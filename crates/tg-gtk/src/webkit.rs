//! Optional WebKitGTK 6.0, loaded at run time.
//!
//! Lingram must start, and every other feature work, on a machine without a
//! web engine, so WebKit is opened with `dlopen` the first time a page is
//! needed, as libmpv is. Only a handful of C functions are resolved; the rest
//! of the API is reached through GObject itself — the web view is an
//! ordinary `GtkWidget` subclass, its settings are properties and its events
//! are signals — so no binding crate and no build-time dependency is needed.
//!
//! Every window gets a web view of its own with an ephemeral network session
//! (nothing it stores outlives the window), settings hardened for what it
//! shows (`tg_core::web::Hardening`), TLS errors refused, every permission
//! request denied, no downloads (every download the engine starts is
//! cancelled before it chooses a file, whatever started it), no file
//! chooser, no notifications, no full screen and no pop-up windows. Navigation is decided by
//! `tg_core::web::decide_navigation` through [`NavigationHandler`].
//!
//! Nothing here runs off the GTK main thread, and no Rust function is handed
//! to C as a raw callback: every signal goes through glib's closures.

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use glib::translate::{from_glib, from_glib_full, IntoGlib, ToGlibPtr};
use gtk::prelude::*;
use tg_core::web::{Hardening, BRIDGE_HANDLER, BRIDGE_WORLD, PAGE_SHIM, WORLD_RELAY};

type GType = glib::ffi::GType;
type Gboolean = glib::ffi::gboolean;
type Ptr = *mut c_void;

const POLICY_NAVIGATION_ACTION: c_int = 0;
const POLICY_NEW_WINDOW_ACTION: c_int = 1;
const POLICY_RESPONSE: c_int = 2;

const LOAD_STARTED: c_int = 0;
const LOAD_COMMITTED: c_int = 2;
const LOAD_FINISHED: c_int = 3;

const INJECT_TOP_FRAME: c_int = 1;
const INJECT_AT_DOCUMENT_START: c_int = 0;

const TLS_ERRORS_POLICY_FAIL: c_int = 1;

/// `WEBKIT_NETWORK_ERROR_CANCELLED` and
/// `WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED_BY_POLICY_CHANGE`: a load
/// stopped on purpose, by a new navigation, `stop()` or a refused response.
const NETWORK_ERROR_CANCELLED: c_int = 302;
const POLICY_ERROR_FRAME_LOAD_INTERRUPTED: c_int = 102;

const SCRIPT_DIALOG_ALERT: c_int = 0;
const SCRIPT_DIALOG_CONFIRM: c_int = 1;
const SCRIPT_DIALOG_PROMPT: c_int = 2;
const SCRIPT_DIALOG_BEFORE_UNLOAD_CONFIRM: c_int = 3;

/// The WebKitGTK 6.0 functions used here, by their C signatures
/// (`webkit/*.h` and `jsc/JSCValue.h` of WebKitGTK 2.54).
struct Api {
    web_view_get_type: unsafe extern "C" fn() -> GType,
    network_session_new_ephemeral: unsafe extern "C" fn() -> Ptr,
    network_session_set_tls_errors_policy: unsafe extern "C" fn(Ptr, c_int),
    settings_new: unsafe extern "C" fn() -> Ptr,
    get_major_version: unsafe extern "C" fn() -> std::ffi::c_uint,
    get_minor_version: unsafe extern "C" fn() -> std::ffi::c_uint,
    user_content_manager_new: unsafe extern "C" fn() -> Ptr,
    user_content_manager_register_script_message_handler:
        unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> Gboolean,
    user_content_manager_add_script: unsafe extern "C" fn(Ptr, Ptr),
    user_script_new: unsafe extern "C" fn(
        *const c_char,
        c_int,
        c_int,
        *const *const c_char,
        *const *const c_char,
    ) -> Ptr,
    user_script_new_for_world: unsafe extern "C" fn(
        *const c_char,
        c_int,
        c_int,
        *const c_char,
        *const *const c_char,
        *const *const c_char,
    ) -> Ptr,
    user_script_unref: unsafe extern "C" fn(Ptr),
    web_view_load_uri: unsafe extern "C" fn(Ptr, *const c_char),
    web_view_load_html: unsafe extern "C" fn(Ptr, *const c_char, *const c_char),
    #[allow(clippy::type_complexity)]
    web_view_evaluate_javascript: unsafe extern "C" fn(
        Ptr,
        *const c_char,
        isize,
        *const c_char,
        *const c_char,
        Ptr,
        Option<unsafe extern "C" fn(Ptr, Ptr, Ptr)>,
        Ptr,
    ),
    web_view_get_uri: unsafe extern "C" fn(Ptr) -> *const c_char,
    web_view_get_title: unsafe extern "C" fn(Ptr) -> *const c_char,
    web_view_go_back: unsafe extern "C" fn(Ptr),
    web_view_can_go_back: unsafe extern "C" fn(Ptr) -> Gboolean,
    web_view_reload: unsafe extern "C" fn(Ptr),
    web_view_stop_loading: unsafe extern "C" fn(Ptr),
    policy_decision_ignore: unsafe extern "C" fn(Ptr),
    policy_decision_use: unsafe extern "C" fn(Ptr),
    navigation_policy_decision_get_navigation_action: unsafe extern "C" fn(Ptr) -> Ptr,
    navigation_action_get_request: unsafe extern "C" fn(Ptr) -> Ptr,
    navigation_action_is_user_gesture: unsafe extern "C" fn(Ptr) -> Gboolean,
    uri_request_get_uri: unsafe extern "C" fn(Ptr) -> *const c_char,
    response_policy_decision_is_mime_type_supported: unsafe extern "C" fn(Ptr) -> Gboolean,
    response_policy_decision_is_main_frame_main_resource: unsafe extern "C" fn(Ptr) -> Gboolean,
    response_policy_decision_get_response: unsafe extern "C" fn(Ptr) -> Ptr,
    uri_response_get_uri: unsafe extern "C" fn(Ptr) -> *const c_char,
    download_cancel: unsafe extern "C" fn(Ptr),
    network_error_quark: unsafe extern "C" fn() -> glib::ffi::GQuark,
    policy_error_quark: unsafe extern "C" fn() -> glib::ffi::GQuark,
    permission_request_deny: unsafe extern "C" fn(Ptr),
    file_chooser_request_cancel: unsafe extern "C" fn(Ptr),
    script_dialog_get_message: unsafe extern "C" fn(Ptr) -> *const c_char,
    script_dialog_get_dialog_type: unsafe extern "C" fn(Ptr) -> c_int,
    script_dialog_confirm_set_confirmed: unsafe extern "C" fn(Ptr, Gboolean),
    script_dialog_prompt_get_default_text: unsafe extern "C" fn(Ptr) -> *const c_char,
    script_dialog_prompt_set_text: unsafe extern "C" fn(Ptr, *const c_char),
    script_dialog_close: unsafe extern "C" fn(Ptr),
    script_dialog_ref: unsafe extern "C" fn(Ptr) -> Ptr,
    script_dialog_unref: unsafe extern "C" fn(Ptr),
    jsc_value_to_string: unsafe extern "C" fn(Ptr) -> *mut c_char,
}

