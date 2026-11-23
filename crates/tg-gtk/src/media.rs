//! Viewing and listening to message media.
//!
//! TDLib owns the download: the file is fetched
//! into its cache, verified to still exist, and only then handed to a viewer.
//! Music and video prefer optional libmpv, rendered inside GTK, while voice
//! messages and recording stay on GStreamer. Both backends share Lingram's
//! own accessible transport controls, so a screen-reader user can pause and
//! seek without leaving the app. A missing or failed libmpv automatically
//! falls back to GStreamer in the same window.
//!
//! GStreamer decodes only what its installed plugins cover, and it reports
//! that asynchronously: a file it cannot decode (AAC without `gst-libav`, for
//! example) leaves a player that looks fine and does nothing. So every player
//! here watches `MediaStream::error`, says what went wrong, and hands the
//! file to the system's media player instead — and that escape hatch is also
//! a permanent button, not only a failure path.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use adw::prelude::{AlertDialogExt as _, AlertDialogExtManual as _};
use gstreamer as gst;
use gtk::gio;
use gtk::prelude::*;
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::playback::{
    playback_command, step_volume, PlaybackCommand, PlaybackKey, PlaybackModifiers,
};
use tg_core::settings::{nearest_playback_speed, step_playback_speed, PLAYBACK_SPEEDS};
use tg_core::types::{ChatPhoto, FileId, FileRef, MediaKind, Message};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::audio::Audio;
use crate::mpv;
use crate::prefs::Prefs;
use crate::voice::{Player as GstPlayer, PlayerState};

/// Position polling interval for the audio player. Slow enough not to fight
/// the screen reader, fast enough for a usable slider.
const TICK_MS: u64 = 500;

/// What a download in one chat view will do once the file is complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DownloadPurpose {
    /// Open the picture, video, audio or document.
    Open,
    /// Ask where to save a copy.
    Save,
    /// Play the voice message in place.
    Play,
}

/// Files whose action is waiting for a download in one chat view, each with
/// the one thing it will do when the file is complete.
///
/// The reservation is made synchronously, before yielding to the main loop,
/// so a double activation cannot start a second future before TDLib publishes
/// its first progress update. A download carries one purpose only: asked
/// again while it runs — to open a file being downloaded for saving, say —
/// the view says how far it has come and what will happen, instead of
/// queueing a second action that would fire together with the first when the
/// file arrives (a save dialog over a video that started playing). Different
/// files remain independent.
#[derive(Clone, Default)]
pub(crate) struct PendingDownloads {
    files: Rc<RefCell<HashMap<FileId, DownloadPurpose>>>,
}

impl PendingDownloads {
    /// Reserves the file for `purpose`, or returns the purpose it is already
    /// downloading for.
    pub(crate) fn begin(
        &self,
        file_id: FileId,
        purpose: DownloadPurpose,
    ) -> Result<PendingDownload, DownloadPurpose> {
        let mut files = self.files.borrow_mut();
        if let Some(existing) = files.get(&file_id) {
            return Err(*existing);
        }
        files.insert(file_id, purpose);
        Ok(PendingDownload {
            file_id,
            files: Rc::clone(&self.files),
        })
    }
}

pub(crate) struct PendingDownload {
    file_id: FileId,
    files: Rc<RefCell<HashMap<FileId, DownloadPurpose>>>,
}

impl Drop for PendingDownload {
    fn drop(&mut self) {
        self.files.borrow_mut().remove(&self.file_id);
    }
}

/// What is said when a file is asked for while it is still downloading: that
/// it is, how far it has come, and what will happen when it is done.
/// `in_progress` is the first of those, worded for the kind of media.
pub(crate) fn still_downloading(
    session: &Session,
    file_id: FileId,
    in_progress: String,
    purpose: DownloadPurpose,
) -> String {
    let said = match session
        .store
        .file(file_id)
        .and_then(|file| file.download_progress())
    {
        Some(progress) => t!(
            "media-download-progress",
            state = in_progress,
            progress = tg_summary::download_progress_text(progress)
        ),
        None => in_progress,
    };
    format!("{said}. {}", pending_purpose_sentence(purpose))
}

fn pending_purpose_sentence(purpose: DownloadPurpose) -> String {
    match purpose {
        DownloadPurpose::Open => t!("media-download-pending-open"),
        DownloadPurpose::Save => t!("media-download-pending-save"),
        DownloadPurpose::Play => t!("media-download-pending-play"),
    }
}

/// The application-wide services every media surface needs: what speaks for
/// it, what it plays through, and where the volume it is left at is kept.
///
/// They travel together because every one of them reaches the innermost
/// player: the announcer says what a backend could not do, the devices are
/// re-resolved at each backend start, and the volume is read when a player
/// opens and written back when the user changes it.
#[derive(Clone)]
pub struct MediaEnv {
    pub announcer: Announcer,
    pub audio: Audio,
    pub prefs: Prefs,
}

impl MediaEnv {
    pub fn new(announcer: &Announcer, audio: &Audio, prefs: &Prefs) -> MediaEnv {
        MediaEnv {
            announcer: announcer.clone(),
            audio: audio.clone(),
            prefs: prefs.clone(),
        }
    }
}

/// Downloads the message's media if needed and opens the right surface for
/// it: a picture window, a video window, an audio player, or the system
/// handler for documents.
pub fn open(
    session: &Arc<Session>,
    env: &MediaEnv,
    pending_downloads: &PendingDownloads,
    parent: &gtk::Window,
    message: &Message,
    playback_speed: f64,
) {
    let announcer = &env.announcer;
    let Some((kind, file)) = message.content.media() else {
        announcer.announce(Class::Info, &t!("media-nothing-to-open"));
        return;
    };
    let file_id = file.id;
    let title = tg_summary::content_summary(&message.content);
    let caption = message.content.caption().to_owned();
    let chat_id = message.chat_id;
    let message_id = message.id;
    // Existence-checked, as every other read of a cached path here is: a file
    // TDLib still calls downloaded may have been evicted, and
    // `ensure_local_file` below then fetches it again — a download that must
    // hold the reservation and be announced like any other.
    let needs_download = ready_existing_path(file).is_none();

    let pending_download = if needs_download {
        match pending_downloads.begin(file_id, DownloadPurpose::Open) {
            Ok(pending) => Some(pending),
            Err(purpose) => {
                // Asked again while it downloads: how far it has come, and
                // what it is downloading for. Nothing more is queued.
                let in_progress = t!("media-download-in-progress", kind = kind_key(kind));
                announcer.announce(
                    Class::Info,
                    &still_downloading(session, file_id, in_progress, purpose),
                );
                return;
            }
        }
    } else {
        None
    };

    if needs_download {
        announcer.announce(Class::Info, &t!("media-downloading", kind = kind_key(kind)));
    }

    let session = Arc::clone(session);
    let env = env.clone();
    let announcer = env.announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        // Keep the reservation until every success and failure path finishes.
        let _pending_download = pending_download;
        let file = match session.ensure_local_file(file_id).await {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(error = %e, "media download failed");
                announcer.announce(
                    Class::Urgent,
                    &t!("media-download-failed", kind = kind_key(kind)),
                );
                return;
            }
        };
        let Some(path) = file.ready_path() else {
            announcer.announce(
                Class::Urgent,
                &t!("media-unavailable", kind = kind_key(kind)),
            );
            return;
        };

        // Clears the "Not played" state on voice and round messages, exactly
        // as opening them in any other client does.
        if matches!(kind, MediaKind::Voice | MediaKind::VideoNote) {
            session.open_message_content(chat_id, message_id);
        }
        if needs_download {
            announcer.announce(Class::Info, &t!("media-ready", kind = kind_key(kind)));
        }

        match kind {
            MediaKind::Photo => present_photo(&parent, &announcer, &title, path, &caption).await,
            MediaKind::Video | MediaKind::Animation | MediaKind::VideoNote => {
                present_video(&parent, &env, &title, path)
            }
            MediaKind::Audio | MediaKind::Voice => present_audio(
                &parent,
                &env,
                &title,
                path,
                playback_speed,
                prefers_mpv_audio(kind),
            ),
            MediaKind::Document => open_externally(Some(&parent), path, &announcer),
        }
    });
}

/// Opens with the best preview already at hand and progressively replaces it
/// with the full profile picture as TDLib downloads it.
///
/// Every picture this viewer shows, the preview included, is measured and
/// decoded on a worker thread first (`decode_picture`); the window is
/// presented once the preview has been, so it opens with the preview in it,
/// as `present_photo` opens with its photo.
pub fn open_profile_photo(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    title: &str,
    photo: &ChatPhoto,
) {
    let viewer_title = t!("media-profile-picture-title", title = title);
    let (window, content) = shell(parent, announcer, &viewer_title);

    let picture = gtk::Picture::new();
    picture.set_vexpand(true);
    picture.set_can_shrink(true);
    picture.set_accessible_role(gtk::AccessibleRole::Img);
    picture.set_focusable(true);
    picture.update_property(&[
        gtk::accessible::Property::Label(&viewer_title),
        gtk::accessible::Property::Description(&t!("media-profile-picture-description")),
    ]);
    content.append(&picture);

    let status = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status);

    let progress = gtk::ProgressBar::builder().show_text(true).build();
    progress.update_property(&[gtk::accessible::Property::Label(&t!(
        "media-profile-picture-progress"
    ))]);
    progress.set_visible(false);
    content.append(&progress);

    let action = gtk::Button::with_label(&t!("media-profile-picture-cancel"));
    action.update_property(&[gtk::accessible::Property::Description(&t!(
        "media-profile-picture-cancel-description"
    ))]);
    action.set_visible(false);
    content.append(&action);

    let small = session
        .store
        .file(photo.small.id)
        .unwrap_or_else(|| photo.small.clone());
    let big = session
        .store
        .file(photo.big.id)
        .unwrap_or_else(|| photo.big.clone());
    let state = Rc::new(ProfilePhotoViewer {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        picture,
        status,
        progress,
        action: action.clone(),
        small,
        big,
        minithumbnail: photo.minithumbnail.clone(),
        generation: Cell::new(0),
        downloading: Cell::new(false),
        full_ready: Cell::new(false),
        full_refused: Cell::new(false),
        file_task: RefCell::new(None),
    });

    {
        let weak = Rc::downgrade(&state);
        action.connect_clicked(move |_| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            if state.downloading.get() {
                cancel_profile_full_download(&state);
            } else if !state.full_ready.get() {
                start_profile_full_download(&state, 32);
            }
        });
    }

    // Retain the state exactly for the modal's lifetime, and stop only the
    // UI subscription on close. TDLib may finish the cache download in the
    // background.
    {
        let state = Rc::clone(&state);
        window.connect_close_request(move |_| {
            abort_profile_file_task(&state);
            glib::Propagation::Proceed
        });
    }
    // Held strongly until the window is presented: nothing can close a
    // window that is not on screen yet.
    glib::spawn_future_local(async move {
        show_profile_photo_preview(&state).await;
        if !state.full_ready.get() {
            // The small picture is still worth having when the full one was
            // refused: it is the only one this viewer can show.
            start_profile_thumbnail_download(&state);
            if !state.full_refused.get() {
                start_profile_full_download(&state, 16);
                state
                    .announcer
                    .announce(Class::Info, &t!("media-profile-picture-opened"));
            }
        }
        window.present();
        state.picture.grab_focus();
    });
}

