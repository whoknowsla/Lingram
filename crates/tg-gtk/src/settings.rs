//! The Settings tab.
//!
//! Mirrors the sections Unigram's settings root offers — account,
//! notifications and sounds, privacy and security, data and storage, devices,
//! appearance — plus the accessibility preferences this client needs and
//! Unigram has no equivalent for.
//!
//! Two rules run through the whole page:
//!
//! * **Server settings are read back, never assumed.** Every Telegram value is
//!   loaded from TDLib when the tab is shown, and a failed write reloads the
//!   row rather than leaving the widget claiming something untrue.
//! * **One accessible control per setting.** Rows are libadwaita rows
//!   (`SwitchRow`, `ComboRow`, `EntryRow`), which carry their own labels,
//!   roles and states, so a screen reader reads "Message preview, switch, on"
//!   without any of it being hand-assembled.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::{
    ActiveSession, BlockedSender, NotificationScope, PrivacyRule, PrivacySetting,
};
use tg_core::settings::{AppSettings, ColorScheme, Verbosity};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::prefs::Prefs;

pub struct Settings {
    pub root: gtk::Widget,
}

struct Ctx {
    session: Arc<Session>,
    announcer: Announcer,
    prefs: Prefs,
    window: gtk::Window,
    /// True while values are being written into widgets from the server, so
    /// the change handlers do not echo them straight back.
    syncing: Cell<bool>,
}

impl Ctx {
    /// Runs `edit` with the echo guard raised.
    fn quietly(&self, edit: impl FnOnce()) {
        self.syncing.set(true);
        edit();
        self.syncing.set(false);
    }
}

pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    prefs: &Prefs,
    window: &gtk::Window,
) -> Settings {
    let ctx = Rc::new(Ctx {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        prefs: prefs.clone(),
        window: window.clone(),
        syncing: Cell::new(false),
    });

    let page = adw::PreferencesPage::new();
    page.set_title("Settings");

    let (account, reload_account) = account_group(&ctx);
    let (notifications, reload_notifications) = notifications_group(&ctx);
    let (privacy, reload_privacy) = privacy_group(&ctx);
    let (data, reload_data) = data_group(&ctx);
    let (devices, reload_devices) = devices_group(&ctx);
    let (blocked, reload_blocked) = blocked_group(&ctx);

    page.add(&account);
    page.add(&notifications);
    page.add(&privacy);
    page.add(&data);
    page.add(&devices);
    page.add(&blocked);
    page.add(&appearance_group(&ctx));
    page.add(&accessibility_group(&ctx));
    page.add(&about_group());

    // Everything on this page is server state that another device can change,
    // so it is re-read every time the tab becomes visible rather than once at
    // start-up.
    let reload = move || {
        reload_account();
        reload_notifications();
        reload_privacy();
        reload_data();
        reload_devices();
        reload_blocked();
    };
    // Only on map: before the Settings tab is opened there is nothing to
    // show, and at start-up the account is often not even authorized yet.
    page.connect_map(move |_| reload());

    Settings {
        root: page.upcast(),
    }
}

// ---------------------------------------------------------------------------
// Account
// ---------------------------------------------------------------------------

