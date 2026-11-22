//! Notifications and sounds, per Telegram scope plus this client's own cues.

use std::rc::{Rc, Weak};

use adw::prelude::*;
use glib::clone;
use tg_core::account::{NotificationScope, ScopeSettings};
use tg_i18n::t;

use super::{category, on_open, read_back_failed, read_failed, Ctx, Generation, Serial};
use crate::announcer::Class;

/// One scope's three switches, and the queue its reads and writes share.
struct ScopeRows {
    scope: NotificationScope,
    enabled: adw::SwitchRow,
    preview: adw::SwitchRow,
    pinned: adw::SwitchRow,
    /// Every read and write of this scope, one at a time. Each flip is a
    /// read-modify-write of the whole object, and two in flight together
    /// read the same object: the second write put back what the first had
    /// changed, while the first switch went on showing it.
    queue: Serial,
    /// Advanced by every flip, so a read queued before one cannot redraw the
    /// switches over it.
    flips: Generation,
}

/// Which of a scope's switches was flipped. Each writes its own field and
/// nothing else.
#[derive(Clone, Copy)]
enum Field {
    Enabled,
    Preview,
    Pinned,
}

impl Field {
    /// Sets this switch's field in a scope's settings to `on`.
    ///
    /// Notifications on or off is a mute, and a mute has a length: a scope
    /// muted for eight hours by another device is muted, and must stay
    /// muted for eight hours. So `mute_for` is only touched when the answer
    /// actually changes — and never by the other two switches, which used to
    /// write it too and turned every timed mute into a permanent one.
    fn apply(self, settings: &mut ScopeSettings, on: bool) {
        match self {
            Field::Enabled => {
                if settings.is_muted() == on {
                    settings.mute_for = if on { 0 } else { i64::from(i32::MAX) };
                }
            }
            Field::Preview => settings.show_preview = on,
            Field::Pinned => settings.disable_pinned_message_notifications = !on,
        }
    }
}

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "notifications-and-sounds",
        &t!("settings-notifications-title"),
        &t!("settings-notifications-subtitle"),
    )
    .with_icon(
        &[
            "preferences-system-notifications-symbolic",
            "audio-volume-high-symbolic",
        ],
        0,
    );

    let mut scopes = Vec::new();
    for scope in NotificationScope::ALL {
        // Not answerable until the scope has been read: a switch drawn "off"
        // over notifications that are on is a lie one flip away from being
        // written.
        let enabled = adw::SwitchRow::builder()
            .title(t!("settings-notifications-enabled", scope = scope.label()))
            .sensitive(false)
            .build();
        let preview = adw::SwitchRow::builder()
            .title(t!("settings-notifications-preview", scope = scope.label()))
            .subtitle(t!("settings-notifications-preview-subtitle"))
            .sensitive(false)
            .build();
        let pinned = adw::SwitchRow::builder()
            .title(t!("settings-notifications-pinned", scope = scope.label()))
            .sensitive(false)
            .build();
        row.add_row(&enabled);
        row.add_row(&preview);
        row.add_row(&pinned);

        let rows = Rc::new(ScopeRows {
            scope,
            enabled,
            preview,
            pinned,
            queue: Serial::default(),
            flips: Generation::default(),
        });
        for (field, switch) in [
            (Field::Enabled, &rows.enabled),
            (Field::Preview, &rows.preview),
            (Field::Pinned, &rows.pinned),
        ] {
            // Weak: the scope's rows hold this switch.
            let rows = Rc::downgrade(&rows);
            switch.connect_active_notify(clone!(
                #[strong]
                ctx,
                move |switch| {
                    if ctx.syncing.get() {
                        return;
                    }
                    let Some(rows) = rows.upgrade() else {
                        return;
                    };
                    write(&ctx, &rows, field, switch.is_active());
                }
            ));
        }
        scopes.push(rows);
    }

    // This client's own cue preference lives here, where a user looks for it.
    let cues = adw::SwitchRow::builder()
        .title(t!("settings-notifications-sound-cues"))
        .subtitle(t!("settings-notifications-sound-cues-subtitle"))
        .active(ctx.prefs.get().sound_cues)
        .build();
    row.add_row(&cues);
    cues.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            if ctx.syncing.get() {
                return;
            }
            let on = switch.is_active();
            ctx.prefs.update(|settings| settings.sound_cues = on);
        }
    ));
    super::follow_preferences(
        ctx,
        &cues,
        clone!(
            #[weak]
            cues,
            move |settings: &tg_core::settings::AppSettings| cues.set_active(settings.sound_cues)
        ),
    );

    on_open(
        &row,
        clone!(
            #[strong]
            ctx,
            move || {
                for rows in &scopes {
                    read(&ctx, rows, false);
                }
            }
        ),
    );

    row
}

