//! Where the TDLib database encryption key lives.
//!
//! Until this module existed, `setTdlibParameters` was answered with an empty
//! `database_encryption_key`, which is `DbKey::empty()` inside TDLib and
//! means **no binlog encryption**. `td.binlog` is where TDLib keeps the
//! MTProto authorization key and the key that decrypts `db.sqlite`, so
//! anything able to read that one file has full, immediate access to the
//! account: no password, no login code, and two-factor authentication does
//! not protect a session that is already established. It also yields the
//! message database, the contact cache and — `use_secret_chats` is on —
//! secret-chat key material.
//!
//! The protection was Unix mode `0600` and nothing else, which is defeated by
//! an unencrypted backup or `rsync` of `$HOME`, cloud sync of the home
//! directory, a resold device without full-disk encryption, a
//! `systemd-coredump` capture, hibernation to unencrypted swap, and any other
//! process running as the same uid — which on a desktop is every application
//! the user runs.
//!
//! This is also a divergence from the reference client that the project's own
//! rules do not allow: Unigram holds its database key in the Windows
//! credential vault. The Linux equivalent is the Secret Service (gnome-keyring,
//! KWallet, or a portal in a sandbox), reached here through `oo7`.
//!
//! **Nothing here fails a sign-in.** A machine with no secret store still
//! runs — it reports [`Protection::Unencrypted`] and the surface says so,
//! which is the "degrade explicitly and tell the user" half of the rule.
//! Silently storing the key in the clear while looking encrypted would be
//! worse than the state this replaces.

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;

use base64::Engine as _;
use tg_i18n::t;
use zeroize::Zeroizing;

/// Bytes of key material. TDLib accepts any length; 32 is what its own
/// documentation and every other client use.
const KEY_BYTES: usize = 32;

/// What the user is told about the database on disk.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Protection {
    /// No client has reported yet.
    #[default]
    Unknown,
    /// The binlog is encrypted with a key held in the platform secret store.
    Encrypted,
    /// It is not, and this is why. The sentence is fit to be shown as-is.
    Unencrypted(String),
}

/// Whether this account's message database could be opened.
///
/// Until it is, TDLib sits at `authorizationStateWaitTdlibParameters` and
/// nothing about the account can connect, so a refusal is the one thing the
/// sign-in screen has to say — "Connecting to Telegram…" forever is a client
/// that hides why it cannot work.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DatabaseState {
    #[default]
    Opening,
    Open,
    Refused(DatabaseRefusal),
}

/// Why the database could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseRefusal {
    /// It is encrypted, and the password store holds no key for it.
    KeyMissing,
    /// It is encrypted, and the key the password store holds does not open
    /// it.
    KeyWrong,
    /// It is encrypted, and the password store could not give its key.
    KeyUnreadable(StoreProblem),
    /// TDLib could not open it for some other reason.
    Failed(String),
}

/// Why the password store could not give a key. Said in plain words; the
/// technical detail goes to the log, because a D-Bus error read aloud tells
/// the user nothing they can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreProblem {
    /// No Secret Service is running.
    Missing,
    /// It is locked, and was not unlocked.
    Locked,
    /// It answered, but not with the key.
    Unreadable,
}

/// What the password store held for a database TDLib then refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeySource {
    Stored,
    Missing,
    Unreadable(StoreProblem),
}

/// TDLib's answer to a key that does not decrypt the binlog
/// (`TdDb.cpp`, `Binlog::Error::WrongPassword`). The empty key on an
/// encrypted database gets the same answer.
///
/// TDLib's text is "Wrong database encryption key". It is matched by its
/// subject rather than verbatim, ignoring case, so that a rewording in a
/// TDLib upgrade does not quietly turn every wrong key into an unexplained
/// failure and stop the interrupted-migration retry. The code alone is not
/// enough: TDLib also answers 401 "Unauthorized", before sign-in and while
/// the client is being destroyed (`Td.cpp`).
pub fn is_wrong_key(error: &td_client::TdError) -> bool {
    matches!(
        error,
        td_client::TdError::Api { code: 401, message }
            if message.to_ascii_lowercase().contains("database encryption key")
    )
}