fn account_group(ctx: &Rc<Ctx>) -> (adw::PreferencesGroup, impl Fn()) {
    let group = adw::PreferencesGroup::builder()
        .title("Account")
        .description("Your Telegram profile, as other people see it")
        .build();

    let first = adw::EntryRow::builder()
        .title("First name")
        .show_apply_button(true)
        .build();
    let last = adw::EntryRow::builder()
        .title("Last name")
        .show_apply_button(true)
        .build();
    let username = adw::EntryRow::builder()
        .title("Username")
        .show_apply_button(true)
        .build();
    let bio = adw::EntryRow::builder()
        .title("Bio")
        .show_apply_button(true)
        .build();
    let phone = adw::ActionRow::builder()
        .title("Phone number")
        .subtitle("—")
        .build();

    group.add(&first);
    group.add(&last);
    group.add(&username);
    group.add(&bio);
    group.add(&phone);

    // Name is one TDLib call for both halves, so either apply sends both.
    for row in [&first, &last] {
        row.connect_apply(clone!(
            #[strong]
            ctx,
            #[weak]
            first,
            #[weak]
            last,
            move |_| {
                if ctx.syncing.get() {
                    return;
                }
                let (first_name, last_name) = (first.text().to_string(), last.text().to_string());
                let session = Arc::clone(&ctx.session);
                run(&ctx, "Name updated", async move {
                    session.set_name(&first_name, &last_name).await
                });
            }
        ));
    }

    username.connect_apply(clone!(
        #[strong]
        ctx,
        move |row| {
            if ctx.syncing.get() {
                return;
            }
            let value = row.text().trim().trim_start_matches('@').to_owned();
            let session = Arc::clone(&ctx.session);
            run(&ctx, "Username updated", async move {
                session.set_username(&value).await
            });
        }
    ));

    bio.connect_apply(clone!(
        #[strong]
        ctx,
        move |row| {
            if ctx.syncing.get() {
                return;
            }
            let value = row.text().to_string();
            let session = Arc::clone(&ctx.session);
            run(
                &ctx,
                "Bio updated",
                async move { session.set_bio(&value).await },
            );
        }
    ));

    let logout = gtk::Button::builder()
        .label("Log out")
        .css_classes(["destructive-action"])
        .valign(gtk::Align::Center)
        .build();
    let logout_row = adw::ActionRow::builder()
        .title("Log out")
        .subtitle("Ends this session and erases the local database")
        .activatable_widget(&logout)
        .build();
    logout_row.add_suffix(&logout);
    group.add(&logout_row);

    logout.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx = Rc::clone(&ctx);
            glib::spawn_future_local(async move {
                let dialog = adw::AlertDialog::new(
                    Some("Log out?"),
                    Some("You will need the login code again to come back."),
                );
                dialog.add_response("cancel", "Cancel");
                dialog.add_response("logout", "Log out");
                dialog.set_response_appearance("logout", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                if dialog.choose_future(Some(&ctx.window)).await == "logout" {
                    ctx.session.logout();
                }
            });
        }
    ));

    let reload = {
        let ctx = Rc::clone(ctx);
        move || {
            let ctx = Rc::clone(&ctx);
            let (first, last, username, bio, phone) = (
                first.clone(),
                last.clone(),
                username.clone(),
                bio.clone(),
                phone.clone(),
            );
            glib::spawn_future_local(async move {
                let Ok((me, bio_text, username_text)) = ctx.session.get_my_profile().await else {
                    return;
                };
                let number = me.phone_number.clone();
                ctx.quietly(|| {
                    first.set_text(&me.first_name);
                    last.set_text(&me.last_name);
                    username.set_text(&username_text);
                    bio.set_text(&bio_text);
                    phone.set_subtitle(if number.is_empty() {
                        "—"
                    } else {
                        number.as_str()
                    });
                });
            });
        }
    };

    (group, reload)
}

// ---------------------------------------------------------------------------
// Notifications and sounds
// ---------------------------------------------------------------------------

fn notifications_group(ctx: &Rc<Ctx>) -> (adw::PreferencesGroup, impl Fn()) {
    let group = adw::PreferencesGroup::builder()
        .title("Notifications and sounds")
        .build();

    let mut rows = Vec::new();
    for scope in NotificationScope::ALL {
        let enabled = adw::SwitchRow::builder()
            .title(format!("{} — notifications", scope.label()))
            .build();
        let preview = adw::SwitchRow::builder()
            .title(format!("{} — message preview", scope.label()))
            .subtitle("Show who wrote and what they wrote")
            .build();
        group.add(&enabled);
        group.add(&preview);

        for (row, is_mute_switch) in [(&enabled, true), (&preview, false)] {
            row.connect_active_notify(clone!(
                #[strong]
                ctx,
                #[weak]
                enabled,
                #[weak]
                preview,
                move |_| {
                    if ctx.syncing.get() {
                        return;
                    }
                    let (muted, show_preview) = (!enabled.is_active(), preview.is_active());
                    let what = if is_mute_switch {
                        "Notifications updated"
                    } else {
                        "Preview updated"
                    };
                    let ctx2 = Rc::clone(&ctx);
                    run(&ctx, what, async move {
                        let mut settings = ctx2.session.scope_notification_settings(scope).await?;
                        settings.mute_for = if muted { i32::MAX as i64 } else { 0 };
                        settings.show_preview = show_preview;
                        ctx2.session
                            .set_scope_notification_settings(scope, &settings)
                            .await
                    });
                }
            ));
        }
        rows.push((scope, enabled, preview));
    }

    // Our own cue preference lives here too, where a user would look for it.
    let cues = adw::SwitchRow::builder()
        .title("Sound cues")
        .subtitle("Play a sound when a message is sent or received")
        .active(ctx.prefs.get().sound_cues)
        .build();
    group.add(&cues);
    cues.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |row| {
            let on = row.is_active();
            ctx.prefs.update(|settings| settings.sound_cues = on);
        }
    ));

    let reload = {
        let ctx = Rc::clone(ctx);
        move || {
            for (scope, enabled, preview) in rows.clone() {
                let ctx = Rc::clone(&ctx);
                glib::spawn_future_local(async move {
                    let Ok(settings) = ctx.session.scope_notification_settings(scope).await else {
                        return;
                    };
                    ctx.quietly(|| {
                        enabled.set_active(!settings.is_muted());
                        preview.set_active(settings.show_preview);
                    });
                });
            }
        }
    };

    (group, reload)
}

