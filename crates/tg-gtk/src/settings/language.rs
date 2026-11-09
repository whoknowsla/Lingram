//! Language: which of the shipped catalogs the interface uses.
//!
//! The choice is this client's, not the account's, so it is kept in the
//! settings file rather than read from TDLib — and it is the language every
//! account then tells Telegram it reads (`tg_core::reducer`). It applies at
//! the next start (`tg_i18n`): the page says so, and offers the restart.

use std::rc::Rc;

use gtk::prelude::*;
use tg_core::settings::AppSettings;
use tg_i18n::t;

use super::{button_row, category, choice_row, Category, ChoiceRow, Ctx};
use crate::announcer::Class;
use crate::restart::{self, Refusal};

pub(super) fn build(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "language",
        &t!("settings-language-title"),
        &t!("settings-language-subtitle"),
    )
    .with_icon(
        &[
            "preferences-desktop-locale-symbolic",
            "globe-symbolic",
            "web-browser-symbolic",
        ],
        3,
    );

    let languages = Rc::new(tg_i18n::languages());
    let running = tg_i18n::current();
    let chosen = chosen_language(&ctx.prefs.get());

    let (choice, drop_down) = language_choice(&languages, chosen);
    row.add_row(choice.widget());

    let (restart_row, restart_button) = button_row(
        &t!("settings-language-restart-title"),
        &t!("settings-language-restart-subtitle"),
        &t!("settings-language-restart-button"),
    );
    row.add_row(&restart_row);

    // The page follows the saved choice wherever it was made — here, or on
    // the Language page of another account's Settings, which is the same
    // preference — and is written once now. Following is done quietly, so it
    // is not taken for the user choosing. Everything the listener reaches is
    // held weakly: the preferences outlive any one account's Settings, and a
    // listener holding this page's widgets would keep them alive, and keep
    // rewriting them, for as long as the application runs. It goes with the
    // row: an account's Settings can be thrown away, and a listener left
    // behind for each would be called on every preference change for good.
    let listener = ctx.prefs.connect_changed_until({
        let ctx = Rc::downgrade(ctx);
        let choice = choice.downgrade();
        let restart_row = restart_row.downgrade();
        let languages = Rc::clone(&languages);
        move |settings| {
            let (Some(ctx), Some(choice), Some(restart_row)) =
                (ctx.upgrade(), choice.upgrade(), restart_row.upgrade())
            else {
                return;
            };
            let chosen = chosen_language(settings);
            select(&ctx, choice.drop_down(), &languages, chosen);
            show_pending(&choice, &restart_row, &languages, running, chosen);
        }
    });
    choice.widget().connect_destroy({
        let prefs = ctx.prefs.clone();
        move |_| prefs.disconnect(listener)
    });

    {
        let ctx = Rc::downgrade(ctx);
        let languages = Rc::clone(&languages);
        drop_down.connect_selected_notify(move |drop_down| {
            let Some(ctx) = ctx.upgrade() else {
                return;
            };
            if ctx.syncing.get() {
                return;
            }
            let Some(language) = languages.get(drop_down.selected() as usize) else {
                return;
            };
            let code = language.code;
            match ctx
                .prefs
                .update_and_save(|settings| settings.language = Some(code.to_owned()))
            {
                Ok(()) => {
                    let name = language.name.as_str();
                    let said = if code == running {
                        t!("settings-language-unchanged", language = name)
                    } else {
                        t!("settings-language-pending", language = name)
                    };
                    ctx.announcer.announce(Class::Info, &said);
                }
                Err(e) => {
                    // Nothing was kept, so the combo box goes back to what
                    // is: a choice shown but not saved would be a lie.
                    tracing::warn!(error = %e, "could not save the language");
                    select(
                        &ctx,
                        drop_down,
                        &languages,
                        chosen_language(&ctx.prefs.get()),
                    );
                    ctx.announcer.announce(
                        Class::Urgent,
                        &t!("settings-language-not-saved", error = e.to_string()),
                    );
                }
            }
        });
    }

    {
        let ctx = Rc::clone(ctx);
        restart_button.connect_clicked(move |_| {
            let refusal = match restart::request(&ctx.window) {
                Ok(()) => return,
                Err(Refusal::Unavailable) => t!("settings-language-restart-unavailable"),
                Err(Refusal::CallInProgress) => t!("settings-language-restart-during-call"),
            };
            ctx.announcer.announce(Class::Urgent, &refusal);
        });
    }

    row
}

/// A language under its own name, or its code when it does not ship.
fn language_name(languages: &[tg_i18n::Language], code: &str) -> String {
    languages
        .iter()
        .find(|language| language.code == code)
        .map_or_else(|| code.to_owned(), |language| language.name.clone())
}

/// The caption, the combo box's description and the restart row all say the
/// same thing: whether a language is waiting for a restart. The row is shown
/// only then, so it is never a stop that would do nothing.
fn show_pending(
    choice: &ChoiceRow,
    restart_row: &adw::ActionRow,
    languages: &[tg_i18n::Language],
    running: &str,
    chosen: &str,
) {
    let pending = chosen != running;
    let caption = if pending {
        t!(
            "settings-language-pending-caption",
            current = language_name(languages, running),
            chosen = language_name(languages, chosen)
        )
    } else {
        t!("settings-language-description")
    };
    choice.set_subtitle(&caption);
    restart_row.set_visible(pending);
}

/// The combo box itself: every shipped language under its own name, with
/// `chosen` selected, named "Language" by a persistent label.
fn language_choice(languages: &[tg_i18n::Language], chosen: &str) -> (ChoiceRow, gtk::DropDown) {
    let names: Vec<&str> = languages
        .iter()
        .map(|language| language.name.as_str())
        .collect();
    choice_row(
        &t!("settings-language-label"),
        &t!("settings-language-description"),
        &names,
        position_of(languages, chosen).unwrap_or(0),
    )
}

/// Where `code` is among the shipped languages. `chosen_language` only ever
/// answers a shipped one, so a miss means a catalog was dropped without that
/// being followed here: logged, because the combo box then shows a language
/// that is neither saved nor running.
fn position_of(languages: &[tg_i18n::Language], code: &str) -> Option<u32> {
    let position = languages
        .iter()
        .position(|language| language.code == code)
        .map(|index| index as u32);
    if position.is_none() {
        tracing::warn!(code, "language is not among the shipped catalogs");
    }
    position
}

/// The language row as the accessibility fixture shows it, built by the real
/// builder with the running language selected.
pub(crate) fn fixture() -> gtk::Box {
    let (choice, _) = language_choice(&tg_i18n::languages(), tg_i18n::current());
    choice.widget().clone()
}

/// The language the settings file holds, or the one in force when nothing
/// was ever chosen: the system's locale picked it, and that is what the
/// reader is hearing now.
fn chosen_language(settings: &AppSettings) -> &'static str {
    settings
        .language
        .as_deref()
        .and_then(tg_i18n::supported)
        .unwrap_or_else(tg_i18n::current)
}

/// Shows `code` as the combo box's answer without it counting as a choice.
fn select(ctx: &Ctx, drop_down: &gtk::DropDown, languages: &[tg_i18n::Language], code: &str) {
    let Some(index) = position_of(languages, code) else {
        return;
    };
    if drop_down.selected() != index {
        ctx.quietly(|| drop_down.set_selected(index));
    }
}
