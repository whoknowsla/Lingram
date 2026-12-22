//! Lingram's own wording, in every language it ships.
//!
//! The text lives in Project Fluent catalogs under `locales/<code>/*.ftl`,
//! compiled into the binary (`build.rs`), so a language can never be missing
//! from disk at run time. Code asks for a sentence by identifier with
//! [`t!`]; the catalog decides the words, their order, and every plural and
//! grammatical choice the sentence needs.
//!
//! What is *not* here: anything that is data rather than wording — names,
//! message text, titles, usernames, TDLib's own error text, identifiers and
//! log lines all stay exactly as they arrive.
//!
//! One language is in force for the life of the process. It is chosen once,
//! before the first window is built ([`set_language`]); changing it in
//! Settings takes effect at the next start, because the interface is built
//! once and a half-translated window is worse for a screen-reader user than
//! a restart.
//!
//! English is the fallback at every step: an unknown language code resolves
//! to it, and a message the active catalog lacks — or cannot format — is
//! taken from the English catalog instead.
//!
//! TDLib has a localization system of its own (language packs). It serves
//! the official apps' string tables, keyed by each app's own identifiers,
//! downloaded per account at run time; none of this client's sentences are
//! in it and none can be added. What it is good for is telling Telegram which
//! language the user reads, and `tg-core` passes it [`current`] for exactly
//! that.

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

use fluent_bundle::concurrent::FluentBundle;
use fluent_bundle::FluentResource;
use unic_langid::LanguageIdentifier;

pub use fluent_bundle::{FluentArgs, FluentValue};

include!(concat!(env!("OUT_DIR"), "/locales.rs"));

/// The language every other one falls back to.
pub const FALLBACK: &str = "en";

/// [`FALLBACK`]'s place in the catalogs. `build.rs` puts English first and
/// stops the build if it is missing; `english_is_first_and_the_default`
/// checks that the two still agree.
const FALLBACK_INDEX: usize = 0;

/// Asks the active catalog for a sentence.
///
/// ```ignore
/// t!("settings-title")
/// t!("chat-unread", count = 3, title = chat.title.as_str())
/// ```
///
/// The identifier is always a literal, so the catalog tests can find every
/// one in the source and check it against every language.
#[macro_export]
macro_rules! t {
    ($id:literal) => {
        $crate::message($id, None)
    };
    ($id:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = $crate::FluentArgs::new();
        $( args.set(stringify!($name), $crate::FluentValue::from($value)); )+
        $crate::message($id, Some(&args))
    }};
}

/// One language's catalog.
struct Catalog {
    code: &'static str,
    bundle: FluentBundle<FluentResource>,
    /// Its `number-decimal-separator`, if it has one that can stand between
    /// digits ([`decimal_mark`]).
    decimal_mark: Option<String>,
}

static CATALOGS: LazyLock<Vec<Catalog>> = LazyLock::new(|| {
    SOURCES
        .iter()
        .map(|(code, files)| load(code, files))
        .collect()
});

fn load(code: &'static str, files: &[(&str, &str)]) -> Catalog {
    // `build.rs` admits only bare language codes, which always parse. A
    // code that did not would quietly get the root locale's plural and
    // number rules, so it is a build mistake, not something to run with.
    let id: LanguageIdentifier = code
        .parse()
        .unwrap_or_else(|error| panic!("catalog code {code:?} is not a language: {error}"));
    let mut bundle = FluentBundle::new_concurrent(vec![id]);
    // Fluent wraps every placeable in Unicode isolation marks by default.
    // They are invisible on screen but not to everything that reads the
    // text, and this client already strips such marks from names it shows
    // (`tg_core::text::sanitize_spoken`); it must not add them back.
    bundle.set_use_isolating(false);
    for (name, source) in files {
        let resource = match FluentResource::try_new((*source).to_owned()) {
            Ok(resource) => resource,
            Err((resource, errors)) => {
                tracing::warn!(
                    language = code,
                    file = name,
                    ?errors,
                    "catalog has syntax errors"
                );
                resource
            }
        };
        if let Err(errors) = bundle.add_resource(resource) {
            tracing::warn!(
                language = code,
                file = name,
                ?errors,
                "catalog repeats a message"
            );
        }
    }
    let mut catalog = Catalog {
        code,
        bundle,
        decimal_mark: None,
    };
    catalog.decimal_mark = decimal_mark(&catalog);
    catalog
}