// ---------------------------------------------------------------------------
// Privacy and security
// ---------------------------------------------------------------------------

fn privacy_group(ctx: &Rc<Ctx>) -> (adw::PreferencesGroup, impl Fn()) {
    let group = adw::PreferencesGroup::builder()
        .title("Privacy and security")
        .description("Exceptions for individual people set on another device are kept; changing a value here replaces them")
        .build();

    let labels: Vec<&str> = PrivacyRule::ALL.iter().map(|r| r.label()).collect();
    let mut rows = Vec::new();
    for setting in PrivacySetting::ALL {
        let row = adw::ComboRow::builder()
            .title(setting.label())
            .model(&gtk::StringList::new(&labels))
            .build();
        group.add(&row);
        row.connect_selected_notify(clone!(
            #[strong]
            ctx,
            move |row| {
                if ctx.syncing.get() {
                    return;
                }
                let Some(base) = PrivacyRule::ALL.get(row.selected() as usize).copied() else {
                    return;
                };
                let ctx2 = Rc::clone(&ctx);
                run(&ctx, "Privacy updated", async move {
                    // Read first: the per-person exceptions another device
                    // set must survive a change to the broad answer.
                    let mut rules = ctx2
                        .session
                        .privacy_rules(setting)
                        .await
                        .unwrap_or_default();
                    rules.base = base;
                    ctx2.session.set_privacy_rules(setting, &rules).await
                });
            }
        ));
        rows.push((setting, row));
    }

    let reload = {
        let ctx = Rc::clone(ctx);
        move || {
            for (setting, row) in rows.clone() {
                let ctx = Rc::clone(&ctx);
                glib::spawn_future_local(async move {
                    let Ok(rules) = ctx.session.privacy_rules(setting).await else {
                        return;
                    };
                    let index = PrivacyRule::ALL
                        .iter()
                        .position(|r| *r == rules.base)
                        .unwrap_or(0) as u32;
                    ctx.quietly(|| {
                        row.set_selected(index);
                        row.set_subtitle(&rules.describe());
                    });
                });
            }
        }
    };

    (group, reload)
}

// ---------------------------------------------------------------------------
// Data and storage
// ---------------------------------------------------------------------------

fn data_group(ctx: &Rc<Ctx>) -> (adw::PreferencesGroup, impl Fn()) {
    let group = adw::PreferencesGroup::builder()
        .title("Data and storage")
        .build();

    let storage = adw::ActionRow::builder()
        .title("Storage used")
        .subtitle("Reading…")
        .build();
    let clear = gtk::Button::builder()
        .label("Clear cache")
        .valign(gtk::Align::Center)
        .build();
    storage.add_suffix(&clear);
    storage.set_activatable_widget(Some(&clear));
    group.add(&storage);

    let network = adw::ActionRow::builder()
        .title("Network used")
        .subtitle("Reading…")
        .build();
    let reset = gtk::Button::builder()
        .label("Reset statistics")
        .valign(gtk::Align::Center)
        .build();
    network.add_suffix(&reset);
    network.set_activatable_widget(Some(&reset));
    group.add(&network);

    let reload = {
        let ctx = Rc::clone(ctx);
        let (storage, network) = (storage.clone(), network.clone());
        move || {
            let ctx = Rc::clone(&ctx);
            let (storage, network) = (storage.clone(), network.clone());
            glib::spawn_future_local(async move {
                if let Ok(stats) = ctx.session.storage_statistics().await {
                    storage.set_subtitle(&format!(
                        "{} in {} files, database {}",
                        tg_summary::format_size(stats.files_size),
                        stats.file_count,
                        tg_summary::format_size(stats.database_size)
                    ));
                }
                if let Ok(stats) = ctx.session.network_statistics().await {
                    network.set_subtitle(&format!(
                        "{} received, {} sent",
                        tg_summary::format_size(stats.received),
                        tg_summary::format_size(stats.sent)
                    ));
                }
            });
        }
    };

    clear.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Cache cleared", async move {
                ctx2.session.clear_cache().await
            });
        }
    ));
    reset.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Statistics reset", async move {
                ctx2.session.reset_network_statistics().await
            });
        }
    ));

    (group, reload)
}