/// Writes one flip: the scope as the server holds it now, with only this
/// switch's field changed.
fn write(ctx: &Rc<Ctx>, rows: &Rc<ScopeRows>, field: Field, on: bool) {
    rows.flips.advance();
    let ctx = Rc::clone(ctx);
    let weak = Rc::downgrade(rows);
    let scope = rows.scope;
    rows.queue.push(async move {
        // Read-modify-write: the object carries fields this client does not
        // model, and writing a fresh one would reset them.
        let written = async {
            let mut settings = ctx.session.scope_notification_settings(scope).await?;
            field.apply(&mut settings, on);
            ctx.session
                .set_scope_notification_settings(scope, &settings)
                .await
        }
        .await;
        match written {
            Ok(()) => ctx
                .announcer
                .announce(Class::Info, &t!("settings-notifications-updated")),
            Err(error) => {
                tracing::warn!(%error, "notification settings write failed");
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("common-error-detail", error = error.to_string()),
                );
                // The switches go back to what the server holds, read again
                // rather than guessed — unless a newer flip is on its way.
                if let Some(rows) = weak.upgrade() {
                    read(&ctx, &rows, true);
                }
            }
        }
    });
}

/// Reads a scope into its switches, behind any write still queued for it.
/// `recovering` is a refused flip's read-back: the switch still shows it.
fn read(ctx: &Rc<Ctx>, rows: &Rc<ScopeRows>, recovering: bool) {
    let at = rows.flips.current();
    let ctx = Rc::clone(ctx);
    let weak: Weak<ScopeRows> = Rc::downgrade(rows);
    let scope = rows.scope;
    rows.queue.push(async move {
        let read = ctx.session.scope_notification_settings(scope).await;
        let Some(rows) = weak.upgrade() else {
            return;
        };
        match read {
            Ok(settings) => {
                if !rows.flips.is_current(at) {
                    return;
                }
                ctx.quietly(|| {
                    rows.enabled.set_active(!settings.is_muted());
                    rows.preview.set_active(settings.show_preview);
                    rows.pinned
                        .set_active(!settings.disable_pinned_message_notifications);
                });
                // Also takes back the line a failed read left.
                rows.enabled.set_subtitle("");
                for switch in [&rows.enabled, &rows.preview, &rows.pinned] {
                    switch.set_sensitive(true);
                }
            }
            // Never read, the switches stay unanswerable; read before, what
            // they show may be old — after a refused flip it is. Either way
            // the first of them says why, unless a newer flip is on its way,
            // whose own write decides. The switches keep their sensitivity:
            // one turned insensitive under the reading cursor drops focus.
            Err(error) => {
                let failed = read_failed("scope notification settings", &error);
                if rows.flips.is_current(at) {
                    rows.enabled.set_subtitle(&failed);
                    if recovering {
                        read_back_failed(&ctx, &error);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn muted_for(seconds: i64) -> ScopeSettings {
        ScopeSettings {
            mute_for: seconds,
            ..ScopeSettings::default()
        }
    }

    #[test]
    fn a_timed_mute_survives_the_other_two_switches() {
        let mut settings = muted_for(8 * 3600);
        Field::Preview.apply(&mut settings, false);
        Field::Pinned.apply(&mut settings, false);
        assert_eq!(settings.mute_for, 8 * 3600);
        assert!(!settings.show_preview);
        assert!(settings.disable_pinned_message_notifications);
    }

    #[test]
    fn the_enabled_switch_changes_the_mute_only_when_the_answer_changes() {
        // Still muted: a timed mute keeps its length.
        let mut settings = muted_for(8 * 3600);
        Field::Enabled.apply(&mut settings, false);
        assert_eq!(settings.mute_for, 8 * 3600);
        // Turned on: unmuted.
        Field::Enabled.apply(&mut settings, true);
        assert_eq!(settings.mute_for, 0);
        // Turned off: muted until the user says otherwise.
        Field::Enabled.apply(&mut settings, false);
        assert_eq!(settings.mute_for, i64::from(i32::MAX));
    }
}