// SAFETY: the table holds function pointers only, every one of which is
// called on the GTK main thread; the library is never unloaded.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

const NO_DL_DETAIL: &str = "the dynamic loader gave no detail";

impl Api {
    /// Loaded once and kept: unloading a library that registered GTK types
    /// and runs helper processes is not something it supports. A failure is
    /// not kept, so installing WebKitGTK while Lingram runs is enough: the
    /// next page tries again.
    fn shared() -> Result<&'static Api, String> {
        static API: OnceLock<Api> = OnceLock::new();
        if let Some(api) = API.get() {
            return Ok(api);
        }
        let api = Api::load()?;
        Ok(API.get_or_init(|| api))
    }

    fn load() -> Result<Api, String> {
        let handle = open_first(&library_candidates())?;
        // SAFETY: `handle` is a live `dlopen` handle that is never closed.
        // Every field's type is the C signature of the function it names in
        // WebKitGTK 6.0's headers. `jsc_value_to_string` lives in
        // JavaScriptCore, which WebKit links: `dlsym` on WebKit's handle
        // searches its dependencies too.
        let api = unsafe {
            macro_rules! sym {
                ($name:literal) => {
                    crate::ffi::symbol(handle, concat!($name, "\0").as_bytes(), NO_DL_DETAIL)?
                };
            }
            Api {
                web_view_get_type: sym!("webkit_web_view_get_type"),
                network_session_new_ephemeral: sym!("webkit_network_session_new_ephemeral"),
                network_session_set_tls_errors_policy: sym!(
                    "webkit_network_session_set_tls_errors_policy"
                ),
                settings_new: sym!("webkit_settings_new"),
                get_major_version: sym!("webkit_get_major_version"),
                get_minor_version: sym!("webkit_get_minor_version"),
                user_content_manager_new: sym!("webkit_user_content_manager_new"),
                user_content_manager_register_script_message_handler: sym!(
                    "webkit_user_content_manager_register_script_message_handler"
                ),
                user_content_manager_add_script: sym!("webkit_user_content_manager_add_script"),
                user_script_new: sym!("webkit_user_script_new"),
                user_script_new_for_world: sym!("webkit_user_script_new_for_world"),
                user_script_unref: sym!("webkit_user_script_unref"),
                web_view_load_uri: sym!("webkit_web_view_load_uri"),
                web_view_load_html: sym!("webkit_web_view_load_html"),
                web_view_evaluate_javascript: sym!("webkit_web_view_evaluate_javascript"),
                web_view_get_uri: sym!("webkit_web_view_get_uri"),
                web_view_get_title: sym!("webkit_web_view_get_title"),
                web_view_go_back: sym!("webkit_web_view_go_back"),
                web_view_can_go_back: sym!("webkit_web_view_can_go_back"),
                web_view_reload: sym!("webkit_web_view_reload"),
                web_view_stop_loading: sym!("webkit_web_view_stop_loading"),
                policy_decision_ignore: sym!("webkit_policy_decision_ignore"),
                policy_decision_use: sym!("webkit_policy_decision_use"),
                navigation_policy_decision_get_navigation_action: sym!(
                    "webkit_navigation_policy_decision_get_navigation_action"
                ),
                navigation_action_get_request: sym!("webkit_navigation_action_get_request"),
                navigation_action_is_user_gesture: sym!("webkit_navigation_action_is_user_gesture"),
                uri_request_get_uri: sym!("webkit_uri_request_get_uri"),
                response_policy_decision_is_mime_type_supported: sym!(
                    "webkit_response_policy_decision_is_mime_type_supported"
                ),
                response_policy_decision_is_main_frame_main_resource: sym!(
                    "webkit_response_policy_decision_is_main_frame_main_resource"
                ),
                response_policy_decision_get_response: sym!(
                    "webkit_response_policy_decision_get_response"
                ),
                uri_response_get_uri: sym!("webkit_uri_response_get_uri"),
                download_cancel: sym!("webkit_download_cancel"),
                network_error_quark: sym!("webkit_network_error_quark"),
                policy_error_quark: sym!("webkit_policy_error_quark"),
                permission_request_deny: sym!("webkit_permission_request_deny"),
                file_chooser_request_cancel: sym!("webkit_file_chooser_request_cancel"),
                script_dialog_get_message: sym!("webkit_script_dialog_get_message"),
                script_dialog_get_dialog_type: sym!("webkit_script_dialog_get_dialog_type"),
                script_dialog_confirm_set_confirmed: sym!(
                    "webkit_script_dialog_confirm_set_confirmed"
                ),
                script_dialog_prompt_get_default_text: sym!(
                    "webkit_script_dialog_prompt_get_default_text"
                ),
                script_dialog_prompt_set_text: sym!("webkit_script_dialog_prompt_set_text"),
                script_dialog_close: sym!("webkit_script_dialog_close"),
                script_dialog_ref: sym!("webkit_script_dialog_ref"),
                script_dialog_unref: sym!("webkit_script_dialog_unref"),
                jsc_value_to_string: sym!("jsc_value_to_string"),
            }
        };
        Ok(api)
    }
}

