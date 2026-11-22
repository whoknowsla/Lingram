//! Privacy and security: who can see what, per-person exceptions, two-step
//! verification, blocked people, and the contact data Telegram keeps.
//!
//! The page is three short sections rather than one long list. **Privacy**
//! has one row per setting, read as the setting and its answer ("Phone
//! number. My contacts, 2 always allowed"); Enter opens that setting's own
//! page, which holds its question, its two exception lists and, where one
//! belongs with it, a second setting about the same thing. **Security** and
//! **Contacts** hold the rest. Back returns to the row the page was opened
//! from.
//!
//! Every page reads its settings from the server each time it is shown.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use glib::clone;
use tg_core::account::{BlockedSender, PrivacyRule, PrivacyRules, PrivacySetting};
use tg_i18n::t;

use super::dialogs;
use super::{
    button_row, category, clamped, on_open, read_back_failed, read_failed, ChoiceRow, Ctx,
    Generation, Serial,
};
use crate::announcer::Class;
use crate::focus;
use crate::widgets::{page_shell, status_label};

/// One privacy setting's question and exceptions, and the queue its reads
/// and writes share.
struct RuleRow {
    setting: PrivacySetting,
    choice: ChoiceRow,
    combo: gtk::DropDown,
    /// The answers the drop-down offers now, in its order.
    shown: RefCell<Vec<PrivacyRule>>,
    /// The always-allow and never-allow rows, for a setting that takes
    /// exceptions.
    always: Option<adw::ActionRow>,
    never: Option<adw::ActionRow>,
    /// The setting's row on the main page, for the setting a page is named
    /// after.
    summary: Option<SummaryRow>,
    /// Every read and write of this setting, one at a time. Each is a
    /// read-modify-write of the whole rule list, so a change to the broad
    /// answer and an exception edit in flight together both read the same
    /// list, and whichever landed second undid the other.
    queue: Serial,
    /// Advanced by every choice in the drop-down, so a read queued before
    /// one cannot put the old answer back over it.
    flips: Generation,
}

/// A row read as one sentence, "Title. Summary", whose summary changes.
/// Built by hand for the reason every readable row here is: libadwaita's
/// rows expose their title and subtitle as label children, which a screen
/// reader then reads a second time.
#[derive(Clone)]
struct SummaryRow {
    row: gtk::ListBoxRow,
    title: String,
    subtitle: gtk::Label,
}