struct ProfilePhotoViewer {
    session: Arc<Session>,
    announcer: Announcer,
    picture: gtk::Picture,
    status: gtk::Label,
    progress: gtk::ProgressBar,
    action: gtk::Button,
    small: FileRef,
    big: FileRef,
    minithumbnail: Vec<u8>,
    generation: Cell<u64>,
    downloading: Cell<bool>,
    full_ready: Cell<bool>,
    /// The full-size picture is on disk and too large to decode here.
    /// Downloading it again would only refuse it again — and say so twice.
    full_refused: Cell<bool>,
    file_task: RefCell<Option<glib::JoinHandle<()>>>,
}

/// The best picture already at hand: the full one, else the small one, else
/// the minithumbnail the chat photo carries. Each is decoded only when the
/// one before it is missing or refused.
async fn show_profile_photo_preview(state: &Rc<ProfilePhotoViewer>) {
    if let Some(path) = ready_existing_path(&state.big) {
        if show_profile_photo(state, decode_picture(path).await, true) {
            return;
        }
        state.full_refused.set(true);
    }
    if let Some(path) = ready_existing_path(&state.small) {
        if show_profile_photo(state, decode_picture(path).await, false) || state.full_refused.get()
        {
            return;
        }
    }
    if !state.minithumbnail.is_empty() {
        if let DecodedPicture::Ready(texture) =
            decode_picture_bytes(state.minithumbnail.clone()).await
        {
            state.picture.set_paintable(Some(&texture));
            state
                .status
                .set_label(&t!("media-profile-picture-low-resolution"));
            return;
        }
    }
    // A refused full picture is not downloaded again, so "downloading" would
    // be false; the status keeps saying why nothing is shown.
    if !state.full_refused.get() {
        state
            .status
            .set_label(&t!("media-profile-picture-downloading"));
    }
}

fn start_profile_thumbnail_download(state: &Rc<ProfilePhotoViewer>) {
    if state.small.id == 0
        || state.small.id == state.big.id
        || ready_existing_path(&state.small).is_some()
    {
        return;
    }
    let session = Arc::clone(&state.session);
    let file_id = state.small.id;
    let weak = Rc::downgrade(state);
    // The viewer, while the small picture is still worth showing in it: not
    // once it has closed, nor over the full picture.
    let current = move || weak.upgrade().filter(|state| !state.full_ready.get());
    glib::spawn_future_local(async move {
        let result = session.ensure_local_file_at_priority(file_id, 1).await;
        let Some(path) = result.as_ref().ok().and_then(ready_existing_path) else {
            return;
        };
        if current().is_none() {
            return;
        }
        // Asked again after the decode: the window may have closed, or the
        // full picture arrived, in the meantime.
        let picture = decode_picture(path).await;
        if let Some(state) = current() {
            show_profile_photo(&state, picture, false);
        }
    });
}

fn start_profile_full_download(state: &Rc<ProfilePhotoViewer>, priority: i64) {
    if state.big.id == 0
        || state.full_ready.get()
        || state.full_refused.get()
        || state.downloading.replace(true)
    {
        return;
    }
    let generation = state.generation.get() + 1;
    state.generation.set(generation);
    state.progress.set_fraction(0.0);
    state
        .progress
        .set_text(Some(&t!("media-profile-picture-downloading-full")));
    state.progress.set_visible(true);
    let cancel = t!("media-profile-picture-cancel");
    state.action.set_label(&cancel);
    state
        .action
        .update_property(&[gtk::accessible::Property::Label(&cancel)]);
    state.action.set_visible(true);
    state
        .status
        .set_label(&t!("media-profile-picture-downloading-full-resolution"));

    abort_profile_file_task(state);
    let mut events = state.session.subscribe(EventFilter::File(state.big.id));
    let weak = Rc::downgrade(state);
    let task = glib::spawn_future_local(async move {
        while let Some(event) = events.recv().await {
            if !matches!(event, SemanticEvent::FileUpdated { .. }) {
                continue;
            }
            let Some(state) = weak.upgrade() else {
                return;
            };
            if state.generation.get() != generation || !state.downloading.get() {
                return;
            }
            if let Some(file) = state.session.store.file(state.big.id) {
                update_profile_download_progress(&state, &file);
            }
        }
    });
    *state.file_task.borrow_mut() = Some(task);

    let session = Arc::clone(&state.session);
    let file_id = state.big.id;
    let weak = Rc::downgrade(state);
    // The viewer, while this is still the download it waits for: a cancel, a
    // later download or the window closing makes the answer stale.
    let current = move || {
        weak.upgrade()
            .filter(|state| state.generation.get() == generation && state.downloading.get())
    };
    glib::spawn_future_local(async move {
        let result = session
            .ensure_local_file_at_priority(file_id, priority)
            .await;
        if current().is_none() {
            return;
        }
        let picture = match result.as_ref().ok().and_then(ready_existing_path) {
            Some(path) => Some(decode_picture(path).await),
            None => None,
        };
        // Asked again after the decode, which a cancel may have overtaken.
        let Some(state) = current() else {
            return;
        };
        match result {
            Ok(_) => match picture {
                Some(picture) => finish_profile_full_download(&state, picture),
                None => {
                    fail_profile_full_download(&state, &t!("media-profile-picture-unavailable"))
                }
            },
            Err(error) => {
                tracing::warn!(%error, "profile picture download failed");
                fail_profile_full_download(&state, &t!("media-profile-picture-download-failed"));
            }
        }
    });
}

fn update_profile_download_progress(state: &Rc<ProfilePhotoViewer>, file: &FileRef) {
    let total = file.best_size();
    if total > 0 {
        let fraction = (file.downloaded_size.max(0) as f64 / total as f64).clamp(0.0, 1.0);
        state.progress.set_fraction(fraction);
        state.progress.set_text(Some(&t!(
            "media-profile-picture-downloading-percent",
            percent = tg_i18n::fixed(fraction * 100.0, 0)
        )));
    } else {
        state.progress.pulse();
        state
            .progress
            .set_text(Some(&t!("media-profile-picture-downloading-full")));
    }
}

fn finish_profile_full_download(state: &Rc<ProfilePhotoViewer>, picture: DecodedPicture) {
    let shown = show_profile_photo(state, picture, true);
    state.downloading.set(false);
    state.progress.set_visible(false);
    state.action.set_visible(false);
    abort_profile_file_task(state);
    if !shown {
        // Already said, and nothing more can be done here: a second download
        // would bring back the same picture.
        state.full_refused.set(true);
        return;
    }
    state
        .announcer
        .announce(Class::Info, &t!("media-profile-picture-ready"));
}

fn fail_profile_full_download(state: &Rc<ProfilePhotoViewer>, message: &str) {
    state.downloading.set(false);
    state.progress.set_visible(false);
    let download = t!("media-profile-picture-download");
    state.action.set_label(&download);
    state
        .action
        .update_property(&[gtk::accessible::Property::Label(&download)]);
    state.action.set_visible(true);
    state.status.set_label(message);
    abort_profile_file_task(state);
    state.announcer.announce(Class::Urgent, message);
}

fn cancel_profile_full_download(state: &Rc<ProfilePhotoViewer>) {
    state.generation.set(state.generation.get() + 1);
    state.downloading.set(false);
    state.session.cancel_file_download(state.big.id);
    state.progress.set_visible(false);
    let download = t!("media-profile-picture-download");
    state.action.set_label(&download);
    state
        .action
        .update_property(&[gtk::accessible::Property::Label(&download)]);
    state.action.set_visible(true);
    state
        .status
        .set_label(&t!("media-profile-picture-cancelled-status"));
    abort_profile_file_task(state);
    state
        .announcer
        .announce(Class::Info, &t!("media-profile-picture-cancelled"));
}

/// Shows a picture `decode_picture` read, or refuses it — saying so — when it
/// was too large to decode here. Returns whether it is now on screen.
///
/// One the decoder could not read leaves the picture blank, which is what
/// `gtk::Picture::set_filename` did with such a file before the decode moved
/// off the main loop.
fn show_profile_photo(state: &Rc<ProfilePhotoViewer>, picture: DecodedPicture, full: bool) -> bool {
    let texture = match picture {
        DecodedPicture::Ready(texture) => Some(texture),
        DecodedPicture::Refused => {
            let too_large = t!("media-profile-picture-too-large");
            state.status.set_label(&too_large);
            state.announcer.announce(Class::Urgent, &too_large);
            return false;
        }
        DecodedPicture::Unreadable => None,
    };
    state.picture.set_paintable(texture.as_ref());
    state.full_ready.set(full);
    state
        .picture
        .update_property(&[gtk::accessible::Property::Description(&if full {
            t!("media-profile-picture-full")
        } else {
            t!("media-profile-picture-small-description")
        })]);
    state.status.set_label(&if full {
        t!("media-profile-picture-full")
    } else {
        t!("media-profile-picture-small-status")
    });
    true
}

fn ready_existing_path(file: &FileRef) -> Option<&str> {
    file.ready_path()
        .filter(|path| std::path::Path::new(path).exists())
}

fn abort_profile_file_task(state: &Rc<ProfilePhotoViewer>) {
    if let Some(task) = state.file_task.borrow_mut().take() {
        task.abort();
    }
}

/// Hands the file to whatever the desktop registered for it. This is the
/// document path, the "Open in media player" button, and the fallback when
/// GStreamer has no decoder for the format.
///
/// A file the desktop would *run* rather than read is confirmed first
/// (`tg_core::launch::file_risk`), and `parent` is what makes that possible:
/// where there is no window to hang a dialog off — a playback fallback deep
/// inside a player — the risky file is refused instead, which is the same
/// "refuse rather than warn" shape `attach.rs` uses. Handing it over anyway
/// with a spoken warning would be a warning nobody hears: the confirmation
/// this replaces was `Chatter`, which is silent at the default verbosity.
pub fn open_externally(parent: Option<&gtk::Window>, path: &str, announcer: &Announcer) {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned());
    let parent = parent.cloned();
    let path = path.to_owned();
    let announcer = announcer.clone();
    glib::spawn_future_local(async move {
        let risk = match tg_core::launch::file_risk(&name) {
            Some(risk) => Some(risk),
            None => resolved_type_risk(&path).await,
        };
        let Some(risk) = risk else {
            launch_file(&path, &announcer);
            return;
        };
        let Some(parent) = parent else {
            announcer.announce(Class::Urgent, &tg_summary::open_risky_file_refusal(&name));
            return;
        };
        let dialog = adw::AlertDialog::new(
            Some(&tg_summary::open_risky_file_question(&name, risk)),
            Some(&tg_summary::open_risky_file_detail(risk)),
        );
        dialog.add_responses(&[
            ("cancel", t!("common-cancel").as_str()),
            ("open", t!("common-open").as_str()),
        ]);
        // Cancel is the default and the close response: the user got here
        // expecting a document to be read to them.
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("open", adw::ResponseAppearance::Destructive);
        if dialog.choose_future(Some(&parent)).await == "open" {
            launch_file(&path, &announcer);
        } else {
            announcer.announce(Class::Info, &t!("media-not-opened"));
        }
    });
}

