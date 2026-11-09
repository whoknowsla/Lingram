//! Privacy and security: who can see what, per-person exceptions, two-step
//! verification, blocked people.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use glib::clone;
use tg_core::account::{BlockedSender, PrivacyRule, PrivacyRules, PrivacySetting};
use tg_i18n::t;

use super::dialogs;
use super::{
    button_row, category, on_open, read_back_failed, read_failed, ChoiceRow, Ctx, DynamicRows,
    Generation, Serial, WeakCategory,
};
use crate::announcer::Class;

/// One privacy setting's chooser, and the queue its reads and writes share.
struct RuleRow {
    setting: PrivacySetting,
    choice: ChoiceRow,
    combo: gtk::DropDown,
    /// Every read and write of this setting, one at a time. Each is a
    /// read-modify-write of the whole rule list, so a change to the broad
    /// answer and an exception edit in flight together both read the same
    /// list, and whichever landed second undid the other.
    queue: Serial,
    /// Advanced by every choice in the combo box, so a read queued before
    /// one cannot put the old answer back over it.
    flips: Generation,
}

pub(super) fn build(ctx: &Rc<Ctx>) -> super::Category {
    let row = category(
        "privacy-and-security",
        &t!("settings-privacy-title"),
        &t!("settings-privacy-subtitle"),
    )
    .with_icon(&["channel-secure-symbolic", "security-high-symbolic"], 3);
    let category = row.downgrade();

    let labels: Vec<String> = PrivacyRule::ALL.iter().map(|r| r.label()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut rules = Vec::new();
    for setting in PrivacySetting::ALL {
        let (choice, combo) =
            super::choice_row(&setting.label(), &t!("settings-privacy-who"), &labels, 0);
        // Not answerable until the rules have been read: the first answer in
        // the list is the most open one, and drawn over a stricter rule it
        // would tell the user they are more exposed — or, touched, make it so.
        combo.set_sensitive(false);
        row.add_row(choice.widget());
        let rule = Rc::new(RuleRow {
            setting,
            choice,
            combo,
            queue: Serial::default(),
            flips: Generation::default(),
        });
        // Weak from here on: the rule row holds these widgets.
        let weak = Rc::downgrade(&rule);

        rule.combo.connect_selected_notify(clone!(
            #[strong]
            ctx,
            #[strong]
            weak,
            move |combo| {
                if ctx.syncing.get() {
                    return;
                }
                let Some(rule) = weak.upgrade() else {
                    return;
                };
                let Some(base) = PrivacyRule::ALL.get(combo.selected() as usize).copied() else {
                    return;
                };
                change_base(&ctx, &rule, base);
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
                weak,
                move |_| edit_exceptions(&ctx, &weak, allow)
            ));
        }
        rules.push(rule);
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
    let password_reads = Generation::default();

    // -- Blocked people ----------------------------------------------------
    let blocked_header = super::action_row(&t!("settings-privacy-blocked"), &t!("common-reading"));
    row.add_row(&blocked_header);
    let blocked = Rc::new(Blocked {
        ctx: Rc::clone(ctx),
        category: category.clone(),
        header: blocked_header,
        rows: DynamicRows::default(),
        reads: Generation::default(),
        more: RefCell::new(None),
        drawing_more: Cell::new(false),
    });

    let reload = {
        let ctx = Rc::clone(ctx);
        let password_row = password_row.clone();
        let password_reads = password_reads.clone();
        move || {
            for rule in &rules {
                read_rules(&ctx, rule, false);
            }

            storage_row.set_subtitle(&tg_summary::storage_protection_status(
                &ctx.session.storage_protection().borrow(),
            ));

            read_password_state(&ctx, &password_row, &password_reads);

            let stamp = blocked.reads.advance();
            let blocked = Rc::clone(&blocked);
            glib::spawn_future_local(async move {
                let senders = match blocked.ctx.session.blocked_senders().await {
                    Ok(senders) => senders,
                    Err(error) => {
                        let failed = read_failed("blocked senders", &error);
                        if blocked.reads.is_current(stamp) {
                            // An older read's rows are not this answer, and
                            // its "Show more" row would draw nothing: its
                            // read is no longer the newest. Neither stays
                            // under a line saying the list could not be read.
                            if let Some(category) = blocked.category.upgrade() {
                                blocked.rows.clear(&category);
                            }
                            blocked.more.replace(None);
                            blocked.header.set_subtitle(&failed);
                        }
                        return;
                    }
                };
                Blocked::show_page(&blocked, Rc::new(senders), 0, stamp).await;
            });
        }
    };

    password_button.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        password_row,
        #[strong]
        password_reads,
        move |_| {
            let ctx = Rc::clone(&ctx);
            let password_reads = password_reads.clone();
            glib::spawn_future_local(async move {
                // Which form opens depends on the answer, so no answer opens
                // none: taken for "no password", it offered to set one over
                // a password that may well exist.
                let has_password = match ctx.session.password_state().await {
                    Ok(state) => state.has_password,
                    Err(error) => {
                        tracing::warn!(%error, "password state read failed; editor not opened");
                        ctx.announcer.announce(
                            Class::Urgent,
                            &t!("settings-two-step-unreadable", error = error.to_string()),
                        );
                        return;
                    }
                };
                let ctx2 = Rc::clone(&ctx);
                let password_row = password_row.downgrade();
                dialogs::two_step(&ctx, has_password, move || {
                    // Refresh the subtitle from the server, not from what we
                    // think we just did.
                    if let Some(password_row) = password_row.upgrade() {
                        read_password_state(&ctx2, &password_row, &password_reads);
                    }
                });
            });
        }
    ));

    on_open(&row, reload);
    row
}

