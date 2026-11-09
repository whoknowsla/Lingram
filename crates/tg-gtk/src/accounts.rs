//! Multi-account coordination: one live [`Session`] per signed-in account,
//! the registry that names them, and the sign-out/removal choreography.
//!
//! Follows Unigram's `LifetimeService` (`shared-architecture.md §3`): every
//! account's TDLib client is created at start-up and stays connected, so a
//! background account keeps receiving updates; only the account on screen is
//! marked `online`. The shell owns *which* account is showing — this type
//! owns *what accounts there are* and what their sessions are.
//!
//! No GTK widget is touched here. The manager runs on the main thread
//! (`glib::spawn_future_local` for the per-session watchers) and reports
//! changes through callbacks the shell subscribes to.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use tg_core::accounts::{closed_is_sign_out, AccountRecord, ClientClosed, Registry};
use tg_core::config::ApiCredentials;
use tg_core::types::AuthState;
use tg_core::Session;

pub struct AccountManager {
    credentials: ApiCredentials,
    data_dir: PathBuf,
    registry: RefCell<Registry>,
    sessions: RefCell<HashMap<u32, Arc<Session>>>,
    /// Accounts whose client this type is deliberately closing. Their
    /// `AuthState::Closed` is expected and must not be mistaken for the user
    /// signing out — and while an id is here no client is started for it,
    /// because the directory is about to be renamed or deleted under it.
    closing: RefCell<HashSet<u32>>,
    /// Accounts whose client was asked to close and never confirmed it. That
    /// client may still be writing its database for as long as this process
    /// runs, so its directory is never retired or set aside before the next
    /// launch, whatever a later client says.
    unconfirmed: RefCell<HashSet<u32>>,
    started: Cell<bool>,
    shutting_down: Cell<bool>,
    // `Rc` rather than `Box` so a notification can clone the list, drop the
    // borrow, and only then call out — a listener rebuilding the menu reads
    // the registry back, and a live `RefCell` borrow would panic.
    list_changed: RefCell<Vec<ListListener>>,
    session_replaced: RefCell<Vec<SessionListener>>,
    account_removed: RefCell<Vec<SessionListener>>,
    signed_out: RefCell<Vec<SignedOutListener>>,
    files_kept: RefCell<Vec<SignedOutListener>>,
    shutdown: RefCell<Vec<ShutdownListener>>,
}

type ListListener = Rc<dyn Fn()>;
type SessionListener = Rc<dyn Fn(u32)>;
type SignedOutListener = Rc<dyn Fn(AccountRecord)>;
type ShutdownListener = Rc<dyn Fn()>;

impl AccountManager {
    pub fn new(credentials: ApiCredentials, data_dir: PathBuf) -> Rc<AccountManager> {
        if let Err(e) = tg_core::private_files::create_dir_all(&data_dir) {
            tracing::warn!(error = %e, "could not create the data directory");
        }
        Rc::new(AccountManager {
            credentials,
            registry: RefCell::new(Registry::load(&data_dir)),
            data_dir,
            sessions: RefCell::new(HashMap::new()),
            closing: RefCell::new(HashSet::new()),
            unconfirmed: RefCell::new(HashSet::new()),
            started: Cell::new(false),
            shutting_down: Cell::new(false),
            list_changed: RefCell::new(Vec::new()),
            session_replaced: RefCell::new(Vec::new()),
            account_removed: RefCell::new(Vec::new()),
            signed_out: RefCell::new(Vec::new()),
            files_kept: RefCell::new(Vec::new()),
            shutdown: RefCell::new(Vec::new()),
        })
    }

    /// Brings every known account online-capable. Idempotent: activating the
    /// application a second time must not create a second set of clients.
    pub fn start(self: &Rc<Self>) {
        if self.started.replace(true) {
            return;
        }
        for id in self.ids() {
            self.session(id);
        }
    }

