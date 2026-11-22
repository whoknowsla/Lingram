//! Optional libmpv playback and GTK4 OpenGL rendering.
//!
//! Lingram must still start on a machine without libmpv, so this module uses
//! libmpv's stable C client API through a small, dynamically loaded function
//! table. No GTK object crosses a thread: libmpv's render callback only flips
//! an atomic flag and the GTK main loop performs every actual draw and event
//! drain.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int, c_uint, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gtk::prelude::*;

use crate::voice::PlayerState;

const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_DOUBLE: c_int = 5;

const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;

const MPV_END_FILE_REASON_EOF: c_int = 0;
const MPV_END_FILE_REASON_STOP: c_int = 2;
const MPV_END_FILE_REASON_QUIT: c_int = 3;
const MPV_END_FILE_REASON_ERROR: c_int = 4;
const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;

/// `GL_FRAMEBUFFER_BINDING`: which framebuffer object draws go to.
const GL_FRAMEBUFFER_BINDING: c_uint = 0x8CA6;

#[repr(C)]
struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvRenderContext {
    _private: [u8; 0],
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
struct MpvRenderParam {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvOpenGlInitParams {
    get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
struct MpvOpenGlFbo {
    fbo: c_int,
    width: c_int,
    height: c_int,
    internal_format: c_int,
}

type ClientApiVersion = unsafe extern "C" fn() -> u64;
type Create = unsafe extern "C" fn() -> *mut MpvHandle;
type Initialize = unsafe extern "C" fn(*mut MpvHandle) -> c_int;
type TerminateDestroy = unsafe extern "C" fn(*mut MpvHandle);
type SetOptionString = unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type SetPropertyString =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type GetProperty = unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type Command = unsafe extern "C" fn(*mut MpvHandle, *const *const c_char) -> c_int;
type WaitEvent = unsafe extern "C" fn(*mut MpvHandle, c_double) -> *mut MpvEvent;
type ErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type RenderContextCreate =
    unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int;
type RenderContextSetUpdateCallback = unsafe extern "C" fn(
    *mut MpvRenderContext,
    Option<unsafe extern "C" fn(*mut c_void)>,
    *mut c_void,
);
type RenderContextUpdate = unsafe extern "C" fn(*mut MpvRenderContext) -> u64;
type RenderContextRender =
    unsafe extern "C" fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
type RenderContextReportSwap = unsafe extern "C" fn(*mut MpvRenderContext);
type RenderContextFree = unsafe extern "C" fn(*mut MpvRenderContext);
type EpoxyGetProcAddress = unsafe extern "C" fn(*const u8) -> *mut c_void;
type GlGetIntegerv = unsafe extern "C" fn(c_uint, *mut c_int);

/// The resolved libmpv/libepoxy entry points. Function pointers only: the
/// `dlopen` handles are deliberately not kept, because the table is never
/// unloaded (see [`Api::shared`]).
struct Api {
    client_api_version: ClientApiVersion,
    create: Create,
    initialize: Initialize,
    terminate_destroy: TerminateDestroy,
    set_option_string: SetOptionString,
    set_property_string: SetPropertyString,
    get_property: GetProperty,
    command: Command,
    wait_event: WaitEvent,
    error_string: ErrorString,
    render_context_create: RenderContextCreate,
    render_context_set_update_callback: RenderContextSetUpdateCallback,
    render_context_update: RenderContextUpdate,
    render_context_render: RenderContextRender,
    render_context_report_swap: RenderContextReportSwap,
    render_context_free: RenderContextFree,
    epoxy_egl_get_proc_address: EpoxyGetProcAddress,
    epoxy_glx_get_proc_address: EpoxyGetProcAddress,
    /// libepoxy's own dispatching `glGetIntegerv` — the one GTK calls — which
    /// resolves against whichever context is current, EGL or GLX.
    epoxy_gl_get_integerv: GlGetIntegerv,
}

impl Api {
    /// The process-wide function table.
    ///
    /// Loaded once and kept for the life of the process. libmpv pulls the
    /// whole of FFmpeg in with it, so resolving it again for every media file
    /// put that cost in front of every Enter on a video; and unloading it
    /// when the last player closed would have raced libmpv's own threads as
    /// they wound down — the same hazard this project already avoids with
    /// TDLib. A failure is cached too: a machine without libmpv does not
    /// grow one between two messages.
    fn shared() -> Result<Arc<Self>, String> {
        static API: OnceLock<Result<Arc<Api>, String>> = OnceLock::new();
        API.get_or_init(Api::load).clone()
    }

    fn load() -> Result<Arc<Self>, String> {
        let (mpv_handle, tried) = open_first(&library_candidates())?;
        let epoxy_candidates = [PathBuf::from("libepoxy.so.0"), PathBuf::from("libepoxy.so")];
        let (epoxy_handle, _) = match open_first(&epoxy_candidates) {
            Ok(value) => value,
            Err(error) => {
                unsafe { libc::dlclose(mpv_handle) };
                return Err(format!("OpenGL support is unavailable: {error}"));
            }
        };

        // SAFETY: `mpv_handle` and `epoxy_handle` are live `dlopen` handles,
        // closed only below and only if this fails. Every field's declared
        // Rust type is the C signature of the libmpv 2.x client API function
        // it names (`client.h`, `render.h`), or — for `pointer_symbol` — the
        // type of the libepoxy function-pointer variable it reads
        // (`epoxy/egl.h`, `epoxy/glx.h`, `epoxy/gl.h`). The one call made
        // here, `mpv_client_api_version`, takes nothing and touches nothing.
        let loaded = unsafe {
            (|| {
                let api = Api {
                    client_api_version: symbol(mpv_handle, b"mpv_client_api_version\0")?,
                    create: symbol(mpv_handle, b"mpv_create\0")?,
                    initialize: symbol(mpv_handle, b"mpv_initialize\0")?,
                    terminate_destroy: symbol(mpv_handle, b"mpv_terminate_destroy\0")?,
                    set_option_string: symbol(mpv_handle, b"mpv_set_option_string\0")?,
                    set_property_string: symbol(mpv_handle, b"mpv_set_property_string\0")?,
                    get_property: symbol(mpv_handle, b"mpv_get_property\0")?,
                    command: symbol(mpv_handle, b"mpv_command\0")?,
                    wait_event: symbol(mpv_handle, b"mpv_wait_event\0")?,
                    error_string: symbol(mpv_handle, b"mpv_error_string\0")?,
                    render_context_create: symbol(mpv_handle, b"mpv_render_context_create\0")?,
                    render_context_set_update_callback: symbol(
                        mpv_handle,
                        b"mpv_render_context_set_update_callback\0",
                    )?,
                    render_context_update: symbol(mpv_handle, b"mpv_render_context_update\0")?,
                    render_context_render: symbol(mpv_handle, b"mpv_render_context_render\0")?,
                    render_context_report_swap: symbol(
                        mpv_handle,
                        b"mpv_render_context_report_swap\0",
                    )?,
                    render_context_free: symbol(mpv_handle, b"mpv_render_context_free\0")?,
                    // libepoxy exposes the platform resolvers as public
                    // function-pointer variables rather than a generic
                    // `epoxy_get_proc_address` function.
                    epoxy_egl_get_proc_address: pointer_symbol(
                        epoxy_handle,
                        b"epoxy_eglGetProcAddress\0",
                    )?,
                    epoxy_glx_get_proc_address: pointer_symbol(
                        epoxy_handle,
                        b"epoxy_glXGetProcAddressARB\0",
                    )?,
                    epoxy_gl_get_integerv: pointer_symbol(epoxy_handle, b"epoxy_glGetIntegerv\0")?,
                };
                let version = (api.client_api_version)();
                if !compatible_api_version(version) {
                    return Err(format!(
                        "libmpv has unsupported client API {}.{}; API 2.x is required",
                        version >> 16,
                        version & 0xffff
                    ));
                }
                Ok(Arc::new(api))
            })()
        };

        match loaded {
            Ok(api) => Ok(api),
            Err(error) => {
                unsafe {
                    libc::dlclose(epoxy_handle);
                    libc::dlclose(mpv_handle);
                }
                Err(format!("Could not load libmpv ({tried}): {error}"))
            }
        }
    }

    fn error(&self, code: c_int) -> String {
        unsafe {
            let value = (self.error_string)(code);
            if value.is_null() {
                return format!("libmpv error {code}");
            }
            CStr::from_ptr(value).to_string_lossy().into_owned()
        }
    }
}

/// Puts `LC_NUMERIC` back to "C", which libmpv requires.
///
/// `mpv_create` refuses outright — "Non-C locale detected. This is not
/// supported." — and returns null on any other numeric locale, and GTK sets
/// the process locale from the environment during its own start-up. So on
/// every machine whose `LANG` is not `C` or `POSIX`, which is nearly all of
/// them, libmpv could never be created at all and media playback silently
/// spent its whole life on the GStreamer fallback path.
///
/// **Checked before every `mpv_create`, not once.** The locale is process
/// global and anyone may move it: `gtk::init` sets it from the environment, so
/// a GTK initialised *after* libmpv was first bound puts `LC_NUMERIC` straight
/// back and every later player fails. Doing this once left that failure
/// permanent and silent for the rest of the session — the player would fall
/// back to GStreamer and nothing would say why. libmpv reads the locale only
/// when a handle is created, so that is where this belongs.
///
/// **The write is a known, accepted race.** `setlocale` is not thread-safe
/// against other threads reading the locale at the same moment — glibc marks
/// it `MT-Unsafe const:locale`, and TDLib, GStreamer and libmpv threads may be
/// in `strtod` or `printf` here. Checking first does not remove that; it makes
/// the write rare. The common case is a read (`setlocale(cat, NULL)` only
/// queries), and the write happens only when something has really moved
/// `LC_NUMERIC` away from "C" — in practice once, after `gtk::init` adopted the
/// environment, and on the first player of the session. Writing once at
/// start-up instead is what invariant 41 records as broken: `gtk::init` runs
/// after anything that early and puts the locale back. The alternative to
/// accepting the race is no libmpv at all, since `mpv_create` refuses
/// without it. Only `LC_NUMERIC` moves: dates, collation and messages keep the
/// user's locale, and Rust's own formatting is locale-independent, so nothing
/// this client renders changes.
fn force_c_numeric_locale() {
    // SAFETY: a null value queries the current locale rather than setting one,
    // and the returned pointer is owned by libc and only read here.
    let current = unsafe { libc::setlocale(libc::LC_NUMERIC, ptr::null()) };
    if !current.is_null() && unsafe { CStr::from_ptr(current) }.to_bytes() == b"C" {
        return;
    }
    // SAFETY: `setlocale` is given a valid static NUL-terminated string and a
    // real category constant; it returns a pointer we ignore.
    let applied = unsafe { libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr()) };
    if applied.is_null() {
        tracing::warn!("could not set LC_NUMERIC=C; libmpv will refuse to start");
    }
}

type StateHandler = Rc<dyn Fn(PlayerState)>;
type EventHandler = Rc<dyn Fn()>;
type FailureHandler = Rc<dyn Fn(String)>;

/// One libmpv player. It is deliberately main-thread-only.
#[derive(Clone)]
pub struct Player {
    inner: Rc<PlayerInner>,
}

struct PlayerInner {
    api: Arc<Api>,
    handle: NonNull<MpvHandle>,
    render: RefCell<Option<NonNull<MpvRenderContext>>>,
    render_pending: Box<AtomicBool>,
    state: Cell<PlayerState>,
    state_handlers: RefCell<Vec<StateHandler>>,
    finished_handlers: RefCell<Vec<EventHandler>>,
    failure_handlers: RefCell<Vec<FailureHandler>>,
    failed: Cell<bool>,
    /// Whether this player draws video, which it can load only while its
    /// render context exists.
    video: bool,
    /// The file last loaded. libmpv forgets it at the end of the file, and
    /// playing again needs it.
    path: RefCell<Option<String>>,
}

impl Player {
    pub fn new(video: bool, audio_device: Option<&str>) -> Result<Self, String> {
        let api = Api::shared()?;
        force_c_numeric_locale();
        let handle = NonNull::new(unsafe { (api.create)() })
            .ok_or_else(|| "libmpv could not create a player".to_owned())?;

        let configure = (|| {
            for (name, value) in [
                ("config", "no"),
                ("terminal", "no"),
                ("input-default-bindings", "no"),
                ("input-vo-keyboard", "no"),
                ("osc", "no"),
                ("load-scripts", "no"),
                ("ytdl", "no"),
                // Every file this player opens is a received attachment. A
                // playlist or HLS manifest inside one must not make libmpv
                // fetch the address it names: that is a direct request to a
                // sender-chosen host, outside TDLib's proxy, carrying this
                // user's real address and the moment they pressed Enter.
                ("access-references", "no"),
                ("load-unsafe-playlists", "no"),
                ("audio-client-name", "Lingram"),
                ("idle", "yes"),
            ] {
                set_option(&api, handle, name, value)?;
            }
            // Defence in depth under `access-references`: FFmpeg itself may
            // open local files only. Not fatal — an older libmpv that spells
            // the option differently still plays, and the reference switch
            // above is the control.
            if let Err(error) = set_option(
                &api,
                handle,
                "demuxer-lavf-o",
                "protocol_whitelist=[file,crypto,data]",
            ) {
                tracing::info!(error = %error, "libmpv refused the FFmpeg protocol restriction");
            }
            if video {
                set_option(&api, handle, "vo", "libmpv")?;
                set_option(&api, handle, "hwdec", "auto-safe")?;
            } else {
                set_option(&api, handle, "vid", "no")?;
            }
            if let Some(device) = audio_device {
                // A stale preference is allowed to fall back to the server's
                // current default instead of making the media unplayable.
                if let Err(error) = set_option(&api, handle, "audio-device", device) {
                    tracing::info!(error = %error, "libmpv audio device is unavailable; using system default");
                }
            }
            let result = unsafe { (api.initialize)(handle.as_ptr()) };
            if result < 0 {
                return Err(api.error(result));
            }
            Ok(())
        })();
        if let Err(error) = configure {
            unsafe { (api.terminate_destroy)(handle.as_ptr()) };
            return Err(format!("libmpv could not be initialized: {error}"));
        }

        let player = Player {
            inner: Rc::new(PlayerInner {
                api,
                handle,
                render: RefCell::new(None),
                render_pending: Box::new(AtomicBool::new(false)),
                state: Cell::new(PlayerState::Idle),
                state_handlers: RefCell::new(Vec::new()),
                finished_handlers: RefCell::new(Vec::new()),
                failure_handlers: RefCell::new(Vec::new()),
                failed: Cell::new(false),
                video,
                path: RefCell::new(None),
            }),
        };
        player.start_event_pump();
        Ok(player)
    }

    pub fn connect_state(&self, handler: impl Fn(PlayerState) + 'static) {
        self.inner
            .state_handlers
            .borrow_mut()
            .push(Rc::new(handler));
    }

    pub fn connect_finished(&self, handler: impl Fn() + 'static) {
        self.inner
            .finished_handlers
            .borrow_mut()
            .push(Rc::new(handler));
    }

    pub fn connect_failure(&self, handler: impl Fn(String) + 'static) {
        self.inner
            .failure_handlers
            .borrow_mut()
            .push(Rc::new(handler));
    }

    pub fn state(&self) -> PlayerState {
        self.inner.state.get()
    }

    pub fn load_audio(&self, path: &str, rate: f64) -> Result<(), String> {
        self.set_rate(rate)?;
        self.load(path)
    }

    /// Builds the non-focusable video leaf. Loading is deferred until realize,
    /// after the render context exists, so libmpv never creates a foreign
    /// window of its own.
    ///
    /// The path stays with the widget rather than being consumed by the first
    /// realize. Unrealizing frees the render context — the GL context goes
    /// with the widget's surface — and freeing it while a file plays makes the
    /// core drop the video track and mark the file failed (`render.h`,
    /// "video will be disabled forcefully"). A later realize therefore loads
    /// the file again, from where playback was, instead of failing the player
    /// for want of a path the first realize had used up.
    pub fn video_widget(&self, path: &str) -> gtk::GLArea {
        let area = gtk::GLArea::builder()
            .auto_render(false)
            .focusable(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        area.set_accessible_role(gtk::AccessibleRole::Presentation);

        let player = self.clone();
        let path = path.to_owned();
        let loaded = Cell::new(false);
        area.connect_realize(move |area| {
            area.make_current();
            if let Some(error) = area.error() {
                player.fail(format!("OpenGL context could not be created: {error}"));
                return;
            }
            if let Err(error) = player.create_render_context() {
                player.fail(error);
                return;
            }
            if loaded.replace(true) {
                // `start` is the file's starting point for the next load;
                // pause is a player property and survives the reload.
                if let Some(position) = player.position() {
                    let _ = player.set_property("start", &position.to_string());
                }
            }
            if let Err(error) = player.load(&path) {
                player.fail(error);
            }
        });

        let player = self.clone();
        area.connect_render(move |area, _| {
            if let Err(error) = player.render(area) {
                player.fail(error);
            }
            glib::Propagation::Stop
        });

        let player = self.clone();
        area.connect_unrealize(move |area| {
            area.make_current();
            player.free_render_context();
        });

        let weak_player = Rc::downgrade(&self.inner);
        let weak_area = area.downgrade();
        attach_tick(Duration::from_millis(16), move || {
            let (Some(inner), Some(area)) = (weak_player.upgrade(), weak_area.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if inner.render_pending.swap(false, Ordering::AcqRel) {
                area.queue_render();
            }
            glib::ControlFlow::Continue
        });

        area
    }

    pub fn toggle(&self) -> PlayerState {
        // At the end of a file libmpv unloads it and goes idle (`idle=yes`,
        // no `keep-open`), where `pause` toggles nothing: the button would
        // say "Pause" over silence. Play loads the file again, from the
        // start: `start` may still hold where a re-realized video resumed.
        if self.flag("idle-active") == Some(true) {
            let path = self.inner.path.borrow().clone();
            let renderable = !self.inner.video || self.inner.render.borrow().is_some();
            if let (Some(path), true) = (path, renderable) {
                let _ = self.set_property("pause", "no");
                let _ = self.set_property("start", "0");
                if let Err(error) = self.load(&path) {
                    self.fail(error);
                }
                return self.state();
            }
        }
        let paused = self.flag("pause").unwrap_or(false);
        let next = !paused;
        if self
            .set_property("pause", if next { "yes" } else { "no" })
            .is_ok()
        {
            let state = if next {
                PlayerState::Paused
            } else {
                PlayerState::Playing
            };
            self.set_state(state);
        }
        self.state()
    }

    /// Sets the output volume, where 1.0 is the file's own level. libmpv
    /// counts in percent and clamps at `volume-max`, so the caller's 0.0 –
    /// 1.0 fraction is scaled here rather than at every call site.
    pub fn set_volume(&self, volume: f64) -> Result<(), String> {
        let percent = if volume.is_finite() {
            (volume.clamp(0.0, 1.0) * 100.0).round()
        } else {
            100.0
        };
        self.set_property("volume", &percent.to_string())?;
        Ok(())
    }

    pub fn set_rate(&self, rate: f64) -> Result<(), String> {
        let rate = if rate.is_finite() && rate > 0.0 {
            rate
        } else {
            1.0
        };
        self.set_property("speed", &rate.to_string())?;
        Ok(())
    }

    pub fn position(&self) -> Option<f64> {
        self.double("time-pos")
    }

    pub fn duration(&self) -> Option<f64> {
        self.double("duration")
    }

    pub fn seek_relative(&self, seconds: f64) {
        let _ = self.command(&["seek", &seconds.to_string(), "relative+exact"]);
    }

    pub fn stop(&self) {
        let _ = self.command(&["stop"]);
        self.set_state(PlayerState::Idle);
    }

    fn load(&self, path: &str) -> Result<(), String> {
        self.inner.failed.set(false);
        *self.inner.path.borrow_mut() = Some(path.to_owned());
        self.command(&["loadfile", path, "replace"])?;
        self.set_state(PlayerState::Playing);
        Ok(())
    }

    fn command(&self, arguments: &[&str]) -> Result<(), String> {
        let owned: Result<Vec<_>, _> = arguments.iter().map(|value| CString::new(*value)).collect();
        let owned = owned.map_err(|_| "Media path contains an embedded NUL byte".to_owned())?;
        let mut pointers: Vec<_> = owned.iter().map(|value| value.as_ptr()).collect();
        pointers.push(ptr::null());
        let result =
            unsafe { (self.inner.api.command)(self.inner.handle.as_ptr(), pointers.as_ptr()) };
        if result < 0 {
            Err(self.inner.api.error(result))
        } else {
            Ok(())
        }
    }

    fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        let name = CString::new(name).expect("property names are constants");
        let value = CString::new(value).map_err(|_| "Invalid property value".to_owned())?;
        let result = unsafe {
            (self.inner.api.set_property_string)(
                self.inner.handle.as_ptr(),
                name.as_ptr(),
                value.as_ptr(),
            )
        };
        if result < 0 {
            Err(self.inner.api.error(result))
        } else {
            Ok(())
        }
    }

    fn flag(&self, name: &str) -> Option<bool> {
        let name = CString::new(name).expect("property names are constants");
        let mut value: c_int = 0;
        let result = unsafe {
            (self.inner.api.get_property)(
                self.inner.handle.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_FLAG,
                (&mut value as *mut c_int).cast(),
            )
        };
        (result >= 0).then_some(value != 0)
    }

    fn double(&self, name: &str) -> Option<f64> {
        let name = CString::new(name).expect("property names are constants");
        let mut value: f64 = 0.0;
        let result = unsafe {
            (self.inner.api.get_property)(
                self.inner.handle.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                (&mut value as *mut f64).cast(),
            )
        };
        (result >= 0 && value.is_finite()).then_some(value)
    }

    fn start_event_pump(&self) {
        let weak = Rc::downgrade(&self.inner);
        attach_tick(Duration::from_millis(40), move || {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            Player { inner }.drain_events();
            glib::ControlFlow::Continue
        });
    }

    fn drain_events(&self) {
        loop {
            let event = unsafe { (self.inner.api.wait_event)(self.inner.handle.as_ptr(), 0.0) };
            let Some(event) = NonNull::new(event) else {
                self.fail("libmpv returned an invalid event".to_owned());
                return;
            };
            let event = unsafe { event.as_ref() };
            match event.event_id {
                MPV_EVENT_NONE => return,
                MPV_EVENT_FILE_LOADED => self.set_state(PlayerState::Playing),
                MPV_EVENT_END_FILE => {
                    let Some(end) = NonNull::new(event.data.cast::<MpvEventEndFile>()) else {
                        self.fail("libmpv ended playback without a result".to_owned());
                        continue;
                    };
                    let end = unsafe { end.as_ref() };
                    match end.reason {
                        MPV_END_FILE_REASON_EOF => {
                            self.set_state(PlayerState::Idle);
                            let handlers = self.inner.finished_handlers.borrow().clone();
                            for handler in handlers {
                                handler();
                            }
                        }
                        MPV_END_FILE_REASON_ERROR => {
                            self.fail(self.inner.api.error(end.error));
                        }
                        MPV_END_FILE_REASON_STOP | MPV_END_FILE_REASON_QUIT => {
                            self.set_state(PlayerState::Idle);
                        }
                        // A received file that redirects is a playlist or a
                        // manifest pointing somewhere else; it is refused, not
                        // followed.
                        MPV_END_FILE_REASON_REDIRECT => {
                            self.fail(
                                "this file refers to other media and cannot be played".to_owned(),
                            );
                        }
                        _ => self.fail("libmpv stopped for an unknown reason".to_owned()),
                    }
                }
                MPV_EVENT_SHUTDOWN => self.fail("libmpv shut down unexpectedly".to_owned()),
                _ => {}
            }
        }
    }

    fn set_state(&self, state: PlayerState) {
        if self.inner.state.replace(state) == state {
            return;
        }
        // Every handler list is copied out before it is run: a `for` loop
        // holds the `borrow()` guard of its iterator expression until the
        // loop ends, so a handler that connected another would otherwise
        // find its own list still borrowed.
        let handlers = self.inner.state_handlers.borrow().clone();
        for handler in handlers {
            handler(state);
        }
    }

    fn fail(&self, error: String) {
        if self.inner.failed.replace(true) {
            return;
        }
        tracing::warn!(error = %error, "libmpv playback failed");
        self.set_state(PlayerState::Idle);
        let handlers = self.inner.failure_handlers.borrow().clone();
        for handler in handlers {
            handler(error.clone());
        }
    }

    fn create_render_context(&self) -> Result<(), String> {
        if self.inner.render.borrow().is_some() {
            return Ok(());
        }
        let api_name = c"opengl".as_ptr().cast_mut().cast::<c_void>();
        let mut init = MpvOpenGlInitParams {
            get_proc_address: Some(opengl_get_proc_address),
            get_proc_address_ctx: Arc::as_ptr(&self.inner.api).cast_mut().cast(),
        };
        let mut params = [
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_API_TYPE,
                data: api_name,
            },
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: (&mut init as *mut MpvOpenGlInitParams).cast(),
            },
            MpvRenderParam {
                kind: 0,
                data: ptr::null_mut(),
            },
        ];
        let mut render = ptr::null_mut();
        let result = unsafe {
            (self.inner.api.render_context_create)(
                &mut render,
                self.inner.handle.as_ptr(),
                params.as_mut_ptr(),
            )
        };
        if result < 0 {
            return Err(format!(
                "libmpv could not create its video renderer: {}",
                self.inner.api.error(result)
            ));
        }
        let render = NonNull::new(render)
            .ok_or_else(|| "libmpv returned an empty video renderer".to_owned())?;
        unsafe {
            (self.inner.api.render_context_set_update_callback)(
                render.as_ptr(),
                Some(render_update),
                (&*self.inner.render_pending as *const AtomicBool)
                    .cast_mut()
                    .cast(),
            );
        }
        *self.inner.render.borrow_mut() = Some(render);
        Ok(())
    }

    /// Draws the current frame into the framebuffer GTK bound for this
    /// `render` emission.
    ///
    /// That framebuffer is GTK's own object, not 0: `GtkGLArea` renders into a
    /// texture it attaches to a framebuffer of its own and binds before it
    /// emits `render` (`gtk_gl_area_attach_buffers`), so it is asked for here
    /// rather than assumed. Framebuffer 0 is the surface's default one, which
    /// GTK never shows for this widget.
    ///
    /// And it draws every time it is asked, paused or not. GTK emits `render`
    /// whenever it needs the area repainted — a resize, a newly allocated
    /// texture — and hands over a texture from its pool whose contents are
    /// whatever was last in it. libmpv redraws its last frame when no new one
    /// is queued (`mpv_render_context_render`), so a paused video still shows
    /// the frame it stopped on.
    fn render(&self, area: &gtk::GLArea) -> Result<(), String> {
        let Some(render) = *self.inner.render.borrow() else {
            return Ok(());
        };
        let mut bound: c_int = 0;
        // SAFETY: GTK makes the area's context current before `render` is
        // emitted, which is the only place this runs; `bound` is a valid
        // `GLint` for the single value `GL_FRAMEBUFFER_BINDING` writes.
        unsafe { (self.inner.api.epoxy_gl_get_integerv)(GL_FRAMEBUFFER_BINDING, &mut bound) };
        let scale = area.scale_factor().max(1);
        let mut fbo = MpvOpenGlFbo {
            fbo: bound,
            width: area.width().max(1) * scale,
            height: area.height().max(1) * scale,
            internal_format: 0,
        };
        let mut flip: c_int = 1;
        let mut params = [
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_OPENGL_FBO,
                data: (&mut fbo as *mut MpvOpenGlFbo).cast(),
            },
            MpvRenderParam {
                kind: MPV_RENDER_PARAM_FLIP_Y,
                data: (&mut flip as *mut c_int).cast(),
            },
            MpvRenderParam {
                kind: 0,
                data: ptr::null_mut(),
            },
        ];
        unsafe {
            // Acknowledges the update callback, as `render.h` asks of the
            // render thread. Its flags say whether a *new* frame is queued,
            // which no longer decides whether to draw (see above).
            (self.inner.api.render_context_update)(render.as_ptr());
            let result =
                (self.inner.api.render_context_render)(render.as_ptr(), params.as_mut_ptr());
            if result < 0 {
                return Err(self.inner.api.error(result));
            }
            (self.inner.api.render_context_report_swap)(render.as_ptr());
        }
        Ok(())
    }

    fn free_render_context(&self) {
        // Taken out first, so the cell is not borrowed across
        // `mpv_render_context_free`, which waits for libmpv's video output.
        let render = self.inner.render.borrow_mut().take();
        if let Some(render) = render {
            unsafe {
                (self.inner.api.render_context_set_update_callback)(
                    render.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
                (self.inner.api.render_context_free)(render.as_ptr());
            }
        }
    }
}

impl Drop for PlayerInner {
    fn drop(&mut self) {
        // The ordinary path frees the render context before this runs:
        // `connect_unrealize` makes the area's context current and calls
        // `free_render_context()`, and that handler holds a strong `Player`,
        // so the last reference cannot go while the area is realized.
        //
        // A render context still here means the widget went without emitting
        // `unrealize`, and then neither way out is safe. `render_gl.h` wants
        // the GL context current for `mpv_render_context_free`, and this drop
        // does not know which one that is — freeing it off-context is a crash
        // inside the driver. And `render.h` says the render context must be
        // freed *before* the core is destroyed: `mpv_terminate_destroy` with
        // one alive is undefined behaviour (the core waits on a video output
        // that cannot be torn down). So both are left behind, deliberately,
        // after the two things that are safe without GL: the update callback
        // is cleared, because it points at `render_pending`, which is freed
        // with this struct; and playback is stopped, so a core nobody can
        // reach does not go on making sound.
        if let Some(render) = self.render.get_mut().take() {
            tracing::warn!(
                "a libmpv render context outlived its GL area; leaving it and \
                 its player allocated rather than freeing either unsafely"
            );
            let stop = [c"stop".as_ptr(), ptr::null()];
            // SAFETY: plain client-API calls on live handles; neither touches
            // GL. The command array is NUL-terminated as `mpv_command` needs.
            unsafe {
                (self.api.render_context_set_update_callback)(
                    render.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
                (self.api.command)(self.handle.as_ptr(), stop.as_ptr());
            }
            return;
        }
        unsafe { (self.api.terminate_destroy)(self.handle.as_ptr()) };
    }
}

fn set_option(
    api: &Api,
    handle: NonNull<MpvHandle>,
    name: &str,
    value: &str,
) -> Result<(), String> {
    let name = CString::new(name).expect("option names are constants");
    let value = CString::new(value).map_err(|_| "Invalid libmpv option value".to_owned())?;
    let result = unsafe { (api.set_option_string)(handle.as_ptr(), name.as_ptr(), value.as_ptr()) };
    if result < 0 {
        Err(api.error(result))
    } else {
        Ok(())
    }
}

unsafe extern "C" fn render_update(data: *mut c_void) {
    crate::ffi::guard("render_update", (), || {
        if let Some(pending) = data.cast::<AtomicBool>().as_ref() {
            pending.store(true, Ordering::Release);
        }
    });
}

unsafe extern "C" fn opengl_get_proc_address(
    context: *mut c_void,
    name: *const c_char,
) -> *mut c_void {
    crate::ffi::guard("opengl_get_proc_address", ptr::null_mut(), || {
        if context.is_null() || name.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: `context` is the `Arc::as_ptr` of the table
        // `create_render_context` was given, and that table is the one
        // `Api::shared` caches in a process-wide `OnceLock` and never drops,
        // so it outlives every render context — the deliberately leaked one
        // in `Drop for PlayerInner` included. Dropping that cache would make
        // this a use-after-free.
        let api = &*context.cast::<Api>();
        let name = name.cast::<u8>();
        let pointer = (api.epoxy_egl_get_proc_address)(name);
        if pointer.is_null() {
            (api.epoxy_glx_get_proc_address)(name)
        } else {
            pointer
        }
    })
}

/// Runs `tick` every `interval` on the main context this player belongs to,
/// until it answers `Break`.
///
/// `glib::timeout_add_local` always attaches to `MainContext::default()`,
/// whichever context the caller is actually running on, and asserts that the
/// calling thread owns that one. In the application those are the same context
/// and it makes no difference — but it ties every player's timers to a
/// process-wide global rather than to the loop it was built under, and a source
/// left on the default context outlives the player that owned it: whoever
/// iterates that context next runs a closure belonging to a thread that has
/// gone, which is a `ThreadGuard` panic rather than a missed frame.
///
/// Attaching to the thread-default context instead keeps each player's timers
/// with the loop that owns it, and lets that loop take them away with it.
/// `MainContext::ref_thread_default` is the default context when no other has
/// been pushed, so the application's behaviour is unchanged; it is also what
/// `glib::timeout_future` resolves against, so the source and the future that
/// drives it cannot disagree about where they live.
fn attach_tick(interval: Duration, mut tick: impl FnMut() -> glib::ControlFlow + 'static) {
    let context = glib::MainContext::ref_thread_default();
    context.spawn_local(async move {
        loop {
            glib::timeout_future(interval).await;
            if matches!(tick(), glib::ControlFlow::Break) {
                break;
            }
        }
    });
}

fn compatible_api_version(version: u64) -> bool {
    version >> 16 == 2
}

fn library_candidates() -> Vec<PathBuf> {
    library_candidates_with(std::env::var_os("LINGRAM_MPV_LIB").map(PathBuf::from))
}

fn library_candidates_with(explicit: Option<PathBuf>) -> Vec<PathBuf> {
    let mut candidates = explicit.into_iter().collect::<Vec<_>>();
    candidates.push(PathBuf::from("libmpv.so.2"));
    candidates.push(PathBuf::from("libmpv.so"));
    candidates
}

fn open_first(candidates: &[PathBuf]) -> Result<(*mut c_void, String), String> {
    let mut errors = Vec::new();
    for path in candidates {
        let Ok(path_c) = CString::new(path.as_os_str().as_bytes()) else {
            continue;
        };
        unsafe {
            libc::dlerror();
            let handle = libc::dlopen(path_c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if !handle.is_null() {
                return Ok((handle, path.display().to_string()));
            }
        }
        errors.push(format!("{}: {}", path.display(), dl_error()));
    }
    Err(errors.join("; "))
}

/// What this module says when `dlerror` reports nothing.
const NO_DL_DETAIL: &str = "dynamic loader returned no detail";

unsafe fn symbol<T: Copy>(handle: *mut c_void, name: &[u8]) -> Result<T, String> {
    crate::ffi::symbol(handle, name, NO_DL_DETAIL)
}

/// The value of an exported *variable* — not a function — as a `T`. libepoxy
/// publishes its resolvers and its dispatching `glGetIntegerv` this way:
/// `dlsym` gives the variable's address, and the function pointer is what is
/// stored there.
///
/// `name` is one C string, NUL included, checked as [`crate::ffi::symbol`]
/// checks it.
///
/// # Safety
/// `handle` must be a live `dlopen` handle, and `name` must name a data
/// object whose type is exactly `T` — in practice a function-pointer
/// variable whose pointee has `T`'s signature. A function symbol, or a
/// variable of any other type, is read as `T` regardless, which is undefined
/// behaviour.
unsafe fn pointer_symbol<T: Copy>(handle: *mut c_void, name: &[u8]) -> Result<T, String> {
    // Every `T` read here is a function pointer, the size of the variable
    // that holds it; a wider one would read past the end of that variable.
    const {
        assert!(std::mem::size_of::<T>() == std::mem::size_of::<*mut c_void>());
    }
    let Ok(name) = CStr::from_bytes_with_nul(name) else {
        return Err(format!(
            "{} is not a C string",
            String::from_utf8_lossy(name)
        ));
    };
    libc::dlerror();
    let variable = libc::dlsym(handle, name.as_ptr());
    if variable.is_null() {
        return Err(dl_error());
    }
    // SAFETY: `variable` is the non-null address of the exported object, so
    // it is valid and aligned for its own type, which the caller guarantees
    // is `T`; the size was checked above.
    Ok(*variable.cast::<T>())
}

fn dl_error() -> String {
    unsafe { crate::ffi::dl_error(NO_DL_DETAIL) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_client_api_two_is_accepted() {
        assert!(compatible_api_version((2_u64 << 16) | 5));
        assert!(compatible_api_version(2_u64 << 16));
        assert!(!compatible_api_version((1_u64 << 16) | 999));
        assert!(!compatible_api_version(3_u64 << 16));
    }

    /// The bug this guards: `gtk::init` sets the process locale from the
    /// environment, so a GTK initialised after libmpv was first bound put
    /// `LC_NUMERIC` back and `mpv_create` refused ever after — silently, with
    /// playback spending the rest of the session on the GStreamer fallback.
    #[test]
    fn a_locale_moved_after_the_first_player_is_put_back() {
        let _globals = crate::process_globals::lock();
        let original =
            unsafe { CStr::from_ptr(libc::setlocale(libc::LC_NUMERIC, ptr::null())) }.to_owned();
        // Exactly what GTK does: adopt the environment's locale.
        unsafe { libc::setlocale(libc::LC_NUMERIC, c"".as_ptr()) };

        force_c_numeric_locale();

        let restored = unsafe { CStr::from_ptr(libc::setlocale(libc::LC_NUMERIC, ptr::null())) };
        assert_eq!(restored.to_bytes(), b"C");
        unsafe { libc::setlocale(libc::LC_NUMERIC, original.as_ptr()) };
    }

    #[test]
    fn explicit_library_precedes_soname_fallbacks() {
        let candidates = library_candidates_with(Some(PathBuf::from("/tmp/custom-libmpv.so")));
        assert_eq!(candidates[0], PathBuf::from("/tmp/custom-libmpv.so"));
        assert_eq!(candidates[1], PathBuf::from("libmpv.so.2"));
        assert_eq!(candidates[2], PathBuf::from("libmpv.so"));
    }

    #[test]
    #[ignore = "measurement: cost of resolving libmpv once versus per media file"]
    fn measure_libmpv_binding_cost() {
        use std::time::Instant;
        const MEDIA_FILES: u32 = 8;

        // The old shape: each Player owned the table, so the last one closing
        // dropped the reference count to zero and really unloaded libmpv —
        // and the next media file paid the whole load again.
        //
        // Nothing may hold a reference while this runs or `dlclose` is only a
        // refcount decrement, so the cycle below must come first and no other
        // test may hold a player open while it runs.
        let _globals = crate::process_globals::lock();
        let candidates = library_candidates();
        let started = Instant::now();
        for _ in 0..MEDIA_FILES {
            let (handle, _) = open_first(&candidates).expect("libmpv open");
            let _create: Create = unsafe { symbol(handle, b"mpv_create\0") }.expect("symbol");
            unsafe { libc::dlclose(handle) };
        }
        let unload_cycle = started.elapsed();

        let started = Instant::now();
        for _ in 0..MEDIA_FILES {
            Api::shared().expect("shared libmpv table");
        }
        let shared = started.elapsed();

        eprintln!("libmpv {MEDIA_FILES}x open+close cycle: {unload_cycle:?}");
        eprintln!("libmpv {MEDIA_FILES}x shared table:     {shared:?}");
    }

    /// A short silent mono WAV, so a test plays something without sound.
    fn silent_wav(path: &std::path::Path, samples: u32) {
        let data = samples * 2;
        let mut bytes = Vec::with_capacity(44 + data as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        bytes.resize(44 + data as usize, 0);
        std::fs::write(path, bytes).expect("a test file is written");
    }

    /// At the end of a file libmpv unloads it and goes idle, so toggling
    /// `pause` then played nothing while the button said "Pause". Play after
    /// the end plays the file again, from the start.
    #[test]
    #[ignore = "requires the optional libmpv runtime"]
    fn installed_libmpv_plays_a_finished_file_again() {
        let _globals = crate::process_globals::lock();
        let scratch = tg_core::private_files::Scratch::new("libmpv-replay");
        let fixture = scratch.join("silence.wav");
        silent_wav(&fixture, 1600);

        let context = glib::MainContext::new();
        let _owner = context.acquire().expect("test main context");
        context
            .with_thread_default(|| {
                let player = Player::new(false, None).expect("installed libmpv should initialize");
                // Nothing reaches the sound server.
                player.set_property("ao", "null").expect("the null output");
                let finished = Rc::new(Cell::new(0));
                player.connect_finished({
                    let finished = Rc::clone(&finished);
                    move || finished.set(finished.get() + 1)
                });
                let wait_for = |count: u32| {
                    let deadline = std::time::Instant::now() + Duration::from_secs(5);
                    while finished.get() < count && std::time::Instant::now() < deadline {
                        while context.iteration(false) {}
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    finished.get() >= count
                };
                player
                    .load_audio(fixture.to_str().expect("UTF-8 path"), 1.0)
                    .expect("loadfile is accepted");
                assert!(wait_for(1), "the file never finished");
                assert_eq!(player.state(), PlayerState::Idle);

                assert_eq!(player.toggle(), PlayerState::Playing);
                assert_eq!(player.flag("idle-active"), Some(false), "nothing is loaded");
                assert!(wait_for(2), "Play after the end played nothing");
                player.stop();
            })
            .expect("thread-default test context");
    }

    #[test]
    #[ignore = "requires the optional libmpv runtime"]
    fn installed_libmpv_initializes_with_lingram_options() {
        // Holds libmpv open, which `measure_libmpv_binding_cost` unloads.
        let _globals = crate::process_globals::lock();
        let context = glib::MainContext::new();
        let _owner = context.acquire().expect("test main context");
        context
            .with_thread_default(|| {
                let player = Player::new(false, None).expect("installed libmpv should initialize");
                player.stop();
            })
            .expect("thread-default test context");
    }

    #[test]
    #[ignore = "requires the optional libmpv runtime"]
    fn installed_libmpv_does_not_follow_a_playlist_inside_an_attachment() {
        let _globals = crate::process_globals::lock();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback listener");
        listener
            .set_nonblocking(true)
            .expect("non-blocking listener");
        let port = listener.local_addr().expect("listener address").port();
        let scratch = tg_core::private_files::Scratch::new("libmpv-playlist");
        let fixture = scratch.join("playlist.mp3");
        std::fs::write(
            &fixture,
            format!("#EXTM3U\n#EXTINF:1,x\nhttp://127.0.0.1:{port}/leak.mp3\n"),
        )
        .expect("playlist fixture");

        let context = glib::MainContext::new();
        let _owner = context.acquire().expect("test main context");
        let contacted = context
            .with_thread_default(|| {
                let player = Player::new(false, None).expect("installed libmpv should initialize");
                player
                    .load_audio(fixture.to_str().expect("UTF-8 path"), 1.0)
                    .expect("loadfile is accepted");
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                let mut contacted = false;
                while std::time::Instant::now() < deadline && !contacted {
                    while context.iteration(false) {}
                    contacted = listener.accept().is_ok();
                    std::thread::sleep(Duration::from_millis(20));
                }
                player.stop();
                contacted
            })
            .expect("thread-default test context");
        assert!(
            !contacted,
            "libmpv fetched the address a received file named"
        );
    }

    #[test]
    #[ignore = "requires a display and the optional libmpv runtime"]
    fn installed_libmpv_creates_a_gtk_opengl_renderer() {
        // GTK belongs to one thread per process, and this player holds libmpv
        // open; `with_gtk` runs the body there with the lock held.
        crate::process_globals::with_gtk(installed_libmpv_creates_a_gtk_opengl_renderer_on_gtk);
    }

    fn installed_libmpv_creates_a_gtk_opengl_renderer_on_gtk() {
        let scratch = tg_core::private_files::Scratch::new("libmpv-render");
        let image = scratch.join("picture.ppm");
        std::fs::write(&image, b"P6\n1 1\n255\n\x20\x40\x80").expect("test image");

        let player = Player::new(true, None).expect("installed libmpv should initialize");
        let area = player.video_widget(image.to_str().expect("UTF-8 test path"));
        let window = gtk::Window::new();
        window.set_default_size(160, 120);
        window.set_child(Some(&area));
        window.present();

        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while player.inner.render.borrow().is_none() && std::time::Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            player.inner.render.borrow().is_some(),
            "libmpv OpenGL context was not created"
        );

        // And the picture GTK shows is the image. The area draws into a
        // framebuffer of GTK's own, not 0, and only a render that targets it
        // reaches the screen; a render GTK asks for must draw even when no new
        // frame is queued. `queue_render` before each look makes GTK ask.
        let expected = [0x80_u8, 0x40, 0x20]; // B, G, R of the test image
        let close_to = |pixel: &[u8]| {
            pixel
                .iter()
                .zip(expected)
                .all(|(got, want)| got.abs_diff(want) <= 12)
        };
        let deadline = std::time::Instant::now() + Duration::from_millis(900);
        let mut seen = Vec::new();
        while std::time::Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            area.queue_render();
            seen = centre_pixel(&area).unwrap_or_default();
            if seen.len() == 4 && close_to(&seen[..3]) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        window.close();
        while glib::MainContext::default().iteration(false) {}
        assert!(
            seen.len() == 4 && close_to(&seen[..3]),
            "the GL area shows {seen:02x?}, not the image's {expected:02x?}"
        );
    }

    /// The centre pixel of what `widget` shows, as GTK composites it
    /// (B, G, R, A), rendered by the widget's own renderer.
    fn centre_pixel(widget: &impl IsA<gtk::Widget>) -> Option<Vec<u8>> {
        let widget = widget.as_ref();
        let (width, height) = (widget.width(), widget.height());
        if width <= 0 || height <= 0 {
            return None;
        }
        // Through the parent, as GTK draws it: that re-runs the area's
        // snapshot, and with it the `render` that `queue_render` asked for.
        let snapshot = gtk::Snapshot::new();
        widget.parent()?.snapshot_child(widget, &snapshot);
        let node = snapshot.to_node()?;
        let renderer = widget.native()?.renderer()?;
        let texture = renderer.render_texture(&node, None);
        let stride = texture.width() as usize * 4;
        let mut data = vec![0_u8; stride * texture.height() as usize];
        texture.download(&mut data, stride);
        let offset = (texture.height() as usize / 2) * stride + (texture.width() as usize / 2) * 4;
        Some(data[offset..offset + 4].to_vec())
    }
}
