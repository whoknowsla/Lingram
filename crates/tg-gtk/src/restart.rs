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
    /// Lingram cannot start itself again, and the user has to close it and
    /// open it by hand. Either the program cannot be found again — it was
    /// replaced or removed while running (`/proc/self/exe` then names a
    /// deleted file) — or the window asked to restart is not part of the
    /// running application, so there is nothing to quit. The second is a
    /// lifecycle error, never a state the user caused; it is logged, and
    /// the advice is the same.
    Unavailable,
    /// A call window is open. Quitting would hang up on the person at the
    /// other end, which a settings button must not do.
    CallInProgress,
}

/// The program to run again, if it is still where it was started from; the
/// reason, with the path in it, when it is not.
fn executable() -> std::io::Result<PathBuf> {
    let path = std::env::current_exe()?;
    if path.is_file() {
        Ok(path)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} is no longer there", path.display()),
        ))
    }
}

/// Closes `shell` and quits, so that `main` starts Lingram again.
///
/// `shell` is the main window. It is closed rather than destroyed so its own
/// close handler runs, exactly as when the user closes it by hand.
pub fn request(shell: &gtk::Window) -> Result<(), Refusal> {
    if let Err(error) = executable() {
        tracing::warn!(%error, "cannot restart: the program cannot be found again");
        return Err(Refusal::Unavailable);
    }
    let Some(application) = shell.application() else {
        tracing::error!("cannot restart: the window is not part of the running application");
        return Err(Refusal::Unavailable);
    };
    // Every window the application owns besides the shell is a call window
    // (`calls.rs`, `group_calls.rs`); no other window is added to it. GTK
    // adds a window to an application only when asked to — a transient
    // dialog is not one (the split-view conversation window in `app.rs`
    // relies on the same) — and were that ever to change, this refuses a
    // restart rather than hanging up a call, the safe way to be wrong.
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
    let program = match executable() {
        Ok(program) => program,
        Err(error) => return error,
    };
    close_on_exec_from(FIRST_AFTER_STDIO);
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

/// The first descriptor the new process does not inherit on purpose.
///
/// 0, 1 and 2 are kept: they are the standard input, output and error the
/// user started Lingram with, and the new process needs the same ones. This
/// assumes they were open at start. Had one been closed, the next file
/// opened would have taken its number — TDLib's log, say — and that file
/// would be inherited as the new process's standard stream; nothing here can
/// tell such a file from a real standard stream.
const FIRST_AFTER_STDIO: i32 = 3;

/// Marks every descriptor from `first` up as close-on-exec. Not everything
/// this process opened asked for that: TDLib's file log (`td_init_logging`)
/// is opened without `O_CLOEXEC`, and each restart would otherwise hand the
/// next process one more open `tdlib.log`.
///
/// A descriptor that cannot be listed or marked is logged rather than
/// skipped silently: it is exactly the leak this exists to prevent.
fn close_on_exec_from(first: i32) {
    let entries = match std::fs::read_dir("/proc/self/fd") {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(%error, "cannot list open descriptors; some may leak into the new process");
            return;
        }
    };
    let mut descriptors = Vec::new();
    for entry in entries {
        let name = match entry {
            Ok(entry) => entry.file_name(),
            Err(error) => {
                tracing::warn!(%error, "an open descriptor could not be listed and may leak into the new process");
                continue;
            }
        };
        match name.to_str().and_then(|name| name.parse::<i32>().ok()) {
            Some(fd) if fd >= first => descriptors.push(fd),
            Some(_) => {}
            None => tracing::warn!(
                ?name,
                "an open descriptor has an unexpected name and may leak into the new process"
            ),
        }
    }
    for fd in descriptors {
        // SAFETY: fcntl with F_GETFD/F_SETFD takes a descriptor number and
        // touches no memory, so any number is sound to pass; one that has
        // since closed (the directory listing's own) answers EBADF and is
        // left alone. Other threads may still be running here — shutdown
        // joined TDLib's and Tokio's, not every library's — so the number
        // can be closed and reused between the two calls. That is harmless:
        // FD_CLOEXEC is the only descriptor flag, so whichever descriptor
        // holds the number then ends up close-on-exec, which is what every
        // descriptor from `first` up is meant to be.
        let refused = unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            (flags >= 0 && libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) < 0)
                .then(std::io::Error::last_os_error)
        };
        if let Some(error) = refused {
            tracing::warn!(
                fd,
                %error,
                "a descriptor could not be marked close-on-exec and will leak into the new process"
            );
        }
    }
}
