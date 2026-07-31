//! The single credential/configuration module (per project policy no other
//! module may read Telegram credentials).
//!
//! Resolution order for `TELEGRAM_API_ID` / `TELEGRAM_API_HASH`:
//! 1. Values baked at compile time from the build environment — this is how
//!    release builds receive GitHub Actions secrets.
//! 2. Runtime process environment.
//! 3. A `.env` file at the workspace root (searched upward from the current
//!    directory). If none exists, one is created with the development
//!    defaults below so a fresh clone runs without manual setup.
//!
//! Credentials are never logged: `ApiCredentials` redacts its `Debug` output
//! and there is no `Display` impl.

use std::fmt;
use std::path::{Path, PathBuf};

/// Compile-time capture of the CI build environment (GitHub Actions secrets
/// are exported as env vars before `cargo build`).
const BAKED_API_ID: Option<&str> = option_env!("TELEGRAM_API_ID");
const BAKED_API_HASH: Option<&str> = option_env!("TELEGRAM_API_HASH");

/// Development defaults written into a freshly created `.env`.
const DEV_ENV_FILE: &str =
    "TELEGRAM_API_ID=<redacted>\nTELEGRAM_API_HASH=<redacted>\n";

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
    #[error("Telegram credentials not found (compile-time, environment, or .env)")]
    Missing,
    #[error("cannot create .env: {0}")]
    Io(#[from] std::io::Error),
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
        let path = find_or_create_dotenv()?;
        let content = std::fs::read_to_string(&path)?;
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
            (Some(id), Some(hash)) if !id.is_empty() && !hash.is_empty() => Self::parse(&id, &hash),
            _ => Err(ConfigError::Missing),
        }
    }

    fn parse(id: &str, hash: &str) -> Result<Self, ConfigError> {
        Ok(Self {
            api_id: id.trim().parse().map_err(|_| ConfigError::BadApiId)?,
            api_hash: hash.trim().to_owned(),
        })
    }
}

/// Searches upward from the current directory for `.env`; when absent,
/// creates one with development defaults next to `Cargo.toml` (workspace
/// root) or, failing that, in the current directory.
fn find_or_create_dotenv() -> Result<PathBuf, ConfigError> {
    let cwd = std::env::current_dir()?;
    for dir in cwd.ancestors() {
        let candidate = dir.join(".env");
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    let root = cwd
        .ancestors()
        .find(|d| d.join("Cargo.toml").is_file())
        .map(Path::to_path_buf)
        .unwrap_or(cwd);
    let path = root.join(".env");
    std::fs::write(&path, DEV_ENV_FILE)?;
    tracing::info!(path = %path.display(), ".env created with development defaults");
    Ok(path)
}

/// XDG data directory for session databases: `~/.local/share/lingram`.
pub fn data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").expect("HOME not set")).join(".local/share")
        })
        .join("lingram")
}