/// The risk of the content type the desktop will resolve for `path` — the
/// same query `launch_default_for_uri` makes, which sniffs the bytes when the
/// name does not settle it. A file whose type cannot be read is treated as a
/// local web page: asking is the safe answer to "we could not tell".
///
/// Asked asynchronously: the sniff reads the file, and on a slow disk that
/// read would otherwise hold up the main loop and every announcement on it.
async fn resolved_type_risk(path: &str) -> Option<tg_core::launch::FileRisk> {
    let info = gio::File::for_path(path)
        .query_info_future(
            gio::FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE,
            gio::FileQueryInfoFlags::NONE,
            glib::Priority::DEFAULT,
        )
        .await;
    let Some(resolved) = info.ok().and_then(|info| info.content_type()) else {
        return Some(tg_core::launch::FileRisk::LocalWebPage);
    };
    tg_core::launch::content_type_risk(|kind| gio::content_type_is_a(&resolved, kind))
}

/// The launch itself, once the policy has allowed it.
///
/// Announced at `Info`, not `Chatter`: something outside Lingram is now
/// running with this user's privileges, and `Chatter` is silent at the
/// default verbosity tier, so the old confirmation gave no signal at all
/// under normal settings.
fn launch_file(path: &str, announcer: &Announcer) {
    let uri = gio::File::for_path(path).uri();
    match gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        Ok(()) => announcer.announce(Class::Info, &t!("media-opened-externally")),
        Err(e) => {
            tracing::warn!(error = %e, "launching the default application failed");
            announcer.announce(Class::Urgent, &t!("media-no-application"));
        }
    }
}

/// Copies the message's media out of TDLib's cache to a user-chosen path,
/// downloading it first when it is not complete.
///
/// A download started here is announced, reserved for saving and followed to
/// the end like one started by opening the file, and the save dialog comes
/// when it is done. While it runs, opening the same file says how far it has
/// come instead of opening it as well when it arrives.
pub(crate) fn save(
    session: &Arc<Session>,
    announcer: &Announcer,
    pending_downloads: &PendingDownloads,
    parent: &gtk::Window,
    message: &Message,
) {
    let Some((kind, file)) = message.content.media() else {
        return;
    };
    let file_id = file.id;
    let needs_download = ready_existing_path(file).is_none();
    let pending_download = if needs_download {
        match pending_downloads.begin(file_id, DownloadPurpose::Save) {
            Ok(pending) => Some(pending),
            Err(purpose) => {
                let in_progress = t!("media-download-in-progress", kind = kind_key(kind));
                announcer.announce(
                    Class::Info,
                    &still_downloading(session, file_id, in_progress, purpose),
                );
                return;
            }
        }
    } else {
        None
    };
    if needs_download {
        announcer.announce(
            Class::Info,
            &format!(
                "{}. {}",
                t!("media-downloading", kind = kind_key(kind)),
                pending_purpose_sentence(DownloadPurpose::Save)
            ),
        );
    }
    let suggested = message.content.suggested_file_name();
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        // Held until the dialog has been answered: while it is up, Enter on
        // the message must not start another action on the same file.
        let _pending_download = pending_download;
        let file = match session.ensure_local_file(file_id).await {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(error = %e, "download before save failed");
                announcer.announce(
                    Class::Urgent,
                    &t!("media-download-failed", kind = kind_key(kind)),
                );
                return;
            }
        };
        let Some(source) = file.ready_path().map(str::to_owned) else {
            announcer.announce(Class::Urgent, &t!("media-file-unavailable"));
            return;
        };
        if needs_download {
            // The dialog may come long after the request: say why it is here.
            announcer.announce(
                Class::Info,
                &format!(
                    "{}. {}",
                    t!("media-ready", kind = kind_key(kind)),
                    t!("media-save-choose")
                ),
            );
        }
        let dialog = gtk::FileDialog::builder()
            .title(t!("media-save-as"))
            .initial_name(&suggested)
            .modal(true)
            .build();
        let destination = match dialog.save_future(Some(&parent)).await {
            Ok(destination) => destination,
            // Dismissing the dialog is the user's answer, and says nothing.
            Err(error)
                if error.matches(gtk::DialogError::Dismissed)
                    || error.matches(gtk::DialogError::Cancelled) =>
            {
                return;
            }
            // A dialog that could not open, a file-chooser portal that
            // failed, arrives the same way, after the user pressed Save or
            // heard "choose where to save it": silence would leave them
            // waiting for a dialog that never comes.
            Err(error) => {
                tracing::warn!(%error, "the save dialog failed");
                announcer.announce(
                    Class::Urgent,
                    &t!("media-save-failed", error = error.message()),
                );
                return;
            }
        };
        let Some(destination) = destination.path() else {
            announcer.announce(Class::Urgent, &t!("media-location-not-writable"));
            return;
        };
        // On a worker thread: a video can be gigabytes, and a copy on the main
        // loop freezes the window and every announcement until it is done.
        let copied = {
            let destination = destination.clone();
            gio::spawn_blocking(move || std::fs::copy(&source, &destination))
                .await
                .unwrap_or_else(|_| Err(std::io::Error::other("the copy was interrupted")))
        };
        match copied {
            // The whole path, not the basename. A sighted user reads the
            // folder off the dialog they just confirmed; here the
            // announcement is the only account of where the file went, and
            // the proposed name came from the sender. Inside a Flatpak the
            // dialog may answer with the document portal's own path, which
            // is resolved to the user's (invariant 185); when the portal
            // cannot say, the name is read with the folder left as chosen,
            // never the sandbox's path.
            Ok(_) => match crate::document_portal::spoken_path(&destination).await {
                Some(path) => announcer.announce(
                    Class::Info,
                    &t!("media-saved-as", path = path.display().to_string()),
                ),
                None => announcer.announce(
                    Class::Info,
                    &t!(
                        "media-saved-in-chosen-folder",
                        name = destination
                            .file_name()
                            .unwrap_or(destination.as_os_str())
                            .to_string_lossy()
                            .into_owned()
                    ),
                ),
            },
            Err(e) => {
                tracing::warn!(error = %e, "saving media failed");
                announcer.announce(
                    Class::Urgent,
                    &t!("media-save-failed", error = e.to_string()),
                );
            }
        }
    });
}

/// The kind of media as the catalog's selectors name it: each download
/// sentence is written whole for every kind, because the noun's case and
/// position differ between languages.
fn kind_key(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Photo => "photo",
        MediaKind::Video => "video",
        MediaKind::Animation => "gif",
        MediaKind::Audio => "music",
        MediaKind::Voice => "voice",
        MediaKind::VideoNote => "round",
        MediaKind::Document => "document",
    }
}

fn prefers_mpv_audio(kind: MediaKind) -> bool {
    matches!(kind, MediaKind::Audio)
}

/// Common window shell: modal, titled with the narration text, Escape closes.
///
/// The announcer is not optional. `gtk_accessible_announce` emits from one
/// node and a screen reader follows the focused window, so a window that
/// speaks — and every one of these does — has to register itself or its
/// announcements are made in the shell window the user is no longer in. This
/// is the same registration the call windows and split view's conversation
/// window make.
fn shell(parent: &gtk::Window, announcer: &Announcer, title: &str) -> (gtk::Window, gtk::Box) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(760)
        .default_height(560)
        .build();
    announcer.add_root(&window);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    window.set_child(Some(&content));

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    // Weakly: the controller belongs to the window, and a window that holds
    // itself is never disposed (invariant 167), so its `destroy` handlers,
    // which stop the players' timers, would never run.
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                // A popup owns Escape while it is up: this controller captures
                // at the window, so without the check the first Escape out of
                // the speed list would close the whole player instead of the
                // list.
                if crate::focus::focus_is_inside_popover(&window) {
                    return glib::Propagation::Proceed;
                }
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(keys);

    (window, content)
}

/// Whether the picture at `path` may be decoded in this process: its header
/// is read and measured first (`tg_core::image`), because the decoder
/// allocates for whatever pixel count the header claims and the process it
/// would kill holds every account.
fn picture_within_limits(path: &str) -> bool {
    use std::io::Read;
    let mut header = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(tg_core::image::HEADER_PROBE_BYTES as u64)
                .read_to_end(&mut header)
        })
        .is_ok_and(|_| tg_core::image::within_limits(&header))
}

/// A picture read and decoded for one of the viewers, or why it was not.
enum DecodedPicture {
    Ready(gtk::gdk::Texture),
    /// Its header refused it (`tg_core::image::within_limits`): too large to
    /// decode here, or a header this client cannot measure.
    Refused,
    /// Measured and allowed, but the decoder could not read it.
    Unreadable,
}

/// The header check and the decode behind it, on a worker thread. Both read
/// the file, and a large photo read and decoded on the main loop holds up the
/// window and every announcement queued on it — the reason
/// `resolved_type_risk` and `save` already leave it. The check still comes
/// first: the decoder allocates for whatever the header declares, on any
/// thread, in the one process that holds every account.
///
/// `gdk_texture_new_from_filename` is documented as thread-safe for exactly
/// this, and a `GdkTexture` is immutable once made, so it crosses back to the
/// main loop as it is.
async fn decode_picture(path: &str) -> DecodedPicture {
    let path = path.to_owned();
    gio::spawn_blocking(move || {
        if !picture_within_limits(&path) {
            return DecodedPicture::Refused;
        }
        match gtk::gdk::Texture::from_filename(&path) {
            Ok(texture) => DecodedPicture::Ready(texture),
            Err(error) => {
                tracing::warn!(%error, "a photo could not be decoded");
                DecodedPicture::Unreadable
            }
        }
    })
    .await
    .unwrap_or(DecodedPicture::Unreadable)
}

/// [`decode_picture`] for a picture already in memory: the minithumbnail a
/// chat photo carries. Measured first like any file, because the decoder
/// allocates for whatever its header declares, however few bytes follow.
async fn decode_picture_bytes(bytes: Vec<u8>) -> DecodedPicture {
    gio::spawn_blocking(move || {
        if !tg_core::image::within_limits(&bytes) {
            return DecodedPicture::Refused;
        }
        match gtk::gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)) {
            Ok(texture) => DecodedPicture::Ready(texture),
            Err(_) => DecodedPicture::Unreadable,
        }
    })
    .await
    .unwrap_or(DecodedPicture::Unreadable)
}

async fn present_photo(
    parent: &gtk::Window,
    announcer: &Announcer,
    title: &str,
    path: &str,
    caption: &str,
) {
    let texture = match decode_picture(path).await {
        DecodedPicture::Ready(texture) => Some(texture),
        DecodedPicture::Refused => {
            // Refused rather than risked; the file stays reachable through
            // the desktop's own viewer, a separate process, behind the same
            // checks every downloaded file gets.
            announcer.announce(Class::Urgent, &t!("media-picture-too-large"));
            open_externally(Some(parent), path, announcer);
            return;
        }
        // What `gtk::Picture::for_filename` did with a file it could not
        // read, which this replaces: the window opens, named, with nothing
        // drawn in it.
        DecodedPicture::Unreadable => None,
    };
    let (window, content) = shell(parent, announcer, title);

    let picture = gtk::Picture::new();
    picture.set_paintable(texture.as_ref());
    picture.set_vexpand(true);
    picture.set_can_shrink(true);
    // The image is the content, so it carries the description; without this
    // it is an unnamed node a screen reader can only call "image".
    picture.set_accessible_role(gtk::AccessibleRole::Img);
    picture.update_property(&[gtk::accessible::Property::Label(title)]);
    picture.set_focusable(true);
    content.append(&picture);

    if !caption.is_empty() {
        let label = gtk::Label::builder()
            .label(caption)
            .wrap(true)
            .xalign(0.0)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        content.append(&label);
    }

    window.present();
    picture.grab_focus();
}

