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
/// did not pick. The check and the read are of the same open file
/// ([`crate::private_files::read_private`]), so the file cannot be swapped
/// between them.
///
/// A candidate that does not exist is passed over in silence: most of them
/// do not. One that exists and is refused or cannot be read is logged at
/// `warn`, with the reason — it is probably the one the user meant, and the
/// "credentials not found" that follows would otherwise be the only clue.
fn read_trusted(path: &Path) -> Option<String> {
    match crate::private_files::read_private(path) {
        Ok(Some(content)) => Some(content),
        Ok(None) => {
            tracing::warn!(
                path = %path.display(),
                "ignoring a .env that is not a regular file this user exclusively owns"
            );
            None
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "could not read a .env");
            None
        }
    }
}

/// Pulls the two keys out of `.env` text, or `None` when either is blank.
///
/// Reads the shapes `.env` files are commonly written in, because each of
/// them otherwise failed far from the mistake — a quoted id as "not a
/// number", a quoted hash as TDLib refusing the application: an `export `
/// prefix, spaces around `=`, a value in matching single or double quotes
/// (taken literally), and a ` # comment` after an unquoted value.
fn parse_env_file(content: &str) -> Option<(String, String)> {
    let (mut id, mut hash) = (None, None);
    for line in content.lines() {
        let line = line.trim();
        let line = line
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim_end() {
            "TELEGRAM_API_ID" => id = Some(env_value(value)),
            "TELEGRAM_API_HASH" => hash = Some(env_value(value)),
            _ => {}
        }
    }
    match (id, hash) {
        (Some(id), Some(hash)) if !id.is_empty() && !hash.is_empty() => Some((id, hash)),
        _ => None,
    }
}

/// One `.env` value: the inside of matching quotes, or the bare text up to a
/// `#` that follows whitespace.
fn env_value(raw: &str) -> String {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        if let Some(rest) = raw.strip_prefix(quote) {
            if let Some(end) = rest.find(quote) {
                return rest[..end].to_owned();
            }
        }
    }
    let end = raw
        .char_indices()
        .find(|&(i, c)| c == '#' && raw[..i].ends_with(char::is_whitespace))
        .map_or(raw.len(), |(i, _)| i);
    raw[..end].trim_end().to_owned()
}