    /// Closes every TDLib client and waits for its final authorization state.
    ///
    /// This is synchronous because `GApplication::shutdown` is the last
    /// reliable point at which the GTK main thread can coordinate process
    /// teardown. The actual close work runs concurrently on tg-core; this
    /// thread only waits for those already-running tasks to finish.
    pub fn shutdown(&self) {
        if self.shutting_down.replace(true) {
            return;
        }
        let listeners = self.shutdown.borrow().clone();
        for listener in listeners {
            listener();
        }
        // Whatever clients exist, however they came to: `session` starts one
        // on first use whether or not `start` ran.
        let closes: Vec<_> = self
            .sessions
            .borrow()
            .iter()
            .map(|(id, session)| (*id, session.close()))
            .collect();
        // Every close is already running; waiting on them in turn costs no
        // more than the slowest. A client that did not confirm may not have
        // finished with its database, so it is logged per account and
        // recorded, as every other unconfirmed close is.
        let unconfirmed = tg_core::runtime().block_on(async move {
            let mut unconfirmed = Vec::new();
            for (id, close) in closes {
                if !close.await {
                    unconfirmed.push(id);
                }
            }
            unconfirmed
        });
        for id in unconfirmed {
            tracing::warn!(account = id, "TDLib did not confirm it closed at shutdown");
            self.unconfirmed.borrow_mut().insert(id);
        }
        self.sessions.borrow_mut().clear();
        self.closing.borrow_mut().clear();
    }

    // -- Reading -----------------------------------------------------------

    pub fn records(&self) -> Vec<AccountRecord> {
        self.registry.borrow().accounts().to_vec()
    }

    pub fn ids(&self) -> Vec<u32> {
        self.registry
            .borrow()
            .accounts()
            .iter()
            .map(|a| a.id)
            .collect()
    }

    pub fn active(&self) -> u32 {
        self.registry.borrow().active()
    }

    pub fn record(&self, id: u32) -> Option<AccountRecord> {
        self.registry.borrow().get(id).cloned()
    }

    /// Position of an account in the menu, used for the "Account 2" fallback
    /// label when there is no name to say.
    pub fn position(&self, id: u32) -> usize {
        self.registry
            .borrow()
            .accounts()
            .iter()
            .position(|a| a.id == id)
            .unwrap_or(0)
    }

    pub fn count(&self) -> usize {
        self.registry.borrow().len()
    }

    pub fn can_add(&self) -> bool {
        self.registry.borrow().can_add()
    }

    /// The live session for an account, started on first use. Returns `None`
    /// for an id that is not registered, so a stale menu entry cannot
    /// resurrect a removed account; for one whose client is being let go of,
    /// so nothing opens its directory while it is renamed or deleted; and
    /// once the application is stopping.
    pub fn session(self: &Rc<Self>, id: u32) -> Option<Arc<Session>> {
        // A stale menu entry must not resurrect a removed account.
        self.registry.borrow().get(id)?;
        if let Some(session) = self.sessions.borrow().get(&id) {
            return Some(Arc::clone(session));
        }
        if self.closing.borrow().contains(&id) || self.shutting_down.get() {
            return None;
        }
        let directory = self.registry.borrow().directory_for(id);
        let session = Session::start(&self.credentials, directory);
        self.sessions.borrow_mut().insert(id, Arc::clone(&session));
        self.watch(id, &session);
        Some(session)
    }

    /// Mirrors window activation onto TDLib: only the account on screen is
    /// online (`interaction-invariants.md §11`, extended to several clients —
    /// a background account stays connected but is not "present").
    pub fn set_online(&self, window_active: bool) {
        let active = self.active();
        for (id, session) in self.sessions.borrow().iter() {
            session.set_online(window_active && *id == active);
        }
    }

    // -- Changing ----------------------------------------------------------

    /// Makes `id` the account the shell should show. Returns false for an
    /// unknown id.
    pub fn set_active(&self, id: u32) -> bool {
        if !self.registry.borrow_mut().set_active(id) {
            return false;
        }
        self.notify_list();
        true
    }