/// Classifies a refused open from what the store held and what TDLib said.
pub fn refusal(source: KeySource, error: &td_client::TdError) -> DatabaseRefusal {
    if !is_wrong_key(error) {
        return DatabaseRefusal::Failed(error.to_string());
    }
    match source {
        KeySource::Stored => DatabaseRefusal::KeyWrong,
        KeySource::Missing => DatabaseRefusal::KeyMissing,
        KeySource::Unreadable(problem) => DatabaseRefusal::KeyUnreadable(problem),
    }
}

/// A database encryption key. Zeroized on drop and never logged; there is no
/// `Debug`, deliberately, because `Zeroizing`'s own `Debug` delegates to the
/// value it wraps.
#[derive(Clone)]
pub struct DatabaseKey(Zeroizing<Vec<u8>>);

impl DatabaseKey {
    /// 32 bytes from the operating system's CSPRNG.
    pub fn generate() -> Result<DatabaseKey, String> {
        let mut bytes = Zeroizing::new(vec![0u8; KEY_BYTES]);
        getrandom::fill(&mut bytes)
            .map_err(|e| t!("core-keystore-no-randomness", error = e.to_string()))?;
        Ok(DatabaseKey(bytes))
    }

    /// The form a TDLib `bytes` field takes in JSON.
    pub fn to_tdlib_bytes(&self) -> Zeroizing<String> {
        Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&*self.0))
    }

    fn from_bytes(bytes: &[u8]) -> Option<DatabaseKey> {
        (!bytes.is_empty()).then(|| DatabaseKey(Zeroizing::new(bytes.to_vec())))
    }
}

/// What the secret store had to say about one account's database.
pub enum Lookup {
    /// A key is on record. Open the database with it.
    Found(DatabaseKey),
    /// Nothing on record, and the store is writable. Open with an empty key
    /// and migrate: an existing database was created unencrypted, and a new
    /// one has nothing to lose.
    Absent,
    /// There is no usable secret store. The database stays as it is. The
    /// sentence is the reason [`Protection::Unencrypted`] gives.
    Unavailable(StoreProblem, String),
}

/// The attributes one account's key is filed under.
///
/// Keyed by the **database directory**, not by the account id. The key
/// belongs to a set of files, and account ids are a registry concern: a
/// registry rebuilt from disk can renumber, and filing the key under a number
/// would hand it to whichever database inherited it.
///
/// The directory is the exact string TDLib is given as `database_directory`
/// (`Session::start` makes both from the same `Registry::directory_for`,
/// absolute by construction, and TDLib's JSON is UTF-8 so the lossy form is
/// the directory TDLib really opens). That is deliberate on both counts.
/// Canonicalizing now would re-file the key of every database whose path
/// crosses a symlink and refuse to open them; a lossless byte encoding would
/// file two keys for what TDLib treats as one database.
fn attributes(database_directory: &Path) -> HashMap<&'static str, String> {
    HashMap::from([
        ("application", "lingram".to_owned()),
        ("purpose", "tdlib-database".to_owned()),
        (
            "database",
            database_directory.to_string_lossy().into_owned(),
        ),
    ])
}

/// Runs one secret-store operation on the tg-core runtime, whatever executor
/// is waiting for the answer.
///
/// This is the whole reason nothing in this module is a plain `async fn`, and
/// it is load-bearing rather than tidiness. `oo7` reaches the Secret Service
/// over D-Bus through `zbus`, compiled here with its Tokio backend and no
/// `async-io`, so every task `zbus` starts internally is a `tokio::task`
/// spawn — which **panics** off a runtime instead of returning an error. The
/// GTK main loop is not a Tokio runtime, and a panic inside
/// `glib::spawn_future_local` kills that one future and nothing else: no
/// crash, no log line, just the rest of the caller never running. That is
/// what wedged "cancel adding this account" — the sign-in surface was
/// discarded, then `keystore::forget` died on its first poll, so the account
/// was never dropped from the registry and the shell was never told to show
/// the account the user came back to.
///
/// The work runs on the tg-core runtime; only the waiting happens on the
/// caller's. Same contract as [`crate::Session::close`], for the same reason.
fn on_runtime<T, F>(work: F) -> impl Future<Output = Result<T, String>> + 'static
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let task = crate::runtime().spawn(work);
    async move {
        task.await
            .map_err(|e| t!("core-keystore-unreachable", error = e.to_string()))
    }
}