#[derive(Clone)]
struct VideoPlayer {
    inner: Rc<VideoPlayerInner>,
}

/// The bookkeeping every player keeps whichever backend is behind it.
///
/// Both players fall back from libmpv to GStreamer and then to the system
/// player, so the generation that invalidates a late answer, the reported
/// state, the volume that has to survive a backend swap, and the one-shot
/// escape hatch are identical in each. They were written twice; a rule fixed
/// in one copy silently missed the other.
struct PlayerCore {
    generation: Cell<u64>,
    state: Cell<PlayerState>,
    /// No backend has reported playing or paused yet: the file is still
    /// being opened. `Idle` alone would name the button "Finished" for a
    /// file that has not started, while GStreamer's probe takes seconds.
    loading: Cell<bool>,
    /// Output level, 1.0 being the file's own. Owned here rather than read
    /// back from the backend, so it survives the libmpv-to-GStreamer
    /// fallback and reads the same whichever one is playing.
    volume: Cell<f64>,
    /// Where the volume comes from and where it goes back to. A level the
    /// user chose is a preference like any other: it opens the next file too,
    /// rather than being forgotten with the window it was set in.
    prefs: Prefs,
    listeners: RefCell<Vec<PlaybackStateHandler>>,
    announcer: Announcer,
    audio: Audio,
    path: String,
    opened_externally: Cell<bool>,
}

impl PlayerCore {
    /// Whether this is still the load the caller was registered for. A
    /// backend that has been replaced — by a fallback, or by the next file —
    /// goes on sending events, and acting on one would report the state of
    /// something nobody is playing.
    fn is_current(&self, generation: u64) -> bool {
        self.generation.get() == generation
    }

    fn new(env: &MediaEnv, path: &str) -> Self {
        Self {
            generation: Cell::new(0),
            state: Cell::new(PlayerState::Idle),
            loading: Cell::new(true),
            volume: Cell::new(env.prefs.get().media_volume),
            prefs: env.prefs.clone(),
            listeners: RefCell::new(Vec::new()),
            announcer: env.announcer.clone(),
            audio: env.audio.clone(),
            path: path.to_owned(),
            opened_externally: Cell::new(false),
        }
    }

    fn connect_state(&self, handler: impl Fn(ButtonState) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(handler));
    }

    fn shown(&self) -> ButtonState {
        if self.loading.get() {
            ButtonState::Loading
        } else {
            ButtonState::Player(self.state.get())
        }
    }

    /// Invalidates whatever is in flight: a backend answering for an earlier
    /// generation is answering for a file the user has left.
    fn next_generation(&self) -> u64 {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        generation
    }

    /// A backend's state. Playing or paused ends the loading; `Idle` does
    /// not, since a backend being replaced reports it on its way out.
    fn set_state(&self, state: PlayerState) {
        self.change(|core| {
            core.state.set(state);
            if state != PlayerState::Idle {
                core.loading.set(false);
            }
        });
    }

    /// A backend is being started, by a fallback or for the first time.
    fn start_loading(&self) {
        self.change(|core| core.loading.set(true));
    }

    /// Runs `edit` and tells the listeners if what the button shows changed.
    fn change(&self, edit: impl FnOnce(&Self)) {
        let before = self.shown();
        edit(self);
        let after = self.shown();
        if before == after {
            return;
        }
        // Copied out first: a `for` loop keeps the `borrow()` guard of its
        // iterator expression until the loop ends, and a listener that
        // registers another (`connect_state`) would then find the list
        // still borrowed.
        let listeners = self.listeners.borrow().clone();
        for listener in listeners {
            listener(after);
        }
    }

    fn set_volume(&self, volume: f64) {
        let volume = volume.clamp(0.0, 1.0);
        self.volume.set(volume);
        self.prefs.record(|settings| settings.media_volume = volume);
    }

    /// Last resort: nothing here can play the file, so hand it to the desktop
    /// once and say so.
    fn final_failure(&self, message: &str) {
        self.change(|core| {
            core.state.set(PlayerState::Idle);
            core.loading.set(false);
        });
        self.announcer.announce(Class::Urgent, message);
        if !self.opened_externally.replace(true) {
            open_externally(None, &self.path, &self.announcer);
        }
    }
}

struct VideoPlayerInner {
    backend: RefCell<Option<VideoBackend>>,
    display: RefCell<Option<gtk::Widget>>,
    stack: gtk::Stack,
    core: PlayerCore,
}

#[derive(Clone)]
enum VideoBackend {
    Mpv(mpv::Player),
    Gstreamer(gtk::MediaFile),
}

impl VideoPlayer {
    fn new(stack: &gtk::Stack, env: &MediaEnv, path: &str) -> Self {
        let player = Self {
            inner: Rc::new(VideoPlayerInner {
                backend: RefCell::new(None),
                display: RefCell::new(None),
                stack: stack.clone(),
                core: PlayerCore::new(env, path),
            }),
        };
        player.start_mpv();
        player
    }

    fn connect_state(&self, handler: impl Fn(ButtonState) + 'static) {
        self.inner.core.connect_state(handler);
    }

    fn shown(&self) -> ButtonState {
        self.inner.core.shown()
    }

    fn toggle(&self) -> PlayerState {
        let state = match self.backend() {
            Some(VideoBackend::Mpv(player)) => player.toggle(),
            Some(VideoBackend::Gstreamer(media)) => {
                if media.is_playing() {
                    media.pause();
                    PlayerState::Paused
                } else {
                    media.play();
                    PlayerState::Playing
                }
            }
            None => PlayerState::Idle,
        };
        self.set_state(state);
        state
    }

    fn position(&self) -> Option<f64> {
        match self.backend()? {
            VideoBackend::Mpv(player) => player.position(),
            VideoBackend::Gstreamer(media) => timestamp_seconds(media.timestamp()),
        }
    }

    fn duration(&self) -> Option<f64> {
        match self.backend()? {
            VideoBackend::Mpv(player) => player.duration(),
            VideoBackend::Gstreamer(media) => timestamp_seconds(media.duration()),
        }
    }

    fn seek_relative(&self, seconds: f64) {
        match self.backend() {
            Some(VideoBackend::Mpv(player)) => player.seek_relative(seconds),
            Some(VideoBackend::Gstreamer(media)) => {
                let target = (media.timestamp() + (seconds * 1_000_000.0) as i64).max(0);
                media.seek(target);
            }
            None => {}
        }
    }

    fn volume(&self) -> f64 {
        self.inner.core.volume.get()
    }

    fn set_volume(&self, volume: f64) {
        self.inner.core.set_volume(volume);
        self.apply_volume();
    }

    /// Pushes the stored level at whichever backend is in hand. Called again
    /// after every backend start, because neither one inherits it.
    fn apply_volume(&self) {
        let volume = self.inner.core.volume.get();
        match self.backend() {
            Some(VideoBackend::Mpv(player)) => {
                if let Err(error) = player.set_volume(volume) {
                    tracing::debug!(error = %error, "libmpv refused a volume change");
                }
            }
            Some(VideoBackend::Gstreamer(media)) => media.set_volume(volume),
            None => {}
        }
    }

    fn stop(&self) {
        self.next_generation();
        // Taken out before it is stopped: stopping reports a state, and the
        // borrow must not still be held when that reaches back in here.
        let backend = self.inner.backend.borrow_mut().take();
        if let Some(backend) = backend {
            match backend {
                VideoBackend::Mpv(player) => player.stop(),
                VideoBackend::Gstreamer(media) => media.pause(),
            }
        }
        self.set_state(PlayerState::Idle);
    }

    fn backend(&self) -> Option<VideoBackend> {
        self.inner.backend.borrow().clone()
    }

    fn start_mpv(&self) {
        let device = self.inner.core.audio.mpv_output();
        let player = match mpv::Player::new(true, device.as_deref()) {
            Ok(player) => player,
            Err(error) => {
                tracing::info!(error = %error, "optional libmpv video backend is unavailable");
                announce_mpv_fallback_once(&self.inner.core.announcer);
                self.start_gstreamer();
                return;
            }
        };
        let generation = self.next_generation();
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_state(move |state| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    VideoPlayer { inner }.set_state(state);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_finished(move || {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    inner
                        .core
                        .announcer
                        .announce(Class::Info, &t!("media-finished"));
                    VideoPlayer { inner }.set_state(PlayerState::Idle);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_failure(move |error| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    VideoPlayer { inner }.fallback_from_mpv(error);
                }
            });
        }
        let area = player.video_widget(&self.inner.core.path);
        *self.inner.backend.borrow_mut() = Some(VideoBackend::Mpv(player));
        self.apply_volume();
        self.show_display(area.upcast());
    }

    fn start_gstreamer(&self) {
        // The probe and the stream listing come first and take seconds.
        self.inner.core.start_loading();
        let generation = self.next_generation();
        let weak = Rc::downgrade(&self.inner);
        let wanted = {
            let weak = weak.clone();
            move || {
                weak.upgrade()
                    .is_some_and(|inner| inner.core.is_current(generation))
            }
        };
        probe_gstreamer(&self.inner.core.path, wanted, move |probe| {
            let Some(inner) = weak
                .upgrade()
                .filter(|inner| inner.core.generation.get() == generation)
            else {
                return;
            };
            let player = VideoPlayer { inner };
            match probe {
                GstreamerProbe::MissingPlugins(details) => {
                    player.final_failure(&playback_failure_message(true, &details))
                }
                GstreamerProbe::Ready | GstreamerProbe::Unknown => {
                    player.finish_start_gstreamer(generation);
                }
            }
        });
    }

    /// Lists the sound streams already open before the media file exists:
    /// GTK's pipeline prerolls — and so opens its stream — as soon as the
    /// file is set, not at `play()`, and a stream already open when the list
    /// is taken is never moved to the chosen speaker.
    fn finish_start_gstreamer(&self, generation: u64) {
        let weak = Rc::downgrade(&self.inner);
        self.inner.core.audio.route_foreign_streams(move || {
            // The window may have closed, or the player moved on, meanwhile.
            if let Some(inner) = weak
                .upgrade()
                .filter(|inner| inner.core.is_current(generation))
            {
                VideoPlayer { inner }.open_gstreamer(generation);
            }
        });
    }

