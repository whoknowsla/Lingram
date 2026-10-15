//! Starting Lingram again, for the one setting that only applies at start-up:
//! the interface language (`settings/language.rs`, `tg_i18n`).
//!
//! The restart is an ordinary quit followed by `exec` of the same program.
//! The quit is the one the shell already has — closing the main window
//! flushes drafts and goes offline, and the application's shutdown closes
//! every account and joins TDLib's and Tokio's threads — so by the time
//! `main` reaches [`exec`] nothing is left running that could race the new
//! process image.

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::prelude::*;

static REQUESTED: AtomicBool = AtomicBool::new(false);

/// Why a restart was not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The program cannot be found again: it was replaced or removed while
    /// running (`/proc/self/exe` then names a deleted file).
    Unavailable,
    /// A call window is open. Quitting would hang up on the person at the
    /// other end, which a settings button must not do.
    CallInProgress,
}

/// The program to run again, if it is still where it was started from.
fn executable() -> Option<PathBuf> {
    std::env::current_exe().ok().filter(|path| path.is_file())
}

/// Closes `shell` and quits, so that `main` starts Lingram again.
///
/// `shell` is the main window. It is closed rather than destroyed so its own
/// close handler runs, exactly as when the user closes it by hand.
pub fn request(shell: &gtk::Window) -> Result<(), Refusal> {
    if executable().is_none() {
        return Err(Refusal::Unavailable);
    }
    let Some(application) = shell.application() else {
        return Err(Refusal::Unavailable);
    };
    // Every window the application owns besides the shell is a call window
    // (`calls.rs`, `group_calls.rs`); no other window is added to it.
    if application
        .windows()
        .iter()
        .any(|window| window != shell && window.is_visible())
    {
        return Err(Refusal::CallInProgress);
    }
    REQUESTED.store(true, Ordering::SeqCst);
    tracing::info!("restarting to apply the interface language");
    shell.close();
    application.quit();
    Ok(())
}

/// Whether the process should start again once the application has shut
/// down.
pub fn requested() -> bool {
    REQUESTED.load(Ordering::SeqCst)
}

/// Replaces this process with a fresh start of the same program. Returns
/// only if that failed.
///
/// `language` is `LANGUAGE` as this process found it: `main` may have set it
/// for GTK's own text, and the new process must choose its language from the
/// same environment this one started with.
///
/// The application's bus name needs nothing here: `GApplication` gives it
/// back as `run` returns, and the session bus socket is close-on-exec, so the
/// next instance finds the name free and becomes the primary one.
pub fn exec(language: Option<OsString>) -> std::io::Error {
    let Some(program) = executable() else {
        return std::io::Error::new(std::io::ErrorKind::NotFound, "the program is gone");
    };
    close_on_exec_from(3);
    let mut args = std::env::args_os();
    let mut command = std::process::Command::new(program);
    if let Some(name) = args.next() {
        command.arg0(name);
    }
    command.args(args);
    match language {
        Some(value) => command.env("LANGUAGE", value),
        None => command.env_remove("LANGUAGE"),
    };
    command.exec()
}

/// Marks every descriptor from `first` up as close-on-exec. Not everything
/// this process opened asked for that: TDLib's file log (`td_init_logging`)
/// is opened without `O_CLOEXEC`, and each restart would otherwise hand the
/// next process one more open `tdlib.log`.
fn close_on_exec_from(first: i32) {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return;
    };
    let descriptors: Vec<i32> = entries
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd >= first)
        .collect();
    for fd in descriptors {
        // SAFETY: fcntl on a descriptor number only changes its flags; one
        // that has since closed (the directory listing's own) answers EBADF.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}