async fn keyring() -> Result<oo7::Keyring, (StoreProblem, String)> {
    let keyring = oo7::Keyring::new().await.map_err(|e| {
        (
            StoreProblem::Missing,
            t!("core-keystore-missing", error = e.to_string()),
        )
    })?;
    keyring.unlock().await.map_err(|e| {
        (
            StoreProblem::Locked,
            t!("core-keystore-locked", error = e.to_string()),
        )
    })?;
    Ok(keyring)
}

/// Reads the key for one database directory.
pub fn lookup(database_directory: &Path) -> impl Future<Output = Lookup> + 'static {
    let directory = database_directory.to_path_buf();
    let task = on_runtime(async move { read(&directory).await });
    async move {
        task.await
            .unwrap_or_else(|reason| Lookup::Unavailable(StoreProblem::Unreadable, reason))
    }
}

async fn read(database_directory: &Path) -> Lookup {
    let keyring = match keyring().await {
        Ok(keyring) => keyring,
        Err((problem, reason)) => return Lookup::Unavailable(problem, reason),
    };
    let items = match keyring.search_items(&attributes(database_directory)).await {
        Ok(items) => items,
        Err(e) => {
            return Lookup::Unavailable(
                StoreProblem::Unreadable,
                t!("core-keystore-unreadable", error = e.to_string()),
            )
        }
    };
    let mut secrets = Vec::with_capacity(items.len());
    for item in items {
        // A locked collection answers here rather than at `unlock`.
        secrets.push(
            item.secret()
                .await
                .map(|secret| Zeroizing::new(secret.as_bytes().to_vec()))
                .map_err(|e| (problem_of(&e), e.to_string())),
        );
    }
    settle(secrets)
}

/// Which plain-words problem an `oo7` error is. Only the Secret Service's
/// own "is locked" — or an unlock prompt the user dismissed — is a locked
/// store; telling someone to unlock a store that failed on the wire or in a
/// decryption does not help them.
fn problem_of(error: &oo7::Error) -> StoreProblem {
    use oo7::dbus::{Error as DBus, ServiceError};
    match error {
        oo7::Error::DBus(DBus::Service(ServiceError::IsLocked(_)) | DBus::Dismissed)
        | oo7::Error::File(oo7::file::Error::Locked) => StoreProblem::Locked,
        _ => StoreProblem::Unreadable,
    }
}

/// One item's secret as the store answered: the bytes, or why not.
type StoredSecret = Result<Zeroizing<Vec<u8>>, (StoreProblem, String)>;

