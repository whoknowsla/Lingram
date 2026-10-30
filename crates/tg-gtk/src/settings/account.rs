//! Account category: the profile other people see, plus logging out.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_i18n::t;

use super::{category, on_open, run, Ctx};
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

    // Name is one TDLib call for both halves, so either apply sends both.
    for entry in [&first, &last] {
        entry.connect_apply(clone!(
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
                run(&ctx, t!("settings-account-name-updated"), async move {
                    session.set_name(&first_name, &last_name).await
                });
            }
        ));
    }

    username.connect_apply(clone!(
        #[strong]
        ctx,
        move |entry| {
            if ctx.syncing.get() {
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
        move |entry| {
            if ctx.syncing.get() {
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
                        if !ctx.session.logged_out() {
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

    on_open(
        &row,
        clone!(
            #[strong]
            ctx,
            #[weak]
            first,
            #[weak]
            last,
            #[weak]
            username,
            #[weak]
            bio,
            #[weak]
            phone,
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
                    let Ok((me, bio_text, username_text)) = ctx.session.get_my_profile().await
                    else {
                        return;
                    };
                    ctx.quietly(|| {
                        first.set_text(&me.first_name);
                        last.set_text(&me.last_name);
                        username.set_text(&username_text);
                        bio.set_text(&bio_text);
                        phone.set_subtitle(if me.phone_number.is_empty() {
                            "—"
                        } else {
                            me.phone_number.as_str()
                        });
                    });
                });
            }
        ),
    );

    row
}
