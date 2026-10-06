//! The account registry: which Telegram accounts this installation knows
//! about, which one is showing, and where each one's TDLib database lives.
//!
//! Ported from Unigram's `LifetimeService` (`shared-architecture.md §3`):
//! every account is a numbered directory under the data directory, every
//! account owns its own TDLib client, and the id is allocated as
//! `max(existing) + 1` so a removed account's number is never handed to a
//! different person. Unigram caps the selector at four accounts
//! (`Views/Host/RootPage.xaml.cs:459`); TDLib itself imposes no limit — one
//! process may create as many client ids as it likes — so the cap is a
//! product decision and [`MAX_ACCOUNTS`] is the whole of it here.
//!
//! Two deliberate divergences from Unigram, both in favour of not losing
//! data:
//!
//! * Unigram *deletes* session directories that have no `UserId` recorded.
//!   Here an unknown directory is **adopted** as an unauthorized account
//!   instead. A registry file that goes missing must never cost the user
//!   their message database.
//! * The display name, user id and phone number of every account are cached
//!   in the registry, so the account menu can name all four accounts before
//!   their sessions have finished connecting. They are refreshed from
//!   `getMe` on every sign-in, so the cache can go stale but never wrong for
//!   long — it is a label, never an authorization decision.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How many accounts may be signed in at once. Matches Unigram; TDLib has no
/// limit of its own.
pub const MAX_ACCOUNTS: usize = 4;

/// One known account. `user_id == 0` means "the directory exists but nobody
/// has finished signing in to it yet" — a freshly added account, or one whose
/// authorization was abandoned half-way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRecord {
    pub id: u32,
    #[serde(default)]
    pub user_id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
}

impl AccountRecord {
    fn new(id: u32) -> Self {
        AccountRecord {
            id,
            user_id: 0,
            name: String::new(),
            phone: String::new(),
        }
    }

    /// True once a real user has signed in to this slot.
    pub fn is_authorized(&self) -> bool {
        self.user_id != 0
    }
}

/// Why a TDLib client reported `authorizationStateClosed`, which is the only
/// thing that distinguishes "the user signed out" from "the application is
/// stopping".
///
/// TDLib says `Closed` for three different events: a `logOut` finishing, a
/// `close` request finishing, and the client being destroyed at shutdown.
/// They arrive as the same authorization state, so the *account registry*
/// cannot be driven from that state alone — a client closed at shutdown looks
/// exactly like one the user signed out of, and forgetting an account deletes
/// its database directory. Reading a `Closed` as a sign-out therefore needs
/// the surrounding facts, and [`closed_is_sign_out`] is the one place they
/// are weighed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClientClosed {
    /// The application is stopping and closed every client itself.
    pub app_shutting_down: bool,
    /// This particular client is being retired deliberately (an account being
    /// removed, or a slot being restarted).
    pub deliberately_closing: bool,
    /// TDLib reported `authorizationStateLoggingOut` for this client before
    /// it closed — the only positive evidence that a sign-out happened.
    pub logged_out: bool,
}