    fn open_gstreamer(&self, generation: u64) {
        let media = gtk::MediaFile::for_filename(&self.inner.core.path);
        let picture = gtk::Picture::for_paintable(&media);
        picture.set_can_shrink(true);
        picture.set_vexpand(true);
        picture.set_focusable(false);
        picture.set_accessible_role(gtk::AccessibleRole::Presentation);
        {
            let weak = Rc::downgrade(&self.inner);
            media.connect_playing_notify(move |media| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    let state = if media.is_playing() {
                        PlayerState::Playing
                    } else {
                        PlayerState::Paused
                    };
                    VideoPlayer { inner }.set_state(state);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            media.connect_ended_notify(move |media| {
                // Also notified when `ended` goes back to false, as playing
                // or seeking after the end makes it; that is no ending.
                if !media.is_ended() {
                    return;
                }
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    inner
                        .core
                        .announcer
                        .announce(Class::Info, &t!("media-finished"));
                    VideoPlayer { inner }.set_state(PlayerState::Idle);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            media.connect_error_notify(move |media| {
                let Some(error) = media.error() else {
                    return;
                };
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    tracing::warn!(error = %error, "GStreamer video fallback failed");
                    VideoPlayer { inner }
                        .final_failure(&playback_failure_message(is_missing_decoder(&error), &[]));
                }
            });
        }
        *self.inner.backend.borrow_mut() = Some(VideoBackend::Gstreamer(media.clone()));
        self.apply_volume();
        self.show_display(picture.upcast());
        media.play();
    }

    fn fallback_from_mpv(&self, error: String) {
        tracing::warn!(error = %error, "libmpv video playback failed; trying GStreamer");
        self.inner
            .core
            .announcer
            .announce(Class::Info, &t!("media-mpv-video-failed"));
        // Before the stop, whose `Idle` would otherwise read as finished.
        self.inner.core.start_loading();
        // The generation is still this backend's, so the state `stop`
        // reports comes straight back through `set_state`; the borrow is
        // released before that can happen.
        let backend = self.inner.backend.borrow_mut().take();
        if let Some(VideoBackend::Mpv(player)) = backend {
            player.stop();
        }
        self.start_gstreamer();
    }

    fn final_failure(&self, message: &str) {
        self.inner.core.final_failure(message);
    }

    fn show_display(&self, widget: gtk::Widget) {
        // Released before the old widget goes: removing it unrealizes it, and
        // that runs the backend's own teardown handlers.
        let old = self.inner.display.borrow_mut().replace(widget.clone());
        if let Some(old) = old {
            self.inner.stack.remove(&old);
        }
        self.inner.stack.add_child(&widget);
        self.inner.stack.set_visible_child(&widget);
    }

    fn next_generation(&self) -> u64 {
        self.inner.core.next_generation()
    }

    fn set_state(&self, state: PlayerState) {
        self.inner.core.set_state(state);
    }
}

fn timestamp_seconds(timestamp: i64) -> Option<f64> {
    (timestamp >= 0).then_some(timestamp as f64 / 1_000_000.0)
}

#[derive(Debug)]
enum GstreamerProbe {
    Ready,
    MissingPlugins(Vec<String>),
    Unknown,
}

/// How long the discoverer may spend on one file before it gives up.
const DISCOVERY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// How often the main loop looks for the discoverer's answer.
const DISCOVERY_POLL: std::time::Duration = std::time::Duration::from_millis(50);
/// How long past its own timeout the discoverer is still waited for. Its
/// answer comes from its own thread, so the poll must not give up at the
/// moment the discoverer does, or a timed-out file reads as `Unknown` before
/// the discoverer has said so.
const DISCOVERY_GRACE: std::time::Duration = std::time::Duration::from_secs(1);
/// The polls the answer is waited for, derived from the three above so that
/// changing the discoverer's timeout cannot leave the poll shorter than it.
const DISCOVERY_POLLS: u32 = ((DISCOVERY_TIMEOUT.as_millis() + DISCOVERY_GRACE.as_millis())
    / DISCOVERY_POLL.as_millis()) as u32;

/// `GtkMediaFile` hides its GStreamer bus. Discovering only on the fallback
/// path gives us the structured missing-plugin result before starting that
/// private pipeline, without blocking GTK's main loop.
///
/// `wanted` is asked at every poll: once the player that asked has closed or
/// moved on, the discovery is stopped there and then, rather than kept — and
/// the main loop kept waking — until it answers for nobody.
fn probe_gstreamer(
    path: &str,
    wanted: impl Fn() -> bool + 'static,
    callback: impl FnOnce(GstreamerProbe) + 'static,
) {
    if !crate::voice::ensure_gstreamer() {
        callback(GstreamerProbe::Unknown);
        return;
    }
    let uri = match glib::filename_to_uri(path, None) {
        Ok(uri) => uri,
        Err(_) => {
            callback(GstreamerProbe::Unknown);
            return;
        }
    };
    let timeout = gst::ClockTime::from_mseconds(DISCOVERY_TIMEOUT.as_millis() as u64);
    let discoverer = match gstreamer_pbutils::Discoverer::new(timeout) {
        Ok(discoverer) => discoverer,
        Err(error) => {
            tracing::debug!(error = %error, "GStreamer media discovery is unavailable");
            callback(GstreamerProbe::Unknown);
            return;
        }
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    discoverer.connect_discovered(move |_, info, _| {
        let probe = match info.result() {
            gstreamer_pbutils::DiscovererResult::Ok => GstreamerProbe::Ready,
            gstreamer_pbutils::DiscovererResult::MissingPlugins => {
                // Installer details are deliberately not spoken: they are
                // backend identifiers, not useful codec names. Their presence
                // is the structured proof that this is a package problem.
                let count = info.missing_elements_installer_details().len().max(1);
                let details = vec![t!("media-missing-decoders", count = count)];
                GstreamerProbe::MissingPlugins(details)
            }
            _ => GstreamerProbe::Unknown,
        };
        let _ = sender.send(probe);
    });
    discoverer.start();
    if let Err(error) = discoverer.discover_uri_async(&uri) {
        discoverer.stop();
        tracing::debug!(error = %error, "GStreamer media discovery could not start");
        callback(GstreamerProbe::Unknown);
        return;
    }

    let callback = Rc::new(RefCell::new(Some(callback)));
    let attempts = Rc::new(Cell::new(0_u32));
    glib::timeout_add_local(DISCOVERY_POLL, move || {
        if !wanted() {
            discoverer.stop();
            return glib::ControlFlow::Break;
        }
        let probe = receiver.try_recv().ok().or_else(|| {
            let next = attempts.get() + 1;
            attempts.set(next);
            (next >= DISCOVERY_POLLS).then_some(GstreamerProbe::Unknown)
        });
        let Some(probe) = probe else {
            return glib::ControlFlow::Continue;
        };
        discoverer.stop();
        if let Some(callback) = callback.borrow_mut().take() {
            callback(probe);
        }
        glib::ControlFlow::Break
    });
}

fn present_video(parent: &gtk::Window, env: &MediaEnv, title: &str, path: &str) {
    let announcer = &env.announcer;
    let (window, content) = shell(parent, announcer, title);

    let stack = gtk::Stack::builder().vexpand(true).hexpand(true).build();
    content.append(&stack);
    let player = VideoPlayer::new(&stack, env, path);

    let play = player_play_button(PlayerKind::Video);
    content.append(&play);

    let scale = player_position_scale(&t!("media-video-position"), &tg_summary::player_keys(false));
    content.append(&scale);

    let elapsed = gtk::Label::builder()
        .label(t!("common-loading"))
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&elapsed);
    content.append(&external_button(&window, announcer, path));

    player.connect_state(play_button_follower(&play, PlayerKind::Video));
    update_play_button(&play, player.shown(), PlayerKind::Video);
    play.connect_clicked(glib::clone!(
        #[strong]
        player,
        move |_| {
            player.toggle();
        }
    ));

    let syncing = Rc::new(Cell::new(false));
    scale.connect_change_value(glib::clone!(
        #[strong]
        player,
        #[strong]
        syncing,
        move |_, _, value| {
            if !syncing.get() {
                if let Some(position) = player.position() {
                    player.seek_relative(value.max(0.0) - position);
                }
            }
            glib::Propagation::Proceed
        }
    ));

    let tick = glib::timeout_add_local(
        std::time::Duration::from_millis(TICK_MS),
        glib::clone!(
            #[strong]
            player,
            #[weak]
            scale,
            #[weak]
            elapsed,
            #[strong]
            syncing,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let (Some(duration), Some(position)) = (player.duration(), player.position())
                else {
                    return glib::ControlFlow::Continue;
                };
                if duration > 0.0 && (scale.adjustment().upper() - duration).abs() > 0.5 {
                    scale.set_range(0.0, duration);
                    scale.set_sensitive(true);
                }
                syncing.set(true);
                scale.set_value(position.clamp(0.0, duration.max(0.0)));
                syncing.set(false);
                elapsed.set_label(&elapsed_label(position, duration));
                glib::ControlFlow::Continue
            }
        ),
    );

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        player,
        #[strong]
        announcer,
        move |_, key, _, state| {
            // No speed control in the video window, so Control+Shift is not
            // ours and must reach whatever else wants it.
            let Some(command) = playback_key(key)
                .and_then(|key| playback_command(key, playback_modifiers(state), false))
            else {
                return glib::Propagation::Proceed;
            };
            match command {
                PlaybackCommand::TogglePlay => {
                    player.toggle();
                }
                PlaybackCommand::Seek(seconds) => player.seek_relative(seconds),
                PlaybackCommand::Volume(louder) => {
                    let volume = step_volume(player.volume(), louder);
                    player.set_volume(volume);
                    announce_volume(&announcer, volume);
                }
                PlaybackCommand::Speed(_) => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    ));
    window.add_controller(keys);

    window.connect_close_request(glib::clone!(
        #[strong]
        player,
        move |_| {
            player.stop();
            glib::Propagation::Proceed
        }
    ));
    let tick = RefCell::new(Some(tick));
    window.connect_destroy(move |_| {
        if let Some(tick) = tick.borrow_mut().take() {
            tick.remove();
        }
    });

    window.present();
    play.grab_focus();
}

type PlaybackStateHandler = Rc<dyn Fn(ButtonState)>;

#[derive(Clone)]
struct AudioPlayer {
    inner: Rc<AudioPlayerInner>,
}

struct AudioPlayerInner {
    backend: RefCell<Option<AudioBackend>>,
    rate: Cell<f64>,
    core: PlayerCore,
}

#[derive(Clone)]
enum AudioBackend {
    Mpv(mpv::Player),
    Gstreamer(GstPlayer),
}

impl AudioPlayer {
    fn new(env: &MediaEnv, path: &str, rate: f64, prefer_mpv: bool) -> Self {
        let player = Self {
            inner: Rc::new(AudioPlayerInner {
                backend: RefCell::new(None),
                rate: Cell::new(rate),
                core: PlayerCore::new(env, path),
            }),
        };
        if prefer_mpv {
            player.start_mpv();
        } else {
            player.start_gstreamer();
        }
        player
    }

    fn connect_state(&self, handler: impl Fn(ButtonState) + 'static) {
        self.inner.core.connect_state(handler);
    }

    fn shown(&self) -> ButtonState {
        self.inner.core.shown()
    }

    fn rate(&self) -> f64 {
        self.inner.rate.get()
    }

    fn toggle(&self) -> PlayerState {
        let state = match self.backend() {
            Some(AudioBackend::Mpv(player)) => player.toggle(),
            // The voice player lets its stream go at the end, and toggling
            // nothing did nothing. Play after the end starts the file again.
            Some(AudioBackend::Gstreamer(player)) if player.token().is_none() => {
                player.play("window", &self.inner.core.path, self.inner.rate.get());
                player.state()
            }
            Some(AudioBackend::Gstreamer(player)) => player.toggle(),
            None => PlayerState::Idle,
        };
        self.set_state(state);
        state
    }

    fn set_rate(&self, rate: f64) {
        self.inner.rate.set(rate);
        match self.backend() {
            Some(AudioBackend::Mpv(player)) => {
                if let Err(error) = player.set_rate(rate) {
                    self.fallback_from_mpv(error);
                }
            }
            Some(AudioBackend::Gstreamer(player)) => player.set_rate(rate),
            None => {}
        }
    }

    fn position(&self) -> Option<f64> {
        match self.backend()? {
            AudioBackend::Mpv(player) => player.position(),
            AudioBackend::Gstreamer(player) => player.position(),
        }
    }

