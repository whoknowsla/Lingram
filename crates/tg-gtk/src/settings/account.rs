//! Account category: the profile other people see, plus logging out.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_i18n::t;

use super::{category, on_open, run, Ctx, Generation};
use crate::announcer::Class;

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "account",
        &t!("settings-account-title"),
        &t!("settings-account-subtitle"),
    )
    .with_icon(&["avatar-default-symbolic"], 5);

    let first = adw::EntryRow::builder()
        .title(t!("settings-account-first-name"))
        .show_apply_button(true)
        .build();
    let last = adw::EntryRow::builder()
        .title(t!("settings-account-last-name"))
        .show_apply_button(true)
        .build();
    let username = adw::EntryRow::builder()
        .title(t!("settings-account-username"))
        .show_apply_button(true)
        .build();
    let bio = adw::EntryRow::builder()
        .title(t!("settings-account-bio"))
        .show_apply_button(true)
        .build();
    let phone = super::action_row(&t!("settings-account-phone"), "—");

    for entry in [&first, &last, &username, &bio] {
        row.add_row(entry);
    }
    row.add_row(&phone);

    // Whether the fields hold what the server has, from a read made on this
    // visit. False until the read lands, and after it fails.
    let profile_read = Rc::new(Cell::new(false));
    // Each visit's read takes a stamp; only the newest one fills the fields.
    let reads = Generation::default();

    // Name is one TDLib call for both halves, so either apply sends both —
    // which is why it waits for the read: a half that was never filled in
    // would be sent as empty, and erase that half of the name on the server.
    for entry in [&first, &last] {
        entry.connect_apply(clone!(
            #[strong]
            ctx,
            #[strong]
            profile_read,
            #[weak]
            first,
            #[weak]
            last,
            move |_| {
                if ctx.syncing.get() {
                    return;
                }
                if !profile_read.get() {
                    ctx.announcer
                        .announce(Class::Urgent, &t!("settings-account-name-not-read"));
                    return;
                }
                let (first_name, last_name) = (first.text().to_string(), last.text().to_string());
                let session = Arc::clone(&ctx.session);
                run(&ctx, t!("settings-account-name-updated"), async move {
                    session.set_name(&first_name, &last_name).await
                });
            }
        ));
    }

    // Username and bio are one field each, so neither sends anything it does
    // not show. They still wait for the read: before it lands — or after it
    // failed — the field shows nothing, or what an earlier visit read, while
    // the server may hold something else, and an apply would replace a value
    // the user was never shown.
    username.connect_apply(clone!(
        #[strong]
        ctx,
        #[strong]
        profile_read,
        move |entry| {
            if ctx.syncing.get() {
                return;
            }
            if !profile_read.get() {
                ctx.announcer
                    .announce(Class::Urgent, &t!("settings-account-username-not-read"));
                return;
            }
            let value = entry.text().trim().trim_start_matches('@').to_owned();
            let session = Arc::clone(&ctx.session);
            run(&ctx, t!("settings-account-username-updated"), async move {
                session.set_username(&value).await
            });
        }
    ));

    bio.connect_apply(clone!(
        #[strong]
        ctx,
        #[strong]
        profile_read,
        move |entry| {
            if ctx.syncing.get() {
                return;
            }
            if !profile_read.get() {
                ctx.announcer
                    .announce(Class::Urgent, &t!("settings-account-bio-not-read"));
                return;
            }
            let value = entry.text().to_string();
            let session = Arc::clone(&ctx.session);
            run(&ctx, t!("settings-account-bio-updated"), async move {
                session.set_bio(&value).await
            });
        }
    ));

    let (logout_row, logout) = super::destructive_button_row(
        &t!("settings-account-log-out"),
        &t!("settings-account-log-out-subtitle"),
        &t!("settings-account-log-out"),
    );
    row.add_row(&logout_row);
    logout.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx = Rc::clone(&ctx);
            glib::spawn_future_local(async move {
                if super::confirm(
                    &ctx,
                    &t!("settings-account-log-out-heading"),
                    &t!("settings-account-log-out-body"),
                    &t!("settings-account-log-out"),
                )
                .await
                {
                    // Success needs no word here: the account's own sign-out
                    // handling takes the surface away. A refusal does, since
                    // the session is still live on the server — unless the
                    // client already reported logging out, when the request
                    // only lost a race with a sign-out that is happening.
                    if let Err(error) = ctx.session.logout().await {
                        if ctx.session.logged_out() {
                            // Still written down, so the refusal is never
                            // lost: only the announcement is spared.
                            tracing::debug!(%error, "sign-out request refused while logging out");
                        } else {
                            tracing::warn!(%error, "sign-out failed");
                            ctx.announcer.announce(
                                Class::Urgent,
                                &t!("common-error-detail", error = error.to_string()),
                            );
                        }
                    }
                }
            });
        }
    ));

    // Held weakly across the round trip, so a page torn down meanwhile is
    // neither kept alive by its own read nor written into afterwards.
    let fields = [&first, &last, &username, &bio].map(|entry| entry.downgrade());
    let phone = phone.downgrade();
    let ctx = Rc::clone(ctx);
    on_open(&row, move || {
        let stamp = reads.advance();
        profile_read.set(false);
        // What each field says as the read goes out. A field that says
        // anything else when the answer lands has been typed into since,
        // and the answer does not overwrite what the user is writing.
        let sent: Vec<Option<glib::GString>> = fields
            .iter()
            .map(|field| field.upgrade().map(|entry| entry.text()))
            .collect();
        let ctx = Rc::clone(&ctx);
        let (fields, phone) = (fields.clone(), phone.clone());
        let (reads, profile_read) = (reads.clone(), Rc::clone(&profile_read));
        glib::spawn_future_local(async move {
            let read = ctx.session.get_my_profile().await;
            if !reads.is_current(stamp) {
                return;
            }
            let tg_core::account::MyProfile {
                user: me,
                bio: bio_text,
                username: username_text,
            } = match read {
                Ok(profile) => profile,
                Err(error) => {
                    tracing::warn!(%error, "own profile read failed");
                    ctx.announcer.announce(
                        Class::Urgent,
                        &t!(
                            "settings-account-profile-unreadable",
                            error = error.to_string()
                        ),
                    );
                    return;
                }
            };
            let answers = [
                me.first_name.as_str(),
                me.last_name.as_str(),
                username_text.as_str(),
                bio_text.as_str(),
            ];
            ctx.quietly(|| {
                for ((field, sent), answer) in fields.iter().zip(&sent).zip(answers) {
                    if let Some(entry) = field.upgrade() {
                        if sent.as_ref() == Some(&entry.text()) {
                            entry.set_text(answer);
                        }
                    }
                }
                if let Some(phone) = phone.upgrade() {
                    phone.set_subtitle(if me.phone_number.is_empty() {
                        "—"
                    } else {
                        me.phone_number.as_str()
                    });
                }
            });
            profile_read.set(true);
        });
    });

    row
}
