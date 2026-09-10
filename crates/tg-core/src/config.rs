//! The single credential/configuration module (per project policy no other
//! module may read Telegram credentials).
//!
//! Resolution order for `TELEGRAM_API_ID` / `TELEGRAM_API_HASH`:
//! 1. Values baked at compile time from the build environment — this is how
//!    release builds receive GitHub Actions secrets.
//! 2. Runtime process environment.
//! 3. A `.env` file at one of a *fixed* set of locations (see
//!    [`env_file_candidates`]). When none exists an empty one is created at
//!    the XDG configuration path, mode `0600`, and loading fails with
//!    [`ConfigError::Missing`] naming it.
//!
//! Two rules the third step follows, both learned from a security review:
//!
//! * **No credential is compiled into this repository.** An `api_id`/
//!   `api_hash` pair committed as a source literal is published in every
//!   revision of the history, cannot be rotated out of it, and is shared by
//!   every person who ever clones the project — and Telegram rate-limits or
//!   bans an `api_id` it sees abused, which breaks the application for all of
//!   them at once. A fresh clone that does not run until the developer
//!   registers their own pair at <https://my.telegram.org/apps> is the
//!   correct behaviour, not a papercut to design around.
//! * **`.env` is never searched for upward from the working directory.** That
//!   made the first `.env` in any ancestor of wherever the binary happened to
//!   be launched decide which application the user's traffic was attributed
//!   to — a directory holding a downloaded archive is enough. The candidates
//!   are fixed, and each one has to be owned by the current user and
//!   unwritable by anyone else before it is read.
//!
//! Credentials are never logged: `ApiCredentials` redacts its `Debug` output
//! and there is no `Display` impl.

use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Compile-time capture of the CI build environment (GitHub Actions secrets
/// are exported as env vars before `cargo build`).
const BAKED_API_ID: Option<&str> = option_env!("TELEGRAM_API_ID");
const BAKED_API_HASH: Option<&str> = option_env!("TELEGRAM_API_HASH");

/// What a freshly created `.env` contains: the keys, and nothing in them.
const EMPTY_ENV_FILE: &str = "\
# Telegram API credentials — register your own at https://my.telegram.org/apps
TELEGRAM_API_ID=
TELEGRAM_API_HASH=
";

#[derive(Clone)]
pub struct ApiCredentials {
    pub api_id: i32,
    pub api_hash: String,
}

impl fmt::Debug for ApiCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApiCredentials")
            .field("api_id", &"<redacted>")
            .field("api_hash", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("TELEGRAM_API_ID is not a number")]
    BadApiId,
    #[error(
        "Telegram credentials not found. Register an application at \
         https://my.telegram.org/apps and put its api_id and api_hash in {0}"
    )]
    Missing(PathBuf),
    #[error("cannot create {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("HOME is not set, so there is nowhere to keep this account's data")]
    NoHome,
}

impl ApiCredentials {
    /// Loads credentials following the module-level resolution order.
    pub fn load() -> Result<Self, ConfigError> {
        if let (Some(id), Some(hash)) = (BAKED_API_ID, BAKED_API_HASH) {
            if !id.is_empty() && !hash.is_empty() {
                return Self::parse(id, hash);
            }
        }
        if let (Ok(id), Ok(hash)) = (
            std::env::var("TELEGRAM_API_ID"),
            std::env::var("TELEGRAM_API_HASH"),
        ) {
            if !id.is_empty() && !hash.is_empty() {
                return Self::parse(&id, &hash);
            }
        }
        for candidate in env_file_candidates() {
            let Some(content) = read_trusted(&candidate) else {
                continue;
            };
            if let Some((id, hash)) = parse_env_file(&content) {
                return Self::parse(&id, &hash);
            }
        }
        // Nothing anywhere. Leave the user a file to fill in rather than a
        // path they have to guess, and say which one it is.
        let path = config_env_path()?;
        create_empty_env_file(&path)?;
        Err(ConfigError::Missing(path))
    }

    fn parse(id: &str, hash: &str) -> Result<Self, ConfigError> {
        Ok(Self {
            api_id: id.trim().parse().map_err(|_| ConfigError::BadApiId)?,
            api_hash: hash.trim().to_owned(),
        })
    }
}

/// Every place a `.env` is accepted from, most specific first.
///
/// All of them are fixed: an explicit override, this user's own XDG
/// configuration directory, the directory the running executable sits in
/// (which is how a release tarball ships one beside the binary), and — in a
/// development build only — the workspace this binary was compiled from. The
/// last is a compile-time constant rather than anything derived from the
/// working directory, so it cannot be chosen by whoever launched the process;
/// it is absent from release builds, which also keeps the builder's home path
/// out of the shipped binary.
fn env_file_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(explicit) = std::env::var_os("LINGRAM_ENV_FILE") {
        candidates.push(PathBuf::from(explicit));
    }
    if let Ok(path) = config_env_path() {
        candidates.push(path);
    }
    if let Some(directory) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        candidates.push(directory.join(".env"));
    }
    #[cfg(debug_assertions)]
    candidates.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.env"));
    candidates
}

