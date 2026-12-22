//! tg-core: headless domain layer of the Linux Telegram client.
//!
//! Compiles and tests without GTK.
//! GTK code lives exclusively in `tg-gtk`; this crate owns sessions, the
//! store/reducer pipeline, history and composer state machines.

pub mod account;
pub mod accounts;
pub mod actions;
pub mod appearance;
pub mod block;
pub mod call;
pub mod chat_admin;
pub mod chat_selection;
pub mod commands;
mod completion;
pub mod composer;
pub mod config;
pub mod contacts;
mod diff;
pub mod document_portal;
pub mod events;
pub mod group_call;
pub mod history;
pub mod image;
pub mod instant_view;
pub mod interaction;
pub mod join_requests;
pub mod keystore;
pub mod launch;
pub mod links;
pub mod loader;
pub mod localtime;
pub mod location;
pub mod mentions;
pub mod mini_app;
pub mod moderation;
pub mod payment;
pub mod people;
pub mod permissions;
mod persist;
pub mod playback;
pub mod poll;
pub mod premium;
pub mod private_files;
pub mod profile;
mod reducer;
pub mod report;
pub mod search;
pub mod secret;
pub mod selection;
pub mod session;
pub mod settings;
pub mod shortcuts;
pub mod store;
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support;
pub mod text;
pub mod topics;
pub mod types;
pub mod waveform;
pub mod web;

pub use session::{describe_auth_error, runtime, shutdown, Session};
pub use td_client::{
    disable_logging as td_disable_logging, init_logging as td_init_logging, TdError, TdResult,
};
