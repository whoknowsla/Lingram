//! Notifications and sounds, per Telegram scope plus this client's own cues.

use std::rc::Rc;

use glib::clone;
use tg_core::account::NotificationScope;
use tg_i18n::t;

use super::{category, on_open, run, Ctx};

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
        let enabled = adw::SwitchRow::builder()
            .title(t!("settings-notifications-enabled", scope = scope.label()))
            .build();
        let preview = adw::SwitchRow::builder()
            .title(t!("settings-notifications-preview", scope = scope.label()))
            .subtitle(t!("settings-notifications-preview-subtitle"))
            .build();
        let pinned = adw::SwitchRow::builder()
            .title(t!("settings-notifications-pinned", scope = scope.label()))
            .build();
        row.add_row(&enabled);
        row.add_row(&preview);
        row.add_row(&pinned);

        for switch in [&enabled, &preview, &pinned] {
            switch.connect_active_notify(clone!(
                #[strong]
                ctx,
                #[weak]
                enabled,
                #[weak]
                preview,
                #[weak]
                pinned,
                move |_| {
                    if ctx.syncing.get() {
                        return;
                    }
                    let (muted, show_preview, pinned_on) = (
                        !enabled.is_active(),
                        preview.is_active(),
                        pinned.is_active(),
                    );
                    let ctx2 = Rc::clone(&ctx);
                    run(&ctx, t!("settings-notifications-updated"), async move {
                        // Read-modify-write: the object carries fields this
                        // client does not model, and writing a fresh one
                        // would reset them.
                        let mut settings = ctx2.session.scope_notification_settings(scope).await?;
                        settings.mute_for = if muted { i32::MAX as i64 } else { 0 };
                        settings.show_preview = show_preview;
                        settings.disable_pinned_message_notifications = !pinned_on;
                        ctx2.session
                            .set_scope_notification_settings(scope, &settings)
                            .await
                    });
                }
            ));
        }
        scopes.push((scope, enabled, preview, pinned));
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
            let on = switch.is_active();
            ctx.prefs.update(|settings| settings.sound_cues = on);
        }
    ));

    on_open(
        &row,
        clone!(
            #[strong]
            ctx,
            move || {
                for (scope, enabled, preview, pinned) in scopes.clone() {
                    let ctx = Rc::clone(&ctx);
                    glib::spawn_future_local(async move {
                        let Ok(settings) = ctx.session.scope_notification_settings(scope).await
                        else {
                            return;
                        };
                        ctx.quietly(|| {
                            enabled.set_active(!settings.is_muted());
                            preview.set_active(settings.show_preview);
                            pinned.set_active(!settings.disable_pinned_message_notifications);
                        });
                    });
                }
            }
        ),
    );

    row
}