/// `$XDG_CONFIG_HOME/lingram/.env`, or `~/.config/lingram/.env`.
fn config_env_path() -> Result<PathBuf, ConfigError> {
    let base = match std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        Some(path) => path,
        None => home()?.join(".config"),
    };
    Ok(base.join("lingram").join(".env"))
}

fn home() -> Result<PathBuf, ConfigError> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or(ConfigError::NoHome)
}

/// Reads a candidate `.env`, refusing one this user does not exclusively own.
///
/// A file owned by somebody else, or writable by their group, is their choice
/// of `api_id` — which attributes this user's traffic to an application they
/// did not pick. Refusing is silent by design at `debug` level: most
/// candidates simply do not exist.
fn read_trusted(path: &Path) -> Option<String> {
    match crate::private_files::is_privately_owned(path) {
        Ok(true) => {}
        Ok(false) => {
            tracing::warn!(
                path = %path.display(),
                "ignoring a .env this user does not exclusively own"
            );
            return None;
        }
        Err(_) => return None,
    }
    match std::fs::read_to_string(path) {
        Ok(content) => Some(content),
        Err(e) => {
            tracing::debug!(path = %path.display(), error = %e, "unreadable .env");
            None
        }
    }
}

/// Pulls the two keys out of `.env` text, or `None` when either is blank.
fn parse_env_file(content: &str) -> Option<(String, String)> {
    let (mut id, mut hash) = (None, None);
    for line in content.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("TELEGRAM_API_ID=") {
            id = Some(v.trim().to_owned());
        } else if let Some(v) = line.strip_prefix("TELEGRAM_API_HASH=") {
            hash = Some(v.trim().to_owned());
        }
    }
    match (id, hash) {
        (Some(id), Some(hash)) if !id.is_empty() && !hash.is_empty() => Some((id, hash)),
        _ => None,
    }
}

/// Writes a `.env` with the keys and no values, mode `0600`. An existing file
/// is left exactly as it is — it may be one that failed the ownership check,
/// and overwriting somebody's configuration to report an error is worse than
/// the error.
fn create_empty_env_file(path: &Path) -> Result<(), ConfigError> {
    if path.exists() {
        return Ok(());
    }
    let io = |source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent() {
        crate::private_files::create_dir_all(parent).map_err(io)?;
    }
    let mut file = crate::private_files::create_file(path).map_err(io)?;
    file.write_all(EMPTY_ENV_FILE.as_bytes()).map_err(io)?;
    tracing::info!(path = %path.display(), "created an empty .env; fill in your own credentials");
    Ok(())
}

/// XDG data directory for session databases: `~/.local/share/lingram`.
///
/// Fails rather than panics when there is no home directory: a daemon-like
/// environment with no `HOME` is a configuration problem to report, not a
/// reason to abort the process.
pub fn data_dir() -> Result<PathBuf, ConfigError> {
    let base = match std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        Some(path) => path,
        None => home()?.join(".local/share"),
    };
    Ok(base.join("lingram"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filled_env_file_parses() {
        let content = "TELEGRAM_API_ID=12345\nTELEGRAM_API_HASH=abcdef\n";
        assert_eq!(
            parse_env_file(content),
            Some(("12345".to_owned(), "abcdef".to_owned()))
        );
    }

    /// The shape `.env.example` ships and the one a fresh install creates:
    /// present keys, no values. It must not resolve to empty credentials,
    /// which TDLib would reject far from where the mistake was made.
    #[test]
    fn an_empty_env_file_is_not_credentials() {
        assert_eq!(parse_env_file(EMPTY_ENV_FILE), None);
        assert_eq!(parse_env_file("TELEGRAM_API_ID=7\n"), None);
        assert_eq!(parse_env_file(""), None);
    }

    /// No `api_id`/`api_hash` literal may exist in this crate's source. The
    /// point of the finding is that a committed pair is in every revision of
    /// the history forever, so the regression is worth a test.
    #[test]
    fn no_credentials_are_compiled_in() {
        let source = include_str!("config.rs");
        for line in source.lines() {
            let line = line.trim();
            if let Some(value) = line
                .strip_prefix("TELEGRAM_API_ID=")
                .or_else(|| line.strip_prefix("TELEGRAM_API_HASH="))
            {
                assert!(
                    value
                        .trim_end_matches(&['\\', 'n', '"', ';'][..])
                        .is_empty(),
                    "a credential literal is compiled into config.rs: {line}"
                );
            }
        }
    }

    #[test]
    fn candidates_never_come_from_the_working_directory() {
        let candidates = env_file_candidates();
        let cwd = std::env::current_dir().expect("cwd");
        assert!(
            !candidates.contains(&cwd.join(".env")),
            "the working directory is not a trusted source of credentials"
        );
    }
}