fn library_candidates() -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::env::var_os("LINGRAM_WEBKIT_LIB")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    candidates.push(PathBuf::from("libwebkitgtk-6.0.so.4"));
    candidates
}

fn open_first(candidates: &[PathBuf]) -> Result<Ptr, String> {
    let mut errors = Vec::new();
    for path in candidates {
        let Ok(path_c) = CString::new(path.as_os_str().as_bytes()) else {
            continue;
        };
        // SAFETY: a NUL-terminated path; `dlerror` is read on this thread
        // right after the call, with no other `dl*` call in between.
        unsafe {
            libc::dlerror();
            let handle = libc::dlopen(path_c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !handle.is_null() {
                return Ok(handle);
            }
            errors.push(format!(
                "{}: {}",
                path.display(),
                crate::ffi::dl_error(NO_DL_DETAIL)
            ));
        }
    }
    Err(errors.join("; "))
}

/// One navigation a page is about to make.
pub(crate) struct NavigationRequest {
    pub uri: String,
    pub user_gesture: bool,
    /// The page asked for a window of its own (a `target="_blank"` link,
    /// `window.open`). It is never given one.
    pub new_window: bool,
}

/// Answers whether a navigation may go ahead in the view.
pub(crate) type NavigationHandler = Rc<dyn Fn(&NavigationRequest) -> bool>;

/// Answers whether the top document's response, from the address given,
/// may be shown. The one decision that knows it is about the top document.
pub(crate) type MainResponseHandler = Rc<dyn Fn(&str) -> bool>;

/// Why a view could not be made.
#[derive(Debug)]
pub(crate) enum WebViewError {
    /// WebKitGTK 6.0 could not be loaded.
    Unavailable(String),
    /// It loaded, but the view could not be set up.
    Failed(String),
}

/// A script dialog the page opened (`alert`, `confirm`, `prompt`,
/// "leave this page?"). The handler answers it later through
/// [`ScriptDialog::answer`]; until then the page waits.
pub(crate) struct ScriptDialog {
    api: &'static Api,
    dialog: Ptr,
    pub kind: ScriptDialogKind,
    pub message: String,
    pub default_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptDialogKind {
    Alert,
    Confirm,
    Prompt,
    LeavePage,
}

impl ScriptDialog {
    /// `accepted` is OK for a confirm or a prompt (with `text`), or leave
    /// for the leave-page question; an alert has only one answer.
    pub fn answer(self, accepted: bool, text: Option<&str>) {
        // SAFETY: `dialog` holds the reference taken when this was built,
        // released here exactly once (`self` is consumed).
        unsafe {
            match self.kind {
                ScriptDialogKind::Confirm | ScriptDialogKind::LeavePage => {
                    (self.api.script_dialog_confirm_set_confirmed)(
                        self.dialog,
                        accepted.into_glib(),
                    );
                }
                ScriptDialogKind::Prompt if accepted => {
                    let text =
                        CString::new(text.unwrap_or("").replace('\0', "")).unwrap_or_default();
                    (self.api.script_dialog_prompt_set_text)(self.dialog, text.as_ptr());
                }
                ScriptDialogKind::Prompt | ScriptDialogKind::Alert => {}
            }
            (self.api.script_dialog_close)(self.dialog);
            (self.api.script_dialog_unref)(self.dialog);
        }
        std::mem::forget(self);
    }
}

impl Drop for ScriptDialog {
    /// A dialog dropped unanswered is dismissed, so the page never waits on
    /// a question nobody will answer.
    fn drop(&mut self) {
        // SAFETY: as in `answer`, which forgets `self` instead of dropping.
        unsafe {
            (self.api.script_dialog_close)(self.dialog);
            (self.api.script_dialog_unref)(self.dialog);
        }
    }
}

/// What the view reports as it loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoadEvent {
    Started,
    /// The page's first bytes arrived from `uri`.
    Committed(String),
    Finished,
    Failed {
        uri: String,
        message: String,
    },
    /// The certificate was not trusted; nothing was loaded.
    CertificateRefused {
        uri: String,
    },
    /// The page's own load turned out to be a file to download, which a web
    /// window never does; the page stays as it was.
    DownloadRefused,
    /// The page started a download some other way (a `download` link, the
    /// context menu); it was cancelled before anything was written.
    DownloadCancelled,
    /// The page's process ended (a crash, or too much memory).
    Crashed,
}

/// Everything a view tells its window, set once before the first load.
#[derive(Default)]
pub(crate) struct Handlers {
    pub navigation: Option<NavigationHandler>,
    pub main_response: Option<MainResponseHandler>,
    pub load: Option<Rc<dyn Fn(LoadEvent)>>,
    /// The view's address changed, including moves inside the page
    /// (`history.pushState`, `#fragment`) that load nothing.
    pub uri_changed: Option<Rc<dyn Fn()>>,
    pub title: Option<Rc<dyn Fn(String)>>,
    pub bridge: Option<Rc<dyn Fn(String)>>,
    pub script_dialog: Option<Rc<dyn Fn(ScriptDialog)>>,
    /// `window.close()` from the page.
    pub close: Option<Rc<dyn Fn()>>,
}

/// A hardened web view.
#[derive(Clone)]
pub(crate) struct WebView {
    api: &'static Api,
    object: glib::Object,
    pub widget: gtk::Widget,
    handlers: Rc<RefCell<Handlers>>,
}

impl WebView {
    /// A view with `hardening`, the Telegram bridge if it asks for one, and
    /// `content_security_policy` applied to every document it loads.
    pub fn new(
        hardening: Hardening,
        content_security_policy: Option<&str>,
    ) -> Result<WebView, WebViewError> {
        let api = Api::shared().map_err(WebViewError::Unavailable)?;
        // SAFETY: each constructor returns a new full reference, adopted by
        // `from_glib_full`; the pointers are GObjects of the types named.
        let (session, settings, manager) = unsafe {
            let session: glib::Object = from_glib_full(
                (api.network_session_new_ephemeral)() as *mut glib::gobject_ffi::GObject
            );
            (api.network_session_set_tls_errors_policy)(
                session.as_ptr() as Ptr,
                TLS_ERRORS_POLICY_FAIL,
            );
            let settings: glib::Object =
                from_glib_full((api.settings_new)() as *mut glib::gobject_ffi::GObject);
            let manager: glib::Object =
                from_glib_full((api.user_content_manager_new)() as *mut glib::gobject_ffi::GObject);
            (session, settings, manager)
        };
        // SAFETY: plain version reads.
        let version = unsafe { ((api.get_major_version)(), (api.get_minor_version)()) };
        harden(&settings, hardening, version);
        if hardening.bridge {
            install_bridge(api, &manager).map_err(WebViewError::Failed)?;
        }
        // SAFETY: registers the type if WebKit has not yet; returns its id.
        let view_type: glib::Type = unsafe { from_glib((api.web_view_get_type)()) };
        let mut builder = glib::Object::builder_with_type(view_type)
            .property("network-session", &session)
            .property("user-content-manager", &manager)
            .property("settings", &settings);
        if let Some(policy) = content_security_policy {
            builder = builder.property("default-content-security-policy", policy);
        }
        let object = builder.build();
        let widget = object
            .clone()
            .downcast::<gtk::Widget>()
            .map_err(|_| WebViewError::Failed("the web view is not a GTK widget".to_owned()))?;
        widget.set_vexpand(true);
        widget.set_hexpand(true);
        let view = WebView {
            api,
            object,
            widget,
            handlers: Rc::new(RefCell::new(Handlers::default())),
        };
        view.wire_signals(&manager);
        view.refuse_downloads(&session);
        Ok(view)
    }

    /// The engine's own view object, for the tests that reach past this
    /// wrapper.
    #[cfg(test)]
    pub(crate) fn object(&self) -> &glib::Object {
        &self.object
    }

    pub fn set_handlers(&self, handlers: Handlers) {
        *self.handlers.borrow_mut() = handlers;
    }

    fn ptr(&self) -> Ptr {
        self.object.as_ptr() as Ptr
    }

    pub fn load_uri(&self, uri: &str) {
        let Ok(uri) = CString::new(uri) else { return };
        // SAFETY: a live view and a NUL-terminated string kept across the call.
        unsafe { (self.api.web_view_load_uri)(self.ptr(), uri.as_ptr()) };
    }

    /// Loads Lingram's own HTML. `base_uri` only resolves relative
    /// addresses; it grants the document nothing.
    pub fn load_html(&self, html: &str, base_uri: &str) {
        let (Ok(html), Ok(base)) = (CString::new(html.replace('\0', "")), CString::new(base_uri))
        else {
            return;
        };
        // SAFETY: as in `load_uri`.
        unsafe { (self.api.web_view_load_html)(self.ptr(), html.as_ptr(), base.as_ptr()) };
    }

    /// Runs `script` in Lingram's bridge world, where no page script runs,
    /// ignoring its result. WebKit runs it as if the user had just acted,
    /// which is why nothing Lingram evaluates runs in the page's world: an
    /// answer reaches the page through the relay, outside that activation
    /// (`tg_core::web::receive_event_script`).
    pub fn run_bridge_script(&self, script: &str) {
        self.evaluate(Some(BRIDGE_WORLD), script);
    }

    /// Runs `script` in the page's own world, as if the user had just acted:
    /// the tests' stand-in for a click.
    #[cfg(test)]
    pub fn run_script(&self, script: &str) {
        self.evaluate(None, script);
    }

    fn evaluate(&self, world: Option<&str>, script: &str) {
        let Ok(script) = CString::new(script) else {
            return;
        };
        let world = world.and_then(|world| CString::new(world).ok());
        // SAFETY: a live view; `-1` means the script is NUL-terminated; the
        // world is null (the page's) or a NUL-terminated name kept across
        // the call; no source URI, no cancellable, no callback.
        unsafe {
            (self.api.web_view_evaluate_javascript)(
                self.ptr(),
                script.as_ptr(),
                -1,
                world
                    .as_ref()
                    .map_or(std::ptr::null(), |world| world.as_ptr()),
                std::ptr::null(),
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
            );
        }
    }

    /// The view's active address. Never used to decide where a message came
    /// from, or which document is shown: while a page loads, it is already
    /// the address being loaded.
    #[cfg(test)]
    pub fn uri(&self) -> String {
        // SAFETY: a live view; the string is owned by the view, copied here.
        unsafe { owned((self.api.web_view_get_uri)(self.ptr())) }
    }

    pub fn can_go_back(&self) -> bool {
        // SAFETY: a live view.
        unsafe { (self.api.web_view_can_go_back)(self.ptr()) != 0 }
    }

    pub fn go_back(&self) {
        // SAFETY: a live view.
        unsafe { (self.api.web_view_go_back)(self.ptr()) };
    }

    pub fn reload(&self) {
        // SAFETY: a live view.
        unsafe { (self.api.web_view_reload)(self.ptr()) };
    }

    pub fn stop(&self) {
        // SAFETY: a live view.
        unsafe { (self.api.web_view_stop_loading)(self.ptr()) };
    }

    fn wire_signals(&self, manager: &glib::Object) {
        let api = self.api;
        let handlers = Rc::downgrade(&self.handlers);

        self.object.connect_local("decide-policy", false, {
            let handlers = handlers.clone();
            move |values| {
                let decision = values.get(1)?.get::<glib::Object>().ok()?;
                // SAFETY: the third argument is a `WebKitPolicyDecisionType`.
                let kind =
                    unsafe { glib::gobject_ffi::g_value_get_enum(values[2].to_glib_none().0) };
                let decision_ptr = decision.as_ptr() as Ptr;
                let handlers = handlers.upgrade();
                // SAFETY: `decision_ptr` is the live decision of this
                // emission; for the two navigation kinds it is a
                // `WebKitNavigationPolicyDecision`, for a response a
                // `WebKitResponsePolicyDecision`. Strings are copied.
                let allowed = unsafe {
                    match kind {
                        POLICY_NAVIGATION_ACTION | POLICY_NEW_WINDOW_ACTION => {
                            let action = (api.navigation_policy_decision_get_navigation_action)(
                                decision_ptr,
                            );
                            let request = (api.navigation_action_get_request)(action);
                            let navigation = NavigationRequest {
                                uri: owned((api.uri_request_get_uri)(request)),
                                user_gesture: (api.navigation_action_is_user_gesture)(action) != 0,
                                new_window: kind == POLICY_NEW_WINDOW_ACTION,
                            };
                            let handler = handlers.and_then(|h| h.borrow().navigation.clone());
                            // A new window is never opened: the handler may
                            // load its address here instead, or hand it out.
                            let allowed = handler.is_some_and(|handler| handler(&navigation));
                            allowed && kind == POLICY_NAVIGATION_ACTION
                        }
                        POLICY_RESPONSE => {
                            let main = (api.response_policy_decision_is_main_frame_main_resource)(
                                decision_ptr,
                            ) != 0;
                            let supported =
                                (api.response_policy_decision_is_mime_type_supported)(decision_ptr)
                                    != 0;
                            if !supported {
                                if main {
                                    emit_load(&handlers, LoadEvent::DownloadRefused);
                                }
                                false
                            } else if main {
                                let response =
                                    (api.response_policy_decision_get_response)(decision_ptr);
                                let uri = if response.is_null() {
                                    String::new()
                                } else {
                                    owned((api.uri_response_get_uri)(response))
                                };
                                let handler =
                                    handlers.and_then(|h| h.borrow().main_response.clone());
                                handler.is_none_or(|handler| handler(&uri))
                            } else {
                                true
                            }
                        }
                        _ => false,
                    }
                };
                // SAFETY: the decision is answered once, here.
                unsafe {
                    if allowed {
                        (api.policy_decision_use)(decision_ptr);
                    } else {
                        (api.policy_decision_ignore)(decision_ptr);
                    }
                }
                Some(true.to_value())
            }
        });

        self.object.connect_local("load-changed", false, {
            let handlers = handlers.clone();
            let view = self.object.downgrade();
            move |values| {
                // SAFETY: the argument is a `WebKitLoadEvent`.
                let event =
                    unsafe { glib::gobject_ffi::g_value_get_enum(values[1].to_glib_none().0) };
                let event = match event {
                    LOAD_STARTED => LoadEvent::Started,
                    LOAD_COMMITTED => {
                        let uri = view
                            .upgrade()
                            // SAFETY: a live view; the string is copied.
                            .map(|view| unsafe {
                                owned((api.web_view_get_uri)(view.as_ptr() as Ptr))
                            })
                            .unwrap_or_default();
                        LoadEvent::Committed(uri)
                    }
                    LOAD_FINISHED => LoadEvent::Finished,
                    _ => return None,
                };
                emit_load(&handlers.upgrade(), event);
                None
            }
        });

        self.object.connect_local("load-failed", false, {
            let handlers = handlers.clone();
            move |values| {
                let uri = values
                    .get(2)?
                    .get::<Option<String>>()
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let error = values
                    .get(3)
                    .and_then(|value| value.get::<glib::Error>().ok());
                // A load stopped on purpose — a new navigation, `stop()`, a
                // refused response — is not a failure. Told apart by the
                // error's domain and code: its message is translated.
                let deliberate = error.as_ref().is_some_and(|error| {
                    // SAFETY: a live `GError` of this emission, read only.
                    let (domain, code) = unsafe {
                        let raw: *const glib::ffi::GError = error.to_glib_none().0;
                        ((*raw).domain, (*raw).code)
                    };
                    // SAFETY: plain quark lookups.
                    let (network, policy) =
                        unsafe { ((api.network_error_quark)(), (api.policy_error_quark)()) };
                    (domain == network && code == NETWORK_ERROR_CANCELLED)
                        || (domain == policy && code == POLICY_ERROR_FRAME_LOAD_INTERRUPTED)
                });
                if !deliberate {
                    let message = error
                        .map(|error| error.message().to_owned())
                        .unwrap_or_default();
                    emit_load(&handlers.upgrade(), LoadEvent::Failed { uri, message });
                }
                // Handled: WebKit's own error page is not loaded over the
                // page; the window's status line says what happened.
                Some(true.to_value())
            }
        });

        self.object
            .connect_local("load-failed-with-tls-errors", false, {
                let handlers = handlers.clone();
                move |values| {
                    let uri = values
                        .get(1)?
                        .get::<Option<String>>()
                        .ok()
                        .flatten()
                        .unwrap_or_default();
                    emit_load(&handlers.upgrade(), LoadEvent::CertificateRefused { uri });
                    // Handled: no certificate exception is ever offered.
                    Some(true.to_value())
                }
            });

        // Never a second window: WebKit opens none when this answers null.
        self.object
            .connect_local("create", false, |_| Some(None::<gtk::Widget>.to_value()));

        self.object
            .connect_local("permission-request", false, move |values| {
                if let Some(request) = values.get(1).and_then(|v| v.get::<glib::Object>().ok()) {
                    // SAFETY: a live `WebKitPermissionRequest` of this emission.
                    unsafe { (api.permission_request_deny)(request.as_ptr() as Ptr) };
                }
                Some(true.to_value())
            });

        self.object
            .connect_local("run-file-chooser", false, move |values| {
                if let Some(request) = values.get(1).and_then(|v| v.get::<glib::Object>().ok()) {
                    // SAFETY: a live `WebKitFileChooserRequest` of this emission.
                    unsafe { (api.file_chooser_request_cancel)(request.as_ptr() as Ptr) };
                }
                Some(true.to_value())
            });

        self.object
            .connect_local("show-notification", false, |_| Some(true.to_value()));
        self.object
            .connect_local("enter-fullscreen", false, |_| Some(true.to_value()));

        self.object.connect_local("web-process-terminated", false, {
            let handlers = handlers.clone();
            move |_| {
                emit_load(&handlers.upgrade(), LoadEvent::Crashed);
                None
            }
        });

        self.object.connect_local("close", false, {
            let handlers = handlers.clone();
            move |_| {
                let handler = handlers.upgrade().and_then(|h| h.borrow().close.clone());
                if let Some(handler) = handler {
                    handler();
                }
                None
            }
        });

        self.object.connect_local("script-dialog", false, {
            let handlers = handlers.clone();
            move |values| {
                // SAFETY: the argument is a boxed `WebKitScriptDialog`, valid
                // for this emission; a reference is taken to keep it past it.
                let dialog =
                    unsafe { glib::gobject_ffi::g_value_get_boxed(values[1].to_glib_none().0) };
                if dialog.is_null() {
                    return Some(false.to_value());
                }
                let handler = handlers
                    .upgrade()
                    .and_then(|h| h.borrow().script_dialog.clone());
                let Some(handler) = handler else {
                    return Some(false.to_value());
                };
                // SAFETY: as above; the strings are copied.
                let dialog = unsafe {
                    let dialog = (api.script_dialog_ref)(dialog as Ptr);
                    let kind = match (api.script_dialog_get_dialog_type)(dialog) {
                        SCRIPT_DIALOG_ALERT => ScriptDialogKind::Alert,
                        SCRIPT_DIALOG_CONFIRM => ScriptDialogKind::Confirm,
                        SCRIPT_DIALOG_PROMPT => ScriptDialogKind::Prompt,
                        SCRIPT_DIALOG_BEFORE_UNLOAD_CONFIRM => ScriptDialogKind::LeavePage,
                        _ => ScriptDialogKind::Alert,
                    };
                    let default_text = if kind == ScriptDialogKind::Prompt {
                        owned((api.script_dialog_prompt_get_default_text)(dialog))
                    } else {
                        String::new()
                    };
                    ScriptDialog {
                        api,
                        dialog,
                        kind,
                        message: owned((api.script_dialog_get_message)(dialog)),
                        default_text,
                    }
                };
                handler(dialog);
                Some(true.to_value())
            }
        });

        self.object.connect_notify_local(Some("uri"), {
            let handlers = handlers.clone();
            move |_, _| {
                let handler = handlers
                    .upgrade()
                    .and_then(|h| h.borrow().uri_changed.clone());
                if let Some(handler) = handler {
                    handler();
                }
            }
        });

        self.object.connect_notify_local(Some("title"), {
            let handlers = handlers.clone();
            move |object, _| {
                // SAFETY: a live view; the string is copied.
                let title = unsafe { owned((api.web_view_get_title)(object.as_ptr() as Ptr)) };
                let handler = handlers.upgrade().and_then(|h| h.borrow().title.clone());
                if let Some(handler) = handler {
                    handler(title);
                }
            }
        });

        let detailed = format!("script-message-received::{BRIDGE_HANDLER}");
        manager.connect_local(&detailed, false, move |values| {
            let value = values.get(1)?.get::<glib::Object>().ok()?;
            // SAFETY: a live `JSCValue`; the returned string is newly
            // allocated, copied and freed here.
            let text = unsafe {
                let raw = (api.jsc_value_to_string)(value.as_ptr() as Ptr);
                if raw.is_null() {
                    return None;
                }
                let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
                glib::ffi::g_free(raw as glib::ffi::gpointer);
                text
            };
            let handler = handlers.upgrade().and_then(|h| h.borrow().bridge.clone());
            if let Some(handler) = handler {
                handler(text);
            }
            None
        });
    }
}

impl WebView {
    /// Every download the session starts is cancelled at once, before it
    /// asks for a destination, so nothing is written: a `download` link, the
    /// context menu's download items and a response turned into a download
    /// all end here.
    fn refuse_downloads(&self, session: &glib::Object) {
        let api = self.api;
        let handlers = Rc::downgrade(&self.handlers);
        session.connect_local("download-started", false, move |values| {
            if let Some(download) = values.get(1).and_then(|v| v.get::<glib::Object>().ok()) {
                // SAFETY: a live `WebKitDownload` of this emission.
                unsafe { (api.download_cancel)(download.as_ptr() as Ptr) };
                emit_load(&handlers.upgrade(), LoadEvent::DownloadCancelled);
            }
            None
        });
    }
}

fn emit_load(handlers: &Option<Rc<RefCell<Handlers>>>, event: LoadEvent) {
    let handler = handlers.as_ref().and_then(|h| h.borrow().load.clone());
    if let Some(handler) = handler {
        handler(event);
    }
}

/// Settings WebKit has retired, with the release that retired each: from
/// then on it does nothing, and writing it (or reading it) prints a warning.
/// Hyperlink auditing is always on from 2.50; what a `ping` link sends, a page
/// that runs script can send anyway, and Lingram's own article has none.
const RETIRED_SETTINGS: [(&str, (u32, u32)); 3] = [
    ("enable-offline-web-application-cache", (2, 44)),
    ("enable-dns-prefetching", (2, 48)),
    ("enable-hyperlink-auditing", (2, 50)),
];

/// Settings for what the window shows, against WebKit `version` (major,
/// minor). Every property is checked to exist first, so an older or newer
/// WebKit without one is not a crash; one this version has retired is left
/// alone.
fn harden(settings: &glib::Object, hardening: Hardening, version: (u32, u32)) {
    let set = |name: &str, value: bool| {
        let retired = RETIRED_SETTINGS
            .iter()
            .any(|(retired, since)| *retired == name && version >= *since);
        if !retired
            && settings
                .find_property(name)
                .is_some_and(|spec| spec.value_type() == bool::static_type())
        {
            settings.set_property(name, value);
        }
    };
    set("enable-javascript", hardening.javascript);
    set("enable-javascript-markup", hardening.javascript);
    set("javascript-can-open-windows-automatically", false);
    set("javascript-can-access-clipboard", false);
    set("allow-file-access-from-file-urls", false);
    set("allow-universal-access-from-file-urls", false);
    set("allow-top-navigation-to-data-urls", false);
    set("allow-modal-dialogs", false);
    set("enable-developer-extras", false);
    set("enable-write-console-messages-to-stdout", false);
    set("enable-webgl", hardening.webgl);
    set("enable-webaudio", hardening.media);
    set("enable-media", hardening.media);
    set("enable-mediasource", hardening.media);
    set("enable-media-stream", false);
    set("enable-mock-capture-devices", false);
    set("enable-webrtc", false);
    set("enable-encrypted-media", false);
    set("enable-html5-local-storage", hardening.local_storage);
    set("enable-html5-database", hardening.local_storage);
    set("enable-offline-web-application-cache", false);
    set("enable-hyperlink-auditing", false);
    set("enable-dns-prefetching", false);
    set("enable-fullscreen", false);
    set("enable-page-cache", false);
    set("enable-back-forward-navigation-gestures", false);
    set("media-playback-requires-user-gesture", true);
    // Tab reaches links as well as form fields: the keyboard's way round a
    // page.
    set("enable-tabs-to-links", true);
}

/// The Telegram bridge: the page shim in the page's world and the relay in
/// Lingram's, both top frame only, and the handler in Lingram's world alone.
fn install_bridge(api: &'static Api, manager: &glib::Object) -> Result<(), String> {
    let manager_ptr = manager.as_ptr() as Ptr;
    let handler = CString::new(BRIDGE_HANDLER).expect("no NUL in the handler name");
    let world = CString::new(BRIDGE_WORLD).expect("no NUL in the world name");
    let shim = CString::new(PAGE_SHIM).expect("no NUL in the shim");
    let relay = CString::new(WORLD_RELAY).expect("no NUL in the relay");
    // SAFETY: a live content manager; NUL-terminated strings kept across the
    // calls; each script is unreferenced once the manager holds it.
    unsafe {
        if (api.user_content_manager_register_script_message_handler)(
            manager_ptr,
            handler.as_ptr(),
            world.as_ptr(),
        ) == 0
        {
            return Err("the bridge handler could not be registered".to_owned());
        }
        let page_script = (api.user_script_new)(
            shim.as_ptr(),
            INJECT_TOP_FRAME,
            INJECT_AT_DOCUMENT_START,
            std::ptr::null(),
            std::ptr::null(),
        );
        let world_script = (api.user_script_new_for_world)(
            relay.as_ptr(),
            INJECT_TOP_FRAME,
            INJECT_AT_DOCUMENT_START,
            world.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
        );
        if page_script.is_null() || world_script.is_null() {
            return Err("the bridge scripts could not be created".to_owned());
        }
        (api.user_content_manager_add_script)(manager_ptr, page_script);
        (api.user_content_manager_add_script)(manager_ptr, world_script);
        (api.user_script_unref)(page_script);
        (api.user_script_unref)(world_script);
    }
    Ok(())
}

/// Copies a C string WebKit owns; empty for null.
///
/// # Safety
/// `raw` is null or a NUL-terminated string alive for the call.
unsafe fn owned(raw: *const c_char) -> String {
    if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    }
}