/// Writes a new broad answer: the rules as the server holds them now, with
/// only the broad answer changed, so per-person exceptions set on another
/// device survive. A failed read writes nothing — a default written back
/// would delete every exception and could loosen the answer the server
/// actually holds — and a failed write puts the combo box back to what the
/// server still says.
fn change_base(ctx: &Rc<Ctx>, rule: &Rc<RuleRow>, base: PrivacyRule) {
    rule.flips.advance();
    let ctx = Rc::clone(ctx);
    let weak = Rc::downgrade(rule);
    let setting = rule.setting;
    rule.queue.push(async move {
        let written = async {
            let mut rules = ctx.session.privacy_rules(setting).await?;
            rules.base = base;
            ctx.session.set_privacy_rules(setting, &rules).await?;
            Ok::<_, tg_core::TdError>(rules)
        }
        .await;
        let Some(rule) = weak.upgrade() else {
            return;
        };
        match written {
            Ok(rules) => {
                rule.choice.set_subtitle(&rules.describe());
                ctx.announcer
                    .announce(Class::Info, &t!("settings-privacy-updated"));
            }
            Err(error) => {
                tracing::warn!(%error, "privacy rule write failed");
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("common-error-detail", error = error.to_string()),
                );
                // A privacy control must never show a stricter answer than
                // the one in force.
                read_rules(&ctx, &rule, true);
            }
        }
    });
}

/// Opens the exception editor for one setting's "always" or "never" list.
fn edit_exceptions(ctx: &Rc<Ctx>, rule: &Weak<RuleRow>, allow: bool) {
    let Some(setting) = rule.upgrade().map(|rule| rule.setting) else {
        return;
    };
    let ctx = Rc::clone(ctx);
    let rule = rule.clone();
    glib::spawn_future_local(async move {
        let rules = match ctx.session.privacy_rules(setting).await {
            Ok(rules) => rules,
            Err(error) => {
                tracing::warn!(%error, "privacy rules read failed; not editing");
                ctx.announcer
                    .announce(Class::Urgent, &t!("settings-privacy-setting-unreadable"));
                return;
            }
        };
        let selected = if allow {
            rules.allowed_users
        } else {
            rules.restricted_users
        };
        let title = if allow {
            t!("settings-privacy-always-allow")
        } else {
            t!("settings-privacy-never-allow")
        };
        let ctx2 = Rc::clone(&ctx);
        dialogs::pick_users(&ctx, &title, selected, move |edit| {
            let Some(row) = rule.upgrade() else {
                return;
            };
            let ctx = Rc::clone(&ctx2);
            let weak = rule.clone();
            let at = row.flips.current();
            // The editor may have been open for minutes: the list is read
            // again when the write goes out, and the edit applied to that,
            // so whatever changed in between — this setting's broad answer,
            // its other list, a person added elsewhere — is not undone.
            row.queue.push(async move {
                let written = async {
                    let mut rules = ctx.session.privacy_rules(setting).await?;
                    let list = if allow {
                        &mut rules.allowed_users
                    } else {
                        &mut rules.restricted_users
                    };
                    *list = edit.apply_to(list);
                    ctx.session.set_privacy_rules(setting, &rules).await?;
                    Ok::<_, tg_core::TdError>(rules)
                }
                .await;
                match written {
                    Ok(rules) => {
                        if let Some(rule) = weak.upgrade() {
                            if rule.flips.is_current(at) {
                                show(&ctx, &rule, &rules);
                            }
                        }
                        ctx.announcer
                            .announce(Class::Info, &t!("settings-privacy-exceptions-updated"));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "privacy exceptions write failed");
                        ctx.announcer.announce(
                            Class::Urgent,
                            &t!("common-error-detail", error = error.to_string()),
                        );
                    }
                }
            });
        });
    });
}