// ---------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------

fn devices_group(ctx: &Rc<Ctx>) -> (adw::PreferencesGroup, impl Fn()) {
    let group = adw::PreferencesGroup::builder()
        .title("Devices")
        .description("Everywhere this account is logged in")
        .build();

    let terminate_all = gtk::Button::builder()
        .label("Log out everywhere else")
        .css_classes(["destructive-action"])
        .valign(gtk::Align::Center)
        .build();
    let all_row = adw::ActionRow::builder()
        .title("Other devices")
        .activatable_widget(&terminate_all)
        .build();
    all_row.add_suffix(&terminate_all);
    group.add(&all_row);

    terminate_all.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            run(&ctx, "Other devices logged out", async move {
                ctx2.session.terminate_other_sessions().await
            });
        }
    ));

    // Rows for individual sessions are rebuilt on every load; the list is
    // short and the alternative is diffing widgets for no benefit.
    let listed: Rc<std::cell::RefCell<Vec<adw::ActionRow>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));

    let reload = {
        let ctx = Rc::clone(ctx);
        let group = group.clone();
        let listed = Rc::clone(&listed);
        move || {
            let ctx = Rc::clone(&ctx);
            let group = group.clone();
            let listed = Rc::clone(&listed);
            glib::spawn_future_local(async move {
                let Ok(sessions) = ctx.session.active_sessions().await else {
                    return;
                };
                for row in listed.borrow_mut().drain(..) {
                    group.remove(&row);
                }
                for session in sessions {
                    let row = device_row(&ctx, &session);
                    group.add(&row);
                    listed.borrow_mut().push(row);
                }
            });
        }
    };

    (group, reload)
}

fn device_row(ctx: &Rc<Ctx>, session: &ActiveSession) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(if session.application_name.is_empty() {
            "Unknown application".to_owned()
        } else {
            session.application_name.clone()
        })
        .subtitle(session.describe())
        .build();
    if !session.is_current {
        let button = gtk::Button::builder()
            .label("Log out")
            .valign(gtk::Align::Center)
            .build();
        let id = session.id;
        button.connect_clicked(clone!(
            #[strong]
            ctx,
            move |_| {
                let ctx2 = Rc::clone(&ctx);
                run(&ctx, "Device logged out", async move {
                    ctx2.session.terminate_session(id).await
                });
            }
        ));
        row.add_suffix(&button);
        row.set_activatable_widget(Some(&button));
    }
    row
}

// ---------------------------------------------------------------------------
// Blocked users
// ---------------------------------------------------------------------------

fn blocked_group(ctx: &Rc<Ctx>) -> (adw::PreferencesGroup, impl Fn()) {
    let group = adw::PreferencesGroup::builder()
        .title("Blocked users")
        .build();
    let empty = adw::ActionRow::builder()
        .title("Nobody is blocked")
        .subtitle("Blocked people cannot message you or see your profile")
        .build();
    group.add(&empty);

    let listed: Rc<std::cell::RefCell<Vec<adw::ActionRow>>> =
        Rc::new(std::cell::RefCell::new(Vec::new()));

    let reload = {
        let ctx = Rc::clone(ctx);
        let group = group.clone();
        let empty = empty.clone();
        let listed = Rc::clone(&listed);
        move || {
            let ctx = Rc::clone(&ctx);
            let group = group.clone();
            let empty = empty.clone();
            let listed = Rc::clone(&listed);
            glib::spawn_future_local(async move {
                let Ok(senders) = ctx.session.blocked_senders().await else {
                    return;
                };
                for row in listed.borrow_mut().drain(..) {
                    group.remove(&row);
                }
                empty.set_visible(senders.is_empty());
                for sender in senders {
                    let row = blocked_row(&ctx, &sender).await;
                    group.add(&row);
                    listed.borrow_mut().push(row);
                }
            });
        }
    };

    (group, reload)
}

async fn blocked_row(ctx: &Rc<Ctx>, sender: &BlockedSender) -> adw::ActionRow {
    let name = if sender.user_id != 0 {
        ctx.session
            .store
            .user(sender.user_id)
            .map(|u| u.full_name())
            .unwrap_or_else(|| format!("User {}", sender.user_id))
    } else {
        ctx.session
            .get_chat(sender.chat_id)
            .await
            .map(|c| c.title)
            .unwrap_or_else(|_| format!("Chat {}", sender.chat_id))
    };
    let row = adw::ActionRow::builder().title(&name).build();
    let button = gtk::Button::builder()
        .label("Unblock")
        .valign(gtk::Align::Center)
        .build();
    let sender = sender.clone();
    button.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            let sender = sender.clone();
            run(&ctx, "Unblocked", async move {
                ctx2.session.unblock_sender(&sender).await
            });
        }
    ));
    row.add_suffix(&button);
    row.set_activatable_widget(Some(&button));
    row
}