    /// Adds an empty account slot and returns its id, or why there is none.
    pub fn add(self: &Rc<Self>) -> Result<u32, tg_core::accounts::AddError> {
        let record = self.registry.borrow_mut().add()?;
        self.notify_list();
        Ok(record.id)
    }

    /// Forgets an account: closes its client, retires its database, and
    /// hands activity to whatever remains. Returns the id now active, or
    /// `None` when the account could not safely be let go of.
    ///
    /// The order is the whole of this function and every step of it is a
    /// precondition for the next:
    ///
    /// 1. Close the TDLib client and **wait for it to say so**. The wait is
    ///    bounded, so it can end without a confirmation — a stall or a large
    ///    binlog flush is enough — and deleting the database then corrupts
    ///    what a live client is still writing. An unconfirmed close keeps the
    ///    account; the next launch finds an intact database and reconciles.
    /// 2. Retire the directory, which renames it out of the numeric namespace
    ///    before deleting it, and only then drop the record — both inside
    ///    [`tg_core::accounts::Registry::remove`], which keeps the record
    ///    when the directory could not be moved. A record dropped while its
    ///    database stays put is a database [`tg_core::accounts::reconcile`]
    ///    *adopts* on the next launch, which is how a removed account came
    ///    back signed in.
    /// 3. Only then tell the shell, which is holding a live surface built on
    ///    the session just closed.
    pub async fn remove(self: Rc<Self>, id: u32) -> Option<u32> {
        match Rc::clone(&self).removal(id).await {
            Removal::Removed(active) => Some(active),
            // Kept as the only slot, and nobody else will give it a client:
            // this removal took its old one.
            Removal::BecameLast => {
                self.start_fresh_client(id);
                None
            }
            Removal::LastAccount | Removal::Busy | Removal::Kept => None,
        }
    }

    /// [`AccountManager::remove`], saying why an account was not let go of.
    async fn removal(self: Rc<Self>, id: u32) -> Removal {
        if self.registry.borrow().len() <= 1 {
            return Removal::LastAccount;
        }
        if !self.claim(id) {
            return Removal::Busy;
        }
        let closed = self.close_client(id).await;
        // Each registry borrow is taken and released around the awaits
        // below: this manager runs on the GTK main thread and a listener
        // reading the registry back would otherwise find it already borrowed.
        let outcome = if !closed {
            tracing::warn!(
                account = id,
                "TDLib did not confirm it closed; keeping the account and its database"
            );
            Removal::Kept
        } else {
            let directory = self.registry.borrow().directory_for(id);
            let removed = self.registry.borrow_mut().remove(id);
            match removed {
                Err(e) => {
                    tracing::warn!(
                        account = id, error = %e,
                        "could not retire the account database; keeping the account"
                    );
                    Removal::Kept
                }
                // The registry keeps the last account. Nothing else forgets
                // a claimed one, so this is the other way to get here:
                // another account's removal finished while this client was
                // closing, and left this one the only account.
                Ok(None) => {
                    debug_assert!(
                        self.registry.borrow().get(id).is_some(),
                        "a claimed account was forgotten by someone else"
                    );
                    tracing::info!(
                        account = id,
                        "another account was removed meanwhile; this one is now the last and keeps its slot"
                    );
                    Removal::BecameLast
                }
                Ok(Some(active)) => {
                    // The database is gone, so its key protects nothing.
                    tg_core::keystore::forget(&directory).await;
                    Removal::Removed(active)
                }
            }
        };
        self.closing.borrow_mut().remove(&id);
        match outcome {
            Removal::Removed(_) => {
                // The shell still has this account's chat list, conversation
                // and composer parented and visible, built on the
                // `Arc<Session>` that was just closed, over a database that
                // no longer exists.
                self.notify_account_removed(id);
                self.notify_list();
            }
            // The account stays, and its client is the one just closed and
            // taken out of the map: without a new one the shell goes on
            // showing a surface built on a dead session, and its
            // notifications stop for good. Over the old folder, as
            // `set_aside_database` does — and when that client never
            // confirmed it closed, TDLib refuses the shared database and the
            // database page says so, with Try again.
            Removal::Kept => self.start_fresh_client(id),
            // Left to the caller, who knows what the last slot keeps.
            Removal::BecameLast | Removal::LastAccount | Removal::Busy => {}
        }
        outcome
    }