/// A WebKit function the view itself never calls, for the tests that read
/// back what it set. WebKit must already be loaded.
///
/// # Safety
/// The caller casts the pointer to the function's real C signature.
#[cfg(test)]
pub(crate) unsafe fn test_symbol(name: &CStr) -> Ptr {
    let library = c"libwebkitgtk-6.0.so.4";
    let handle = libc::dlopen(library.as_ptr(), libc::RTLD_NOW | libc::RTLD_NOLOAD);
    assert!(!handle.is_null(), "WebKitGTK is not loaded");
    let symbol = libc::dlsym(handle, name.as_ptr());
    assert!(!symbol.is_null(), "no {name:?} in WebKitGTK");
    symbol
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::translate::from_glib_none;
    use tg_core::web::WebPurpose;

    /// Builds a view against the installed engine and reads back what the
    /// hardening set. Needs WebKitGTK 6.0 and a display; nothing is loaded,
    /// so no web process starts.
    #[test]
    #[ignore = "requires WebKitGTK 6.0 and a display"]
    fn a_view_is_built_with_its_hardening() {
        crate::process_globals::with_gtk(view_hardening_reads_back);
    }

    fn view_hardening_reads_back() {
        Api::shared().expect("WebKitGTK loads");
        for purpose in [
            WebPurpose::PaymentForm,
            WebPurpose::MiniApp,
            WebPurpose::InstantView,
        ] {
            let hardening = purpose.hardening();
            let view = WebView::new(hardening, purpose.content_security_policy())
                .expect("a view is built");
            // `settings` is write-only on the view; its getter reads it.
            // SAFETY: the C signature of `webkit_web_view_get_settings`, on a
            // live view; the settings are borrowed, so a reference is taken.
            let settings: glib::Object = unsafe {
                let get: unsafe extern "C" fn(Ptr) -> Ptr =
                    std::mem::transmute(test_symbol(c"webkit_web_view_get_settings"));
                from_glib_none(get(view.ptr()) as *mut glib::gobject_ffi::GObject)
            };
            // SAFETY: plain version reads.
            let version = unsafe {
                (
                    (view.api.get_major_version)(),
                    (view.api.get_minor_version)(),
                )
            };
            for (name, since) in RETIRED_SETTINGS {
                if version < since {
                    assert!(!settings.property::<bool>(name), "{name} is on");
                }
            }
            assert_eq!(
                settings.property::<bool>("enable-javascript"),
                hardening.javascript
            );
            assert!(!settings.property::<bool>("enable-developer-extras"));
            assert!(!settings.property::<bool>("javascript-can-open-windows-automatically"));
            assert!(!settings.property::<bool>("javascript-can-access-clipboard"));
            assert!(!settings.property::<bool>("allow-file-access-from-file-urls"));
            assert!(!settings.property::<bool>("enable-webrtc"));
            assert!(settings.property::<bool>("enable-tabs-to-links"));
            let session = view.object.property::<glib::Object>("network-session");
            assert!(session.property::<bool>("is-ephemeral"));
            if let Some(policy) = purpose.content_security_policy() {
                assert_eq!(
                    view.object
                        .property::<String>("default-content-security-policy"),
                    policy
                );
            }
            assert!(view.uri().is_empty());
            assert!(!view.can_go_back());
            view.run_bridge_script(&tg_core::web::receive_event_script(
                "theme_changed",
                &serde_json::Value::Null,
            ));
        }
    }
}