/// Whether a `Closed` client means the user signed out of that account.
///
/// Deliberately conservative: anything that is not *known* to be a sign-out is
/// treated as an ordinary close. The asymmetry is not stylistic — answering
/// "yes" wrongly deletes a signed-in account's message database, while
/// answering "no" wrongly costs nothing but a stale row until the next start.
pub fn closed_is_sign_out(context: ClientClosed) -> bool {
    if context.app_shutting_down || context.deliberately_closing {
        return false;
    }
    context.logged_out
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Persisted {
    #[serde(default)]
    active: u32,
    #[serde(default)]
    accounts: Vec<AccountRecord>,
    /// The next id to hand out, persisted so removing an account cannot make
    /// its number available again. Absent in files written before this
    /// existed, where it is recovered from the surviving ids.
    #[serde(default)]
    next_id: u32,
}

/// The registry, backed by `accounts.json` in the data directory.
#[derive(Debug)]
pub struct Registry {
    data_dir: PathBuf,
    accounts: Vec<AccountRecord>,
    active: u32,
    next_id: u32,
}

impl Registry {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("accounts.json")
    }

    /// The TDLib database directory for one account.
    pub fn directory(data_dir: &Path, id: u32) -> PathBuf {
        data_dir.join(id.to_string())
    }

    /// Reads the registry and reconciles it with the directories actually
    /// present. Never fails: an unreadable registry is treated as an empty
    /// one, which the directory scan then repopulates.
    pub fn load(data_dir: &Path) -> Registry {
        let persisted = std::fs::read_to_string(Registry::path(data_dir))
            .ok()
            .and_then(|text| match serde_json::from_str::<Persisted>(&text) {
                Ok(value) => Some(value),
                Err(e) => {
                    tracing::warn!(error = %e, "accounts.json unreadable; rebuilding from disk");
                    None
                }
            })
            .unwrap_or_default();

        let accounts = reconcile(persisted.accounts, &session_directories(data_dir));
        let active = resolve_active(&accounts, persisted.active);
        let next_id = next_id(persisted.next_id, &accounts);
        let registry = Registry {
            data_dir: data_dir.to_path_buf(),
            accounts,
            active,
            next_id,
        };
        // A database that was renamed out of the way but could not be
        // deleted last time is deleted now. It is already unreachable —
        // this only stops it taking up space indefinitely.
        registry.sweep_retired();
        registry
    }

    pub fn accounts(&self) -> &[AccountRecord] {
        &self.accounts
    }

    pub fn active(&self) -> u32 {
        self.active
    }

    pub fn get(&self, id: u32) -> Option<&AccountRecord> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn len(&self) -> usize {
        self.accounts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    /// Whether another account may be added — the only place the cap is
    /// enforced.
    pub fn can_add(&self) -> bool {
        self.accounts.len() < MAX_ACCOUNTS
    }

    pub fn directory_for(&self, id: u32) -> PathBuf {
        Registry::directory(&self.data_dir, id)
    }

    /// Appends an empty account slot. `None` when the cap is reached, so the
    /// caller does not have to re-check.
    ///
    /// The database directory is created here rather than left to the TDLib
    /// client, because [`reconcile`] drops a record with no directory: a slot
    /// added and not yet signed in to would otherwise vanish if the app
    /// stopped before its client started.
    pub fn add(&mut self) -> Option<AccountRecord> {
        if !self.can_add() {
            return None;
        }
        let record = AccountRecord::new(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        // Owner-only: this directory becomes one person's whole message
        // database, contact cache and secret-chat key material.
        if let Err(e) = crate::private_files::create_dir_all(&self.directory_for(record.id)) {
            tracing::warn!(error = %e, account = record.id, "could not create account directory");
        }
        self.accounts.push(record.clone());
        self.save();
        Some(record)
    }

    /// Forgets an account and returns the id that should become active. The
    /// caller owns closing that account's TDLib client *before* calling
    /// [`Registry::delete_directory`], because TDLib holds the database open.
    ///
    /// The last account is never removed: signing out of it leaves an empty
    /// slot to sign back in to, exactly as a single-account install behaves.
    pub fn remove(&mut self, id: u32) -> Option<u32> {
        if self.accounts.len() <= 1 || !self.accounts.iter().any(|a| a.id == id) {
            return None;
        }
        self.accounts.retain(|a| a.id != id);
        self.active = resolve_active(&self.accounts, self.active);
        self.save();
        Some(self.active)
    }

    /// Puts an account's database beyond reach and then deletes it. Only safe
    /// once its TDLib client has reported `authorizationStateClosed`.
    ///
    /// The rename is the load-bearing half, and it is why this is not a plain
    /// `remove_dir_all`. A directory walk is not atomic: TDLib writing a
    /// journal file into it mid-walk gives `ENOTEMPTY`, and a permission or
    /// space error does the same. The old code swallowed that, dropped the
    /// record anyway, and left an intact database in the numeric namespace —
    /// which [`reconcile`] then *adopts* on the next launch, so an account
    /// the user removed came back signed in. Moving it out of that namespace
    /// first is one `rename` syscall: it either happens or it does not, and
    /// afterwards nothing can adopt what is left.
    ///
    /// `Err` means the account is still reachable and its record must be
    /// kept. A failure of the delete *after* a successful rename is not an
    /// error by that definition — the data is orphaned, logged, and cleaned
    /// up by the next call.
    pub fn retire_directory(&self, id: u32) -> std::io::Result<()> {
        let path = self.directory_for(id);
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        // Not a number, so `session_directories` never sees it again.
        let retired = self.data_dir.join(format!("removed-{id}-{stamp}"));
        std::fs::rename(&path, &retired)?;
        if let Err(e) = std::fs::remove_dir_all(&retired) {
            tracing::warn!(
                error = %e, path = %retired.display(),
                "account database was retired but could not be deleted; it is orphaned"
            );
        }
        Ok(())
    }

    /// Moves an account's database out of the way **without deleting it**,
    /// so the slot can start over with an empty one, and returns where it
    /// went.
    ///
    /// For a database this client cannot open — encrypted, with its key gone
    /// from the password store. Signing in again recovers everything Telegram
    /// keeps, but secret chats and downloaded files live only in that folder,
    /// and the key may yet turn up; deleting it would make the loss final.
    /// The new name is outside the numeric namespace, so nothing adopts it,
    /// and does not start with `removed-`, so [`Registry::sweep_retired`]
    /// never deletes it: `3.set-aside`, then `3.set-aside-2` and so on.
    pub fn set_aside_directory(&self, id: u32) -> std::io::Result<PathBuf> {
        let path = self.directory_for(id);
        let name = set_aside_name(id, |name| self.data_dir.join(name).exists());
        let kept = self.data_dir.join(name);
        std::fs::rename(&path, &kept)?;
        Ok(kept)
    }

    /// Removes anything a previous [`Registry::retire_directory`] could not
    /// finish deleting. Cheap, and it runs at load so an orphan does not
    /// outlive the session that made it.
    pub fn sweep_retired(&self) {
        let Ok(entries) = std::fs::read_dir(&self.data_dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with("removed-") {
                continue;
            }
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if let Err(e) = std::fs::remove_dir_all(entry.path()) {
                tracing::debug!(error = %e, "an orphaned account database is still there");
            }
        }
    }

    /// Marks `id` active. Returns false when the id is unknown, so a stale
    /// menu entry cannot point the shell at an account that no longer exists.
    pub fn set_active(&mut self, id: u32) -> bool {
        if !self.accounts.iter().any(|a| a.id == id) {
            return false;
        }
        if self.active != id {
            self.active = id;
            self.save();
        }
        true
    }

    /// Caches who signed in, for the account menu. Returns true when
    /// something actually changed, so callers can skip a redundant redraw.
    pub fn set_identity(&mut self, id: u32, user_id: i64, name: &str, phone: &str) -> bool {
        let Some(record) = self.accounts.iter_mut().find(|a| a.id == id) else {
            return false;
        };
        if record.user_id == user_id && record.name == name && record.phone == phone {
            return false;
        }
        record.user_id = user_id;
        record.name = name.to_owned();
        record.phone = phone.to_owned();
        self.save();
        true
    }

    /// Clears the cached identity without forgetting the slot — what a
    /// sign-out of the only account leaves behind.
    pub fn clear_identity(&mut self, id: u32) {
        if let Some(record) = self.accounts.iter_mut().find(|a| a.id == id) {
            *record = AccountRecord::new(id);
            self.save();
        }
    }

    fn save(&self) {
        let persisted = Persisted {
            active: self.active,
            accounts: self.accounts.clone(),
            next_id: self.next_id,
        };
        let written = serde_json::to_vec_pretty(&persisted)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
            .and_then(|text| crate::persist::write_atomic(&Registry::path(&self.data_dir), &text));
        if let Err(e) = written {
            tracing::warn!(error = %e, "could not write accounts.json");
        }
    }
}

/// Numeric subdirectories of the data directory, sorted. Anything else there
/// (`settings.json`, `tdlib.log`) is not an account.
fn session_directories(data_dir: &Path) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(data_dir) else {
        return Vec::new();
    };
    let mut ids: Vec<u32> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .collect();
    ids.sort_unstable();
    ids
}

/// Brings the persisted list in line with what is on disk.
///
/// The first free name for a set-aside database of account `id`.
fn set_aside_name(id: u32, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("{id}.set-aside");
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{id}.set-aside-{n}"))
        .find(|name| !taken(name))
        .expect("an unbounded range has a free name")
}

/// Records without a directory are dropped (the database is gone; the record
/// is a label for nothing). Directories without a record are adopted as
/// unauthorized accounts rather than deleted — see the module note. An
/// installation with neither always yields exactly one empty slot, so the
/// rest of the app never has to reason about "no accounts at all".
pub fn reconcile(persisted: Vec<AccountRecord>, directories: &[u32]) -> Vec<AccountRecord> {
    let mut accounts: Vec<AccountRecord> = persisted
        .into_iter()
        .filter(|record| directories.contains(&record.id))
        .collect();
    accounts.dedup_by_key(|record| record.id);

    for &id in directories {
        if !accounts.iter().any(|record| record.id == id) {
            accounts.push(AccountRecord::new(id));
        }
    }

    if accounts.is_empty() {
        accounts.push(AccountRecord::new(0));
    }
    accounts
}

/// Unigram's allocation rule: one past the highest id **ever** used, so a
/// number is not recycled onto a different person's database.
///
/// "Ever" is the whole point and it is why the counter is persisted rather
/// than derived. Taking `max` over the accounts that survive hands a removed
/// account's number straight back — `[0, 1]`, remove `1`, and the next `add`
/// is `1` again, pointing at the directory that was just retired and at the
/// shell's cached surface for it.
///
/// `persisted` is 0 in a registry written before the counter existed; the
/// surviving ids are the best evidence available there.
fn next_id(persisted: u32, accounts: &[AccountRecord]) -> u32 {
    let from_accounts = accounts.iter().map(|a| a.id).max().map_or(0, |max| max + 1);
    persisted.max(from_accounts)
}

fn resolve_active(accounts: &[AccountRecord], preferred: u32) -> u32 {
    if accounts.iter().any(|a| a.id == preferred) {
        preferred
    } else {
        accounts.first().map_or(0, |a| a.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: u32, user_id: i64) -> AccountRecord {
        AccountRecord {
            id,
            user_id,
            name: format!("User {id}"),
            phone: String::new(),
        }
    }

    /// The reported bug: adding a second account, using it, and quitting lost
    /// it entirely — every client reports `Closed` at shutdown, and that was
    /// read as a sign-out, which forgets the account *and deletes its
    /// database directory*.
    #[test]
    fn shutting_down_is_never_a_sign_out() {
        assert!(!closed_is_sign_out(ClientClosed {
            app_shutting_down: true,
            ..Default::default()
        }));
        // Even a client that really was logging out when the app stopped is
        // left alone: the next start reads TDLib's own state.
        assert!(!closed_is_sign_out(ClientClosed {
            app_shutting_down: true,
            logged_out: true,
            deliberately_closing: false,
        }));
    }

    #[test]
    fn a_client_this_app_is_retiring_is_never_a_sign_out() {
        assert!(!closed_is_sign_out(ClientClosed {
            deliberately_closing: true,
            logged_out: true,
            ..Default::default()
        }));
    }

    /// A close with no logging-out state before it is TDLib stopping, not the
    /// user leaving; the account keeps its database.
    #[test]
    fn a_bare_close_is_not_a_sign_out() {
        assert!(!closed_is_sign_out(ClientClosed::default()));
    }

    #[test]
    fn logging_out_while_the_app_runs_is_a_sign_out() {
        assert!(closed_is_sign_out(ClientClosed {
            logged_out: true,
            ..Default::default()
        }));
    }

    #[test]
    fn a_fresh_installation_has_exactly_one_empty_slot() {
        let accounts = reconcile(Vec::new(), &[]);
        assert_eq!(accounts, vec![AccountRecord::new(0)]);
        assert!(!accounts[0].is_authorized());
    }

    /// The upgrade path: a single-account install predating the registry has
    /// directory `0` and no `accounts.json`.
    #[test]
    fn an_unregistered_directory_is_adopted_not_deleted() {
        let accounts = reconcile(Vec::new(), &[0, 2]);
        assert_eq!(
            accounts.iter().map(|a| a.id).collect::<Vec<_>>(),
            vec![0, 2]
        );
    }

    #[test]
    fn a_record_whose_database_is_gone_is_dropped() {
        let accounts = reconcile(vec![record(0, 11), record(1, 22)], &[1]);
        assert_eq!(accounts, vec![record(1, 22)]);
    }

    #[test]
    fn adoption_preserves_the_cached_identity_of_known_accounts() {
        let accounts = reconcile(vec![record(1, 22)], &[0, 1]);
        assert_eq!(accounts[0], record(1, 22));
        assert_eq!(accounts[1], AccountRecord::new(0));
    }

    /// The invariant the doc comment claims, which the old `max(surviving)`
    /// rule did not hold: a number handed out once is never handed out again,
    /// including after the account holding it is removed.
    #[test]
    fn ids_are_never_recycled() {
        // A registry with no counter yet derives one from what is there.
        assert_eq!(next_id(0, &[record(0, 1), record(3, 2)]), 4);
        assert_eq!(next_id(0, &[]), 0);

        // Accounts 0 and 1 existed; 1 was removed. Its number must not come
        // back, or the "new empty slot" is the old account's directory and
        // the shell's cached surface for it.
        assert_eq!(next_id(2, &[record(0, 1)]), 2);

        // The persisted counter wins even when it is the only evidence, and
        // never goes backwards.
        assert_eq!(next_id(9, &[record(0, 1)]), 9);
        assert_eq!(next_id(1, &[record(0, 1), record(5, 2)]), 6);
    }

    #[test]
    fn a_removed_account_number_is_not_handed_out_again() {
        let dir = temp_dir("recycle");
        std::fs::create_dir_all(&dir).expect("scratch");
        {
            let mut registry = Registry::load(&dir);
            let first = registry.accounts()[0].id;
            let second = registry.add().expect("second slot").id;
            assert_ne!(first, second);
            registry.remove(second);
            registry.retire_directory(second).expect("retire");
            let third = registry.add().expect("third slot").id;
            assert_ne!(third, second, "a removed id came back");
        }
        // And it survives a restart, which is the case `max(surviving)` got
        // wrong even when the same process would have got it right.
        {
            let mut registry = Registry::load(&dir);
            let fourth = registry.add().expect("fourth slot").id;
            assert!(fourth >= 3, "next id went backwards to {fourth}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A database set aside is kept — never swept, never adopted — and a
    /// second one does not overwrite the first.
    #[test]
    fn a_set_aside_database_is_kept_and_never_adopted() {
        let dir = temp_dir("set-aside");
        std::fs::create_dir_all(&dir).expect("scratch");
        let registry = Registry::load(&dir);
        let path = registry.directory_for(3);
        for round in 1..=2 {
            std::fs::create_dir_all(&path).expect("account dir");
            std::fs::write(path.join("td.binlog"), [round]).expect("payload");
            let kept = registry.set_aside_directory(3).expect("set aside");
            assert!(!path.exists());
            assert_eq!(
                std::fs::read(kept.join("td.binlog")).expect("kept"),
                [round]
            );
        }
        assert!(dir.join("3.set-aside").exists());
        assert!(dir.join("3.set-aside-2").exists());
        registry.sweep_retired();
        assert!(dir.join("3.set-aside").exists(), "the sweep deleted it");
        assert!(session_directories(&dir).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn set_aside_names_count_up_from_the_first_free_one() {
        assert_eq!(set_aside_name(3, |_| false), "3.set-aside");
        assert_eq!(
            set_aside_name(3, |name| name == "3.set-aside" || name == "3.set-aside-2"),
            "3.set-aside-3"
        );
    }

    /// A directory left in the numeric namespace is adopted on the next
    /// launch, which is how a removed account returned signed in. Retiring
    /// renames it out of that namespace first, so a failure to delete costs
    /// disk space rather than the removal itself.
    #[test]
    fn a_retired_directory_cannot_be_adopted() {
        let dir = temp_dir("retire");
        std::fs::create_dir_all(&dir).expect("scratch");
        let registry = Registry::load(&dir);
        let path = registry.directory_for(0);
        std::fs::create_dir_all(&path).expect("account dir");
        std::fs::write(path.join("td.binlog"), b"x").expect("payload");

        registry.retire_directory(0).expect("retire");
        assert!(!path.exists());
        assert!(session_directories(&dir).is_empty());
        // Retiring what is not there is not an error.
        registry.retire_directory(0).expect("idempotent");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_active_id_that_no_longer_exists_falls_back_to_the_first() {
        assert_eq!(resolve_active(&[record(1, 1), record(2, 2)], 5), 1);
        assert_eq!(resolve_active(&[record(1, 1), record(2, 2)], 2), 2);
        assert_eq!(resolve_active(&[], 3), 0);
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lingram-accounts-{}-{tag}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn the_registry_round_trips_through_disk() {
        let dir = temp_dir("roundtrip");
        let mut registry = Registry::load(&dir);
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.active(), 0);
        registry.set_identity(0, 4242, "Ada", "+15550100");

        std::fs::create_dir_all(registry.directory_for(0)).expect("session dir");
        let reloaded = Registry::load(&dir);
        assert_eq!(reloaded.get(0).map(|a| a.name.as_str()), Some("Ada"));
        assert_eq!(reloaded.get(0).map(|a| a.user_id), Some(4242));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_cap_is_four_accounts() {
        let dir = temp_dir("cap");
        let mut registry = Registry::load(&dir);
        for expected in 1..MAX_ACCOUNTS as u32 {
            assert_eq!(registry.add().map(|a| a.id), Some(expected));
        }
        assert_eq!(registry.len(), MAX_ACCOUNTS);
        assert!(!registry.can_add());
        assert_eq!(registry.add(), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A slot that is added but never signed in to still has to survive a
    /// restart: the registry drops records whose directory is gone, so the
    /// directory has to exist from the moment the slot does.
    #[test]
    fn an_added_account_survives_a_restart_before_it_signs_in() {
        let dir = temp_dir("added");
        let mut registry = Registry::load(&dir);
        let added = registry.add().expect("slot").id;
        assert!(registry.directory_for(added).is_dir());

        let reloaded = Registry::load(&dir);
        assert!(reloaded.get(added).is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn removing_the_active_account_hands_activity_to_another() {
        let dir = temp_dir("remove");
        let mut registry = Registry::load(&dir);
        registry.add();
        assert!(registry.set_active(1));
        assert_eq!(registry.remove(1), Some(0));
        assert_eq!(registry.active(), 0);
        assert_eq!(registry.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Signing out of the only account empties the slot instead of deleting
    /// it, so the app still has somewhere to sign back in.
    #[test]
    fn the_last_account_is_never_removed() {
        let dir = temp_dir("last");
        let mut registry = Registry::load(&dir);
        registry.set_identity(0, 7, "Grace", "");
        assert_eq!(registry.remove(0), None);
        registry.clear_identity(0);
        assert!(!registry.get(0).expect("slot").is_authorized());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn set_active_rejects_an_unknown_id() {
        let dir = temp_dir("active");
        let mut registry = Registry::load(&dir);
        assert!(!registry.set_active(9));
        assert_eq!(registry.active(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }
}