/// Writes a `.env` with the keys and no values, mode `0600`. Anything already
/// at the path is left exactly as it is — it may be a file that failed the
/// ownership check, and overwriting somebody's configuration to report an
/// error is worse than the error.
///
/// "Already there" is decided by the exclusive create itself rather than
/// checked first: a check followed by a create could truncate a file that
/// appeared in between, and `exists()` is false for a dangling symlink,
/// which a plain create then writes through to wherever it points.
fn create_empty_env_file(path: &Path) -> Result<(), ConfigError> {
    let io = |source| ConfigError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = path.parent() {
        crate::private_files::create_dir_all(parent).map_err(io)?;
    }
    let mut file = match crate::private_files::create_new_file(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(()),
        Err(e) => return Err(io(e)),
    };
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
        let content = "TELEGRAM_API_ID=123\nTELEGRAM_API_HASH=abcdef\n";
        assert_eq!(
            parse_env_file(content),
            Some(("123".to_owned(), "abcdef".to_owned()))
        );
    }

    /// The shapes shells and dotenv tools write. Each used to reach TDLib —
    /// or the id parser — with its quotes or comment still attached.
    #[test]
    fn common_env_file_shapes_parse_to_the_bare_values() {
        let pair = || Some(("123".to_owned(), "abcdef".to_owned()));
        for content in [
            "TELEGRAM_API_ID=\"123\"\nTELEGRAM_API_HASH='abcdef'\n",
            "export TELEGRAM_API_ID=123\nexport  TELEGRAM_API_HASH=abcdef\n",
            "TELEGRAM_API_ID = 123\nTELEGRAM_API_HASH= abcdef # from my.telegram.org\n",
            "TELEGRAM_API_ID=123\t# mine\nTELEGRAM_API_HASH=\"abcdef\" # quoted\n",
            "# TELEGRAM_API_ID=999\nTELEGRAM_API_ID=123\nTELEGRAM_API_HASH=abcdef",
        ] {
            assert_eq!(parse_env_file(content), pair(), "{content:?}");
        }
        // Inside quotes a `#` is the value's own.
        assert_eq!(env_value("\"a # b\""), "a # b");
        assert_eq!(env_value("a#b"), "a#b");
        // A quote that is never closed is not stripped.
        assert_eq!(env_value("\"abc"), "\"abc");
    }

    /// The template is written once, exclusively: a file — or a link —
    /// already at the path is left as it is.
    #[test]
    fn the_empty_env_file_never_replaces_anything() {
        let dir = std::env::temp_dir().join(format!("lingram-env-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("scratch");

        let existing = dir.join("kept.env");
        std::fs::write(&existing, "mine").expect("write");
        create_empty_env_file(&existing).expect("an existing file is fine");
        assert_eq!(std::fs::read_to_string(&existing).expect("read"), "mine");

        let target = dir.join("elsewhere");
        let link = dir.join("dangling.env");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");
        create_empty_env_file(&link).expect("a link is left alone");
        assert!(!target.exists(), "wrote through a dangling link");

        let fresh = dir.join("lingram").join(".env");
        create_empty_env_file(&fresh).expect("created");
        assert_eq!(
            parse_env_file(&std::fs::read_to_string(&fresh).expect("read")),
            None
        );
        std::fs::remove_dir_all(&dir).ok();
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
    ///
    /// Shape-based rather than prefix-based, so `api_id: …` or a hash in a
    /// constant is caught too: an `api_hash` is 32 hex digits, and an
    /// `api_id` is a number far longer than any fixture here.
    #[test]
    fn no_credentials_are_compiled_in() {
        let source = include_str!("config.rs");
        for line in source.lines() {
            let longest_hex = line
                .split(|c: char| !c.is_ascii_hexdigit())
                .map(str::len)
                .max()
                .unwrap_or(0);
            assert!(
                longest_hex < 32,
                "an api_hash-shaped literal is compiled into config.rs: {line}"
            );
            if line.to_ascii_lowercase().contains("api_id") {
                let longest_number = line
                    .split(|c: char| !c.is_ascii_digit())
                    .map(str::len)
                    .max()
                    .unwrap_or(0);
                assert!(
                    longest_number < 5,
                    "an api_id-shaped literal is compiled into config.rs: {line}"
                );
            }
        }
    }

    /// Lexically resolved, so `a/b/../.env` and `a/.env` compare equal.
    fn normalized(path: &Path) -> PathBuf {
        let mut out = PathBuf::new();
        for component in path.components() {
            match component {
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::CurDir => {}
                other => out.push(other),
            }
        }
        out
    }

    /// A relative candidate would be resolved against wherever the process
    /// was started, which is the attack; and none may *be* the working
    /// directory's `.env`, compared after resolving `..` and symlinks — the
    /// development candidate is spelt with `..` and would never compare equal
    /// as written. `cargo test` runs this from the package directory, which
    /// no fixed candidate names.
    #[test]
    fn candidates_never_come_from_the_working_directory() {
        let explicit = std::env::var_os("LINGRAM_ENV_FILE").map(PathBuf::from);
        let cwd = std::env::current_dir().expect("cwd");
        let resolve = |path: &Path| {
            let path = normalized(path);
            match path.parent().map(std::fs::canonicalize) {
                Some(Ok(parent)) => parent.join(path.file_name().unwrap_or_default()),
                _ => path,
            }
        };
        let cwd_env = resolve(&cwd.join(".env"));
        for candidate in env_file_candidates() {
            if Some(&candidate) == explicit.as_ref() {
                // The user's own explicit choice, however they spelt it.
                continue;
            }
            assert!(
                candidate.is_absolute(),
                "{} is relative",
                candidate.display()
            );
            assert_ne!(
                resolve(&candidate),
                cwd_env,
                "the working directory is not a trusted source of credentials"
            );
        }
    }
}