/// `catalog`'s decimal mark, if it can stand between the digits of a
/// number: one character that is not itself a digit, a sign, a space or a
/// control character. The mark is formatting data, but a translator types
/// it like any sentence, and an empty one, a digit or a word would garble
/// every number shown. A catalog without one reads English's.
fn decimal_mark(catalog: &Catalog) -> Option<String> {
    let mark = format(catalog, "number-decimal-separator", None)?;
    let mut chars = mark.chars();
    let usable = matches!(
        (chars.next(), chars.next()),
        (Some(c), None)
            if !(c.is_numeric() || c.is_whitespace() || c.is_control() || matches!(c, '-' | '+'))
    );
    if !usable {
        tracing::warn!(
            language = catalog.code,
            ?mark,
            "decimal separator is not a single mark"
        );
    }
    usable.then_some(mark)
}

/// The decimal mark in force on this thread: the active catalog's, else
/// English's, else ".". Never a message identifier, whatever the catalogs
/// hold.
fn decimal_separator() -> &'static str {
    separator_in(&CATALOGS, active_index())
}

fn separator_in(catalogs: &[Catalog], active: usize) -> &str {
    [active, FALLBACK_INDEX]
        .into_iter()
        .find_map(|index| catalogs.get(index)?.decimal_mark.as_deref())
        .unwrap_or(".")
}

/// The catalog in force for the process, as an index into [`CATALOGS`].
static ACTIVE: AtomicUsize = AtomicUsize::new(FALLBACK_INDEX);

thread_local! {
    /// A per-thread override, so a test can read a sentence in Turkish while
    /// the tests beside it on other threads read English.
    static OVERRIDE: Cell<Option<usize>> = const { Cell::new(None) };
}

fn index_of(code: &str) -> Option<usize> {
    SOURCES.iter().position(|(known, _)| *known == code)
}

fn active_index() -> usize {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| ACTIVE.load(Ordering::Relaxed))
}

