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
mod call_native;
mod calls;
mod chat_list;
mod chat_profile;
mod chat_search;
mod chat_view;
mod focus;
mod forward;
mod group_calls;
mod media;
mod menu;
mod message_text;
mod notifications;
mod payment;
mod poll;
mod prefs;
mod search;
mod secret;
mod settings;
mod sounds;
mod voice;

use gtk::prelude::*;
use tg_core::config::{data_dir, ApiCredentials};

const APP_ID: &str = "dev.lingram.Lingram";

fn main() -> glib::ExitCode {
    // Log to stderr; credentials are never part of any span or event.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tg_core=debug".into()),
        )
        .with_writer(std::io::stderr)
        .init();

    if std::env::var_os("LINGRAM_ATSPI_FIXTURE").is_some() {
        return atspi_fixture::run();
    }

    let credentials = match ApiCredentials::load() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("lingram: {e}");
            return glib::ExitCode::FAILURE;
        }
    };

    let base = data_dir();
    std::fs::create_dir_all(&base).ok();
    // TDLib file log configured before any client exists (Unigram order);
    // verbosity 1 = errors only, no payloads or credentials.
    tg_core::td_init_logging(base.join("tdlib.log").to_string_lossy().as_ref(), 1);

    // Accounts are discovered from disk here, but their TDLib clients are
    // only created once the GTK main context is running: each session installs
    // a `spawn_future_local` watcher.
    let accounts = accounts::AccountManager::new(credentials, base);

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| {
        // Preferences are per-process, loaded once the GTK main context
        // exists so listeners can touch widgets.
        let prefs = prefs::Prefs::load(data_dir());
        accounts.start();
        app::build_window(app, &accounts, &prefs);
    });
    // GTK consumes no CLI arguments here.
    app.run_with_args::<&str>(&[])
}