/// Reads one setting into its combo box, behind any write still queued.
/// `recovering` is a refused change's read-back: the combo box still shows
/// the answer the server refused.
fn read_rules(ctx: &Rc<Ctx>, rule: &Rc<RuleRow>, recovering: bool) {
    let at = rule.flips.current();
    let ctx = Rc::clone(ctx);
    let weak = Rc::downgrade(rule);
    let setting = rule.setting;
    rule.queue.push(async move {
        let read = ctx.session.privacy_rules(setting).await;
        let Some(rule) = weak.upgrade() else {
            return;
        };
        match read {
            Ok(rules) if rule.flips.is_current(at) => show(&ctx, &rule, &rules),
            Ok(_) => {}
            // Never read: left unanswerable, saying why — not the default
            // answer drawn as if it were the server's. Read before, the
            // answer shown may be old, and after a refused change it is the
            // refused one: said on the row and, then, aloud. The combo box
            // keeps its sensitivity — turned insensitive under the reading
            // cursor it would drop focus — and a newer change on its way
            // decides by its own write.
            Err(error) => {
                let failed = read_failed("privacy rules", &error);
                if rule.flips.is_current(at) {
                    rule.choice.set_subtitle(&failed);
                    if recovering {
                        read_back_failed(&ctx, &error);
                    }
                }
            }
        }
    });
}

/// Draws rules the server gave as the setting's answer.
fn show(ctx: &Ctx, rule: &RuleRow, rules: &PrivacyRules) {
    if let Some(index) = PrivacyRule::ALL.iter().position(|r| *r == rules.base) {
        ctx.quietly(|| rule.combo.set_selected(index as u32));
    }
    rule.choice.set_subtitle(&rules.describe());
    rule.combo.set_sensitive(true);
}

/// The two-step verification row's line, from the server — drawn only by the
/// newest of `reads`: a visit's read and the one after a password change can
/// both be out, and the older answering last would put back "no password"
/// over one just set.
fn read_password_state(ctx: &Rc<Ctx>, password_row: &adw::ActionRow, reads: &Generation) {
    let stamp = reads.advance();
    let ctx = Rc::clone(ctx);
    let reads = reads.clone();
    let password_row = password_row.downgrade();
    glib::spawn_future_local(async move {
        let read = ctx.session.password_state().await;
        let Some(password_row) = password_row.upgrade().filter(|_| reads.is_current(stamp)) else {
            return;
        };
        password_row.set_subtitle(&match read {
            Ok(state) => state.describe(),
            Err(error) => read_failed("password state", &error),
        });
    });
}

/// Blocked senders drawn at a time. The whole list is read, so the count is
/// right and every entry reachable, but a row for each — its name possibly a
/// round trip — built on every visit to Privacy and every unblock ran to
/// thousands of rows on the main thread.
const BLOCKED_PAGE: usize = 100;

/// The blocked-people section: its header, the rows drawn under it, and
/// which read may draw them.
struct Blocked {
    ctx: Rc<Ctx>,
    category: WeakCategory,
    header: adw::ActionRow,
    rows: DynamicRows,
    /// Advanced by every read, so only the newest draws.
    reads: Generation,
    /// The "Show more" row, while senders are left undrawn.
    more: RefCell<Option<adw::ActionRow>>,
    /// A page is being built for "Show more": a second activation meanwhile
    /// would draw the same page twice.
    drawing_more: Cell<bool>,
}

