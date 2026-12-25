//! lingram — keyboard-first, Orca-accessible Telegram client for Linux.
//!
//! GTK code lives only in this crate; the domain layer (`tg-core`) is
//! headless. All widget mutation happens on the GTK main thread — session
//! events arrive over channels drained with `MainContext::spawn_local`.

mod accounts;
mod announcer;
mod app;
mod atspi_fixture;
mod attach;
mod audio;
mod auth;
mod busy;
mod call_native;
mod calls;
mod chat_create;
mod chat_edit;
mod chat_list;
mod chat_profile;
mod chat_search;
mod chat_view;
mod clock;
mod contact_form;
mod contacts;
mod document_portal;
mod emoji;
mod event_log;
mod ffi;
mod focus;
mod forward;
mod group_calls;
mod instant_view;
mod join_requests;
mod keymap;
mod link_open;
mod media;
mod member_edit;
mod members;
mod menu;
mod message_text;
mod mpv;
mod notifications;
mod payment;
mod poll;
mod prefs;
mod premium;
#[cfg(test)]
mod process_globals;
mod report;
mod restart;
mod search;
mod secret;
mod settings;
mod sounds;
mod style;
#[cfg(test)]
mod test_support;
mod timers;
mod topics;
mod voice;
mod web_app;
mod web_links;
mod web_window;
mod webkit;
mod widgets;

use std::ffi::OsString;
use std::rc::Rc;

use gtk::prelude::*;
use tg_core::config::{data_dir, ApiCredentials};
use tg_core::settings::AppSettings;
use tg_i18n::t;

const APP_ID: &str = "dev.lingram.Lingram";
/// Where `lingram --help` sends people for everything else.
const USER_GUIDE: &str =
    "https://github.com/whoknowsla/Lingram/blob/main/docs/user-guide/introduction.md";

fn main() -> glib::ExitCode {
    // Answered before anything else starts: no display, no credentials and no
    // data directory are needed, so installers and packages can run
    // `lingram --version` to check that the program and its libraries load.
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match command_line(&args) {
        CommandLine::Version => {
            println!("Lingram {}", env!("CARGO_PKG_VERSION"));
            return glib::ExitCode::SUCCESS;
        }
        CommandLine::Help => {
            // The system's language: reading the saved choice could move an
            // unreadable settings file aside, and help changes nothing.
            choose_language(None);
            println!("{}", help_text());
            return glib::ExitCode::SUCCESS;
        }
        CommandLine::Run => {}
    }

    // Log to stderr; credentials are never part of any span or event.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tg_core=debug".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    // `LANGUAGE` as the process found it, for a restart to start from.
    let inherited_language = std::env::var_os("LANGUAGE");

    if std::env::var_os("LINGRAM_ATSPI_FIXTURE").is_some() {
        // Deterministic: English unless a check asks for another language.
        let language = std::env::var("LINGRAM_LANGUAGE").unwrap_or_else(|_| "en".to_owned());
        choose_language(Some(&language));
        return atspi_fixture::run();
    }

    let credentials = match ApiCredentials::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("lingram: {e}");
            return glib::ExitCode::FAILURE;
        }
    };

    let base = match data_dir() {
        Ok(base) => base,
        Err(e) => {
            eprintln!("lingram: {e}");
            return glib::ExitCode::FAILURE;
        }
    };
    // Owner-only: this directory holds every account's message database and
    // the registry naming who is signed in, phone numbers included. Created
    // `0700`, and narrowed to that when an older version or a restore left it
    // wider; one another user owns is refused rather than written into.
    if let Err(e) = tg_core::private_files::ensure_private_dir(&base) {
        eprintln!(
            "lingram: cannot keep the data directory {} private: {e}",
            base.display()
        );
        return glib::ExitCode::FAILURE;
    }
    choose_language(AppSettings::load(&base).language.as_deref());

    // TDLib file log configured before any client exists; verbosity 1 =
    // errors only, no payloads or credentials. TDLib takes the path as text,
    // and a lossy copy of a path that is not UTF-8 names some other file
    // outside the private directory, so there is no log instead — turned off
    // explicitly, because TDLib left alone logs everything to stderr.
    let log_path = base.join("tdlib.log");
    match log_path.to_str() {
        Some(path) => tg_core::td_init_logging(path, 1),
        None => {
            tg_core::td_disable_logging();
            eprintln!(
                "lingram: TDLib keeps no log: the data directory {} is not valid UTF-8",
                base.display()
            );
        }
    }

    // Accounts are discovered from disk here, but their TDLib clients are
    // only created once the GTK main context is running: each session installs
    // a `spawn_future_local` watcher.
    let prefs_dir = base.clone();
    let accounts = accounts::AccountManager::new(credentials, base);

    let app = adw::Application::builder().application_id(APP_ID).build();
    let shutdown_accounts = Rc::clone(&accounts);
    // Filled on the first activation, for shutdown to write down a preference
    // that is still waiting to be saved (`Prefs::record`).
    let loaded_prefs: Rc<std::cell::RefCell<Option<prefs::Prefs>>> = Rc::default();
    let shutdown_prefs = Rc::clone(&loaded_prefs);
    app.connect_activate(move |app| {
        // A second launch of an already-running Lingram activates the primary
        // instance instead of starting its own. Building another window there
        // would give the screen reader two identical, equally live
        // accessibility trees for one account; raise the existing one.
        // The shell window by identity, not `windows().first()` or
        // `active_window()`: both answer with the most recently focused
        // window, which is a call window when the shell has been closed
        // behind a call, and a shell that has never taken focus is still a
        // shell.
        if app::present_shell() {
            return;
        }
        if let Some(window) = app.windows().first() {
            window.present();
            return;
        }
        // Preferences are per-process, loaded once the GTK main context
        // exists so listeners can touch widgets.
        let prefs = prefs::Prefs::load(prefs_dir.clone());
        *loaded_prefs.borrow_mut() = Some(prefs.clone());
        clock::install(&prefs);
        accounts.start();
        app::build_window(app, &accounts, &prefs);
    });
    app.connect_shutdown(move |_| {
        if let Some(prefs) = shutdown_prefs.borrow().as_ref() {
            prefs.flush();
        }
        // Each shell stops native media first; the manager then closes every
        // TDLib client before the receive and Tokio worker threads are joined.
        shutdown_accounts.shutdown();
        tg_core::shutdown();
    });
    // GTK consumes no CLI arguments here.
    let code = app.run_with_args::<&str>(&[]);
    if restart::requested() {
        let error = restart::exec(inherited_language);
        eprintln!("lingram: could not start again: {error}");
        return glib::ExitCode::FAILURE;
    }
    code
}