/// Puts `code` in force for the whole process. Called once, at start-up,
/// before any text is built; an unknown code leaves English in force and
/// answers `false`.
pub fn set_language(code: &str) -> bool {
    match index_of(code) {
        Some(index) => {
            ACTIVE.store(index, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

/// The code of the language in force on this thread: `"en"`, `"tr"`.
pub fn current() -> &'static str {
    SOURCES[active_index()].0
}

/// Runs `f` with `code` in force on this thread only, then restores what was
/// there before. For tests, and for anything that must show a sentence in a
/// language other than the running one.
///
/// A code that does not ship is a mistake in the caller: a debug build
/// stops on it, because a test that misspelt its language would otherwise
/// check the English sentences and pass. A release build reads English, as
/// [`set_language`] leaves it.
pub fn with_language<R>(code: &str, f: impl FnOnce() -> R) -> R {
    let index = index_of(code);
    debug_assert!(index.is_some(), "with_language: no catalog for {code:?}");
    let index = index.unwrap_or(FALLBACK_INDEX);
    let previous = OVERRIDE.with(|cell| cell.replace(Some(index)));
    struct Restore(Option<usize>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(previous);
    f()
}

/// A shipped language, named in itself: "English", "Türkçe".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    pub code: &'static str,
    pub name: String,
}

/// Every shipped language, English first. Each is named by its own catalog,
/// so a reader finds their language under the name they know it by whatever
/// language the interface is in now.
pub fn languages() -> Vec<Language> {
    CATALOGS
        .iter()
        .map(|catalog| Language {
            code: catalog.code,
            name: format(catalog, "language-name", None).unwrap_or_else(|| catalog.code.to_owned()),
        })
        .collect()
}

/// The language to use, from the user's explicit choice if there is one and
/// it still ships, then from the system's locale names in their order of
/// preference (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`, as
/// `g_get_language_names` lists them), then English.
///
/// A system name matches on its language alone: `tr_TR.UTF-8`, `tr_CY` and
/// `tr` all choose Turkish; `C` and `POSIX` match nothing. That is enough
/// because every catalog is named by a bare language code, which `build.rs`
/// enforces: a regional catalog (`pt-BR`) would first need matching here
/// that tries the region before the language.
pub fn resolve<'a>(
    chosen: Option<&str>,
    system: impl IntoIterator<Item = &'a str>,
) -> &'static str {
    if let Some(code) = chosen.and_then(supported) {
        return code;
    }
    system.into_iter().find_map(supported).unwrap_or(FALLBACK)
}

/// The shipped language a code or locale name stands for, if any.
pub fn supported(name: &str) -> Option<&'static str> {
    let language = name
        .split(['_', '-', '.', '@'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    SOURCES
        .iter()
        .map(|(code, _)| *code)
        .find(|code| *code == language)
}

/// A decimal number in the active language's notation: "1.5" in English,
/// "1,5" in Turkish. At most `max_fraction` digits after the separator, and
/// none of the trailing zeros.
pub fn decimal(value: f64, max_fraction: usize) -> String {
    let text = without_negative_zero(format!("{value:.max_fraction$}"));
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    match text.split_once('.') {
        Some((whole, fraction)) => format!("{whole}{}{fraction}", decimal_separator()),
        None => text.to_owned(),
    }
}

/// A decimal number with exactly `digits` digits after the active language's
/// separator: `fixed(1.0, 1)` is "1.0" in English, "1,0" in Turkish.
pub fn fixed(value: f64, digits: usize) -> String {
    let text = without_negative_zero(format!("{value:.digits$}"));
    match text.split_once('.') {
        Some((whole, fraction)) => format!("{whole}{}{fraction}", decimal_separator()),
        None => text,
    }
}

/// Rust writes a small negative number that rounds to nothing as `-0.00`,
/// which a screen reader says as "minus zero". No one means that number.
fn without_negative_zero(text: String) -> String {
    match text.strip_prefix('-') {
        Some(magnitude) if magnitude.bytes().all(|byte| matches!(byte, b'0' | b'.')) => {
            magnitude.to_owned()
        }
        _ => text,
    }
}

/// The sentence `id` in the active language, falling back to English. Use
/// [`t!`] rather than calling this directly.
pub fn message(id: &str, args: Option<&FluentArgs>) -> String {
    message_in(&CATALOGS, active_index(), id, args)
}

fn message_in(catalogs: &[Catalog], active: usize, id: &str, args: Option<&FluentArgs>) -> String {
    if active != FALLBACK_INDEX {
        if let Some(text) = format(&catalogs[active], id, args) {
            return text;
        }
        tracing::debug!(
            id,
            language = catalogs[active].code,
            "message falls back to English"
        );
    }
    match render(&catalogs[FALLBACK_INDEX], id, args) {
        Some((text, errors)) if errors.is_empty() => text,
        // Even an imperfect English sentence beats the identifier, but the
        // call that produced it is wrong and has to be findable. The errors
        // name the variables and messages involved, never their values.
        Some((text, errors)) => {
            tracing::warn!(id, ?errors, "message formatted with errors");
            text
        }
        None => {
            tracing::warn!(id, "no such message in any catalog");
            id.to_owned()
        }
    }
}

/// One catalog's sentence with whatever went wrong formatting it (a
/// variable it expected was not given), or `None` if it lacks the message.
fn render(
    catalog: &Catalog,
    id: &str,
    args: Option<&FluentArgs>,
) -> Option<(String, Vec<fluent_bundle::FluentError>)> {
    let pattern = catalog.bundle.get_message(id)?.value()?;
    let mut errors = Vec::new();
    let text = catalog.bundle.format_pattern(pattern, args, &mut errors);
    Some((text.into_owned(), errors))
}

/// One catalog's sentence, or `None` if it lacks the message or could not
/// format it cleanly.
fn format(catalog: &Catalog, id: &str, args: Option<&FluentArgs>) -> Option<String> {
    render(catalog, id, args).and_then(|(text, errors)| errors.is_empty().then_some(text))
}

/// Every catalog's code and source files, for the catalog tests.
#[doc(hidden)]
pub fn sources() -> &'static [(&'static str, &'static [(&'static str, &'static str)])] {
    SOURCES
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_first_and_the_default() {
        assert_eq!(SOURCES[0].0, "en");
        assert_eq!(SOURCES[FALLBACK_INDEX].0, FALLBACK);
        assert_eq!(CATALOGS[FALLBACK_INDEX].code, FALLBACK);
        assert_eq!(current(), "en");
    }

    #[test]
    fn an_explicit_choice_beats_the_system() {
        assert_eq!(resolve(Some("en"), ["tr_TR.UTF-8", "tr"]), "en");
        assert_eq!(resolve(Some("tr"), ["en_US.UTF-8"]), "tr");
    }

    #[test]
    fn the_system_decides_when_nothing_was_chosen() {
        assert_eq!(resolve(None, ["tr_TR.UTF-8", "tr_TR", "tr", "C"]), "tr");
        assert_eq!(resolve(None, ["tr_CY"]), "tr");
        assert_eq!(resolve(None, ["en_GB.UTF-8"]), "en");
    }

    #[test]
    fn the_first_supported_system_language_wins() {
        // LANGUAGE=de:tr — German does not ship, Turkish does.
        assert_eq!(resolve(None, ["de_DE", "de", "tr_TR", "tr"]), "tr");
    }

    #[test]
    fn anything_unsupported_falls_back_to_english() {
        assert_eq!(resolve(None, ["de_DE.UTF-8", "de", "C"]), "en");
        assert_eq!(resolve(None, ["C", "POSIX"]), "en");
        assert_eq!(resolve(None, std::iter::empty()), "en");
        // A choice saved by a build that shipped a language this one lacks.
        assert_eq!(resolve(Some("xx"), ["C"]), "en");
        assert_eq!(resolve(Some("xx"), ["tr_TR.UTF-8"]), "tr");
    }

    #[test]
    fn languages_are_named_in_themselves() {
        let names: Vec<(&str, String)> = languages()
            .into_iter()
            .map(|language| (language.code, language.name))
            .collect();
        assert_eq!(
            names,
            [("en", "English".to_owned()), ("tr", "Türkçe".to_owned())]
        );
        // Whatever language is in force.
        with_language("tr", || assert_eq!(languages()[0].name, "English"));
    }

    #[test]
    fn a_thread_can_read_another_language_and_restore_its_own() {
        assert_eq!(t!("common-cancel"), "Cancel");
        with_language("tr", || {
            assert_eq!(current(), "tr");
            assert_eq!(t!("common-cancel"), "İptal");
        });
        assert_eq!(t!("common-cancel"), "Cancel");
    }

    #[test]
    fn a_message_no_catalog_has_falls_back_to_its_identifier() {
        with_language("tr", || {
            assert_eq!(message("common-cancel", None), "İptal");
            assert_eq!(message("no-such-message", None), "no-such-message");
        });
    }

    /// Exercised against catalogs built here, so the shipped ones can stay
    /// complete.
    #[test]
    fn a_translation_that_is_missing_or_cannot_format_falls_back_to_english() {
        let catalogs = [
            load(
                "en",
                &[(
                    "t.ftl",
                    "greeting = Hello\nfarewell = Goodbye\nthanks = Thanks\n",
                )],
            ),
            // Turkish asks for a variable the caller never gave, and lacks
            // one message altogether.
            load(
                "tr",
                &[(
                    "t.ftl",
                    "greeting = Merhaba { $name }\nthanks = Teşekkürler\n",
                )],
            ),
        ];
        let turkish = 1;
        assert_ne!(turkish, FALLBACK_INDEX);
        assert_eq!(
            message_in(&catalogs, turkish, "thanks", None),
            "Teşekkürler"
        );
        assert_eq!(message_in(&catalogs, turkish, "greeting", None), "Hello");
        assert_eq!(message_in(&catalogs, turkish, "farewell", None), "Goodbye");
        assert_eq!(message_in(&catalogs, turkish, "nothing", None), "nothing");
    }

    #[test]
    fn decimals_use_the_languages_separator() {
        assert_eq!(decimal(1.5, 2), "1.5");
        assert_eq!(decimal(1.25, 2), "1.25");
        assert_eq!(decimal(2.0, 2), "2");
        with_language("tr", || {
            assert_eq!(decimal(1.5, 2), "1,5");
            assert_eq!(decimal(0.25, 2), "0,25");
            assert_eq!(decimal(3.0, 1), "3");
        });
    }

    #[test]
    fn fixed_keeps_its_digits_in_every_language() {
        assert_eq!(fixed(1.0, 1), "1.0");
        assert_eq!(fixed(2.25, 2), "2.25");
        assert_eq!(fixed(7.0, 0), "7");
        with_language("tr", || assert_eq!(fixed(1.0, 1), "1,0"));
    }

    /// Every shipped language names a mark of its own, so none of them is
    /// reading English's by accident.
    #[test]
    fn every_catalog_has_a_usable_decimal_mark() {
        for catalog in CATALOGS.iter() {
            assert!(catalog.decimal_mark.is_some(), "{}", catalog.code);
        }
    }

    /// A mark that cannot stand between digits is passed over for
    /// English's, and with none usable a number still reads as a number,
    /// never with the message identifier in the middle of it.
    #[test]
    fn a_number_never_carries_a_broken_decimal_mark() {
        let mark = |source: &str| load("tr", &[("t.ftl", source)]).decimal_mark;
        assert_eq!(mark("number-decimal-separator = ,\n").as_deref(), Some(","));
        // Arabic's own decimal mark is one character too.
        assert_eq!(
            mark("number-decimal-separator = \u{066b}\n").as_deref(),
            Some("\u{066b}")
        );
        for broken in ["..", "5", "-", "comma", "\u{00a0}"] {
            assert_eq!(
                mark(&format!("number-decimal-separator = {broken}\n")),
                None,
                "{broken:?}"
            );
        }
        assert_eq!(mark("greeting = Merhaba\n"), None);

        let english = load("en", &[("t.ftl", "number-decimal-separator = .\n")]);
        let broken = load("tr", &[("t.ftl", "number-decimal-separator = 0\n")]);
        let comma = load("tr", &[("t.ftl", "number-decimal-separator = ,\n")]);
        let catalogs = [english, broken];
        assert_eq!(separator_in(&catalogs, 1), ".");
        let catalogs = [load("en", &[]), comma];
        assert_eq!(separator_in(&catalogs, 1), ",");
        let catalogs = [load("en", &[]), load("tr", &[])];
        assert_eq!(separator_in(&catalogs, 1), ".");
        assert_eq!(separator_in(&catalogs, FALLBACK_INDEX), ".");
    }

    #[test]
    fn placeables_carry_no_isolation_marks() {
        let text = t!("common-error-detail", error = "boom");
        assert!(!text.contains(['\u{2068}', '\u{2069}']), "{text:?}");
    }

    #[test]
    fn a_number_rounded_to_nothing_has_no_sign() {
        assert_eq!(decimal(-0.001, 2), "0");
        assert_eq!(decimal(-0.0, 1), "0");
        assert_eq!(fixed(-0.01, 1), "0.0");
        assert_eq!(fixed(-0.4, 0), "0");
        with_language("tr", || assert_eq!(fixed(-0.01, 1), "0,0"));
        // A number that is still negative after rounding keeps its sign.
        assert_eq!(decimal(-1.5, 2), "-1.5");
        assert_eq!(decimal(-0.006, 2), "-0.01");
        assert_eq!(fixed(-0.06, 1), "-0.1");
    }

    /// Every shipped catalog is named by a bare language code, which is all
    /// [`supported`] matches and what chooses the plural rules.
    #[test]
    fn every_catalog_is_a_bare_language() {
        for (code, _) in SOURCES {
            let id: LanguageIdentifier = code.parse().unwrap();
            assert_eq!(id.language.as_str(), *code);
            assert!(id.region.is_none() && id.script.is_none(), "{code}");
            assert_eq!(supported(code), Some(*code));
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "no catalog")]
    fn reading_a_language_that_does_not_ship_is_a_mistake() {
        with_language("xx", || ());
    }

    /// Counts the warnings logged while it is the thread's subscriber.
    struct Warnings(std::sync::Arc<AtomicUsize>);

    impl tracing::Subscriber for Warnings {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            if *event.metadata().level() == tracing::Level::WARN {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    fn warnings_while<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let count = std::sync::Arc::new(AtomicUsize::new(0));
        let result = tracing::subscriber::with_default(Warnings(std::sync::Arc::clone(&count)), f);
        (result, count.load(Ordering::Relaxed))
    }

    /// A call that leaves out a variable still reads as much English as
    /// there is, and says so in the log, in English as in any other
    /// language.
    #[test]
    fn a_sentence_missing_a_variable_is_read_and_logged() {
        let (text, warned) = warnings_while(|| message("common-error-detail", None));
        assert!(text.starts_with("That did not work: "), "{text}");
        assert_eq!(warned, 1);
        let (text, warned) =
            warnings_while(|| with_language("tr", || message("common-error-detail", None)));
        assert!(text.starts_with("That did not work: "), "{text}");
        assert_eq!(warned, 1);
        let (_, warned) = warnings_while(|| t!("common-error-detail", error = "boom"));
        assert_eq!(warned, 0);
    }
}
