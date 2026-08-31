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
    /// signing out.
    closing: RefCell<HashSet<u32>>,
    started: Cell<bool>,
    shutting_down: Cell<bool>,
    // `Rc` rather than `Box` so a notification can clone the list, drop the
    // borrow, and only then call out — a listener rebuilding the menu reads
    // the registry back, and a live `RefCell` borrow would panic.
    list_changed: RefCell<Vec<ListListener>>,
    session_replaced: RefCell<Vec<SessionListener>>,
    shutdown: RefCell<Vec<ShutdownListener>>,
}

type ListListener = Rc<dyn Fn()>;
type SessionListener = Rc<dyn Fn(u32)>;
type ShutdownListener = Rc<dyn Fn()>;

impl AccountManager {
    pub fn new(credentials: ApiCredentials, data_dir: PathBuf) -> Rc<AccountManager> {
        std::fs::create_dir_all(&data_dir).ok();
        Rc::new(AccountManager {
            credentials,
            registry: RefCell::new(Registry::load(&data_dir)),
            data_dir,
            sessions: RefCell::new(HashMap::new()),
            closing: RefCell::new(HashSet::new()),
            started: Cell::new(false),
            shutting_down: Cell::new(false),
            list_changed: RefCell::new(Vec::new()),
            session_replaced: RefCell::new(Vec::new()),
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
        if !self.started.replace(false) {
            return;
        }
        let closes: Vec<_> = self
            .sessions
            .borrow()
            .values()
            .map(|session| session.close())
            .collect();
        tg_core::runtime().block_on(async move {
            for close in closes {
                close.await;
            }
        });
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
    /// only for an id that is not registered, so a stale menu entry cannot
    /// resurrect a removed account.
    pub fn session(self: &Rc<Self>, id: u32) -> Option<Arc<Session>> {
        // A stale menu entry must not resurrect a removed account.
        self.registry.borrow().get(id)?;
        if let Some(session) = self.sessions.borrow().get(&id) {
            return Some(Arc::clone(session));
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

    /// Adds an empty account slot and returns its id, or `None` at the cap.
    pub fn add(self: &Rc<Self>) -> Option<u32> {
        let record = self.registry.borrow_mut().add()?;
        self.notify_list();
        Some(record.id)
    }

    /// Forgets an account: closes its client, deletes its database, and
    /// hands activity to whatever remains. Returns the id now active.
    ///
    /// The order matters — TDLib holds the database open, so the directory
    /// can only go once the client has reported `Closed`.
    pub async fn remove(self: Rc<Self>, id: u32) -> Option<u32> {
        if self.registry.borrow().len() <= 1 {
            return None;
        }
        self.closing.borrow_mut().insert(id);
        let session = self.sessions.borrow_mut().remove(&id);
        if let Some(session) = session {
            session.close().await;
        }
        let next = self.registry.borrow_mut().remove(id);
        if let Some(next) = next {
            self.registry.borrow().delete_directory(id);
            self.closing.borrow_mut().remove(&id);
            self.notify_list();
            return Some(next);
        }
        self.closing.borrow_mut().remove(&id);
        None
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

    /// Registers UI/native cleanup which must run before account clients are
    /// closed. Weak captures are expected so the manager does not own shells.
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

    /// A signed-out account is forgotten — unless it is the last one, which
    /// keeps its slot and gets a fresh client so the sign-in screen works
    /// again without restarting the app.
    fn handle_signed_out(self: &Rc<Self>, id: u32) {
        if self.registry.borrow().len() > 1 {
            // The session stays in the map so `remove` can retire its client
            // properly: it is already closed, so `close` only drops the update
            // route, but leaving that route registered leaks it for the life
            // of the process.
            let manager = Rc::clone(self);
            glib::spawn_future_local(async move {
                manager.remove(id).await;
            });
            return;
        }
        // TDLib deletes the database on log out and the client is spent;
        // a new one starts the authorization state machine over.
        if let Some(spent) = self.sessions.borrow_mut().remove(&id) {
            glib::spawn_future_local(async move { spent.close().await });
        }
        self.registry.borrow_mut().clear_identity(id);
        let directory = self.registry.borrow().directory_for(id);
        let session = Session::start(&self.credentials, directory);
        self.sessions.borrow_mut().insert(id, Arc::clone(&session));
        self.watch(id, &session);
        self.notify_list();
        self.notify_session_replaced(id);
    }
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