    /// Claims a slot for letting go of its client. False when another removal
    /// already holds it: two of them would each close the client, and the
    /// one that found it already gone would take the database as released
    /// and retire it under the other's still-closing client.
    fn claim(&self, id: u32) -> bool {
        self.closing.borrow_mut().insert(id)
    }

    /// Takes a claimed slot's client out and closes it. Answers whether its
    /// directory may now be renamed or deleted: only when TDLib confirmed the
    /// close, and never for a slot whose earlier client did not.
    async fn close_client(&self, id: u32) -> bool {
        let session = self.sessions.borrow_mut().remove(&id);
        let confirmed = match session {
            Some(session) => session.close().await,
            // No client was ever created for this slot, so nothing holds the
            // database open.
            None => true,
        };
        if !confirmed {
            self.unconfirmed.borrow_mut().insert(id);
        }
        confirmed && !self.unconfirmed.borrow().contains(&id)
    }

    /// Starts an account over with an empty database, keeping the old one
    /// under a new name (`Registry::set_aside_directory`), and returns where
    /// it went — for a database this client cannot open.
    ///
    /// `remove`'s order, for `remove`'s reason: the client is closed and the
    /// close confirmed before its folder is touched, because moving files a
    /// live TDLib still holds is how a database is damaged. Whatever happens
    /// the slot gets a client again — over the empty folder once the old one
    /// has moved, over the old one when it could not be — so the sign-in
    /// screen never sits on a closed session. A client over a folder whose
    /// old client never confirmed it closed cannot share that database:
    /// TDLib locks the binlog per process and makes the new one wait for the
    /// lock, then refuse the database (`Binlog::open`), which the database
    /// page shows with Try again.
    pub async fn set_aside_database(self: Rc<Self>, id: u32) -> Result<PathBuf, SetAsideError> {
        if self.registry.borrow().get(id).is_none() {
            return Err(SetAsideError::Gone);
        }
        if !self.claim(id) {
            // Another removal is closing this client and will rebuild the
            // surface itself; nothing was touched here.
            return Err(SetAsideError::Busy);
        }
        let closed = self.close_client(id).await;
        let outcome = if closed {
            let kept = self.registry.borrow().set_aside_directory(id);
            kept.map_err(|error| {
                tracing::warn!(account = id, %error, "could not set the account database aside");
                SetAsideError::Moving(error)
            })
        } else {
            tracing::warn!(
                account = id,
                "TDLib did not confirm it closed; the database stays where it is"
            );
            Err(SetAsideError::NotClosed)
        };
        self.closing.borrow_mut().remove(&id);
        if outcome.is_ok() {
            // The name and number belonged to the database just set aside.
            self.registry.borrow_mut().clear_identity(id);
        }
        self.start_fresh_client(id);
        outcome
    }

    /// Gives a slot a new client over its directory, creating the directory
    /// when it is not there, and tells the shell its surface is stale.
    fn start_fresh_client(self: &Rc<Self>, id: u32) {
        let directory = self.registry.borrow().directory_for(id);
        // `reconcile` drops a record with no directory, so the empty slot has
        // to exist again before the fresh client opens it.
        if let Err(error) = tg_core::private_files::create_dir_all(&directory) {
            tracing::warn!(account = id, %error, "could not recreate the account directory");
        }
        // A new client starts the authorization state machine over.
        let session = Session::start(&self.credentials, directory);
        self.sessions.borrow_mut().insert(id, Arc::clone(&session));
        self.watch(id, &session);
        self.notify_list();
        self.notify_session_replaced(id);
    }