impl SummaryRow {
    fn new(title: &str, summary: &str) -> SummaryRow {
        let title_label = gtk::Label::builder()
            .label(title)
            .xalign(0.0)
            .css_classes(["category-title"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let subtitle = gtk::Label::builder()
            .label(summary)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["category-subtitle"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.append(&title_label);
        text.append(&subtitle);
        // Decoration all the way down: the row's sentence is its only node.
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["category-row"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        content.append(&text);
        if let Some(chevron) = crate::style::decorative_icon(&["go-next-symbolic"], 16) {
            chevron.add_css_class("dim-label");
            content.append(&chevron);
        }
        let row = gtk::ListBoxRow::builder()
            .activatable(true)
            .child(&content)
            .build();
        let summary_row = SummaryRow {
            row,
            title: title.to_owned(),
            subtitle,
        };
        summary_row.set_summary(summary);
        summary_row
            .row
            .update_property(&[gtk::accessible::Property::Description(&t!(
                "settings-privacy-opens-page"
            ))]);
        summary_row
    }

    fn set_summary(&self, summary: &str) {
        self.subtitle.set_label(summary);
        self.row
            .update_property(&[gtk::accessible::Property::Label(&t!(
                "settings-category-row",
                title = self.title.as_str(),
                subtitle = summary
            ))]);
    }
}

/// A section of a page: its heading and its list, named after each other so
/// the list is announced by its heading when focus enters it.
fn section(heading: &str, description: &str) -> (gtk::Box, gtk::ListBox) {
    let title = gtk::Label::builder()
        .label(heading)
        .xalign(0.0)
        .css_classes(["heading"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.update_relation(&[gtk::accessible::Relation::LabelledBy(&[title.upcast_ref()])]);
    if !description.is_empty() {
        list.update_property(&[gtk::accessible::Property::Description(description)]);
    }
    focus::ignore_horizontal_arrows(&list);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.set_margin_bottom(18);
    column.append(&title);
    column.append(&list);
    (column, list)
}

/// A page pushed from this category: a header with its title and Back, and
/// `column` scrolled under it.
fn sub_page(title: &str, tag: &str, column: &gtk::Box) -> adw::NavigationPage {
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    // Not a stop of its own: an unnamed scroll pane before the controls is
    // a Tab that says nothing.
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamped(column))
        .focusable(false)
        .vexpand(true)
        .build();
    adw::NavigationPage::builder()
        .child(&page_shell(&scroller, title))
        .title(title)
        .tag(tag)
        .build()
}

pub(super) fn build(ctx: &Rc<Ctx>, view: &adw::NavigationView) -> super::Category {
    let row = category(
        "privacy-and-security",
        &t!("settings-privacy-title"),
        &t!("settings-privacy-subtitle"),
    )
    .with_icon(&["channel-secure-symbolic", "security-high-symbolic"], 3);

    // -- Privacy: a row per setting, each opening its own page -------------
    let (privacy_section, privacy_list) = section(
        &t!("settings-privacy-section-privacy"),
        &t!("settings-privacy-section-privacy-description"),
    );
    row.add_row(&privacy_section);
    let mut pages: Vec<(gtk::ListBoxRow, String)> = Vec::new();
    let mut rules: Vec<Rc<RuleRow>> = Vec::new();
    for setting in PrivacySetting::PAGES {
        let summary = SummaryRow::new(&setting.label(), &t!("common-reading"));
        privacy_list.append(&summary.row);
        let tag = format!("privacy-{}", setting.id());
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let mut page_rules = vec![rule_section(ctx, &column, setting, Some(summary.clone()))];
        if let Some(companion) = setting.companion() {
            page_rules.push(rule_section(ctx, &column, companion, None));
        }
        let page = sub_page(&setting.label(), &tag, &column);
        // Read again each time the page is shown: another device may have
        // changed it since the list was drawn.
        {
            let ctx = Rc::clone(ctx);
            let page_rules: Vec<Weak<RuleRow>> = page_rules.iter().map(Rc::downgrade).collect();
            page.connect_showing(move |_| {
                for rule in page_rules.iter().filter_map(Weak::upgrade) {
                    read_rules(&ctx, &rule, false);
                }
            });
        }
        // The page starts at its question, which the visit to the category
        // has normally read and made answerable. Not yet read, or unreadable,
        // it cannot take focus, and the first exception row does instead:
        // the page never opens with focus nowhere.
        page.connect_shown({
            let combo = page_rules[0].combo.downgrade();
            let always = page_rules[0].always.as_ref().map(|row| row.downgrade());
            move |_| {
                let on_question = combo.upgrade().is_some_and(|combo| combo.grab_focus());
                if !on_question {
                    if let Some(always) = always.as_ref().and_then(|row| row.upgrade()) {
                        always.grab_focus();
                    }
                }
            }
        });
        // Back lands on the row the page was opened from.
        page.connect_hidden({
            let row = summary.row.downgrade();
            move |_| {
                if let Some(row) = row.upgrade() {
                    row.grab_focus();
                }
            }
        });
        view.add(&page);
        pages.push((summary.row.clone(), tag));
        rules.extend(page_rules);
    }
    {
        let view = view.downgrade();
        privacy_list.connect_row_activated(move |_, activated| {
            let Some(view) = view.upgrade() else {
                return;
            };
            if let Some((_, tag)) = pages.iter().find(|(row, _)| row == activated) {
                view.push_by_tag(tag);
            }
        });
    }

    // -- Security ---------------------------------------------------------
    let (security_section, security_list) = section(&t!("settings-privacy-section-security"), "");
    row.add_row(&security_section);

    let (password_row, password_button) = button_row(
        &t!("settings-two-step-title"),
        &t!("common-reading"),
        &t!("settings-privacy-change"),
    );
    security_list.append(&password_row);
    let password_reads = Generation::default();

    // Read from the session rather than remembered: the answer is settled
    // asynchronously during bootstrap, and a machine whose password store is
    // unlocked later gives a different one.
    let storage_row = super::action_row(
        &t!("settings-privacy-storage"),
        &t!("settings-privacy-checking"),
    );
    security_list.append(&storage_row);

    let blocked_summary = SummaryRow::new(&t!("settings-privacy-blocked"), &t!("common-reading"));
    security_list.append(&blocked_summary.row);
    let blocked = Blocked::build(ctx, view, &blocked_summary);
    security_list.connect_row_activated({
        let view = view.downgrade();
        let blocked_row = blocked_summary.row.clone();
        move |_, activated| {
            if *activated == blocked_row {
                if let Some(view) = view.upgrade() {
                    view.push_by_tag(BLOCKED_TAG);
                }
            }
        }
    });

    // -- Contacts ---------------------------------------------------------
    let (contacts_section, contacts_list) = section(&t!("settings-privacy-section-contacts"), "");
    row.add_row(&contacts_section);
    // "Reading…" until the server answers: an insensitive switch drawn off
    // would read as a settled answer.
    let suggest = adw::SwitchRow::builder()
        .title(t!("settings-privacy-suggest"))
        .subtitle(t!("common-reading"))
        .sensitive(false)
        .build();
    contacts_list.append(&suggest);
    let suggest_flips = Generation::default();
    let (synced_row, synced_button) = button_row(
        &t!("settings-privacy-synced"),
        &t!("common-reading"),
        &t!("settings-privacy-synced-delete"),
    );
    synced_button.add_css_class("destructive-action");
    // Nothing to activate until the count is known.
    synced_button.set_visible(false);
    synced_row.set_activatable(false);
    contacts_list.append(&synced_row);
    let synced_reads = Generation::default();

    wire_suggest(ctx, &suggest, &suggest_flips);
    wire_synced(ctx, &synced_row, &synced_button, &synced_reads);

    let reload = {
        let ctx = Rc::clone(ctx);
        let password_row = password_row.clone();
        let password_reads = password_reads.clone();
        let suggest = suggest.downgrade();
        let synced_row = synced_row.downgrade();
        let synced_button = synced_button.downgrade();
        move || {
            for rule in &rules {
                read_rules(&ctx, rule, false);
            }
            storage_row.set_subtitle(&tg_summary::storage_protection_status(
                &ctx.session.storage_protection().borrow(),
            ));
            read_password_state(&ctx, &password_row, &password_reads);
            Blocked::read(&blocked);
            if let Some(suggest) = suggest.upgrade() {
                read_suggest(&ctx, &suggest, &suggest_flips);
            }
            if let (Some(row), Some(button)) = (synced_row.upgrade(), synced_button.upgrade()) {
                read_synced(&ctx, &row, &button, &synced_reads);
            }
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

/// One setting's part of its page: the question as a drop-down, then, for a
/// setting that takes them, its exceptions. A companion setting is headed by
/// its own name; the page's own setting needs none, the page is named after
/// it.
fn rule_section(
    ctx: &Rc<Ctx>,
    column: &gtk::Box,
    setting: PrivacySetting,
    summary: Option<SummaryRow>,
) -> Rc<RuleRow> {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 6);
    block.set_margin_bottom(18);
    if summary.is_none() {
        let heading = gtk::Label::builder()
            .label(setting.label())
            .xalign(0.0)
            .css_classes(["heading"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build();
        block.append(&heading);
    }
    let shown = setting.offered_rules().to_vec();
    let labels: Vec<String> = shown.iter().map(|rule| rule.label()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let (choice, combo) = super::choice_row(&setting.question(), &t!("common-reading"), &labels, 0);
    // Not answerable until the rules have been read: the first answer in
    // the list is the most open one, and drawn over a stricter rule it would
    // tell the user they are more exposed, or, touched, make it so.
    combo.set_sensitive(false);
    // Drawn as a card, and not wrapped in a list row: the drop-down is the
    // stop, and a row around it would be an unnamed one before it.
    choice.widget().add_css_class("card");
    block.append(choice.widget());

    let (always, never) = if setting.has_exceptions() {
        let (exceptions, list) = section(
            &t!("settings-privacy-exceptions"),
            &t!("settings-privacy-exceptions-description"),
        );
        exceptions.set_margin_top(12);
        exceptions.set_margin_bottom(0);
        let (always_row, always) = button_row(
            &t!("settings-privacy-always-allow"),
            &t!("common-reading"),
            &t!("settings-privacy-choose"),
        );
        let (never_row, never) = button_row(
            &t!("settings-privacy-never-allow"),
            &t!("common-reading"),
            &t!("settings-privacy-choose"),
        );
        list.append(&always_row);
        list.append(&never_row);
        block.append(&exceptions);
        (Some((always_row, always)), Some((never_row, never)))
    } else {
        (None, None)
    };
    column.append(&block);

    let rule = Rc::new(RuleRow {
        setting,
        choice,
        combo,
        shown: RefCell::new(shown),
        always: always.as_ref().map(|(row, _)| row.clone()),
        never: never.as_ref().map(|(row, _)| row.clone()),
        summary,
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
            let Some(base) = rule.shown.borrow().get(combo.selected() as usize).copied() else {
                return;
            };
            change_base(&ctx, &rule, base);
        }
    ));
    for (button, allow) in [(always, true), (never, false)]
        .into_iter()
        .filter_map(|(pair, allow)| pair.map(|(_, button)| (button, allow)))
    {
        button.connect_clicked(clone!(
            #[strong]
            ctx,
            #[strong]
            weak,
            move |_| edit_exceptions(&ctx, &weak, allow)
        ));
    }
    rule
}

/// Writes a new broad answer: the rules as the server holds them now, with
/// only the broad answer changed, so per-person exceptions set on another
/// device survive. A failed read writes nothing — a default written back
/// would delete every exception and could loosen the answer the server
/// actually holds — and a failed write puts the drop-down back to what the
/// server still says.
fn change_base(ctx: &Rc<Ctx>, rule: &Rc<RuleRow>, base: PrivacyRule) {
    // A newer change on its way draws its own answer: drawn from this one,
    // the drop-down would jump back to the older choice and then forward.
    let at = rule.flips.advance();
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
                if rule.flips.is_current(at) {
                    show(&ctx, &rule, &rules);
                }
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
            t!(
                "settings-privacy-always-allow-title",
                setting = setting.label()
            )
        } else {
            t!(
                "settings-privacy-never-allow-title",
                setting = setting.label()
            )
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
                // Everyone on the saved list leaves the other one, so the
                // person is decided by this choice and not by whichever list
                // is edited next (`PrivacyRules::set_exceptions`).
                let written = async {
                    let mut rules = ctx.session.privacy_rules(setting).await?;
                    let list = edit.apply_to(if allow {
                        &rules.allowed_users
                    } else {
                        &rules.restricted_users
                    });
                    let moved = rules.set_exceptions(allow, list);
                    ctx.session.set_privacy_rules(setting, &rules).await?;
                    Ok::<_, tg_core::TdError>((rules, moved))
                }
                .await;
                match written {
                    Ok((rules, moved)) => {
                        if let Some(rule) = weak.upgrade() {
                            if rule.flips.is_current(at) {
                                show(&ctx, &rule, &rules);
                            }
                        }
                        // The other row's count changed too; said, since
                        // nothing else would tell the reader.
                        let said = match (moved, allow) {
                            (0, _) => t!("settings-privacy-exceptions-updated"),
                            (count, true) => t!(
                                "settings-privacy-exceptions-updated-off-never",
                                count = count
                            ),
                            (count, false) => t!(
                                "settings-privacy-exceptions-updated-off-always",
                                count = count
                            ),
                        };
                        ctx.announcer.announce(Class::Info, &said);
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

/// Reads one setting into its controls, behind any write still queued.
/// `recovering` is a refused change's read-back: the drop-down still shows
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
            // refused one: said on the row and, then, aloud. The drop-down
            // keeps its sensitivity — turned insensitive under the reading
            // cursor it would drop focus — and a newer change on its way
            // decides by its own write.
            Err(error) => {
                let failed = read_failed("privacy rules", &error);
                if rule.flips.is_current(at) {
                    rule.choice.set_subtitle(&failed);
                    if let Some(summary) = &rule.summary {
                        summary.set_summary(&failed);
                    }
                    // The exception rows are focusable where the drop-down
                    // may not be yet: they say the failure too, rather than
                    // "Reading…" for good, or a count the read did not
                    // confirm.
                    for row in [&rule.always, &rule.never].into_iter().flatten() {
                        row.set_subtitle(&failed);
                    }
                    if recovering {
                        read_back_failed(&ctx, &error);
                    }
                }
            }
        }
    });
}

/// Draws rules the server gave as the setting's answer, everywhere it shows.
fn show(ctx: &Ctx, rule: &RuleRow, rules: &PrivacyRules) {
    let shown = rule.setting.rules_shown(rules.base);
    let index = shown.iter().position(|r| *r == rules.base).unwrap_or(0) as u32;
    if *rule.shown.borrow() != shown {
        let labels: Vec<String> = shown.iter().map(|rule| rule.label()).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        super::set_choices(ctx, &rule.combo, &labels, index);
        *rule.shown.borrow_mut() = shown;
    } else {
        ctx.quietly(|| rule.combo.set_selected(index));
    }
    let described = rules.describe();
    rule.choice.set_subtitle(&described);
    if let Some(summary) = &rule.summary {
        summary.set_summary(&described);
    }
    // A list the picker cannot show (group members, Premium users, bots set
    // in another app) is said with the people, never read as "Nobody".
    let people = |count: usize, other: bool| {
        let people = t!("settings-privacy-people", count = count);
        if other {
            t!("settings-privacy-people-and-other", people = people)
        } else {
            people
        }
    };
    if let Some(always) = &rule.always {
        always.set_subtitle(&people(rules.allowed_users.len(), rules.other_allowing()));
    }
    if let Some(never) = &rule.never {
        never.set_subtitle(&people(
            rules.restricted_users.len(),
            rules.other_restricting(),
        ));
    }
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

// ---------------------------------------------------------------------------
// Contacts
// ---------------------------------------------------------------------------

/// "Suggest frequent contacts". Turning it off deletes what Telegram has
/// learned, so that is asked first; a refused write puts the switch back.
fn wire_suggest(ctx: &Rc<Ctx>, suggest: &adw::SwitchRow, flips: &Generation) {
    let ctx = Rc::clone(ctx);
    let flips = flips.clone();
    suggest.connect_active_notify(move |switch| {
        if ctx.syncing.get() {
            return;
        }
        flips.advance();
        let on = switch.is_active();
        let ctx = Rc::clone(&ctx);
        let switch = switch.downgrade();
        glib::spawn_future_local(async move {
            if !on {
                let confirmed = super::confirm(
                    &ctx,
                    &t!("settings-privacy-suggest-question"),
                    &t!("settings-privacy-suggest-body"),
                    &t!("settings-privacy-suggest-turn-off"),
                )
                .await;
                if !confirmed {
                    if let Some(switch) = switch.upgrade() {
                        ctx.quietly(|| switch.set_active(true));
                    }
                    return;
                }
            }
            match ctx.session.set_suggests_frequent_contacts(on).await {
                Ok(()) => ctx.announcer.announce(
                    Class::Info,
                    &if on {
                        t!("settings-privacy-suggest-on")
                    } else {
                        t!("settings-privacy-suggest-off")
                    },
                ),
                Err(error) => {
                    tracing::warn!(%error, "frequent contacts option write failed");
                    ctx.announcer.announce(
                        Class::Urgent,
                        &t!("common-error-detail", error = error.to_string()),
                    );
                    if let Some(switch) = switch.upgrade() {
                        ctx.quietly(|| switch.set_active(!on));
                    }
                }
            }
        });
    });
}

fn read_suggest(ctx: &Rc<Ctx>, suggest: &adw::SwitchRow, flips: &Generation) {
    let at = flips.current();
    let ctx = Rc::clone(ctx);
    let flips = flips.clone();
    let suggest = suggest.downgrade();
    glib::spawn_future_local(async move {
        let read = ctx.session.suggests_frequent_contacts().await;
        let Some(suggest) = suggest.upgrade().filter(|_| flips.is_current(at)) else {
            return;
        };
        match read {
            Ok(on) => {
                ctx.quietly(|| suggest.set_active(on));
                suggest.set_subtitle(&t!("settings-privacy-suggest-subtitle"));
                suggest.set_sensitive(true);
            }
            Err(error) => suggest.set_subtitle(&read_failed("frequent contacts", &error)),
        }
    });
}

/// "Synced contacts": how many address-book numbers the account's devices
/// imported, and a Delete for them while there are any.
fn wire_synced(ctx: &Rc<Ctx>, row: &adw::ActionRow, button: &gtk::Button, reads: &Generation) {
    let ctx = Rc::clone(ctx);
    let reads = reads.clone();
    let row = row.downgrade();
    button.connect_clicked(move |button| {
        let ctx = Rc::clone(&ctx);
        let reads = reads.clone();
        let row = row.clone();
        let button = button.downgrade();
        glib::spawn_future_local(async move {
            let confirmed = super::confirm(
                &ctx,
                &t!("settings-privacy-synced-question"),
                &t!("settings-privacy-synced-body"),
                &t!("settings-privacy-synced-confirm"),
            )
            .await;
            if !confirmed {
                return;
            }
            match ctx.session.clear_imported_contacts().await {
                Ok(()) => ctx
                    .announcer
                    .announce(Class::Info, &t!("settings-privacy-synced-deleted")),
                Err(error) => {
                    tracing::warn!(%error, "clearing imported contacts failed");
                    ctx.announcer.announce(
                        Class::Urgent,
                        &t!("common-error-detail", error = error.to_string()),
                    );
                }
            }
            // The count from the server either way, never the one assumed.
            if let (Some(row), Some(button)) = (row.upgrade(), button.upgrade()) {
                read_synced(&ctx, &row, &button, &reads);
            }
        });
    });
}

fn read_synced(ctx: &Rc<Ctx>, row: &adw::ActionRow, button: &gtk::Button, reads: &Generation) {
    let stamp = reads.advance();
    let ctx = Rc::clone(ctx);
    let reads = reads.clone();
    let row = row.downgrade();
    let button = button.downgrade();
    glib::spawn_future_local(async move {
        let read = ctx.session.imported_contact_count().await;
        let (Some(row), Some(button)) = (row.upgrade(), button.upgrade()) else {
            return;
        };
        if !reads.is_current(stamp) {
            return;
        }
        match read {
            Ok(count) => {
                row.set_subtitle(&t!("settings-privacy-synced-count", count = count));
                // Nothing to delete is no button at all: a control that does
                // nothing is a stop that leads nowhere. Focus on it, as after
                // a delete, moves to its row.
                let had_focus = button.has_focus();
                button.set_visible(count > 0);
                row.set_activatable(count > 0);
                if had_focus && count == 0 {
                    row.grab_focus();
                }
            }
            Err(error) => row.set_subtitle(&read_failed("imported contacts", &error)),
        }
    });
}

// ---------------------------------------------------------------------------
// Blocked people
// ---------------------------------------------------------------------------

const BLOCKED_TAG: &str = "privacy-blocked";

/// Blocked senders drawn at a time. The whole list is read, so the count is
/// right and every entry reachable, but a row for each — its name possibly a
/// round trip — built on every visit to Privacy and every unblock ran to
/// thousands of rows on the main thread.
const BLOCKED_PAGE: usize = 100;

/// The blocked people: the row on the main page that counts them, and the
/// page that lists them.
struct Blocked {
    ctx: Rc<Ctx>,
    summary: SummaryRow,
    /// The line at the top of the page, counting them as the row does.
    status: gtk::Label,
    list: gtk::ListBox,
    /// The rows drawn into `list`.
    rows: RefCell<Vec<gtk::Widget>>,
    /// Advanced by every read, so only the newest draws.
    reads: Generation,
    /// The "Show more" row, while senders are left undrawn.
    more: RefCell<Option<adw::ActionRow>>,
    /// A page is being built for "Show more": a second activation meanwhile
    /// would draw the same page twice.
    drawing_more: Cell<bool>,
}

impl Blocked {
    fn build(ctx: &Rc<Ctx>, view: &adw::NavigationView, summary: &SummaryRow) -> Rc<Blocked> {
        let title = t!("settings-privacy-blocked");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let status = status_label(t!("common-reading"));
        // Focus has to have somewhere to stay when the last person is
        // unblocked and the list empties under it: the line that says so.
        status.set_focusable(true);
        column.append(&status);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        list.update_property(&[gtk::accessible::Property::Label(&title)]);
        focus::ignore_horizontal_arrows(&list);
        column.append(&list);
        let page = sub_page(&title, BLOCKED_TAG, &column);
        let blocked = Rc::new(Blocked {
            ctx: Rc::clone(ctx),
            summary: summary.clone(),
            status,
            list,
            rows: RefCell::new(Vec::new()),
            reads: Generation::default(),
            more: RefCell::new(None),
            drawing_more: Cell::new(false),
        });
        {
            let weak = Rc::downgrade(&blocked);
            page.connect_showing(move |_| {
                if let Some(blocked) = weak.upgrade() {
                    Blocked::read(&blocked);
                }
            });
        }
        page.connect_shown({
            let weak = Rc::downgrade(&blocked);
            move |_| {
                // A row, or the line above the list while it has none: an
                // empty list box takes focus too, and arrows there find
                // nothing and leave it.
                if let Some(blocked) = weak.upgrade() {
                    if !focus::focus_list_row(&blocked.list) {
                        blocked.status.grab_focus();
                    }
                }
            }
        });
        page.connect_hidden({
            let row = summary.row.downgrade();
            move |_| {
                if let Some(row) = row.upgrade() {
                    row.grab_focus();
                }
            }
        });
        view.add(&page);
        blocked
    }

    fn clear(&self) {
        let rows = std::mem::take(&mut *self.rows.borrow_mut());
        for row in rows {
            self.list.remove(&row);
        }
        self.more.replace(None);
    }

    /// Reads the whole list and draws its first page.
    fn read(blocked: &Rc<Blocked>) {
        let stamp = blocked.reads.advance();
        let blocked = Rc::clone(blocked);
        glib::spawn_future_local(async move {
            let senders = match blocked.ctx.session.blocked_senders().await {
                Ok(senders) => senders,
                Err(error) => {
                    let failed = read_failed("blocked senders", &error);
                    if blocked.reads.is_current(stamp) {
                        // An older read's rows are not this answer, and its
                        // "Show more" row would draw nothing: its read is no
                        // longer the newest. Neither stays under a line
                        // saying the list could not be read.
                        let had_focus = blocked.list.focus_child().is_some();
                        blocked.clear();
                        blocked.status.set_label(&failed);
                        blocked.summary.set_summary(&failed);
                        // Focus on a removed row is focus nowhere: the line
                        // saying why the list is gone takes it.
                        if had_focus {
                            blocked.status.grab_focus();
                        }
                    }
                    return;
                }
            };
            Blocked::show_page(&blocked, Rc::new(senders), 0, stamp).await;
        });
    }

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
            entries.push(blocked_row(blocked, sender, &name));
        }
        if !blocked.reads.is_current(stamp) {
            return None;
        }
        let more = blocked.more.borrow_mut().take();
        // Where focus was in the list, when it was there: a redraw replaces
        // every row, and focus left on a removed one is focus nowhere.
        let focused_at = blocked
            .list
            .focus_child()
            .and_downcast::<gtk::ListBoxRow>()
            .map(|row| row.index().max(0));
        if start == 0 {
            blocked.clear();
            let count = t!("settings-privacy-blocked-count", count = senders.len());
            blocked.status.set_label(&count);
            blocked.summary.set_summary(&count);
        } else if let Some(more) = more {
            blocked
                .rows
                .borrow_mut()
                .retain(|row| row != more.upcast_ref::<gtk::Widget>());
            blocked.list.remove(&more);
        }
        for entry in &entries {
            blocked.list.append(entry);
            blocked.rows.borrow_mut().push(entry.clone().upcast());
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
            blocked.list.append(&more);
            blocked.rows.borrow_mut().push(more.clone().upcast());
            *blocked.more.borrow_mut() = Some(more);
        }
        if let (Some(index), 0) = (focused_at, start) {
            // The row that took the removed one's place, or the one before
            // it at the end, or the count when nobody is left. A row beyond
            // the first page, drawn by "Show more" before the redraw, lands
            // on the list's last row: the "Show more" that leads back to it.
            let landing = blocked
                .list
                .row_at_index(index)
                .or_else(|| blocked.list.row_at_index(index - 1))
                .or_else(|| blocked.list.last_child().and_downcast::<gtk::ListBoxRow>());
            match landing {
                Some(row) => {
                    row.grab_focus();
                }
                None => {
                    blocked.status.grab_focus();
                }
            }
        } else if start == 0 && blocked.status.is_focus() {
            // The page opened on the line while the list was still being
            // read: the rows it was waiting for are here now.
            focus::focus_list_row(&blocked.list);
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

fn blocked_row(blocked: &Rc<Blocked>, sender: &BlockedSender, name: &str) -> adw::ActionRow {
    let (row, button) = button_row(
        name,
        &t!("settings-privacy-blocked-row"),
        &t!("settings-privacy-unblock"),
    );
    let sender = sender.clone();
    let weak = Rc::downgrade(blocked);
    button.connect_clicked(move |_| {
        let Some(blocked) = weak.upgrade() else {
            return;
        };
        let sender = sender.clone();
        glib::spawn_future_local(async move {
            match blocked.ctx.session.unblock_sender(&sender).await {
                Ok(()) => {
                    // The list is read back from the server, because a row
                    // for someone no longer blocked is a list that lies; the
                    // redraw puts focus on the row that takes this one's
                    // place.
                    blocked
                        .ctx
                        .announcer
                        .announce(Class::Info, &t!("settings-privacy-unblocked"));
                    Blocked::read(&blocked);
                }
                Err(error) => {
                    tracing::warn!(error = %error, "unblock failed");
                    blocked.ctx.announcer.announce(
                        Class::Urgent,
                        &t!("common-error-detail", error = error.to_string()),
                    );
                }
            }
        });
    });
    row
}

/// The privacy section as the accessibility fixture shows it, built by the
/// real builders: its heading names the list, and each row is one node whose
/// name is its sentence.
pub(super) fn fixture() -> gtk::Box {
    let (section_box, list) = section(
        &t!("settings-privacy-section-privacy"),
        &t!("settings-privacy-section-privacy-description"),
    );
    for (setting, summary) in [
        (PrivacySetting::PhoneNumber, PrivacyRule::Contacts.label()),
        (PrivacySetting::LastSeen, PrivacyRule::Nobody.label()),
    ] {
        list.append(&SummaryRow::new(&setting.label(), &summary).row);
    }
    section_box
}

#[cfg(test)]
mod tests {
    use tg_i18n::{t, with_language};

    #[test]
    fn counts_and_exception_titles_read_in_both_languages() {
        let blocked = |count: usize| t!("settings-privacy-blocked-count", count = count);
        assert_eq!(blocked(0), "Nobody is blocked");
        assert_eq!(blocked(1), "1 person");
        assert_eq!(blocked(4), "4 people");
        let people = |count: usize| t!("settings-privacy-people", count = count);
        assert_eq!(people(0), "Nobody");
        assert_eq!(people(2), "2 people");
        with_language("tr", || {
            assert_eq!(blocked(0), "Engellenen kimse yok");
            assert_eq!(blocked(1), "1 kullanıcı");
            assert_eq!(blocked(4), "4 kullanıcı");
            assert_eq!(people(0), "Hiç kimse");
            assert_eq!(
                t!(
                    "settings-privacy-never-allow-title",
                    setting = tg_core::account::PrivacySetting::Calls.label()
                ),
                "Aramalar, hiçbir zaman izin verme"
            );
        });
    }
}