    fn duration(&self) -> Option<f64> {
        match self.backend()? {
            AudioBackend::Mpv(player) => player.duration(),
            AudioBackend::Gstreamer(player) => player.duration(),
        }
    }

    fn seek_relative(&self, seconds: f64) {
        match self.backend() {
            Some(AudioBackend::Mpv(player)) => player.seek_relative(seconds),
            Some(AudioBackend::Gstreamer(player)) => player.seek_relative(seconds),
            None => {}
        }
    }

    fn volume(&self) -> f64 {
        self.inner.core.volume.get()
    }

    fn set_volume(&self, volume: f64) {
        self.inner.core.set_volume(volume);
        self.apply_volume();
    }

    fn apply_volume(&self) {
        let volume = self.inner.core.volume.get();
        match self.backend() {
            Some(AudioBackend::Mpv(player)) => {
                if let Err(error) = player.set_volume(volume) {
                    tracing::debug!(error = %error, "libmpv refused a volume change");
                }
            }
            Some(AudioBackend::Gstreamer(player)) => player.set_volume(volume),
            None => {}
        }
    }

    fn stop(&self) {
        // First, as the video player does: a failure the backend reports
        // after the window has closed must not start the GStreamer fallback,
        // or hand the file to the system player, for nobody.
        self.next_generation();
        // Taken out before it is stopped, as the video player does.
        let backend = self.inner.backend.borrow_mut().take();
        if let Some(backend) = backend {
            match backend {
                AudioBackend::Mpv(player) => player.stop(),
                AudioBackend::Gstreamer(player) => player.stop(),
            }
        }
        self.set_state(PlayerState::Idle);
    }

    fn backend(&self) -> Option<AudioBackend> {
        self.inner.backend.borrow().clone()
    }

    fn start_mpv(&self) {
        let device = self.inner.core.audio.mpv_output();
        let player = match mpv::Player::new(false, device.as_deref()) {
            Ok(player) => player,
            Err(error) => {
                tracing::info!(error = %error, "optional libmpv audio backend is unavailable");
                announce_mpv_fallback_once(&self.inner.core.announcer);
                self.start_gstreamer();
                return;
            }
        };
        let generation = self.next_generation();
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_state(move |state| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    AudioPlayer { inner }.set_state(state);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_finished(move || {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    inner
                        .core
                        .announcer
                        .announce(Class::Info, &t!("media-finished"));
                    AudioPlayer { inner }.set_state(PlayerState::Idle);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_failure(move |error| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    AudioPlayer { inner }.fallback_from_mpv(error);
                }
            });
        }
        *self.inner.backend.borrow_mut() = Some(AudioBackend::Mpv(player.clone()));
        self.apply_volume();
        if let Err(error) = player.load_audio(&self.inner.core.path, self.inner.rate.get()) {
            self.fallback_from_mpv(error);
        }
    }

    fn start_gstreamer(&self) {
        let generation = self.next_generation();
        let player = GstPlayer::new(&self.inner.core.announcer, &self.inner.core.audio);
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_state(move |state| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    AudioPlayer { inner }.set_state(state);
                }
            });
        }
        {
            let weak = Rc::downgrade(&self.inner);
            player.connect_failure(move |message| {
                if let Some(inner) = weak.upgrade().filter(|i| i.core.is_current(generation)) {
                    AudioPlayer { inner }.final_failure(&message);
                }
            });
        }
        *self.inner.backend.borrow_mut() = Some(AudioBackend::Gstreamer(player.clone()));
        self.apply_volume();
        player.play("window", &self.inner.core.path, self.inner.rate.get());
    }

    fn fallback_from_mpv(&self, error: String) {
        tracing::warn!(error = %error, "libmpv audio playback failed; trying GStreamer");
        self.inner
            .core
            .announcer
            .announce(Class::Info, &t!("media-mpv-audio-failed"));
        self.inner.core.start_loading();
        // Released before `stop`, whose state comes straight back here.
        let backend = self.inner.backend.borrow_mut().take();
        if let Some(AudioBackend::Mpv(player)) = backend {
            player.stop();
        }
        self.start_gstreamer();
    }

    fn final_failure(&self, message: &str) {
        self.inner.core.final_failure(message);
    }

    fn next_generation(&self) -> u64 {
        self.inner.core.next_generation()
    }

    fn set_state(&self, state: PlayerState) {
        self.inner.core.set_state(state);
    }
}

fn announce_mpv_fallback_once(announcer: &Announcer) {
    static ANNOUNCED: AtomicBool = AtomicBool::new(false);
    if !ANNOUNCED.swap(true, Ordering::AcqRel) {
        announcer.announce(Class::Info, &t!("media-mpv-unavailable"));
    }
}

/// Audio keeps explicit controls for playback rate. Normal music prefers
/// libmpv; voice messages deliberately stay on the GStreamer speech path.
fn present_audio(
    parent: &gtk::Window,
    env: &MediaEnv,
    title: &str,
    path: &str,
    rate: f64,
    prefer_mpv: bool,
) {
    let announcer = &env.announcer;
    let (window, content) = shell(parent, announcer, title);
    window.set_default_size(520, 260);

    let heading = gtk::Label::builder()
        .label(title)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-4"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&heading);

    let player = AudioPlayer::new(env, path, rate, prefer_mpv);

    let play = player_play_button(PlayerKind::Audio);
    content.append(&play);

    // A slider is the one control a screen reader already knows how to
    // announce and drive: Left/Right seek, and its value reads as a position.
    let scale = player_position_scale(&t!("media-audio-position"), &tg_summary::player_keys(true));
    content.append(&scale);

    let elapsed = gtk::Label::builder()
        .label(t!("common-loading"))
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&elapsed);

    // The same rate ladder as the keyboard shortcut, offered as a real combo
    // box so it can also be reached without knowing the shortcut exists.
    let (speed_box, speed) = playback_speed_control(rate);
    content.append(&speed_box);

    content.append(&external_button(&window, announcer, path));

    // The button follows the stream rather than predicting it: with
    // GStreamer, playback can fail asynchronously, and a label that lies
    // about the state is worse than no label.
    player.connect_state(play_button_follower(&play, PlayerKind::Audio));
    update_play_button(&play, player.shown(), PlayerKind::Audio);

    play.connect_clicked(glib::clone!(
        #[strong]
        player,
        move |_| {
            player.toggle();
        }
    ));

    speed.connect_selected_notify(glib::clone!(
        #[strong]
        player,
        #[strong]
        announcer,
        move |combo| {
            let Some(rate) = PLAYBACK_SPEEDS.get(combo.selected() as usize).copied() else {
                return;
            };
            if (rate - player.rate()).abs() < f64::EPSILON {
                return;
            }
            player.set_rate(rate);
            announcer.announce(Class::Info, &tg_summary::playback_speed_announcement(rate));
        }
    ));

    // Guards the slider against fighting its own periodic update.
    let syncing = Rc::new(Cell::new(false));
    scale.connect_change_value(glib::clone!(
        #[strong]
        player,
        #[strong]
        syncing,
        move |_, _, value| {
            if !syncing.get() {
                if let Some(position) = player.position() {
                    player.seek_relative(value.max(0.0) - position);
                }
            }
            glib::Propagation::Proceed
        }
    ));

    let announced_duration = Rc::new(Cell::new(false));
    let tick = glib::timeout_add_local(
        std::time::Duration::from_millis(TICK_MS),
        glib::clone!(
            #[strong]
            player,
            #[weak]
            scale,
            #[weak]
            elapsed,
            #[strong]
            syncing,
            #[strong]
            announcer,
            #[strong]
            announced_duration,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let (Some(duration), Some(position)) = (player.duration(), player.position())
                else {
                    return glib::ControlFlow::Continue;
                };
                if duration > 0.0 && (scale.adjustment().upper() - duration).abs() > 0.5 {
                    scale.set_range(0.0, duration);
                    scale.set_sensitive(true);
                }
                if duration > 0.0 && !announced_duration.replace(true) {
                    announcer.announce(
                        Class::Info,
                        &t!(
                            "media-playing-duration",
                            duration = tg_summary::format_duration(duration as i64)
                        ),
                    );
                }
                syncing.set(true);
                scale.set_value(position);
                syncing.set(false);
                elapsed.set_label(&elapsed_label(position, duration));
                glib::ControlFlow::Continue
            }
        ),
    );

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[strong]
        player,
        #[strong]
        announcer,
        #[weak]
        speed,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| {
            // This controller captures at the window, so it sees keys aimed
            // at the speed drop-down's own popup list before the list does.
            // Arrowing through that list has to keep choosing a speed rather
            // than changing the volume, and Space there has to open it.
            if focus_is_within(&speed) {
                return glib::Propagation::Proceed;
            }
            let Some(command) = playback_key(key)
                .and_then(|key| playback_command(key, playback_modifiers(state), true))
            else {
                return glib::Propagation::Proceed;
            };
            match command {
                PlaybackCommand::TogglePlay => {
                    player.toggle();
                }
                PlaybackCommand::Seek(seconds) => player.seek_relative(seconds),
                PlaybackCommand::Volume(louder) => {
                    let volume = step_volume(player.volume(), louder);
                    player.set_volume(volume);
                    announce_volume(&announcer, volume);
                }
                PlaybackCommand::Speed(faster) => {
                    if let Some(rate) = step_playback_speed(player.rate(), faster) {
                        // Driving the combo box makes the shortcut and the
                        // visible control one state, not two.
                        speed.set_selected(speed_index(rate));
                    } else {
                        announcer.announce(
                            Class::Info,
                            &tg_summary::playback_speed_announcement(player.rate()),
                        );
                    }
                }
            }
            glib::Propagation::Stop
        }
    ));
    window.add_controller(keys);

    window.connect_close_request(glib::clone!(
        #[strong]
        player,
        move |_| {
            player.stop();
            glib::Propagation::Proceed
        }
    ));
    // The timer holds strong references to the widgets; stop it with the
    // window or it keeps the whole player alive.
    let tick = RefCell::new(Some(tick));
    window.connect_destroy(move |_| {
        if let Some(tick) = tick.borrow_mut().take() {
            tick.remove();
        }
    });

    window.present();
    play.grab_focus();
}

/// The modifiers a player window decides on. Alt, Super, Hyper and Meta are
/// reported as held so the key goes past the window untouched; Caps Lock and
/// the pointer buttons are not modifiers of a key press here.
fn playback_modifiers(state: gtk::gdk::ModifierType) -> PlaybackModifiers {
    use gtk::gdk::ModifierType;
    PlaybackModifiers {
        ctrl: state.contains(ModifierType::CONTROL_MASK),
        shift: state.contains(ModifierType::SHIFT_MASK),
        other: state.intersects(
            ModifierType::ALT_MASK
                | ModifierType::SUPER_MASK
                | ModifierType::HYPER_MASK
                | ModifierType::META_MASK,
        ),
    }
}

/// The keys the player windows bind, keypad variants folded onto the same
/// decision. Anything else is not theirs.
fn playback_key(key: gtk::gdk::Key) -> Option<PlaybackKey> {
    use gtk::gdk::Key;
    match key {
        Key::space | Key::KP_Space => Some(PlaybackKey::Space),
        Key::Left | Key::KP_Left => Some(PlaybackKey::Left),
        Key::Right | Key::KP_Right => Some(PlaybackKey::Right),
        Key::Up | Key::KP_Up => Some(PlaybackKey::Up),
        Key::Down | Key::KP_Down => Some(PlaybackKey::Down),
        _ => None,
    }
}