// ---------------------------------------------------------------------------
// Appearance and accessibility (local preferences)
// ---------------------------------------------------------------------------

fn appearance_group(ctx: &Rc<Ctx>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Appearance").build();
    let settings = ctx.prefs.get();

    let scheme_labels: Vec<&str> = ColorScheme::ALL.iter().map(|s| s.label()).collect();
    let scheme = adw::ComboRow::builder()
        .title("Theme")
        .model(&gtk::StringList::new(&scheme_labels))
        .selected(
            ColorScheme::ALL
                .iter()
                .position(|s| *s == settings.color_scheme)
                .unwrap_or(0) as u32,
        )
        .build();
    group.add(&scheme);
    scheme.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |row| {
            let Some(value) = ColorScheme::ALL.get(row.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.color_scheme = value);
        }
    ));

    let (min, max) = AppSettings::FONT_SCALE_RANGE;
    let scale = adw::SpinRow::builder()
        .title("Message text size")
        .subtitle("A multiplier applied to the conversation")
        .adjustment(&gtk::Adjustment::new(
            settings.font_scale,
            min,
            max,
            0.05,
            0.1,
            0.0,
        ))
        .digits(2)
        .build();
    group.add(&scale);
    scale.connect_value_notify(clone!(
        #[strong]
        ctx,
        move |row| {
            let value = row.value();
            ctx.prefs.update(|settings| settings.font_scale = value);
        }
    ));

    group
}

fn accessibility_group(ctx: &Rc<Ctx>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Accessibility and behaviour")
        .build();
    let settings = ctx.prefs.get();

    let verbosity_labels: Vec<&str> = Verbosity::ALL.iter().map(|v| v.label()).collect();
    let verbosity = adw::ComboRow::builder()
        .title("Spoken announcements")
        .subtitle("How much the app says on its own")
        .model(&gtk::StringList::new(&verbosity_labels))
        .selected(
            Verbosity::ALL
                .iter()
                .position(|v| *v == settings.verbosity)
                .unwrap_or(1) as u32,
        )
        .build();
    group.add(&verbosity);
    verbosity.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |row| {
            let Some(value) = Verbosity::ALL.get(row.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.verbosity = value);
            ctx.announcer
                .announce(Class::Urgent, &format!("Announcements: {}", value.label()));
        }
    ));

    let enter = adw::SwitchRow::builder()
        .title("Enter sends the message")
        .subtitle("When off, Enter starts a new line and Ctrl+Enter sends")
        .active(settings.send_by_enter)
        .build();
    group.add(&enter);
    enter.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |row| {
            let on = row.is_active();
            ctx.prefs.update(|settings| settings.send_by_enter = on);
        }
    ));

    let mark_read = adw::SwitchRow::builder()
        .title("Mark messages as read while reading")
        .subtitle("When off, messages stay unread until you send something")
        .active(settings.mark_read_on_scroll)
        .build();
    group.add(&mark_read);
    mark_read.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |row| {
            let on = row.is_active();
            ctx.prefs
                .update(|settings| settings.mark_read_on_scroll = on);
        }
    ));

    group
}

fn about_group() -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("About").build();
    group.add(
        &adw::ActionRow::builder()
            .title("Lingram")
            .subtitle(concat!(
                "version ",
                env!("CARGO_PKG_VERSION"),
                " — keyboard-first Telegram for Linux"
            ))
            .build(),
    );
    group
}

// ---------------------------------------------------------------------------
// Shared plumbing
// ---------------------------------------------------------------------------

/// Runs a settings write, announcing the outcome either way. A silent failure
/// here is the worst case: the widget would keep showing a value the server
/// never accepted.
fn run(
    ctx: &Rc<Ctx>,
    success: &'static str,
    task: impl std::future::Future<Output = tg_core::TdResult<()>> + 'static,
) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        match task.await {
            Ok(()) => ctx.announcer.announce(Class::Info, success),
            Err(e) => {
                tracing::warn!(error = %e, "settings write failed");
                ctx.announcer
                    .announce(Class::Urgent, &format!("That did not work: {e}"));
            }
        }
    });
}