impl Blocked {
    /// Draws `senders` from `start` on, a page of them, then a "Show more"
    /// row while any are left, and returns the first row drawn. A page from
    /// the start replaces whatever an older read drew.
    ///
    /// Every row of the page is built — names may take a round trip each —
    /// before any is drawn, and drawn only by the newest read: clearing first
    /// and adding between awaits let two overlapping reads both clear and
    /// then both add.
    async fn show_page(
        blocked: &Rc<Blocked>,
        senders: Rc<Vec<BlockedSender>>,
        start: usize,
        stamp: u64,
    ) -> Option<adw::ActionRow> {
        let end = (start + BLOCKED_PAGE).min(senders.len());
        let page = senders.get(start..end).unwrap_or_default();
        // The names are read together: a chat's may be a round trip, and a
        // page of them one after another kept every row off the screen until
        // the last had answered.
        let names: Vec<_> = page
            .iter()
            .map(|sender| {
                let ctx = Rc::clone(&blocked.ctx);
                let sender = sender.clone();
                glib::spawn_future_local(async move { blocked_name(&ctx, &sender).await })
            })
            .collect();
        let mut entries = Vec::with_capacity(page.len());
        for (sender, name) in page.iter().zip(names) {
            let name = match name.await {
                Ok(name) => name,
                Err(error) => {
                    tracing::warn!(%error, "blocked sender name read dropped");
                    fallback_name(sender)
                }
            };
            entries.push(blocked_row(
                &blocked.ctx,
                &blocked.category,
                &blocked.header,
                sender,
                &name,
            ));
        }
        let row = blocked
            .category
            .upgrade()
            .filter(|_| blocked.reads.is_current(stamp))?;
        let more = blocked.more.borrow_mut().take();
        if start == 0 {
            blocked.rows.clear(&row);
            blocked
                .header
                .set_subtitle(&t!("settings-privacy-blocked-count", count = senders.len()));
        } else if let Some(more) = more {
            blocked.rows.remove(&row, &more);
        }
        for entry in &entries {
            blocked.rows.add(&row, entry);
        }
        let left = senders.len() - end;
        if left > 0 {
            let more = super::action_row(&t!("settings-pick-more", count = left), "");
            more.set_activatable(true);
            let weak = Rc::downgrade(blocked);
            more.connect_activated(move |_| {
                let Some(blocked) = weak.upgrade() else {
                    return;
                };
                if blocked.drawing_more.replace(true) {
                    return;
                }
                let senders = Rc::clone(&senders);
                glib::spawn_future_local(async move {
                    let first = Blocked::show_page(&blocked, senders, end, stamp).await;
                    blocked.drawing_more.set(false);
                    // Reading goes on where "Show more" was.
                    if let Some(first) = first {
                        first.grab_focus();
                    }
                });
            });
            blocked.rows.add(&row, &more);
            *blocked.more.borrow_mut() = Some(more);
        }
        entries.into_iter().next()
    }
}

/// What a blocked sender's row is called: a person by their name from the
/// store, a chat by its title — a round trip when it is not loaded.
async fn blocked_name(ctx: &Ctx, sender: &BlockedSender) -> String {
    if sender.user_id != 0 {
        ctx.session
            .store
            .user(sender.user_id)
            .map(|u| u.full_name())
            .unwrap_or_else(|| fallback_name(sender))
    } else {
        ctx.session
            .get_chat(sender.chat_id)
            .await
            .map(|c| c.title)
            .unwrap_or_else(|_| fallback_name(sender))
    }
}

/// A blocked sender named by number, when nothing better is known.
fn fallback_name(sender: &BlockedSender) -> String {
    if sender.user_id != 0 {
        t!(
            "settings-user-fallback-name",
            id = sender.user_id.to_string()
        )
    } else {
        t!(
            "settings-chat-fallback-name",
            id = sender.chat_id.to_string()
        )
    }
}

fn blocked_row(
    ctx: &Rc<Ctx>,
    category: &WeakCategory,
    landing: &adw::ActionRow,
    sender: &BlockedSender,
    name: &str,
) -> adw::ActionRow {
    let (row, button) = button_row(
        name,
        &t!("settings-privacy-blocked-row"),
        &t!("settings-privacy-unblock"),
    );
    let sender = sender.clone();
    let category = category.clone();
    button.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        landing,
        move |_| {
            let ctx2 = Rc::clone(&ctx);
            let sender = sender.clone();
            super::run_and_reload(
                &ctx,
                &category,
                Some(landing.clone().upcast()),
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
