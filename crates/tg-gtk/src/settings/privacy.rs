//! Privacy and security: who can see what, per-person exceptions, two-step
//! verification, blocked people.

use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::{BlockedSender, PrivacyRule, PrivacySetting};
use tg_i18n::t;

use super::dialogs;
use super::{button_row, category, on_open, run, Ctx, DynamicRows};
use crate::announcer::Class;

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "privacy-and-security",
        &t!("settings-privacy-title"),
        &t!("settings-privacy-subtitle"),
    )
    .with_icon(&["channel-secure-symbolic", "security-high-symbolic"], 3);

    let labels: Vec<String> = PrivacyRule::ALL.iter().map(|r| r.label()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut combos = Vec::new();
    for setting in PrivacySetting::ALL {
        let (combo_row, combo) =
            super::choice_row(&setting.label(), &t!("settings-privacy-who"), &labels, 0);
        row.add_row(combo_row.widget());
        combo.connect_selected_notify(clone!(
            #[strong]
            ctx,
            #[strong]
            combo_row,
            move |combo| {
                if ctx.syncing.get() {
                    return;
                }
                let Some(base) = PrivacyRule::ALL.get(combo.selected() as usize).copied() else {
                    return;
                };
                let ctx2 = Rc::clone(&ctx);
                let combo_row = combo_row.clone();
                run(&ctx, t!("settings-privacy-updated"), async move {
                    // Read first: the per-person exceptions another device set
                    // must survive a change to the broad answer.
                    // A failed read writes nothing: a default written back
                    // would delete every exception and could loosen the
                    // answer the server actually holds.
                    let mut rules = ctx2.session.privacy_rules(setting).await?;
                    rules.base = base;
                    let result = ctx2.session.set_privacy_rules(setting, &rules).await;
                    if result.is_ok() {
                        combo_row.set_subtitle(&rules.describe());
                    }
                    result
                });
            }
        ));

        // Exceptions live one row below the answer they modify.
        let (always_row, always) = button_row(
            &t!(
                "settings-privacy-always-allow-row",
                setting = setting.label()
            ),
            &t!("settings-privacy-always-allow-subtitle"),
            &t!("settings-privacy-choose"),
        );
        let (never_row, never) = button_row(
            &t!(
                "settings-privacy-never-allow-row",
                setting = setting.label()
            ),
            &t!("settings-privacy-never-allow-subtitle"),
            &t!("settings-privacy-choose"),
        );
        row.add_row(&always_row);
        row.add_row(&never_row);

        for (button, allow) in [(&always, true), (&never, false)] {
            button.connect_clicked(clone!(
                #[strong]
                ctx,
                #[strong]
                combo_row,
                move |_| {
                    let ctx = Rc::clone(&ctx);
                    let combo_row = combo_row.clone();
                    glib::spawn_future_local(async move {
                        let rules = match ctx.session.privacy_rules(setting).await {
                            Ok(rules) => rules,
                            Err(error) => {
                                tracing::warn!(%error, "privacy rules read failed; not editing");
                                ctx.announcer.announce(
                                    Class::Urgent,
                                    &t!("settings-privacy-setting-unreadable"),
                                );
                                return;
                            }
                        };
                        let selected = if allow {
                            rules.allowed_users.clone()
                        } else {
                            rules.restricted_users.clone()
                        };
                        let title = if allow {
                            t!("settings-privacy-always-allow")
                        } else {
                            t!("settings-privacy-never-allow")
                        };
                        let ctx2 = Rc::clone(&ctx);
                        dialogs::pick_users(&ctx, &title, selected, move |chosen| {
                            let ctx3 = Rc::clone(&ctx2);
                            let mut rules = rules.clone();
                            if allow {
                                rules.allowed_users = chosen;
                            } else {
                                rules.restricted_users = chosen;
                            }
                            let combo_row = combo_row.clone();
                            run(
                                &ctx2,
                                t!("settings-privacy-exceptions-updated"),
                                async move {
                                    let result =
                                        ctx3.session.set_privacy_rules(setting, &rules).await;
                                    if result.is_ok() {
                                        combo_row.set_subtitle(&rules.describe());
                                    }
                                    result
                                },
                            );
                        });
                    });
                }
            ));
        }
        combos.push((setting, combo, combo_row));
    }

    // -- Message database on disk ------------------------------------------
    // Read from the session rather than remembered: the answer is settled
    // asynchronously during bootstrap, and a machine whose password store is
    // unlocked later gives a different one.
    let storage_row = super::action_row(
        &t!("settings-privacy-storage"),
        &t!("settings-privacy-checking"),
    );
    row.add_row(&storage_row);

    // -- Two-step verification --------------------------------------------
    let (password_row, password_button) = button_row(
        &t!("settings-two-step-title"),
        &t!("common-reading"),
        &t!("settings-privacy-change"),
    );
    row.add_row(&password_row);

    // -- Blocked people ----------------------------------------------------
    let blocked_header = super::action_row(&t!("settings-privacy-blocked"), &t!("common-reading"));
    row.add_row(&blocked_header);
    let blocked_rows = Rc::new(DynamicRows::default());

    let reload = {
        let ctx = Rc::clone(ctx);
        let row = row.clone();
        let blocked_rows = Rc::clone(&blocked_rows);
        let password_row = password_row.clone();
        let blocked_header = blocked_header.clone();
        let storage_row = storage_row.clone();
        move || {
            for (setting, combo, combo_row) in combos.clone() {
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
                        combo.set_selected(index);
                        combo_row.set_subtitle(&rules.describe());
                    });
                });
            }

            storage_row.set_subtitle(&tg_summary::storage_protection_status(
                &ctx.session.storage_protection().borrow(),
            ));

            let ctx_password = Rc::clone(&ctx);
            let password_row = password_row.clone();
            glib::spawn_future_local(async move {
                if let Ok(state) = ctx_password.session.password_state().await {
                    password_row.set_subtitle(&state.describe());
                }
            });

            let ctx_blocked = Rc::clone(&ctx);
            let row = row.clone();
            let blocked_rows = Rc::clone(&blocked_rows);
            let blocked_header = blocked_header.clone();
            glib::spawn_future_local(async move {
                let Ok(senders) = ctx_blocked.session.blocked_senders().await else {
                    return;
                };
                blocked_rows.clear(&row);
                blocked_header
                    .set_subtitle(&t!("settings-privacy-blocked-count", count = senders.len()));
                for sender in senders {
                    let entry = blocked_row(&ctx_blocked, &row, &blocked_header, &sender).await;
                    blocked_rows.add(&row, &entry);
                }
            });
        }
    };

    password_button.connect_clicked(clone!(
        #[strong]
        ctx,
        #[strong]
        password_row,
        move |_| {
            let ctx = Rc::clone(&ctx);
            let password_row = password_row.clone();
            glib::spawn_future_local(async move {
                let has_password = ctx
                    .session
                    .password_state()
                    .await
                    .is_ok_and(|state| state.has_password);
                let ctx2 = Rc::clone(&ctx);
                dialogs::two_step(&ctx, has_password, move || {
                    // Refresh the subtitle from the server, not from what we
                    // think we just did.
                    let ctx3 = Rc::clone(&ctx2);
                    let password_row = password_row.clone();
                    glib::spawn_future_local(async move {
                        if let Ok(state) = ctx3.session.password_state().await {
                            password_row.set_subtitle(&state.describe());
                        }
                    });
                });
            });
        }
    ));

    on_open(&row, reload);
    row
}