    // -- Notifications -----------------------------------------------------

    /// Runs when the set of accounts, their names, or the active one change —
    /// i.e. whenever the account menu would read differently.
    pub fn connect_list_changed(&self, f: impl Fn() + 'static) {
        self.list_changed.borrow_mut().push(Rc::new(f));
    }

    /// Runs when an account's `Session` object has been replaced by a new
    /// one. Every widget holds an `Arc<Session>`, so that account's UI is
    /// stale and must be rebuilt.
    pub fn connect_session_replaced(&self, f: impl Fn(u32) + 'static) {
        self.session_replaced.borrow_mut().push(Rc::new(f));
    }

    /// Runs when an account has been forgotten and its database retired.
    ///
    /// Separate from [`AccountManager::connect_list_changed`], which only
    /// says the menu would read differently. This one says a specific
    /// account's `Session` is dead and every widget built on it has to go:
    /// rebuilding the menu around a surface that is still on screen is what
    /// left a signed-out account's conversation visible with its database
    /// already deleted.
    pub fn connect_account_removed(&self, f: impl Fn(u32) + 'static) {
        self.account_removed.borrow_mut().push(Rc::new(f));
    }

    /// Runs when TDLib reports that an account was signed out — including
    /// from another device, which is the case with no other signal at all.
    /// Carries the record as it was, because by the time a listener runs the
    /// account may already be gone from the registry.
    pub fn connect_signed_out(&self, f: impl Fn(AccountRecord) + 'static) {
        self.signed_out.borrow_mut().push(Rc::new(f));
    }

    /// Runs when a signed-out account's files could not be removed from this
    /// device — after the sign-out was announced as having deleted them.
    pub fn connect_files_kept(&self, f: impl Fn(AccountRecord) + 'static) {
        self.files_kept.borrow_mut().push(Rc::new(f));
    }

    /// Registers UI/native cleanup which must run before account clients are
    /// closed. Weak captures are expected so the manager does not own shells;
    /// what has to be stopped even after its shell is gone — a surface's call
    /// and draft — is the exception, held for exactly that.
    pub fn connect_shutdown(&self, f: impl Fn() + 'static) {
        self.shutdown.borrow_mut().push(Rc::new(f));
    }

    fn notify_list(&self) {
        let listeners: Vec<Rc<dyn Fn()>> = self.list_changed.borrow().clone();
        for listener in listeners {
            listener();
        }
    }

    fn notify_session_replaced(&self, id: u32) {
        let listeners: Vec<Rc<dyn Fn(u32)>> = self.session_replaced.borrow().clone();
        for listener in listeners {
            listener(id);
        }
    }

    fn notify_account_removed(&self, id: u32) {
        let listeners: Vec<Rc<dyn Fn(u32)>> = self.account_removed.borrow().clone();
        for listener in listeners {
            listener(id);
        }
    }

    fn notify_signed_out(&self, record: AccountRecord) {
        let listeners: Vec<SignedOutListener> = self.signed_out.borrow().clone();
        for listener in listeners {
            listener(record.clone());
        }
    }

    fn notify_files_kept(&self, record: AccountRecord) {
        let listeners: Vec<SignedOutListener> = self.files_kept.borrow().clone();
        for listener in listeners {
            listener(record.clone());
        }
    }

    // -- Per-session watcher ----------------------------------------------

