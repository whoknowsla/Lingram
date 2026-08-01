//! lingram — keyboard-first, Orca-accessible Telegram client for Linux.
//!
//! GTK code lives only in this crate; the domain layer (`tg-core`) is
//! headless. All widget mutation happens on the GTK main thread — session
//! events arrive over channels drained with `MainContext::spawn_local`.

mod announcer;
mod app;
mod auth;
mod chat_list;
mod chat_view;
mod focus;
mod forward;
mod media;
mod menu;
mod prefs;
mod search;
mod settings;
mod sounds;

use gtk::prelude::*;
use tg_core::config::{data_dir, ApiCredentials};
use tg_core::Session;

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

    let session = Session::start(&credentials, base.join("0"));

    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_activate(move |app| {
        // Preferences are per-process, loaded once the GTK main context
        // exists so listeners can touch widgets.
        let prefs = prefs::Prefs::load(data_dir());
        app::build_window(app, &session, &prefs);
    });
    // GTK consumes no CLI arguments here.
    app.run_with_args::<&str>(&[])
}