/// What the items filed under one database amount to.
///
/// A key that is there but cannot be read is not an absent key. Treating it
/// as one sent the database to be opened with the empty key, and a database
/// already encrypted was then refused as if its key had never existed — and
/// had the database still been unencrypted, a fresh key would have been
/// filed over the one that could not be read.
///
/// `create_item` replaces, so one database has one item; more than one with
/// *different* keys was filed by something else. The first readable one is
/// still tried — TDLib says plainly when it is the wrong key — but the
/// disagreement goes to the log, because which one comes first is the
/// store's choice, not this client's. So does a readable key tried while
/// other items could not be read: should TDLib refuse it, the screen says
/// the key is wrong, and the log is where the unread items are on record.
///
/// With no readable key, the reason given is the most useful of the items'
/// own: a locked one if any item was locked — unlocking is the one thing the
/// user can do about it — otherwise the first.
fn settle(secrets: Vec<StoredSecret>) -> Lookup {
    let mut unreadable: Option<(StoreProblem, String)> = None;
    let mut unread_items = 0usize;
    let mut keys: Vec<DatabaseKey> = Vec::new();
    for secret in secrets {
        match secret {
            Ok(bytes) => {
                if let Some(key) = DatabaseKey::from_bytes(&bytes) {
                    if !keys.iter().any(|known| *known.0 == *key.0) {
                        keys.push(key);
                    }
                }
            }
            Err(error) => {
                unread_items += 1;
                let locked_over_other = error.0 == StoreProblem::Locked
                    && unreadable
                        .as_ref()
                        .is_some_and(|(kept, _)| *kept != StoreProblem::Locked);
                if unreadable.is_none() || locked_over_other {
                    unreadable = Some(error);
                }
            }
        }
    }
    if keys.len() > 1 {
        tracing::warn!(
            keys = keys.len(),
            "the password store holds different keys for one database; trying the first"
        );
    }
    if let Some(key) = keys.into_iter().next() {
        if unread_items > 0 {
            tracing::warn!(
                unread_items,
                "the password store has items for this database it could not read; trying the readable key"
            );
        }
        return Lookup::Found(key);
    }
    match unreadable {
        Some((problem, error)) => {
            Lookup::Unavailable(problem, t!("core-keystore-key-unreadable", error = error))
        }
        None => Lookup::Absent,
    }
}

/// Files a key against one database directory, replacing any previous one.
///
/// Called **before** `setDatabaseEncryptionKey`, and that order is
/// deliberate. A crash between the two leaves a stored key and a database
/// that is still unencrypted, which the next start recovers from: opening
/// with the stored key fails, the empty key is tried, and the migration runs
/// again with the same key. The reverse order loses the key to a database
/// that has already been re-encrypted with it, which nothing can recover.
pub fn remember(
    database_directory: &Path,
    key: &DatabaseKey,
) -> impl Future<Output = Result<(), String>> + 'static {
    let directory = database_directory.to_path_buf();
    let key = key.clone();
    let task = on_runtime(async move { write(&directory, &key).await });
    async move { task.await.and_then(|written| written) }
}

async fn write(database_directory: &Path, key: &DatabaseKey) -> Result<(), String> {
    let keyring = keyring().await.map_err(|(_, reason)| reason)?;
    keyring
        .create_item(
            // Only the name a password manager lists; the key is found by
            // its attributes, so a label in another language finds it too.
            &match database_directory.file_name() {
                Some(name) => t!(
                    "core-keystore-item-label",
                    account = name.to_string_lossy().into_owned()
                ),
                None => t!("core-keystore-item-label-unnamed"),
            },
            &attributes(database_directory),
            oo7::Secret::from(key.0.to_vec()),
            true,
        )
        .await
        .map_err(|e| t!("core-keystore-not-saved", error = e.to_string()))
}

/// Drops the key for a database that has been retired. Best-effort: a key
/// left behind protects nothing that still exists, and a database restored
/// from a backup would want it.
pub fn forget(database_directory: &Path) -> impl Future<Output = ()> + 'static {
    let directory = database_directory.to_path_buf();
    let task = on_runtime(async move { erase(&directory).await });
    async move {
        let _ = task.await;
    }
}