    /// Follows one account's authorization state for as long as its session
    /// lives: caches who signed in, and reacts to a sign-out.
    ///
    /// The sign-out arm is the dangerous one — it removes the account and
    /// deletes its TDLib database — so it is gated on
    /// `tg_core::accounts::closed_is_sign_out` rather than on `Closed`
    /// itself. Reading every `Closed` as a sign-out is what silently deleted
    /// second accounts at shutdown.
    fn watch(self: &Rc<Self>, id: u32, session: &Arc<Session>) {
        let manager = Rc::downgrade(self);
        let session = Arc::clone(session);
        let mut auth = session.auth_state();
        glib::spawn_future_local(async move {
            loop {
                let state = auth.borrow_and_update().clone();
                let Some(manager) = manager.upgrade() else {
                    return;
                };
                match state {
                    AuthState::Ready => manager.cache_identity(id, &session).await,
                    // A slot back at the phone-number page is signed out,
                    // whatever the registry still remembers about it. TDLib's
                    // log-out empties the database without removing the
                    // directory, so `reconcile` keeps the record and the
                    // account menu goes on naming the previous holder — their
                    // display name and phone number — on a slot anybody can
                    // now sign in to.
                    AuthState::WaitPhoneNumber => manager.forget_identity(id),
                    AuthState::Closed => {
                        // `Closed` alone says nothing: a sign-out, a client
                        // this type is retiring and the application stopping
                        // all end here. Forgetting an account deletes its
                        // database, so the decision is made from the
                        // surrounding facts, never from the state.
                        if closed_is_sign_out(ClientClosed {
                            app_shutting_down: manager.shutting_down.get(),
                            deliberately_closing: manager.closing.borrow().contains(&id),
                            logged_out: session.logged_out(),
                        }) {
                            // Said before the removal runs, so the record is
                            // still there to name. A session revoked from
                            // another device removes an account and retires
                            // its database with no other perceivable signal.
                            if let Some(record) = manager.record(id) {
                                manager.notify_signed_out(record);
                            }
                            manager.handle_signed_out(id);
                        }
                        return;
                    }
                    _ => {}
                }
                if auth.changed().await.is_err() {
                    return;
                }
            }
        });
    }

    /// Reads back who this account belongs to, so the menu can name it before
    /// its session is connected on the next start-up. A failure is not worth
    /// interrupting the user over — the menu falls back to "Account 2".
    async fn cache_identity(&self, id: u32, session: &Arc<Session>) {
        let Ok(me) = session.get_me().await else {
            tracing::debug!(account = id, "getMe failed; account keeps its cached name");
            return;
        };
        if me.id == 0 {
            return;
        }
        let changed =
            self.registry
                .borrow_mut()
                .set_identity(id, me.id, &me.full_name(), &me.phone_number);
        if changed {
            self.notify_list();
        }
    }

    /// Drops the cached name and phone number of a slot that is back at the
    /// sign-in screen. Cheap and idempotent: the registry answers whether
    /// anything actually changed.
    fn forget_identity(&self, id: u32) {
        let stale = self
            .registry
            .borrow()
            .get(id)
            .is_some_and(|record| record.is_authorized());
        if !stale {
            return;
        }
        self.registry.borrow_mut().clear_identity(id);
        self.notify_list();
    }

    /// A signed-out account is forgotten — unless it is the last one, which
    /// keeps its slot and gets a fresh client so the sign-in screen works
    /// again without restarting the app. Either way its files leave this
    /// device, because the sign-out was announced as having deleted them.
    fn handle_signed_out(self: &Rc<Self>, id: u32) {
        let record = self.record(id);
        // The session stays in the map so `remove` can retire its client
        // properly: it is already closed, so `close` only drops the update
        // route, but leaving that route registered leaks it for the life of
        // the process.
        let manager = Rc::clone(self);
        glib::spawn_future_local(async move {
            // Which path applies is decided by `remove` itself, at the moment
            // it runs: another account removed in between can leave this one
            // the last, and the last one keeps its slot.
            match Rc::clone(&manager).removal(id).await {
                // Already gone, or being let go of by whoever holds the slot
                // and will say how that went.
                Removal::Removed(_) | Removal::Busy => {}
                // `removal` has given the slot a client again.
                Removal::Kept => {
                    if let Some(record) = record {
                        manager.notify_files_kept(record);
                    }
                }
                // Became the last while its client was closing: emptied like
                // any last slot, which also gives it its new client.
                Removal::LastAccount | Removal::BecameLast => {
                    manager.empty_last_slot(id, record).await
                }
            }
        });
    }