async fn blocked_row(
    ctx: &Rc<Ctx>,
    category: &super::Category,
    landing: &adw::ActionRow,
    sender: &BlockedSender,
) -> adw::ActionRow {
    let name = if sender.user_id != 0 {
        ctx.session
            .store
            .user(sender.user_id)
            .map(|u| u.full_name())
            .unwrap_or_else(|| {
                t!(
                    "settings-user-fallback-name",
                    id = sender.user_id.to_string()
                )
            })
    } else {
        ctx.session
            .get_chat(sender.chat_id)
            .await
            .map(|c| c.title)
            .unwrap_or_else(|_| {
                t!(
                    "settings-chat-fallback-name",
                    id = sender.chat_id.to_string()
                )
            })
    };
    let (row, button) = button_row(
        &name,
        &t!("settings-privacy-blocked-row"),
        &t!("settings-privacy-unblock"),
    );
    let sender = sender.clone();
    let category = category.clone();
    let landing: gtk::Widget = landing.clone().upcast();
    button.connect_clicked(clone!(
        #[strong]
        ctx,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            let sender = sender.clone();
            super::run_and_reload(
                &ctx,
                &category,
                Some(landing.clone()),
                t!("settings-privacy-unblocked"),
                async move { ctx2.session.unblock_sender(&sender).await },
            );
        }
    ));
    row
}

#[cfg(test)]
mod tests {
    use tg_i18n::{t, with_language};

    #[test]
    fn blocked_count_and_exception_rows_read_in_both_languages() {
        let blocked = |count: usize| t!("settings-privacy-blocked-count", count = count);
        assert_eq!(blocked(0), "Nobody is blocked");
        assert_eq!(blocked(1), "1 person");
        assert_eq!(blocked(4), "4 people");
        with_language("tr", || {
            assert_eq!(blocked(0), "Engellenen kimse yok");
            assert_eq!(blocked(1), "1 kullanıcı");
            assert_eq!(blocked(4), "4 kullanıcı");
            assert_eq!(
                t!(
                    "settings-privacy-never-allow-row",
                    setting = tg_core::account::PrivacySetting::Calls.label()
                ),
                "Aramalar — hiçbir zaman izin verme"
            );
        });
    }
}
