//! The account registry: which Telegram accounts this installation knows
//! about, which one is showing, and where each one's TDLib database lives.
//!
//! Every account is a numbered directory under the data directory, every
//! account owns its own TDLib client,
//! and the id is allocated as `max(existing) + 1` so a removed account's
//! number is never handed to a different person. TDLib itself imposes no
//! limit on accounts — one process may create as many client ids as it
//! likes — so the cap is a product decision and [`MAX_ACCOUNTS`] is the
//! whole of it here.
//!
//! Two deliberate choices, both in favour of not losing data:
//!
//! * A session directory that has no user id recorded is never deleted. It
//!   is **adopted** as an unauthorized account instead: a registry file that
//!   goes missing must never cost the user their message database.
//! * The display name, user id and phone number of every account are cached
//!   in the registry, so the account menu can name every account before
//!   their sessions have finished connecting. They are refreshed from
//!   `getMe` on every sign-in, so the cache can go stale but never wrong for
//!   long — it is a label, never an authorization decision.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// How many accounts may be signed in at once. TDLib has no limit of its own;
/// each account is one more TDLib client kept connected, so the cap keeps the
/// account menu short enough to arrow through and the memory bounded.
pub const MAX_ACCOUNTS: usize = 10;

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
    /// The user chose to start this slot's sign-in over from the phone
    /// number, and no client of the slot has reached it yet
    /// ([`Registry::sign_in_restart_pending`]). The QR step is left only
    /// through `logOut` ([`crate::types::AuthState::restarts_for_phone_number`]),
    /// so that log-out is what closes the client: it reports
    /// `authorizationStateLoggingOut` exactly as a sign-out does.
    pub restarting_sign_in: bool,
    /// TDLib reported `authorizationStateLoggingOut` for this client before
    /// it closed — the only positive evidence that a sign-out happened.
    pub logged_out: bool,
}

/// What a `Closed` client means for its slot. [`after_close`] decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfterClose {
    /// Nothing for the slot's watcher to do: the application is stopping,
    /// whoever closed the client deliberately decides what comes next, or
    /// nothing says the client logged out.
    Nothing,
    /// The log-out of a sign-in started over has finished. Nobody signed out:
    /// the slot is emptied and given a fresh client, which starts at the
    /// phone number, and it stays where it is in the account list.
    RestartSignIn,
    /// The user signed out of the account (or it was signed out from another
    /// device): the account is forgotten and its files leave this device.
    SignedOut,
}

/// Reads a `Closed` client from the facts around it.
///
/// Deliberately conservative: anything that is not *known* to be a sign-out is
/// treated as an ordinary close. The asymmetry is not stylistic — answering
/// "yes" wrongly deletes a signed-in account's message database, while
/// answering "no" wrongly costs nothing but a stale row until the next start.
///
/// A restarted sign-in needs the same positive evidence, a log-out, and is
/// only told apart from a sign-out by the restart the user asked for. The
/// application stopping and a deliberate close outrank both, as they always
/// have: a restart interrupted by quitting is finished on the next launch,
/// when TDLib finishes the log-out it was in the middle of
/// (`AuthManager` constructor and `start_up`, `"destroy"`) and this is asked again.
pub fn after_close(context: ClientClosed) -> AfterClose {
    if context.app_shutting_down || context.deliberately_closing || !context.logged_out {
        return AfterClose::Nothing;
    }
    if context.restarting_sign_in {
        AfterClose::RestartSignIn
    } else {
        AfterClose::SignedOut
    }
}

/// Whether a `Closed` client means the user signed out of that account
/// ([`after_close`] says [`AfterClose::SignedOut`]).
pub fn closed_is_sign_out(context: ClientClosed) -> bool {
    after_close(context) == AfterClose::SignedOut
}

/// Whether the sign-in screen may offer to abandon this slot.
///
/// Abandoning removes the slot and deletes its directory, so it is offered
/// only for an account being added: one nobody has ever signed in to, at a
/// step where the user is giving TDLib their phone number, a code, a
/// password, an e-mail address or their name. The sign-in screen also shows
/// while a signed-in account connects (`WaitTdlibParameters`, the database
/// page included) and while it closes; offering the way out there deleted a
/// signed-in account, its database, secret chats and downloads, on a single
/// Escape.
pub fn sign_in_may_be_abandoned(ever_signed_in: bool, state: &crate::types::AuthState) -> bool {
    use crate::types::AuthState;
    !ever_signed_in
        && matches!(
            state,
            AuthState::WaitPhoneNumber
                | AuthState::WaitCode(_)
                | AuthState::WaitOtherDeviceConfirmation { .. }
                | AuthState::WaitEmailAddress { .. }
                | AuthState::WaitEmailCode { .. }
                | AuthState::WaitPassword { .. }
                | AuthState::WaitRegistration
        )
}

/// Whether a slot's pending sign-in restart is over once one of its clients
/// reports `state`. `log_out_sent_here` is whether this process sent the
/// restart's `logOut` and has not yet given the slot its fresh client.
///
/// Over at the phone number, which is where it was going. Over too once the
/// slot is signed in, but only by a client this process did not just log
/// out: a restart left pending by a crash before its `logOut` was sent
/// reopens on the QR step, and once that sign-in is completed a later
/// sign-out must be read as one — while the QR code being confirmed on the
/// phone in the same moment as the restart's `logOut` is still that
/// restart, whose log-out then signs the brand-new session out again.
pub fn sign_in_restart_ends(state: &crate::types::AuthState, log_out_sent_here: bool) -> bool {
    match state {
        crate::types::AuthState::WaitPhoneNumber => true,
        crate::types::AuthState::Ready => !log_out_sent_here,
        _ => false,
    }
}