    /// The last slot is emptied the way `remove` empties a retired one, and
    /// keeps a client so its sign-in screen works again. A log-out destroys
    /// TDLib's *database* and only that — db.sqlite and td.binlog — while
    /// `files_directory` is empty, so every download lives in the same
    /// directory; and the database key would be what the next sign-in on this
    /// slot inherits.
    async fn empty_last_slot(self: Rc<Self>, id: u32, record: Option<AccountRecord>) {
        if !self.claim(id) {
            // Whoever holds the slot is closing its client and gives it a new
            // one, and decides what happens to its files. The name and number
            // are another matter: they belong to the user who has just signed
            // out, and the menu must not go on naming them meanwhile.
            tracing::warn!(
                account = id,
                "the signed-out account is already being let go of; its files are left to that"
            );
            self.registry.borrow_mut().clear_identity(id);
            self.notify_list();
            return;
        }
        self.registry.borrow_mut().clear_identity(id);
        let closed = self.close_client(id).await;
        let directory = self.registry.borrow().directory_for(id);
        // Deleting under a client that has not confirmed it closed is the
        // hazard `remove` refuses; the files are kept and that is said.
        let retired = if closed {
            let retired = self.registry.borrow().retire_directory(id);
            retired.map_err(|e| e.to_string())
        } else {
            Err("TDLib did not confirm it closed".to_owned())
        };
        match retired {
            Ok(()) => tg_core::keystore::forget(&directory).await,
            Err(error) => {
                tracing::warn!(
                    account = id, %error,
                    "the signed-out account's files could not be removed"
                );
                if let Some(record) = record {
                    self.notify_files_kept(record);
                }
            }
        }
        self.closing.borrow_mut().remove(&id);
        // Over the old folder too when it could not be retired: a client that
        // never confirmed it closed still holds its binlog's lock, and TDLib
        // makes the new one wait for it (`Binlog::open`, 100 tries) and then
        // refuse the database rather than share it — which the sign-in screen
        // shows, with Try again.
        self.start_fresh_client(id);
    }
}

/// Why [`AccountManager::set_aside_database`] moved nothing.
#[derive(Debug)]
pub enum SetAsideError {
    /// The account is no longer registered.
    Gone,
    /// Another removal or set-aside holds the slot and is closing its client.
    Busy,
    /// TDLib did not confirm the client closed, so its folder was not touched.
    NotClosed,
    /// The folder could not be renamed.
    Moving(std::io::Error),
}

impl SetAsideError {
    /// The reason, worded to complete "The database could not be set aside:
    /// …" (`tg_summary::database_set_aside_failed`).
    pub fn reason(&self) -> String {
        match self {
            SetAsideError::Gone => tg_i18n::t!("accounts-gone"),
            SetAsideError::Busy => tg_i18n::t!("accounts-busy"),
            SetAsideError::NotClosed => tg_i18n::t!("accounts-not-closed"),
            SetAsideError::Moving(error) => error.to_string(),
        }
    }
}

/// How a [`AccountManager::remove`] ended.
enum Removal {
    /// Forgotten, with this account active now.
    Removed(u32),
    /// The only account; removing it would leave no slot.
    LastAccount,
    /// Another removal of the same account is already under way.
    Busy,
    /// Its client did not confirm it closed or its database could not be
    /// retired, so the account and its files are kept — and the slot has a
    /// new client, the old one having been closed.
    Kept,
    /// Another account's removal finished while this one's client was
    /// closing, which left this the only account. Nothing but the client was
    /// touched: it is closed and out of the map, and what the last slot gets
    /// next is the caller's to decide.
    BecameLast,
}

impl std::fmt::Debug for AccountManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccountManager")
            .field("data_dir", &self.data_dir)
            .field("accounts", &self.registry.borrow().len())
            .field("active", &self.registry.borrow().active())
            .finish()
    }
}