/// True when the keyboard is inside `widget` — including a popup it owns,
/// which GTK parents to the widget itself.
fn focus_is_within(widget: &impl IsA<gtk::Widget>) -> bool {
    let widget = widget.as_ref();
    let Some(focus) = widget
        .root()
        .and_then(|root| gtk::prelude::RootExt::focus(&root))
    else {
        return false;
    };
    focus == *widget || focus.is_ancestor(widget)
}

/// `Navigation`, not `Info`: holding an arrow key must speak every step. The
/// rate limit on `Info` would swallow all but the first, leaving the user
/// with no idea where the volume ended up.
fn announce_volume(announcer: &Announcer, volume: f64) {
    announcer.announce(Class::Navigation, &tg_summary::volume_announcement(volume));
}

/// Which window a play button belongs to; its name says what it plays.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayerKind {
    Video,
    Audio,
}

/// "3:05 of 4:10" under the position slider.
fn elapsed_label(position: f64, duration: f64) -> String {
    t!(
        "media-elapsed",
        position = tg_summary::format_duration(position as i64),
        duration = tg_summary::format_duration(duration as i64)
    )
}

/// What a play button shows: the player's state, or that the file is still
/// being opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ButtonState {
    Loading,
    Player(PlayerState),
}

/// The word painted on a play button, and its full accessible name.
fn play_button_text(shown: ButtonState, kind: PlayerKind) -> (String, String) {
    let state = match shown {
        ButtonState::Loading => {
            return match kind {
                PlayerKind::Video => (t!("common-loading"), t!("media-loading-video")),
                PlayerKind::Audio => (t!("common-loading"), t!("media-loading-audio")),
            };
        }
        ButtonState::Player(state) => state,
    };
    match (state, kind) {
        (PlayerState::Playing, PlayerKind::Video) => (t!("media-pause"), t!("media-pause-video")),
        (PlayerState::Playing, PlayerKind::Audio) => (t!("media-pause"), t!("media-pause-audio")),
        (PlayerState::Paused, PlayerKind::Video) => (t!("media-play"), t!("media-play-video")),
        (PlayerState::Paused, PlayerKind::Audio) => (t!("media-play"), t!("media-play-audio")),
        (PlayerState::Idle, PlayerKind::Video) => {
            (t!("media-finished"), t!("media-finished-video"))
        }
        (PlayerState::Idle, PlayerKind::Audio) => {
            (t!("media-finished"), t!("media-finished-audio"))
        }
    }
}

fn update_play_button(button: &gtk::Button, shown: ButtonState, kind: PlayerKind) {
    let (action, accessible) = play_button_text(shown, kind);
    let icon = match shown {
        ButtonState::Player(PlayerState::Playing) => "media-playback-pause-symbolic",
        _ => "media-playback-start-symbolic",
    };
    // The visual is a picture and the word beside it; both are paint, and
    // the button's name is set below either way.
    let mut child = button.child().and_then(|visual| visual.first_child());
    while let Some(widget) = child {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            label.set_label(&action);
        } else if let Some(image) = widget.downcast_ref::<gtk::Image>() {
            image.set_icon_name(crate::style::icon_name(&[icon]));
        }
        child = widget.next_sibling();
    }
    button.update_property(&[gtk::accessible::Property::Label(&accessible)]);
}

/// Keeps the play button's name on the player's state. The button is held
/// weakly: its own clicked handler holds the player, and the player holding
/// the button back would keep both, and the backend behind them, alive after
/// the window has gone.
fn play_button_follower(play: &gtk::Button, kind: PlayerKind) -> impl Fn(ButtonState) + 'static {
    let play = play.downgrade();
    move |shown| {
        if let Some(play) = play.upgrade() {
            update_play_button(&play, shown, kind);
        }
    }
}

fn player_play_button(kind: PlayerKind) -> gtk::Button {
    // Decoration all the way down: the button's name is set explicitly.
    let visual = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    if let Some(image) = crate::style::decorative_icon(&["media-playback-pause-symbolic"], 16) {
        visual.append(&image);
    }
    visual.append(&crate::style::visual_label(&t!("media-pause"), &[]));
    let button = gtk::Button::builder()
        .child(&visual)
        .halign(gtk::Align::Center)
        .css_classes(["pill", "suggested-action"])
        .build();
    update_play_button(&button, ButtonState::Player(PlayerState::Playing), kind);
    // Only the audio window has a speed control.
    button.update_property(&[gtk::accessible::Property::Description(
        &tg_summary::player_button_description(kind == PlayerKind::Audio),
    )]);
    button
}

fn player_position_scale(label: &str, description: &str) -> gtk::Scale {
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    scale.set_draw_value(false);
    scale.set_sensitive(false);
    scale.update_property(&[
        gtk::accessible::Property::Label(label),
        gtk::accessible::Property::Description(description),
    ]);
    scale
}

fn playback_speed_control(rate: f64) -> (gtk::Box, gtk::DropDown) {
    let label = gtk::Label::builder()
        .label(t!("media-playback-speed"))
        .xalign(0.0)
        .build();
    let options: Vec<String> = PLAYBACK_SPEEDS
        .iter()
        .map(|speed| tg_summary::playback_speed_label(*speed))
        .collect();
    let refs: Vec<&str> = options.iter().map(String::as_str).collect();
    let speed = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&refs))
        .selected(speed_index(rate))
        .valign(gtk::Align::Center)
        .build();
    // GtkDropDown renames itself after the selected item, so a Label property
    // would be overwritten on every change; the relation survives.
    speed.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label
        .clone()
        .upcast::<gtk::Widget>()
        .as_ref()])]);
    let container = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    container.append(&label);
    container.append(&speed);
    (container, speed)
}

/// Deterministic player chrome for the account-free AT-SPI fixture. It uses
/// the same control constructors as the real windows without opening a media
/// backend or touching the sound system.
pub(crate) fn accessibility_fixture() -> gtk::Box {
    let fixture = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let heading = gtk::Label::builder()
        .label("Media player fixture")
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    fixture.append(&heading);
    fixture.append(&player_play_button(PlayerKind::Video));
    fixture.append(&player_position_scale(
        &t!("media-video-position"),
        "Left and Right seek five seconds; Space plays or pauses; Escape closes the player",
    ));
    fixture.append(&player_play_button(PlayerKind::Audio));
    fixture.append(&player_position_scale(
        &t!("media-audio-position"),
        "Left and Right seek; Space plays or pauses; Escape closes the player",
    ));
    fixture.append(&playback_speed_control(1.0).0);
    let open_external = t!("media-open-externally");
    let external = gtk::Button::with_label(&open_external);
    external.update_property(&[gtk::accessible::Property::Label(&open_external)]);
    fixture.append(&external);
    fixture
}

/// Index of a rate in the offered ladder, for the combo box.
pub fn speed_index(rate: f64) -> u32 {
    let snapped = nearest_playback_speed(rate);
    PLAYBACK_SPEEDS
        .iter()
        .position(|s| *s == snapped)
        .unwrap_or(3) as u32
}

/// "Open in your media player" — always present, because neither optional
/// libmpv nor the installed GStreamer plugin set guarantees every codec.
fn external_button(window: &gtk::Window, announcer: &Announcer, path: &str) -> gtk::Button {
    let label = t!("media-open-externally");
    let button = gtk::Button::builder()
        .label(label.as_str())
        .halign(gtk::Align::Start)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
    let path = path.to_owned();
    let announcer = announcer.clone();
    // Weakly, for the reason `shell` gives: the button is inside the window.
    let window = window.downgrade();
    button.connect_clicked(move |_| {
        let Some(window) = window.upgrade() else {
            return;
        };
        // A risky file is confirmed in a dialog, and that dialog cannot hang
        // off the player that is closing here: it would be refused or
        // dismissed as Cancel before the user heard the question. The window
        // behind the player stays.
        let host = window.transient_for().unwrap_or_else(|| window.clone());
        window.close();
        open_externally(Some(&host), &path, &announcer);
    });
    button
}

/// Whether a GStreamer error is the missing-decoder case. Told first by the
/// error's domain and code: GStreamer translates its messages through
/// gettext, so they follow the interface language (`LANGUAGE`, `main.rs`)
/// and an English phrase stops matching. The English phrases stay as a
/// second test for an error that reaches here re-wrapped in another domain
/// (`GtkMediaFile` reports what its own player reported).
pub(crate) fn is_missing_decoder(error: &glib::Error) -> bool {
    let message = error.message();
    error.matches(gst::CoreError::MissingPlugin)
        || error.matches(gst::StreamError::CodecNotFound)
        || message.contains("missing a plug-in")
        || message.contains("No suitable plugins found")
}

/// The GStreamer libav codec package as Arch, and as Debian and Ubuntu, name
/// it. The user types these to install it, so they are data the sentence is
/// given, never words a translation could change.
const LIBAV_PACKAGE_ARCH: &str = "gst-libav";
const LIBAV_PACKAGE_DEBIAN: &str = "gstreamer1.0-libav";

/// Keep GStreamer's implementation details out of screen-reader speech while
/// still telling the user how to resolve the common missing-decoder case.
pub(crate) fn playback_failure_message(
    missing_decoder: bool,
    missing_plugins: &[String],
) -> String {
    if missing_decoder || !missing_plugins.is_empty() {
        // GStreamer's own descriptions of what is missing are its data, and
        // a list of them is joined as a list.
        let detail = if missing_plugins.is_empty() {
            t!("media-missing-decoder-unknown")
        } else {
            missing_plugins.join(", ")
        };
        return t!(
            "media-missing-plugins",
            detail = detail,
            arch_package = LIBAV_PACKAGE_ARCH,
            debian_package = LIBAV_PACKAGE_DEBIAN
        );
    }
    t!("media-cannot-play")
}

#[cfg(test)]
mod tests {
    use super::{
        is_missing_decoder, playback_failure_message, prefers_mpv_audio, timestamp_seconds,
        DownloadPurpose, PendingDownloads, DISCOVERY_POLL, DISCOVERY_POLLS, DISCOVERY_TIMEOUT,
    };
    use gstreamer as gst;
    use tg_core::types::MediaKind;

    /// The poll for the discoverer's answer must outlast the discoverer's own
    /// timeout, or a slow file reads as "unknown" before it has been judged.
    #[test]
    fn the_discovery_poll_outlasts_the_discoverer() {
        assert!(DISCOVERY_POLL * DISCOVERY_POLLS > DISCOVERY_TIMEOUT);
    }

    #[test]
    fn duplicate_download_activation_is_blocked_until_the_first_finishes() {
        let downloads = PendingDownloads::default();
        let first = downloads
            .begin(7, DownloadPurpose::Open)
            .expect("first activation is accepted");

        assert_eq!(
            downloads.begin(7, DownloadPurpose::Open).err(),
            Some(DownloadPurpose::Open)
        );
        assert!(downloads.begin(8, DownloadPurpose::Open).is_ok());

        drop(first);
        assert!(downloads.begin(7, DownloadPurpose::Open).is_ok());
    }