async fn erase(database_directory: &Path) {
    let Ok(keyring) = keyring().await else {
        return;
    };
    if let Err(e) = keyring.delete(&attributes(database_directory)).await {
        tracing::debug!(error = %e, "could not remove a retired database key");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Polls a future to completion on a plain thread. Deliberately not a
    /// Tokio runtime: this is what `glib::spawn_future_local` is, and what
    /// every caller on the GTK main thread hands these futures to.
    fn block_on<F: Future>(future: F) -> F::Output {
        use std::sync::Arc;
        use std::task::{Context, Poll, Wake, Waker};

        struct Unpark(std::thread::Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
            fn wake_by_ref(self: &Arc<Self>) {
                self.0.unpark();
            }
        }

        let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                Poll::Ready(value) => return value,
                Poll::Pending => std::thread::park(),
            }
        }
    }

    /// The secret store is reached through `zbus`, whose internal spawns
    /// panic off a Tokio runtime rather than failing — and the GTK main loop
    /// is not one. `spawn_blocking` stands in for those spawns here, because
    /// it panics in exactly the same place and needs no D-Bus: a test that
    /// talked to the real keyring could put an unlock prompt in front of a
    /// user running `cargo test`.
    ///
    /// Awaiting this off a runtime is what "cancel adding this account" does.
    #[test]
    fn secret_store_work_runs_on_the_core_runtime_whatever_awaits_it() {
        let answer = block_on(on_runtime(async {
            tokio::task::spawn_blocking(|| KEY_BYTES)
                .await
                .expect("the blocking task ran")
        }));
        assert_eq!(answer.expect("the runtime took the work"), KEY_BYTES);
    }

    #[test]
    fn a_generated_key_is_thirty_two_random_bytes() {
        let first = DatabaseKey::generate().expect("randomness");
        let second = DatabaseKey::generate().expect("randomness");
        assert_eq!(first.0.len(), KEY_BYTES);
        assert_ne!(first.0, second.0, "two keys must not be the same");
        assert!(first.0.iter().any(|&b| b != 0), "the key is all zeroes");
    }

    /// TDLib's `bytes` fields are base64 in JSON; a raw byte string there is
    /// silently a different key.
    #[test]
    fn the_tdlib_form_is_base64_of_the_key() {
        let key = DatabaseKey(Zeroizing::new(vec![0, 1, 2, 253, 254, 255]));
        assert_eq!(&*key.to_tdlib_bytes(), "AAEC/f7/");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&*key.to_tdlib_bytes())
            .expect("round trip");
        assert_eq!(decoded, *key.0);
    }

    /// The key is filed against the files it encrypts. Account ids are
    /// reassigned by a registry rebuilt from disk; a directory is not.
    #[test]
    fn keys_are_filed_by_database_directory() {
        let one = attributes(Path::new("/home/u/.local/share/lingram/0"));
        let two = attributes(Path::new("/home/u/.local/share/lingram/1"));
        assert_ne!(one["database"], two["database"]);
        assert_eq!(one["application"], "lingram");
        assert_eq!(one["purpose"], "tdlib-database");
    }

    /// The bug that hid a locked key: an item that could not be read was
    /// skipped, and nothing at all read as "no key".
    #[test]
    fn a_key_that_cannot_be_read_is_not_an_absent_key() {
        let locked = || Err::<Zeroizing<Vec<u8>>, _>((StoreProblem::Locked, "locked".to_owned()));
        assert!(matches!(
            settle(vec![locked()]),
            Lookup::Unavailable(StoreProblem::Locked, _)
        ));
        // Not every failure is a locked store, and saying "unlock it" about
        // one that broke on the wire sends the user the wrong way.
        let broken = Err((StoreProblem::Unreadable, "D-Bus went away".to_owned()));
        assert!(matches!(
            settle(vec![broken]),
            Lookup::Unavailable(StoreProblem::Unreadable, _)
        ));
        assert!(matches!(settle(Vec::new()), Lookup::Absent));
        assert!(matches!(
            settle(vec![Ok(Zeroizing::new(Vec::new()))]),
            Lookup::Absent
        ));
        // Any readable key wins over one that could not be read.
        assert!(matches!(
            settle(vec![locked(), Ok(Zeroizing::new(vec![7; 32]))]),
            Lookup::Found(_)
        ));
    }

    /// Several items that could not be read give one reason, and a locked
    /// store is the one worth naming whichever order the store listed them
    /// in: it is the one the user can do something about.
    #[test]
    fn a_locked_item_is_the_reason_given_among_unreadable_ones() {
        let locked = || Err::<Zeroizing<Vec<u8>>, _>((StoreProblem::Locked, "locked".to_owned()));
        let broken = || Err((StoreProblem::Unreadable, "D-Bus went away".to_owned()));
        for secrets in [vec![broken(), locked()], vec![locked(), broken()]] {
            assert!(matches!(
                settle(secrets),
                Lookup::Unavailable(StoreProblem::Locked, _)
            ));
        }
        // Otherwise the first item's own reason is the one kept.
        let first = Err((StoreProblem::Unreadable, "first".to_owned()));
        let second = Err((StoreProblem::Unreadable, "second".to_owned()));
        let Lookup::Unavailable(StoreProblem::Unreadable, reason) = settle(vec![first, second])
        else {
            panic!("two unreadable items are an unreadable store");
        };
        assert!(reason.contains("first"), "{reason}");
    }

    #[test]
    fn a_refused_open_says_what_the_store_held() {
        let wrong = td_client::TdError::Api {
            code: 401,
            message: "Wrong database encryption key".to_owned(),
        };
        assert_eq!(
            refusal(KeySource::Missing, &wrong),
            DatabaseRefusal::KeyMissing
        );
        assert_eq!(
            refusal(KeySource::Stored, &wrong),
            DatabaseRefusal::KeyWrong
        );
        assert_eq!(
            refusal(KeySource::Unreadable(StoreProblem::Locked), &wrong),
            DatabaseRefusal::KeyUnreadable(StoreProblem::Locked)
        );
        // Anything but the wrong-key answer is its own failure, whatever the
        // store held.
        let broken = td_client::TdError::Api {
            code: 400,
            message: "Can't open database".to_owned(),
        };
        for source in [KeySource::Missing, KeySource::Stored] {
            assert_eq!(
                refusal(source, &broken),
                DatabaseRefusal::Failed("TDLib error 400: Can't open database".to_owned())
            );
        }
        assert!(!is_wrong_key(&td_client::TdError::Api {
            code: 401,
            message: "Unauthorized".to_owned(),
        }));
        // The same answer reworded is still the wrong key…
        assert!(is_wrong_key(&td_client::TdError::Api {
            code: 401,
            message: "Invalid Database Encryption Key".to_owned(),
        }));
        // …but not under any other code.
        assert!(!is_wrong_key(&td_client::TdError::Api {
            code: 400,
            message: "Wrong database encryption key".to_owned(),
        }));
    }

    #[test]
    fn only_a_locked_answer_reads_as_a_locked_store() {
        use oo7::dbus::{Error as DBus, ServiceError};
        let locked = oo7::Error::DBus(DBus::Service(ServiceError::IsLocked("x".into())));
        assert_eq!(problem_of(&locked), StoreProblem::Locked);
        assert_eq!(
            problem_of(&oo7::Error::DBus(DBus::Dismissed)),
            StoreProblem::Locked
        );
        assert_eq!(
            problem_of(&oo7::Error::File(oo7::file::Error::Locked)),
            StoreProblem::Locked
        );
        assert_eq!(
            problem_of(&oo7::Error::DBus(DBus::Deleted)),
            StoreProblem::Unreadable
        );
        assert_eq!(
            problem_of(&oo7::Error::DBus(DBus::NotFound("x".into()))),
            StoreProblem::Unreadable
        );
    }

    /// Two different keys for one database are both kept in mind long
    /// enough to say so; the first is the one tried.
    #[test]
    fn disagreeing_keys_still_open_with_the_first() {
        let first = Zeroizing::new(vec![1; 32]);
        let second = Zeroizing::new(vec![2; 32]);
        let Lookup::Found(key) = settle(vec![Ok(first.clone()), Ok(second), Ok(first)]) else {
            panic!("a readable key was not found");
        };
        assert_eq!(*key.0, vec![1; 32]);
    }

    #[test]
    fn an_empty_secret_is_not_a_key() {
        assert!(DatabaseKey::from_bytes(&[]).is_none());
        assert!(DatabaseKey::from_bytes(&[7]).is_some());
    }
}