/// What the command line asks for. Lingram takes no other options: anything
/// else is ignored, as it always has been, so a launcher passing something
/// unexpected still opens the window.
#[derive(Debug, PartialEq, Eq)]
enum CommandLine {
    Run,
    Version,
    Help,
}

/// Reads the arguments after the program's name. Only the first counts.
fn command_line(args: &[OsString]) -> CommandLine {
    match args.first().and_then(|first| first.to_str()) {
        Some("--version" | "-V") => CommandLine::Version,
        Some("--help" | "-h") => CommandLine::Help,
        _ => CommandLine::Run,
    }
}

/// The usage `lingram --help` prints, in the interface language. The program
/// and option names are what the user types, so they stay out of the
/// sentences that are translated.
fn help_text() -> String {
    [
        t!("cli-usage", program = "lingram"),
        String::new(),
        t!("cli-about"),
        String::new(),
        format!("  --version  {}", t!("cli-option-version")),
        format!("  --help     {}", t!("cli-option-help")),
        String::new(),
        t!("cli-guide", url = USER_GUIDE),
    ]
    .join("\n")
}

/// Puts the interface language in force for the life of the process: the
/// user's choice from Settings if they made one, the system's locale if not,
/// English if the system's language does not ship (`tg_i18n::resolve`).
///
/// Runs before GTK starts and before any thread exists. GTK and libadwaita
/// translate their own few words — the Back button, a text field's context
/// menu — through gettext, which follows `LANGUAGE`; an explicit choice is
/// written there so those words agree with the rest of the window. Without
/// one the system's locale already drives both.
fn choose_language(chosen: Option<&str>) {
    let system = glib::language_names_with_category("LC_MESSAGES");
    let language = tg_i18n::resolve(chosen, system.iter().map(|name| name.as_str()));
    tg_i18n::set_language(language);
    if chosen.is_some() {
        // The workspace's one environment write (`clippy.toml`): sound only
        // because it runs before any thread exists, as said above.
        #[allow(clippy::disallowed_methods)]
        std::env::set_var("LANGUAGE", language);
    }
    tracing::info!(language, "interface language");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(list: &[&str]) -> CommandLine {
        let args: Vec<OsString> = list.iter().map(OsString::from).collect();
        command_line(&args)
    }

    #[test]
    fn command_line_asks_for_the_version_by_either_spelling() {
        assert_eq!(read(&["--version"]), CommandLine::Version);
        assert_eq!(read(&["-V"]), CommandLine::Version);
    }

    #[test]
    fn command_line_asks_for_help_by_either_spelling() {
        assert_eq!(read(&["--help"]), CommandLine::Help);
        assert_eq!(read(&["-h"]), CommandLine::Help);
    }

    #[test]
    fn command_line_without_a_known_option_opens_the_window() {
        assert_eq!(read(&[]), CommandLine::Run);
        assert_eq!(read(&["--unknown"]), CommandLine::Run);
        assert_eq!(read(&["some-file"]), CommandLine::Run);
    }

    #[test]
    fn command_line_reads_only_the_first_argument() {
        assert_eq!(read(&["--help", "--version"]), CommandLine::Help);
        assert_eq!(read(&["x", "--version"]), CommandLine::Run);
    }
}