    /// The reported bug: Save as on a video still to download, then Enter on
    /// it, both fired when the download ended — the video played and the save
    /// dialog came up over it. The second request now finds the first.
    #[test]
    fn a_download_for_saving_is_not_also_opened_when_it_arrives() {
        let downloads = PendingDownloads::default();
        let saving = downloads
            .begin(7, DownloadPurpose::Save)
            .expect("saving reserves the file");
        assert_eq!(
            downloads.begin(7, DownloadPurpose::Open).err(),
            Some(DownloadPurpose::Save)
        );
        assert_eq!(
            downloads.begin(7, DownloadPurpose::Play).err(),
            Some(DownloadPurpose::Save)
        );
        drop(saving);
        assert!(downloads.begin(7, DownloadPurpose::Open).is_ok());
    }

    #[test]
    fn normal_music_prefers_mpv_but_voice_stays_on_gstreamer() {
        assert!(prefers_mpv_audio(MediaKind::Audio));
        assert!(!prefers_mpv_audio(MediaKind::Voice));
    }

    #[test]
    fn gtk_media_timestamps_are_microseconds() {
        assert_eq!(timestamp_seconds(2_500_000), Some(2.5));
        assert_eq!(timestamp_seconds(-1), None);
    }

    #[test]
    fn missing_plugin_error_names_the_codec_package() {
        // Recognised by domain and code, whatever language GStreamer wrote
        // its message in.
        for error in [
            glib::Error::new(
                gst::CoreError::MissingPlugin,
                "Kurulumunuzda bir eklenti eksik",
            ),
            glib::Error::new(gst::StreamError::CodecNotFound, "Uygun eklenti bulunamadı"),
        ] {
            assert!(is_missing_decoder(&error));
        }
        assert!(is_missing_decoder(&glib::Error::new(
            gst::ResourceError::Failed,
            "Your GStreamer installation is missing a plug-in."
        )));
        assert!(!is_missing_decoder(&glib::Error::new(
            gst::StreamError::Decode,
            "The file is corrupt at gstdecodebin.c:719"
        )));
        let message = playback_failure_message(true, &[]);
        assert!(
            message.contains("gst-libav on Arch, or gstreamer1.0-libav on Debian and Ubuntu"),
            "{message}"
        );
        assert!(message.contains("Opening it in your media player instead"));
    }

    #[test]
    fn structured_plugin_description_is_used_without_backend_noise() {
        let message = playback_failure_message(false, &["H.264 decoder".to_owned()]);
        assert!(message.contains("H.264 decoder"));
    }

    #[test]
    fn other_errors_are_sanitized_for_speech() {
        let message = playback_failure_message(false, &[]);
        assert!(!message.contains("gstdecodebin"));
        assert!(message.contains("cannot play"));
    }

    #[test]
    fn download_sentences_name_each_kind_whole() {
        use super::kind_key;
        use tg_i18n::t;
        assert_eq!(
            t!(
                "media-download-in-progress",
                kind = kind_key(MediaKind::Animation)
            ),
            "GIF download is already in progress"
        );
        assert_eq!(
            t!("media-downloading", kind = kind_key(MediaKind::VideoNote)),
            "Downloading round message"
        );
        assert_eq!(
            t!("media-download-failed", kind = kind_key(MediaKind::Voice)),
            "Could not download the voice message"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                t!("media-downloading", kind = kind_key(MediaKind::Voice)),
                "Sesli mesaj indiriliyor"
            );
            assert_eq!(
                t!("media-unavailable", kind = kind_key(MediaKind::Document)),
                "Belge kullanılamıyor"
            );
            assert_eq!(
                t!("media-ready", kind = kind_key(MediaKind::VideoNote)),
                "Görüntülü mesaj hazır"
            );
        });
    }

    /// `kind_key` names every kind (its match is exhaustive); this checks
    /// that every language answers each name with a variant of its own. A
    /// name a selector did not know would fall through to the default
    /// variant and be said as another kind, so no two kinds may read alike.
    #[test]
    fn every_kind_has_its_own_download_sentences() {
        use super::kind_key;
        use std::collections::BTreeSet;
        use tg_i18n::t;
        let kinds = [
            MediaKind::Photo,
            MediaKind::Video,
            MediaKind::Animation,
            MediaKind::Audio,
            MediaKind::Voice,
            MediaKind::VideoNote,
            MediaKind::Document,
        ];
        let sentences: [fn(MediaKind) -> String; 5] = [
            |kind| t!("media-download-in-progress", kind = kind_key(kind)),
            |kind| t!("media-downloading", kind = kind_key(kind)),
            |kind| t!("media-download-failed", kind = kind_key(kind)),
            |kind| t!("media-unavailable", kind = kind_key(kind)),
            |kind| t!("media-ready", kind = kind_key(kind)),
        ];
        for language in tg_i18n::languages() {
            tg_i18n::with_language(language.code, || {
                for sentence in sentences {
                    let read: BTreeSet<String> = kinds.iter().map(|kind| sentence(*kind)).collect();
                    assert_eq!(read.len(), kinds.len(), "{}: {read:?}", language.code);
                }
            });
        }
    }

    #[test]
    fn play_button_says_what_it_plays() {
        use super::{play_button_text, ButtonState, PlayerKind};
        use crate::voice::PlayerState;
        // The English names the old "{action}{noun}" produced, word for word.
        assert_eq!(
            play_button_text(ButtonState::Player(PlayerState::Playing), PlayerKind::Video),
            ("Pause".to_owned(), "Pause video".to_owned())
        );
        assert_eq!(
            play_button_text(ButtonState::Player(PlayerState::Idle), PlayerKind::Audio),
            ("Finished".to_owned(), "Finished audio".to_owned())
        );
        // A file still being opened has not finished.
        assert_eq!(
            play_button_text(ButtonState::Loading, PlayerKind::Video),
            ("Loading…".to_owned(), "Loading video".to_owned())
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                play_button_text(ButtonState::Player(PlayerState::Paused), PlayerKind::Video),
                ("Oynat".to_owned(), "Videoyu oynat".to_owned())
            );
            assert_eq!(
                play_button_text(ButtonState::Player(PlayerState::Idle), PlayerKind::Audio),
                ("Bitti".to_owned(), "Ses dosyası bitti".to_owned())
            );
            assert_eq!(
                play_button_text(ButtonState::Loading, PlayerKind::Audio),
                (
                    "Yükleniyor…".to_owned(),
                    "Ses dosyası yükleniyor".to_owned()
                )
            );
        });
    }

    #[test]
    fn missing_decoders_are_counted_in_turkish() {
        use super::elapsed_label;
        use tg_i18n::t;
        assert_eq!(elapsed_label(65.0, 250.0), "1:05 of 4:10");
        tg_i18n::with_language("tr", || {
            let one = t!("media-missing-decoders", count = 1);
            assert_eq!(one, "gerekli bir kod çözücü");
            let message =
                playback_failure_message(false, &[t!("media-missing-decoders", count = 3)]);
            assert!(
                message.contains("eksik olan: 3 gerekli kod çözücü."),
                "{message}"
            );
            assert!(
                message.contains("Arch'ta gst-libav, Debian ve Ubuntu'da gstreamer1.0-libav"),
                "{message}"
            );
            assert_eq!(elapsed_label(65.0, 250.0), "1:05 / 4:10");
        });
    }

    /// A minithumbnail is measured before it is decoded, like every file the
    /// viewers open: a header declaring 65535 × 65535 never reaches the
    /// decoder, on whichever thread it runs.
    #[test]
    fn an_oversized_minithumbnail_is_refused_before_it_is_decoded() {
        use super::{decode_picture_bytes, DecodedPicture};
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&65535_u32.to_be_bytes());
        png.extend_from_slice(&65535_u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        let decoded = glib::MainContext::new().block_on(decode_picture_bytes(png));
        assert!(matches!(decoded, DecodedPicture::Refused));
    }

    type StateListener = Box<dyn Fn(super::ButtonState)>;

    /// Iterates the main loop until `weak` has let go, or two seconds pass.
    fn let_go<T: glib::object::ObjectType>(weak: &glib::WeakRef<T>) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            while glib::MainContext::default().iteration(false) {}
            if weak.upgrade().is_none() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    /// A media window that holds itself never reaches dispose, so its
    /// `destroy` handlers, which stop the players' timers, never run and
    /// everything it shows stays in memory (invariant 167). Closing it must
    /// let it go: the shell's Escape handler and the external-player button
    /// inside it may not hold it.
    #[test]
    #[ignore = "requires a display"]
    fn a_closed_media_window_is_disposed() {
        use gtk::prelude::*;
        crate::process_globals::with_gtk(|| {
            let parent = gtk::Window::new();
            let announcer = crate::announcer::Announcer::new(&parent);
            let (window, content) = super::shell(&parent, &announcer, "Player");
            content.append(&super::external_button(
                &window,
                &announcer,
                "/nonexistent/lingram-test.ogg",
            ));

            // The players' shape: the play button's handler holds the player,
            // and the player holds what follows its state.
            let play = super::player_play_button(super::PlayerKind::Audio);
            content.append(&play);
            let listeners: std::rc::Rc<std::cell::RefCell<Vec<StateListener>>> =
                std::rc::Rc::default();
            listeners
                .borrow_mut()
                .push(Box::new(super::play_button_follower(
                    &play,
                    super::PlayerKind::Audio,
                )));
            play.connect_clicked({
                let listeners = std::rc::Rc::clone(&listeners);
                move |_| {
                    for listener in listeners.borrow().iter() {
                        listener(super::ButtonState::Player(super::PlayerState::Playing));
                    }
                }
            });

            let destroyed = std::rc::Rc::new(std::cell::Cell::new(false));
            window.connect_destroy({
                let destroyed = std::rc::Rc::clone(&destroyed);
                move |_| destroyed.set(true)
            });
            window.present();
            let weak = window.downgrade();
            let play_weak = play.downgrade();
            drop((content, play));
            window.close();
            drop(window);
            assert!(let_go(&weak), "the closed window still holds itself");
            assert!(destroyed.get(), "its destroy handlers never ran");
            assert!(let_go(&play_weak), "the play button outlived its window");
            assert_eq!(
                std::rc::Rc::strong_count(&listeners),
                1,
                "the player is still held"
            );
            parent.destroy();
        });
    }

    /// The photo window end to end: opened from a file, closed, gone, and
    /// its decoded picture with it.
    #[test]
    #[ignore = "requires a display"]
    fn a_closed_photo_window_is_disposed() {
        use gtk::prelude::*;
        crate::process_globals::with_gtk(|| {
            let scratch = tg_core::private_files::Scratch::new("photo-window");
            let path = scratch.join("photo.png");
            let pixels = glib::Bytes::from_owned(vec![200u8; 2 * 2 * 4]);
            let texture =
                gtk::gdk::MemoryTexture::new(2, 2, gtk::gdk::MemoryFormat::R8g8b8a8, &pixels, 8);
            texture
                .save_to_png(&path)
                .expect("a test picture is written");
            let path = path.to_string_lossy().into_owned();

            let parent = gtk::Window::new();
            let announcer = crate::announcer::Announcer::new(&parent);
            glib::MainContext::default().block_on(super::present_photo(
                &parent,
                &announcer,
                "Holiday photo",
                &path,
                "",
            ));
            let window = gtk::Window::list_toplevels()
                .into_iter()
                .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
                .find(|window| window.title().as_deref() == Some("Holiday photo"))
                .expect("the photo window opened");
            let weak = window.downgrade();
            window.close();
            drop(window);
            assert!(let_go(&weak), "the closed photo window still holds itself");
            parent.destroy();
        });
    }
}