/// Why [`Registry::add`] gave no new slot. The messages are for logs; what
/// the user hears is the shell's own, localized wording.
#[derive(Debug, thiserror::Error)]
pub enum AddError {
    /// [`MAX_ACCOUNTS`] are already there.
    #[error("{MAX_ACCOUNTS} accounts are already signed in")]
    Full,
    /// Every account number has been handed out once. Numbers are never
    /// recycled, so there is no next one; a directory with an absurd number
    /// in the data directory is the only realistic way here.
    #[error("every account number has been used")]
    NumbersUsedUp,
    /// The new slot's database directory could not be created. Its number is
    /// spent; nothing else changed.
    #[error("the account directory could not be created")]
    Directory(#[source] std::io::Error),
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
    ///
    /// Wider than an id, so "one past `u32::MAX`" is a value rather than an
    /// overflow: it is the state in which [`Registry::add`] refuses.
    #[serde(default)]
    next_id: u64,
    /// Slots whose sign-in the user chose to start over and which have not
    /// reached the phone number since ([`Registry::begin_sign_in_restart`]).
    /// Absent, and so empty, in files written before this existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    restarting_sign_in: Vec<u32>,
}

/// The registry, backed by `accounts.json` in the data directory.
#[derive(Debug)]
pub struct Registry {
    data_dir: PathBuf,
    accounts: Vec<AccountRecord>,
    active: u32,
    next_id: u64,
    restarting_sign_in: Vec<u32>,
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
        // A restart of a slot that is no longer there is nobody's.
        let mut restarting_sign_in = persisted.restarting_sign_in;
        restarting_sign_in.retain(|id| accounts.iter().any(|a| a.id == *id));
        restarting_sign_in.sort_unstable();
        restarting_sign_in.dedup();
        let registry = Registry {
            data_dir: data_dir.to_path_buf(),
            accounts,
            active,
            next_id,
            restarting_sign_in,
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

    /// Appends an empty account slot, or says why there is none.
    ///
    /// The database directory is created here rather than left to the TDLib
    /// client, because [`reconcile`] drops a record with no directory: a slot
    /// added and not yet signed in to would otherwise vanish if the app
    /// stopped before its client started. A directory that cannot be created
    /// is therefore a slot that cannot be added — returning it anyway handed
    /// the shell an account the next launch silently forgot. Its number is
    /// spent all the same, so a number is still never handed out twice.
    pub fn add(&mut self) -> Result<AccountRecord, AddError> {
        if !self.can_add() {
            return Err(AddError::Full);
        }
        let Ok(id) = u32::try_from(self.next_id) else {
            return Err(AddError::NumbersUsedUp);
        };
        self.next_id += 1;
        // Owner-only: this directory becomes one person's whole message
        // database, contact cache and secret-chat key material.
        if let Err(e) = crate::private_files::create_dir_all(&self.directory_for(id)) {
            tracing::warn!(error = %e, account = id, "could not create account directory");
            self.save_logged();
            return Err(AddError::Directory(e));
        }
        let record = AccountRecord::new(id);
        self.accounts.push(record.clone());
        // A failure here loses nothing: the directory just made is the
        // record, and the next `load` adopts it and counts past its number.
        self.save_logged();
        Ok(record)
    }

    /// Forgets an account and retires its database, and returns the id that
    /// should become active. The caller owns closing that account's TDLib
    /// client — and seeing it confirm the close — *before* calling this,
    /// because TDLib holds the database open.
    ///
    /// The directory goes first and the record only after it. Dropping the
    /// record first left nothing to keep when the retirement then failed:
    /// the database stayed in the numeric namespace, [`reconcile`] adopted it
    /// on the next launch, and the account the user removed came back. So an
    /// `Err` here means nothing changed — the account, its record and its
    /// database are all still there.
    ///
    /// The counter is written before anything moves, and a counter that
    /// cannot be written is that same `Err`. Until the directory goes, it is
    /// what keeps this account's number spent: a registry with no counter on
    /// disk yet (an older file, or one rebuilt from the directories) derives
    /// the next number from the directories it finds, and once this one's is
    /// gone that would hand its number straight back.
    ///
    /// `Ok(None)` is an id this registry does not know, or the last account,
    /// which is never removed: signing out of it leaves an empty slot to sign
    /// back in to, exactly as a single-account install behaves. Neither
    /// touches the disk.
    pub fn remove(&mut self, id: u32) -> std::io::Result<Option<u32>> {
        if self.accounts.len() <= 1 || !self.accounts.iter().any(|a| a.id == id) {
            return Ok(None);
        }
        self.save()?;
        self.retire_directory(id)?;
        self.accounts.retain(|a| a.id != id);
        self.restarting_sign_in.retain(|pending| *pending != id);
        self.active = resolve_active(&self.accounts, self.active);
        // The number is already spent on disk, and a record left behind
        // names a directory that is gone, which the next `load` drops.
        self.save_logged();
        Ok(Some(self.active))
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
    /// kept, which is why [`Registry::remove`] calls this before it forgets
    /// anything. A failure of the delete *after* a successful rename is not an
    /// error by that definition — the data is orphaned, logged, and cleaned
    /// up by the next call.
    ///
    /// The retired name carries the time, but the clock is not what makes it
    /// unique: one slot is retired again on every sign-out of the last
    /// account, a clock before 1970 reads as 0, and a clock stepped back can
    /// repeat itself. A name already there — an orphan the last delete left —
    /// is passed over for the next one, as [`Registry::set_aside_directory`]
    /// does, rather than refusing the retirement.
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
        let retired = self.rename_to_free_name(&path, retired_names(id, stamp))?;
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
    ///
    /// The free name is chosen by [`Registry::rename_to_free_name`].
    pub fn set_aside_directory(&self, id: u32) -> std::io::Result<PathBuf> {
        let path = self.directory_for(id);
        // A missing database is not something to set aside: refused before
        // any name is chosen.
        std::fs::symlink_metadata(&path)?;
        self.rename_to_free_name(&path, set_aside_names(id))
    }

    /// Renames `path` to the first of `names` nothing in the data directory
    /// has, and returns where it went.
    ///
    /// Anything at a name takes it — a file, or a symbolic link even when
    /// its target is gone: `Path::exists` follows links and reads a dangling
    /// one as free, and renaming a directory onto it fails with `ENOTDIR`.
    /// The check and the rename are two steps, so something can claim the
    /// name in between; a rename refused because the name is now taken moves
    /// on to the next one instead of failing. (An *empty* directory claimed
    /// that way is replaced, which loses nothing.) Any other refusal, or one
    /// with the name still free, is the answer.
    fn rename_to_free_name(
        &self,
        path: &Path,
        names: impl Iterator<Item = String>,
    ) -> std::io::Result<PathBuf> {
        let occupied = |target: &Path| std::fs::symlink_metadata(target).is_ok();
        for name in names {
            let target = self.data_dir.join(name);
            if occupied(&target) {
                continue;
            }
            match std::fs::rename(path, &target) {
                Ok(()) => return Ok(target),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::AlreadyExists
                            | std::io::ErrorKind::DirectoryNotEmpty
                            | std::io::ErrorKind::NotADirectory
                    ) && occupied(&target) => {}
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other(
            "no free name to move the account database to",
        ))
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
            self.save_logged();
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
        self.save_logged();
        true
    }

    /// Clears the cached identity without forgetting the slot — what a
    /// sign-out of the only account leaves behind.
    pub fn clear_identity(&mut self, id: u32) {
        if let Some(record) = self.accounts.iter_mut().find(|a| a.id == id) {
            *record = AccountRecord::new(id);
            self.save_logged();
        }
    }

    /// Records, on disk, that the user chose to start this slot's sign-in
    /// over — before the `logOut` that does it is sent, so that log-out is
    /// never read as a sign-out ([`ClientClosed::restarting_sign_in`]).
    ///
    /// On disk because TDLib keeps a log-out it was interrupted in: a client
    /// closed before its auth keys were destroyed writes `"destroy"` to its
    /// binlog, and the next launch's client continues from there, through
    /// `authorizationStateLoggingOut` to `Closed`, with nothing in this
    /// process to say why. A restart that cannot be recorded is refused
    /// (`Err`, and nothing changed): read as a sign-out, that resumed
    /// log-out would remove a slot being added and say it was signed out.
    ///
    /// The slot keeps its number and its directory. That is not a number
    /// reused for someone else: no account is forgotten, and the slot is
    /// emptied the way a signed-out last account is, which has always
    /// retired its directory and opened a fresh one under the same number.
    pub fn begin_sign_in_restart(&mut self, id: u32) -> std::io::Result<()> {
        if self.get(id).is_none() {
            return Err(std::io::ErrorKind::NotFound.into());
        }
        if self.restarting_sign_in.contains(&id) {
            return Ok(());
        }
        self.restarting_sign_in.push(id);
        if let Err(e) = self.save() {
            self.restarting_sign_in.retain(|pending| *pending != id);
            return Err(e);
        }
        Ok(())
    }

    /// Whether a sign-in restart of this slot was asked for and no client of
    /// the slot has reached the phone number since.
    pub fn sign_in_restart_pending(&self, id: u32) -> bool {
        self.restarting_sign_in.contains(&id)
    }

    /// Forgets a sign-in restart ([`sign_in_restart_ends`], or a `logOut`
    /// that was refused). A failed write leaves the entry on disk for the
    /// next launch, where the slot's next client clears it again on reaching
    /// the phone number or signing in. Until then a sign-out of the slot
    /// would be read as a restart: the slot emptied and back at the phone
    /// number, without being removed or announced. The failure is logged.
    pub fn end_sign_in_restart(&mut self, id: u32) {
        if !self.restarting_sign_in.contains(&id) {
            return;
        }
        self.restarting_sign_in.retain(|pending| *pending != id);
        self.save_logged();
    }

    /// Writes `accounts.json`, the only place the next account number is
    /// kept between runs.
    fn save(&self) -> std::io::Result<()> {
        let persisted = Persisted {
            active: self.active,
            accounts: self.accounts.clone(),
            next_id: self.next_id,
            restarting_sign_in: self.restarting_sign_in.clone(),
        };
        let text = serde_json::to_vec_pretty(&persisted)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        crate::persist::write_atomic(&Registry::path(&self.data_dir), &text)
    }

    /// [`Registry::save`] where a failure costs only a cached label or which
    /// account shows first — or, in `add`, nothing the directory just made
    /// does not already record — and is logged rather than returned.
    fn save_logged(&self) {
        if let Err(e) = self.save() {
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
        .filter_map(|e| account_number(e.file_name().to_str()?))
        .collect();
    ids.sort_unstable();
    ids
}

/// The account a directory name is, if it is one: the number written the
/// way [`Registry::directory`] writes it. `"+1"`, `"01"` and `"0000"` parse
/// to a number too, but that number's directory is a different path, so
/// adopting one gave a slot whose database was never the one found.
fn account_number(name: &str) -> Option<u32> {
    let id: u32 = name.parse().ok()?;
    (id.to_string() == name).then_some(id)
}

/// The names a set-aside database of account `id` may take, in order:
/// `3.set-aside`, then `3.set-aside-2` and so on.
fn set_aside_names(id: u32) -> impl Iterator<Item = String> {
    std::iter::once(format!("{id}.set-aside"))
        .chain((2u64..).map(move |n| format!("{id}.set-aside-{n}")))
}

/// The names a retired database of account `id` may take, in order. Each
/// starts with `removed-`, which [`Registry::sweep_retired`] deletes, and
/// none is a number, which [`reconcile`] would adopt.
fn retired_names(id: u32, stamp: u128) -> impl Iterator<Item = String> {
    std::iter::once(format!("removed-{id}-{stamp}"))
        .chain((2u64..).map(move |n| format!("removed-{id}-{stamp}-{n}")))
}

/// Brings the persisted list in line with what is on disk.
///
/// Records without a directory are dropped (the database is gone; the record
/// is a label for nothing). Directories without a record are adopted as
/// unauthorized accounts rather than deleted — see the module note. An
/// installation with neither always yields exactly one empty slot, so the
/// rest of the app never has to reason about "no accounts at all".
///
/// A number that appears twice — a hand-edited or damaged file — keeps its
/// first record. Every lookup by id assumes ids are unique, and the list is
/// in no particular order, so duplicates need not be next to each other.
pub fn reconcile(persisted: Vec<AccountRecord>, directories: &[u32]) -> Vec<AccountRecord> {
    let present: std::collections::HashSet<u32> = directories.iter().copied().collect();
    // The ids already holding a record: the duplicate filter and the
    // adoption below both ask it, so neither is a scan per entry.
    let mut seen = std::collections::HashSet::new();
    let mut accounts: Vec<AccountRecord> = persisted
        .into_iter()
        .filter(|record| present.contains(&record.id))
        .filter(|record| seen.insert(record.id))
        .collect();

    for &id in directories {
        if seen.insert(id) {
            accounts.push(AccountRecord::new(id));
        }
    }

    if accounts.is_empty() {
        accounts.push(AccountRecord::new(0));
    }
    accounts
}

/// The allocation rule: one past the highest id **ever** used, so a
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
///
/// Computed in `u64`: any numeric directory is adopted, so `4294967295` is a
/// possible id, and one past it has to be a number rather than a wrap to 0.
fn next_id(persisted: u64, accounts: &[AccountRecord]) -> u64 {
    let from_accounts = accounts
        .iter()
        .map(|a| u64::from(a.id) + 1)
        .max()
        .unwrap_or(0);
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

    #[test]
    fn only_an_account_being_added_may_be_abandoned_and_only_at_a_sign_in_step() {
        use crate::types::AuthState;
        let steps = [
            AuthState::WaitPhoneNumber,
            AuthState::WaitCode(crate::types::CodeInfo {
                length: 5,
                via: String::new(),
                phone_number: String::new(),
            }),
            AuthState::WaitOtherDeviceConfirmation {
                link: String::new(),
            },
            AuthState::WaitPassword {
                hint: String::new(),
                has_recovery_email_address: false,
                recovery_pattern: String::new(),
            },
            AuthState::WaitRegistration,
        ];
        for state in &steps {
            assert!(sign_in_may_be_abandoned(false, state), "{state:?}");
            assert!(!sign_in_may_be_abandoned(true, state), "{state:?}");
        }
        // Connecting (the database page included), signed in, or closing:
        // never, whoever the account is.
        for state in [
            AuthState::WaitTdlibParameters,
            AuthState::Ready,
            AuthState::LoggingOut,
            AuthState::Closing,
            AuthState::Closed,
            AuthState::Unknown(String::new()),
        ] {
            assert!(!sign_in_may_be_abandoned(false, &state), "{state:?}");
            assert!(!sign_in_may_be_abandoned(true, &state), "{state:?}");
        }
    }

    fn record(id: u32, user_id: i64) -> AccountRecord {
        AccountRecord {
            id,
            user_id,
            name: format!("User {id}"),
            phone: String::new(),
        }
    }

    /// Every combination of what is known when a client reports `Closed`.
    ///
    /// The reported bug: adding a second account, using it, and quitting lost
    /// it entirely — every client reports `Closed` at shutdown, and that was
    /// read as a sign-out, which forgets the account *and deletes its
    /// database directory*.
    ///
    /// The QR step is left through `logOut`, which reports the same
    /// `LoggingOut` a sign-out does. Read as one, it deleted the slot's
    /// database, removed a slot being added, switched to another account and
    /// said "signed out" of an account nobody had signed in to.
    #[test]
    fn only_a_log_out_with_nobody_else_closing_ends_a_session() {
        use AfterClose::{Nothing, RestartSignIn, SignedOut};
        // (app shutting down, deliberately closing, restarting sign-in,
        //  logged out) -> what follows
        let table = [
            // A close with no logging-out state before it is TDLib stopping,
            // not the user leaving; the account keeps its database. The
            // restart needs the same positive evidence a sign-out does: its
            // directory is not emptied on the strength of a pending flag.
            ((false, false, false, false), Nothing),
            ((false, false, true, false), Nothing),
            // A real sign-out is still one with no restart pending.
            ((false, false, false, true), SignedOut),
            ((false, false, true, true), RestartSignIn),
            // A client this app is retiring is never a sign-out, and a slot
            // being removed mid-restart is the removal's.
            ((false, true, false, false), Nothing),
            ((false, true, true, false), Nothing),
            ((false, true, false, true), Nothing),
            ((false, true, true, true), Nothing),
            // Shutting down is never a sign-out. Even a client that really
            // was logging out when the app stopped is left alone: the next
            // start reads TDLib's own state. Quitting mid-restart leaves the
            // restart to the next launch, where TDLib finishes the log-out.
            ((true, false, false, false), Nothing),
            ((true, false, true, false), Nothing),
            ((true, false, false, true), Nothing),
            ((true, false, true, true), Nothing),
            ((true, true, false, false), Nothing),
            ((true, true, true, false), Nothing),
            ((true, true, false, true), Nothing),
            ((true, true, true, true), Nothing),
        ];
        for ((app_shutting_down, deliberately_closing, restarting_sign_in, logged_out), then) in
            table
        {
            let context = ClientClosed {
                app_shutting_down,
                deliberately_closing,
                restarting_sign_in,
                logged_out,
            };
            assert_eq!(after_close(context), then, "{context:?}");
            assert_eq!(
                closed_is_sign_out(context),
                then == SignedOut,
                "{context:?}"
            );
        }
    }

    #[test]
    fn a_restart_ends_at_the_phone_number_or_a_sign_in_it_did_not_log_out() {
        use crate::types::AuthState;
        let qr = AuthState::WaitOtherDeviceConfirmation {
            link: String::new(),
        };
        for log_out_sent_here in [false, true] {
            assert!(sign_in_restart_ends(
                &AuthState::WaitPhoneNumber,
                log_out_sent_here
            ));
            for state in [
                &qr,
                &AuthState::WaitTdlibParameters,
                &AuthState::LoggingOut,
                &AuthState::Closing,
                &AuthState::Closed,
            ] {
                assert!(!sign_in_restart_ends(state, log_out_sent_here), "{state:?}");
            }
        }
        // Left pending by a crash before the `logOut`, then signed in with
        // the QR code: a later sign-out must be heard as one.
        assert!(sign_in_restart_ends(&AuthState::Ready, false));
        // Confirmed on the phone as the restart's `logOut` went out: that
        // log-out signs the new session out again and is still the restart.
        assert!(!sign_in_restart_ends(&AuthState::Ready, true));
    }

    /// The restart is on disk before the `logOut` goes, so a launch that
    /// finds TDLib finishing that log-out reads it as the restart; the
    /// record lasts until it is ended, and goes with a removed slot.
    #[test]
    fn a_sign_in_restart_survives_a_restart_of_the_app_until_it_ends() {
        let dir = temp_dir("restart-sign-in");
        std::fs::create_dir_all(dir.join("0")).expect("first account dir");
        let mut registry = Registry::load(&dir);
        let added = registry.add().expect("slot").id;
        registry.begin_sign_in_restart(added).expect("recorded");
        registry.begin_sign_in_restart(added).expect("idempotent");
        assert!(registry.sign_in_restart_pending(added));
        assert!(!registry.sign_in_restart_pending(0));

        let mut reloaded = Registry::load(&dir);
        assert!(reloaded.sign_in_restart_pending(added));
        // The slot is the same one, under the same number.
        assert!(reloaded.get(added).is_some());
        reloaded.end_sign_in_restart(added);
        assert!(!reloaded.sign_in_restart_pending(added));
        assert!(!Registry::load(&dir).sign_in_restart_pending(added));

        let mut registry = Registry::load(&dir);
        registry.begin_sign_in_restart(added).expect("recorded");
        registry.remove(added).expect("retired");
        assert!(!registry.sign_in_restart_pending(added));
        assert!(!Registry::load(&dir).sign_in_restart_pending(added));
        assert!(registry.begin_sign_in_restart(added).is_err());
    }

    /// A restart that is not on disk could be read as a sign-out on the next
    /// launch, so one that cannot be written is refused and leaves nothing.
    #[test]
    fn a_restart_that_cannot_be_recorded_is_refused() {
        let dir = temp_dir("restart-unsaved");
        let mut registry = Registry::load(&dir);
        std::fs::create_dir_all(Registry::path(&dir)).expect("blocker");
        assert!(registry.begin_sign_in_restart(0).is_err());
        assert!(!registry.sign_in_restart_pending(0));
    }

    /// A file written before the list existed has none; one naming a slot
    /// that is gone keeps no restart for it.
    #[test]
    fn a_restart_list_is_read_from_older_and_damaged_files() {
        let dir = temp_dir("restart-files");
        std::fs::create_dir_all(dir.join("0")).expect("account dir");
        std::fs::write(
            Registry::path(&dir),
            br#"{"active":0,"accounts":[{"id":0}],"next_id":1}"#,
        )
        .expect("old file");
        assert!(!Registry::load(&dir).sign_in_restart_pending(0));
        std::fs::write(
            Registry::path(&dir),
            br#"{"active":0,"accounts":[{"id":0}],"next_id":3,"restarting_sign_in":[0,0,2]}"#,
        )
        .expect("file");
        let registry = Registry::load(&dir);
        assert!(registry.sign_in_restart_pending(0));
        assert!(!registry.sign_in_restart_pending(2));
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
        {
            let mut registry = Registry::load(&dir);
            let first = registry.accounts()[0].id;
            let second = registry.add().expect("second slot").id;
            assert_ne!(first, second);
            registry.remove(second).expect("retire");
            let third = registry.add().expect("third slot").id;
            assert_eq!(third, second + 1, "a removed id came back");
        }
        // And it survives a restart, which is the case `max(surviving)` got
        // wrong even when the same process would have got it right.
        {
            let mut registry = Registry::load(&dir);
            let fourth = registry.add().expect("fourth slot").id;
            assert_eq!(fourth, 3, "the next id after a restart");
        }
    }

    /// A database set aside is kept — never swept, never adopted — and a
    /// second one does not overwrite the first.
    #[test]
    fn a_set_aside_database_is_kept_and_never_adopted() {
        let dir = temp_dir("set-aside");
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
    }

    /// A retired database left behind is deleted at the next start; a file
    /// of the same name, an account's database and a set-aside one are not.
    #[test]
    fn the_sweep_deletes_only_retired_databases() {
        let dir = temp_dir("sweep");
        let registry = Registry::load(&dir);
        std::fs::create_dir_all(dir.join("removed-1").join("db")).expect("retired dir");
        std::fs::write(dir.join("removed-note"), b"x").expect("a file");
        std::fs::create_dir_all(registry.directory_for(0)).expect("account dir");
        std::fs::create_dir_all(dir.join("0.set-aside")).expect("set-aside dir");
        registry.sweep_retired();
        assert!(!dir.join("removed-1").exists());
        assert!(dir.join("removed-note").exists());
        assert!(registry.directory_for(0).exists());
        assert!(dir.join("0.set-aside").exists());
    }

    /// A rename that fails for any reason but a name taken in the meantime
    /// says why, rather than trying every other name.
    #[test]
    fn a_rename_that_fails_for_another_reason_says_why() {
        let dir = temp_dir("rename-error");
        let registry = Registry::load(&dir);
        let refused = registry
            .rename_to_free_name(&dir.join("missing"), ["free".to_owned()].into_iter())
            .expect_err("nothing to rename");
        assert_eq!(refused.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn set_aside_names_count_up_from_the_first_free_one() {
        assert_eq!(
            set_aside_names(3).take(3).collect::<Vec<_>>(),
            ["3.set-aside", "3.set-aside-2", "3.set-aside-3"]
        );
        // A retired name is swept (`removed-`), never adopted as an account
        // (not a number), and never one already used.
        let retired: Vec<String> = retired_names(3, 17).take(3).collect();
        for name in &retired {
            assert!(name.starts_with("removed-"), "{name}");
            assert_eq!(account_number(name), None, "{name}");
        }
        assert_eq!(
            retired
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            retired.len()
        );
    }

    /// `Path::exists` follows links, so a dangling one read as a free name
    /// and the rename onto it failed with `ENOTDIR`, aborting the set-aside.
    #[test]
    fn anything_at_a_name_takes_it_a_dangling_link_included() {
        let dir = temp_dir("set-aside-taken");
        let registry = Registry::load(&dir);
        let path = registry.directory_for(3);
        std::fs::create_dir_all(&path).expect("account dir");
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("3.set-aside")).expect("link");
        std::fs::write(dir.join("3.set-aside-2"), b"a file").expect("file");
        let kept = registry.set_aside_directory(3).expect("set aside");
        assert_eq!(kept, dir.join("3.set-aside-3"));
        assert!(kept.is_dir());
        assert!(!path.exists());
    }

    /// The retired name's time is not what makes it unique: an orphan the
    /// last delete left at the same name — one slot is retired on every
    /// sign-out of the last account, and a clock before 1970 reads as 0 —
    /// made `rename` refuse with `ENOTEMPTY` and the retirement fail.
    #[test]
    fn a_retired_name_already_taken_is_passed_over() {
        let dir = temp_dir("retire-taken");
        let registry = Registry::load(&dir);
        let path = registry.directory_for(0);
        std::fs::create_dir_all(&path).expect("account dir");
        let orphan = dir.join("removed-0-0");
        std::fs::create_dir_all(&orphan).expect("orphan");
        std::fs::write(orphan.join("td.binlog"), b"old").expect("orphan payload");
        let retired = registry
            .rename_to_free_name(&path, retired_names(0, 0))
            .expect("retired");
        assert_ne!(retired, orphan);
        assert!(retired.is_dir());
        let name = retired
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name");
        assert!(name.starts_with("removed-"), "{name}");
        assert_eq!(
            std::fs::read(orphan.join("td.binlog")).expect("kept"),
            b"old"
        );
    }

    /// `"+1"` and `"01"` parse to 1, whose directory is `"1"`: adopted, the
    /// slot opened an empty database beside the one that was found.
    #[test]
    fn only_a_canonical_number_names_an_account() {
        assert_eq!(account_number("0"), Some(0));
        assert_eq!(account_number("12"), Some(12));
        assert_eq!(account_number(&u32::MAX.to_string()), Some(u32::MAX));
        for name in [
            "+1",
            "01",
            "0000",
            "1 ",
            "-1",
            "4294967296",
            "3.set-aside",
            "",
        ] {
            assert_eq!(account_number(name), None, "{name:?}");
        }
        let dir = temp_dir("canonical");
        std::fs::create_dir_all(dir.join("01")).expect("non-canonical dir");
        std::fs::create_dir_all(dir.join("2")).expect("account dir");
        assert_eq!(session_directories(&dir), vec![2]);
    }

    /// A registry with no counter on disk derives the next number from the
    /// directories. Removing the highest one with the counter unwritten gave
    /// its number to the next account added after a restart.
    #[test]
    fn a_removal_whose_counter_cannot_be_written_changes_nothing() {
        let dir = temp_dir("remove-unsaved");
        std::fs::create_dir_all(dir.join("0")).expect("account dir");
        std::fs::create_dir_all(dir.join("1")).expect("account dir");
        let mut registry = Registry::load(&dir);
        // A directory where the file goes: every write of it fails.
        std::fs::create_dir_all(Registry::path(&dir)).expect("blocker");
        assert!(
            registry.remove(1).is_err(),
            "removed with the counter unwritten"
        );
        assert!(registry.get(1).is_some());
        assert!(registry.directory_for(1).is_dir());

        std::fs::remove_dir_all(Registry::path(&dir)).expect("unblock");
        assert_eq!(registry.remove(1).expect("removed"), Some(0));
        let mut reloaded = Registry::load(&dir);
        assert_eq!(
            reloaded.add().expect("slot").id,
            2,
            "a removed number came back"
        );
    }

    /// An id the registry does not know is not removed, even with accounts
    /// to spare: nothing is retired and the registry stays as it was.
    #[test]
    fn an_unknown_account_is_not_removed() {
        let dir = temp_dir("remove-unknown");
        std::fs::create_dir_all(dir.join("0")).expect("account dir");
        std::fs::create_dir_all(dir.join("1")).expect("account dir");
        let mut registry = Registry::load(&dir);
        assert_eq!(registry.remove(7).expect("nothing to do"), None);
        assert_eq!(registry.len(), 2);
        assert!(registry.directory_for(0).is_dir() && registry.directory_for(1).is_dir());
    }

    /// A database directory that cannot even be looked at is not one that
    /// is already gone: retiring it reports the failure instead of letting
    /// the account be dropped with its data still in place.
    #[test]
    fn a_directory_that_cannot_be_looked_at_is_not_taken_for_gone() {
        let dir = temp_dir("retire-unreadable");
        std::fs::create_dir_all(dir.join("0")).expect("account dir");
        std::fs::create_dir_all(dir.join("1")).expect("account dir");
        let registry = Registry::load(&dir);
        let data = dir.join("data");
        let blocked = Registry {
            data_dir: data.clone(),
            ..registry
        };
        std::fs::write(&data, b"").expect("a file where the data directory is");
        let error = blocked
            .retire_directory(1)
            .expect_err("taken for a directory already gone");
        assert_eq!(error.kind(), std::io::ErrorKind::NotADirectory);
    }

    #[test]
    fn an_add_error_says_what_went_wrong() {
        use std::error::Error as _;
        assert_eq!(
            AddError::Full.to_string(),
            "10 accounts are already signed in"
        );
        let refused = AddError::Directory(std::io::ErrorKind::PermissionDenied.into());
        assert_eq!(
            refused.to_string(),
            "the account directory could not be created"
        );
        assert!(refused.source().is_some());
        assert!(AddError::NumbersUsedUp.source().is_none());
    }

    /// A directory left in the numeric namespace is adopted on the next
    /// launch, which is how a removed account returned signed in. Retiring
    /// renames it out of that namespace first, so a failure to delete costs
    /// disk space rather than the removal itself.
    #[test]
    fn a_retired_directory_cannot_be_adopted() {
        let dir = temp_dir("retire");
        let registry = Registry::load(&dir);
        let path = registry.directory_for(0);
        std::fs::create_dir_all(&path).expect("account dir");
        std::fs::write(path.join("td.binlog"), b"x").expect("payload");

        registry.retire_directory(0).expect("retire");
        assert!(!path.exists());
        assert!(session_directories(&dir).is_empty());
        // Retiring what is not there is not an error.
        registry.retire_directory(0).expect("idempotent");
    }

    /// Whether this process can be refused a write by a directory's mode.
    /// Root is not, so the tests that need a refusal skip themselves there.
    fn permissions_bind() -> bool {
        // SAFETY: `geteuid` is always successful and touches no memory.
        unsafe { libc::geteuid() != 0 }
    }

    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("chmod");
    }

    /// The reported bug: the record went first, so a retirement that then
    /// failed had nothing left to keep — the database stayed in the numeric
    /// namespace and the next launch adopted it back.
    #[test]
    fn a_removal_that_cannot_retire_the_database_changes_nothing() {
        if !permissions_bind() {
            return;
        }
        let dir = temp_dir("remove-refused");
        let mut registry = Registry::load(&dir);
        let added = registry.add().expect("slot").id;
        set_mode(&dir, 0o500);
        let removed = registry.remove(added);
        set_mode(&dir, 0o700);
        assert!(removed.is_err(), "the rename could not have happened");
        assert!(
            registry.get(added).is_some(),
            "the record was dropped anyway"
        );
        assert!(registry.directory_for(added).is_dir());
        assert!(Registry::load(&dir).get(added).is_some());
    }

    /// A slot whose directory could not be made would be dropped by the next
    /// `reconcile`, so it is refused rather than returned — and its number
    /// stays spent.
    #[test]
    fn a_slot_without_a_directory_is_not_added() {
        if !permissions_bind() {
            return;
        }
        let dir = temp_dir("add-refused");
        let mut registry = Registry::load(&dir);
        set_mode(&dir, 0o500);
        let refused = registry.add();
        set_mode(&dir, 0o700);
        assert!(matches!(refused, Err(AddError::Directory(_))));
        assert_eq!(registry.len(), 1);
        let next = registry.add().expect("slot").id;
        assert_eq!(next, 2, "the refused slot's number was handed out again");
    }

    /// Any numeric directory is adopted, the highest possible one included;
    /// one past it must neither overflow nor wrap round to an id in use.
    #[test]
    fn the_last_account_number_is_not_followed_by_a_used_one() {
        assert_eq!(next_id(0, &[record(u32::MAX, 0)]), u64::from(u32::MAX) + 1);
        let dir = temp_dir("exhausted");
        std::fs::create_dir_all(dir.join(u32::MAX.to_string())).expect("account dir");
        let mut registry = Registry::load(&dir);
        assert!(registry.get(u32::MAX).is_some());
        assert!(matches!(registry.add(), Err(AddError::NumbersUsedUp)));
        assert!(matches!(registry.add(), Err(AddError::NumbersUsedUp)));
    }

    #[test]
    fn a_duplicated_number_keeps_only_its_first_record() {
        let accounts = reconcile(vec![record(0, 1), record(1, 2), record(0, 3)], &[0, 1]);
        assert_eq!(accounts, vec![record(0, 1), record(1, 2)]);
    }

    #[test]
    fn setting_aside_a_missing_database_is_an_error_and_creates_nothing() {
        let dir = temp_dir("set-aside-missing");
        let registry = Registry::load(&dir);
        let refused = registry
            .set_aside_directory(7)
            .expect_err("nothing to set aside");
        assert_eq!(refused.kind(), std::io::ErrorKind::NotFound);
        assert!(!dir.join("7.set-aside").exists());
    }

    #[test]
    fn an_active_id_that_no_longer_exists_falls_back_to_the_first() {
        assert_eq!(resolve_active(&[record(1, 1), record(2, 2)], 5), 1);
        assert_eq!(resolve_active(&[record(1, 1), record(2, 2)], 2), 2);
        assert_eq!(resolve_active(&[], 3), 0);
    }

    /// A data directory of this test's own, empty and owner-only.
    fn temp_dir(tag: &str) -> crate::private_files::Scratch {
        crate::private_files::Scratch::new(&format!("accounts-{tag}"))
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
    }

    #[test]
    fn the_cap_is_max_accounts() {
        let dir = temp_dir("cap");
        let mut registry = Registry::load(&dir);
        for expected in 1..MAX_ACCOUNTS as u32 {
            assert_eq!(registry.add().ok().map(|a| a.id), Some(expected));
        }
        assert_eq!(registry.len(), MAX_ACCOUNTS);
        assert!(!registry.can_add());
        assert!(matches!(registry.add(), Err(AddError::Full)));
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
    }

    #[test]
    fn removing_the_active_account_hands_activity_to_another() {
        let dir = temp_dir("remove");
        let mut registry = Registry::load(&dir);
        registry.add().expect("second slot");
        assert!(registry.set_active(1));
        assert_eq!(registry.remove(1).expect("retired"), Some(0));
        assert_eq!(registry.active(), 0);
        assert_eq!(registry.len(), 1);
    }

    /// Signing out of the only account empties the slot instead of deleting
    /// it, so the app still has somewhere to sign back in.
    #[test]
    fn the_last_account_is_never_removed() {
        let dir = temp_dir("last");
        let mut registry = Registry::load(&dir);
        registry.set_identity(0, 7, "Grace", "");
        assert!(matches!(registry.remove(0), Ok(None)));
        registry.clear_identity(0);
        assert!(!registry.get(0).expect("slot").is_authorized());
    }

    #[test]
    fn set_active_rejects_an_unknown_id() {
        let dir = temp_dir("active");
        let mut registry = Registry::load(&dir);
        assert!(!registry.set_active(9));
        assert_eq!(registry.active(), 0);
    }

    /// An identity is written, and the registry saved, only when something
    /// in it changed: the same name, number and account again is no change.
    #[test]
    fn an_identity_is_written_only_when_something_in_it_changed() {
        let dir = temp_dir("identity");
        let mut registry = Registry::load(&dir);
        assert!(!registry.get(0).expect("the first slot").is_authorized());
        assert!(registry.set_identity(0, 4242, "Ada", "+15550100"));
        assert!(registry.get(0).expect("the first slot").is_authorized());
        assert!(!registry.set_identity(0, 4242, "Ada", "+15550100"));
        assert!(registry.set_identity(0, 4243, "Ada", "+15550100"));
        assert!(registry.set_identity(0, 4243, "Ada L.", "+15550100"));
        assert!(registry.set_identity(0, 4243, "Ada L.", "+15550101"));
        assert!(!registry.set_identity(7, 1, "Nobody", ""));
    }

    #[test]
    fn a_known_account_becomes_the_active_one_and_stays_so_on_disk() {
        let dir = temp_dir("switch");
        let mut registry = Registry::load(&dir);
        assert!(!registry.is_empty());
        let second = registry.add().expect("a second slot").id;
        std::fs::create_dir_all(registry.directory_for(0)).expect("session dir");
        assert!(registry.set_active(second));
        assert_eq!(registry.active(), second);
        assert_eq!(Registry::load(&dir).active(), second);
    }
}
