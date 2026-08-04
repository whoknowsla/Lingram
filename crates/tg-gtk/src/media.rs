//! Viewing and listening to message media.
//!
//! TDLib owns the download (`subsystem-media-files.md`): the file is fetched
//! into its cache, verified to still exist, and only then handed to a viewer.
//! Playback uses GTK's own media stack (GStreamer) rather than an external
//! player so the transport controls stay inside the accessible focus chain —
//! a screen-reader user must be able to pause and seek without leaving the
//! app.
//!
//! GStreamer decodes only what its installed plugins cover, and it reports
//! that asynchronously: a file it cannot decode (AAC without `gst-libav`, for
//! example) leaves a player that looks fine and does nothing. So every player
//! here watches `MediaStream::error`, says what went wrong, and hands the
//! file to the system's media player instead — and that escape hatch is also
//! a permanent button, not only a failure path.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::gio;
use gtk::prelude::*;
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::settings::{nearest_playback_speed, step_playback_speed, PLAYBACK_SPEEDS};
use tg_core::types::{ChatId, ChatPhoto, FileRef, MediaKind, Message};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::audio::Audio;
use crate::voice::{Player, PlayerState};

/// Position polling interval for the audio player. Slow enough not to fight
/// the screen reader, fast enough for a usable slider.
const TICK_MS: u64 = 500;

/// Downloads the message's media if needed and opens the right surface for
/// it: a picture window, a video window, an audio player, or the system
/// handler for documents.
pub fn open(
    session: &Arc<Session>,
    announcer: &Announcer,
    audio: &Audio,
    parent: &gtk::Window,
    chat_id: ChatId,
    message: &Message,
    playback_speed: f64,
) {
    let Some((kind, file)) = message.content.media() else {
        announcer.announce(Class::Info, "This message has nothing to open");
        return;
    };
    let file_id = file.id;
    let title = tg_summary::content_summary(&message.content);
    let caption = message.content.caption().to_owned();
    let message_id = message.id;
    let needs_download = file.ready_path().is_none();

    if needs_download {
        announcer.announce(Class::Info, &format!("Downloading {}", noun(kind)));
    }

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let audio = audio.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let file = match session.ensure_local_file(file_id).await {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(error = %e, "media download failed");
                announcer.announce(
                    Class::Urgent,
                    &format!("Could not download the {}", noun(kind)),
                );
                return;
            }
        };
        let Some(path) = file.ready_path() else {
            announcer.announce(Class::Urgent, &format!("The {} is unavailable", noun(kind)));
            return;
        };

        // Clears the "Not played" state on voice and round messages, exactly
        // as opening them in any other client does.
        if matches!(kind, MediaKind::Voice | MediaKind::VideoNote) {
            session.open_message_content(chat_id, message_id);
        }
        if needs_download {
            announcer.announce(Class::Info, &format!("{} ready", noun_capitalized(kind)));
        }

        match kind {
            MediaKind::Photo => present_photo(&parent, &title, path, &caption),
            MediaKind::Video | MediaKind::Animation | MediaKind::VideoNote => {
                present_video(&parent, &announcer, &audio, &title, path)
            }
            MediaKind::Audio | MediaKind::Voice => {
                present_audio(&parent, &announcer, &audio, &title, path, playback_speed)
            }
            MediaKind::Document => open_externally(path, &announcer),
        }
    });
}

/// Opens immediately with the best current preview and progressively replaces
/// it with the full profile picture as TDLib downloads it.
pub fn open_profile_photo(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    title: &str,
    photo: &ChatPhoto,
) {
    let viewer_title = format!("Profile picture, {title}");
    let (window, content) = shell(parent, &viewer_title);

    let picture = gtk::Picture::new();
    picture.set_vexpand(true);
    picture.set_can_shrink(true);
    picture.set_accessible_role(gtk::AccessibleRole::Img);
    picture.set_focusable(true);
    picture.update_property(&[
        gtk::accessible::Property::Label(&viewer_title),
        gtk::accessible::Property::Description(
            "A preview is shown immediately while the full picture downloads",
        ),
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
    progress.update_property(&[gtk::accessible::Property::Label(
        "Full profile picture download",
    )]);
    progress.set_visible(false);
    content.append(&progress);

    let action = gtk::Button::with_label("Cancel profile picture download");
    action.update_property(&[gtk::accessible::Property::Description(
        "Cancels the full-resolution download; the preview remains available",
    )]);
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
        file_task: RefCell::new(None),
    });

    show_profile_photo_preview(&state);
    if !state.full_ready.get() {
        start_profile_thumbnail_download(&state);
        start_profile_full_download(&state, 16);
        state.announcer.announce(
            Class::Info,
            "Profile picture preview opened; downloading the full picture",
        );
    }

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
    // background, matching Unigram's gallery behavior.
    {
        let state = Rc::clone(&state);
        window.connect_close_request(move |_| {
            abort_profile_file_task(&state);
            glib::Propagation::Proceed
        });
    }
    window.present();
    state.picture.grab_focus();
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
    file_task: RefCell<Option<glib::JoinHandle<()>>>,
}

fn show_profile_photo_preview(state: &Rc<ProfilePhotoViewer>) {
    if let Some(path) = ready_existing_path(&state.big) {
        show_profile_photo_file(state, path, true);
        return;
    }
    if let Some(path) = ready_existing_path(&state.small) {
        show_profile_photo_file(state, path, false);
        return;
    }
    if !state.minithumbnail.is_empty() {
        let bytes = glib::Bytes::from_owned(state.minithumbnail.clone());
        if let Ok(texture) = gtk::gdk::Texture::from_bytes(&bytes) {
            state.picture.set_paintable(Some(&texture));
            state
                .status
                .set_label("Showing a low-resolution preview; downloading full picture");
            return;
        }
    }
    state.status.set_label("Downloading profile picture…");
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
    glib::spawn_future_local(async move {
        let result = session.ensure_local_file_at_priority(file_id, 1).await;
        let Some(state) = weak.upgrade() else {
            return;
        };
        if state.full_ready.get() {
            return;
        }
        if let Ok(file) = result {
            if let Some(path) = ready_existing_path(&file) {
                show_profile_photo_file(&state, path, false);
            }
        }
    });
}

fn start_profile_full_download(state: &Rc<ProfilePhotoViewer>, priority: i64) {
    if state.big.id == 0 || state.full_ready.get() || state.downloading.replace(true) {
        return;
    }
    let generation = state.generation.get() + 1;
    state.generation.set(generation);
    state.progress.set_fraction(0.0);
    state
        .progress
        .set_text(Some("Downloading full profile picture"));
    state.progress.set_visible(true);
    state.action.set_label("Cancel profile picture download");
    state
        .action
        .update_property(&[gtk::accessible::Property::Label(
            "Cancel profile picture download",
        )]);
    state.action.set_visible(true);
    state
        .status
        .set_label("Downloading the full-resolution profile picture…");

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
    glib::spawn_future_local(async move {
        let result = session
            .ensure_local_file_at_priority(file_id, priority)
            .await;
        let Some(state) = weak.upgrade() else {
            return;
        };
        if state.generation.get() != generation || !state.downloading.get() {
            return;
        }
        match result {
            Ok(file) => match ready_existing_path(&file) {
                Some(path) => finish_profile_full_download(&state, path),
                None => {
                    fail_profile_full_download(&state, "The full profile picture is unavailable")
                }
            },
            Err(error) => {
                tracing::warn!(%error, "profile picture download failed");
                fail_profile_full_download(&state, "Could not download the full profile picture");
            }
        }
    });
}

fn update_profile_download_progress(state: &Rc<ProfilePhotoViewer>, file: &FileRef) {
    let total = file.best_size();
    if total > 0 {
        let fraction = (file.downloaded_size.max(0) as f64 / total as f64).clamp(0.0, 1.0);
        state.progress.set_fraction(fraction);
        state.progress.set_text(Some(&format!(
            "Downloading full profile picture, {:.0}%",
            fraction * 100.0
        )));
    } else {
        state.progress.pulse();
        state
            .progress
            .set_text(Some("Downloading full profile picture"));
    }
}

fn finish_profile_full_download(state: &Rc<ProfilePhotoViewer>, path: &str) {
    show_profile_photo_file(state, path, true);
    state.downloading.set(false);
    state.progress.set_visible(false);
    state.action.set_visible(false);
    abort_profile_file_task(state);
    state
        .announcer
        .announce(Class::Info, "Full profile picture ready");
}

fn fail_profile_full_download(state: &Rc<ProfilePhotoViewer>, message: &str) {
    state.downloading.set(false);
    state.progress.set_visible(false);
    state.action.set_label("Download full profile picture");
    state
        .action
        .update_property(&[gtk::accessible::Property::Label(
            "Download full profile picture",
        )]);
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
    state.action.set_label("Download full profile picture");
    state
        .action
        .update_property(&[gtk::accessible::Property::Label(
            "Download full profile picture",
        )]);
    state.action.set_visible(true);
    state
        .status
        .set_label("Full picture download cancelled; preview remains available");
    abort_profile_file_task(state);
    state
        .announcer
        .announce(Class::Info, "Profile picture download cancelled");
}

fn show_profile_photo_file(state: &Rc<ProfilePhotoViewer>, path: &str, full: bool) {
    state.picture.set_filename(Some(path));
    state.full_ready.set(full);
    state
        .picture
        .update_property(&[gtk::accessible::Property::Description(if full {
            "Full-resolution profile picture"
        } else {
            "Small profile picture preview; full resolution is downloading"
        })]);
    state.status.set_label(if full {
        "Full-resolution profile picture"
    } else {
        "Showing the small profile picture; downloading full picture"
    });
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
pub fn open_externally(path: &str, announcer: &Announcer) {
    let uri = gio::File::for_path(path).uri();
    match gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
        Ok(()) => announcer.announce(Class::Chatter, "Opened in your default application"),
        Err(e) => {
            tracing::warn!(error = %e, "launching the default application failed");
            announcer.announce(
                Class::Urgent,
                "No application on this system can open that file",
            );
        }
    }
}

/// Copies the message's media out of TDLib's cache to a user-chosen path.
pub fn save(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    message: &Message,
) {
    let Some((kind, file)) = message.content.media() else {
        return;
    };
    let file_id = file.id;
    let suggested = message.content.suggested_file_name();
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let file = match session.ensure_local_file(file_id).await {
            Ok(file) => file,
            Err(e) => {
                tracing::warn!(error = %e, "download before save failed");
                announcer.announce(
                    Class::Urgent,
                    &format!("Could not download the {}", noun(kind)),
                );
                return;
            }
        };
        let Some(source) = file.ready_path().map(str::to_owned) else {
            announcer.announce(Class::Urgent, "The file is unavailable");
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title("Save as")
            .initial_name(&suggested)
            .modal(true)
            .build();
        let Ok(destination) = dialog.save_future(Some(&parent)).await else {
            return; // cancelled
        };
        let Some(destination) = destination.path() else {
            announcer.announce(Class::Urgent, "That location cannot be written to");
            return;
        };
        match std::fs::copy(&source, &destination) {
            Ok(_) => announcer.announce(
                Class::Info,
                &format!(
                    "Saved as {}",
                    destination
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ),
            ),
            Err(e) => {
                tracing::warn!(error = %e, "saving media failed");
                announcer.announce(Class::Urgent, &format!("Could not save the file: {e}"));
            }
        }
    });
}

fn noun(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Photo => "photo",
        MediaKind::Video => "video",
        MediaKind::Animation => "GIF",
        MediaKind::Audio => "music",
        MediaKind::Voice => "voice message",
        MediaKind::VideoNote => "round message",
        MediaKind::Document => "document",
    }
}

fn noun_capitalized(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Photo => "Photo",
        MediaKind::Video => "Video",
        MediaKind::Animation => "GIF",
        MediaKind::Audio => "Music",
        MediaKind::Voice => "Voice message",
        MediaKind::VideoNote => "Round message",
        MediaKind::Document => "Document",
    }
}

/// Common window shell: modal, titled with the narration text, Escape closes.
fn shell(parent: &gtk::Window, title: &str) -> (gtk::Window, gtk::Box) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(760)
        .default_height(560)
        .build();

    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    window.set_child(Some(&content));

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let closable = window.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            closable.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);

    (window, content)
}

fn present_photo(parent: &gtk::Window, title: &str, path: &str, caption: &str) {
    let (window, content) = shell(parent, title);

    let picture = gtk::Picture::for_filename(path);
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

fn present_video(
    parent: &gtk::Window,
    announcer: &Announcer,
    audio: &Audio,
    title: &str,
    path: &str,
) {
    let (window, content) = shell(parent, title);

    let media = gtk::MediaFile::for_filename(path);
    let video = gtk::Video::new();
    video.set_media_stream(Some(&media));
    video.set_vexpand(true);
    video.set_autoplay(true);
    video.update_property(&[gtk::accessible::Property::Label(title)]);
    content.append(&video);

    content.append(&external_button(&window, announcer, path));
    watch_for_failure(&media, &window, announcer, path);

    // Space toggles playback wherever focus sits inside the window; handled
    // in the capture phase so a focused control cannot also react to it.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        media,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if matches!(key, gtk::gdk::Key::space | gtk::gdk::Key::KP_Space) {
                toggle(&media);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(keys);

    window.connect_close_request(glib::clone!(
        #[weak]
        media,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_| {
            media.pause();
            glib::Propagation::Proceed
        }
    ));

    window.present();
    video.grab_focus();
    // `GtkMediaFile` owns its pipeline privately, so the chosen speaker
    // cannot be set on it the way every other player here does; the stream is
    // moved once it exists instead.
    audio.route_foreign_streams();
}

/// The audio player window. It runs on `voice::Player` rather than
/// `gtk::MediaFile` for one reason: playback rate. Everything a listener does
/// to a voice message — slow it down, speed it up — is a rate change, and
/// `GtkMediaFile` has no such property.
fn present_audio(
    parent: &gtk::Window,
    announcer: &Announcer,
    audio: &Audio,
    title: &str,
    path: &str,
    rate: f64,
) {
    let (window, content) = shell(parent, title);
    window.set_default_size(520, 260);

    let heading = gtk::Label::builder()
        .label(title)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-4"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&heading);

    let player = Player::new(announcer, audio);

    let play = gtk::Button::builder().label("Pause").build();
    play.update_property(&[gtk::accessible::Property::Label("Pause")]);
    content.append(&play);

    // A slider is the one control a screen reader already knows how to
    // announce and drive: Left/Right seek, and its value reads as a position.
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    scale.set_draw_value(false);
    scale.set_sensitive(false);
    const PLAYER_KEYS: &str = "Left and Right seek, Shift with Left and Right change the speed, Space plays or pauses, Escape closes the player";
    scale.update_property(&[
        gtk::accessible::Property::Label("Position"),
        gtk::accessible::Property::Description(PLAYER_KEYS),
    ]);
    content.append(&scale);

    let elapsed = gtk::Label::builder()
        .label("Loading…")
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&elapsed);

    // The same rate ladder as the keyboard shortcut, offered as a real combo
    // box so it can also be reached without knowing the shortcut exists.
    let speed_label = gtk::Label::builder()
        .label("Playback speed")
        .xalign(0.0)
        .build();
    let speed_options: Vec<String> = PLAYBACK_SPEEDS
        .iter()
        .map(|s| tg_summary::playback_speed_label(*s))
        .collect();
    let speed_refs: Vec<&str> = speed_options.iter().map(String::as_str).collect();
    let speed = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&speed_refs))
        .selected(speed_index(rate))
        .valign(gtk::Align::Center)
        .build();
    // GtkDropDown renames itself after the selected item, so a Label property
    // would be overwritten on every change; the relation survives.
    speed.update_relation(&[gtk::accessible::Relation::LabelledBy(&[speed_label
        .clone()
        .upcast::<gtk::Widget>()
        .as_ref()])]);
    let speed_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    speed_box.append(&speed_label);
    speed_box.append(&speed);
    content.append(&speed_box);

    content.append(&external_button(&window, announcer, path));

    // The button follows the stream rather than predicting it: with
    // GStreamer, playback can fail asynchronously, and a label that lies
    // about the state is worse than no label.
    {
        let play = play.clone();
        player.connect_state(move |state| {
            let label = match state {
                PlayerState::Playing => "Pause",
                PlayerState::Paused => "Play",
                PlayerState::Idle => "Finished",
            };
            play.set_label(label);
            play.update_property(&[gtk::accessible::Property::Label(label)]);
        });
    }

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
                        &format!("Playing, {}", tg_summary::format_duration(duration as i64)),
                    );
                }
                syncing.set(true);
                scale.set_value(position);
                syncing.set(false);
                elapsed.set_label(&format!(
                    "{} of {}",
                    tg_summary::format_duration(position as i64),
                    tg_summary::format_duration(duration as i64)
                ));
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
            use gtk::gdk::Key;
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            match key {
                Key::space | Key::KP_Space => {
                    player.toggle();
                    glib::Propagation::Stop
                }
                Key::Left | Key::KP_Left | Key::Right | Key::KP_Right if shift => {
                    let faster = matches!(key, Key::Right | Key::KP_Right);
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
                    glib::Propagation::Stop
                }
                Key::Left | Key::KP_Left => {
                    player.seek_relative(-5.0);
                    glib::Propagation::Stop
                }
                Key::Right | Key::KP_Right => {
                    player.seek_relative(5.0);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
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

    player.play("window", path, rate);
    window.present();
    play.grab_focus();
}

/// Play ↔ pause for the video window, which stays on `GtkMediaFile`: video
/// has no playback-rate story to tell and `GtkVideo` renders it for free.
fn toggle(media: &gtk::MediaFile) {
    if media.is_playing() {
        media.pause();
    } else {
        media.play();
    }
}

/// Index of a rate in the offered ladder, for the combo box.
pub fn speed_index(rate: f64) -> u32 {
    let snapped = nearest_playback_speed(rate);
    PLAYBACK_SPEEDS
        .iter()
        .position(|s| *s == snapped)
        .unwrap_or(3) as u32
}

/// "Open in your media player" — always present, because GStreamer's plugin
/// set decides what this app can decode and the user should never be stuck
/// with a player that cannot play.
fn external_button(window: &gtk::Window, announcer: &Announcer, path: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .label("Open in your media player")
        .halign(gtk::Align::Start)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(
        "Open in your media player",
    )]);
    let path = path.to_owned();
    let announcer = announcer.clone();
    let window = window.clone();
    button.connect_clicked(move |_| {
        open_externally(&path, &announcer);
        window.close();
    });
    button
}

/// GStreamer reports a missing decoder asynchronously, long after `play()`
/// returned successfully. Without this the window just sits there: a Pause
/// button that does nothing and a slider that never moves.
fn watch_for_failure(
    media: &gtk::MediaFile,
    window: &gtk::Window,
    announcer: &Announcer,
    path: &str,
) {
    let path = path.to_owned();
    let announcer = announcer.clone();
    let window = window.clone();
    media.connect_error_notify(move |media| {
        let Some(error) = media.error() else {
            return;
        };
        tracing::warn!(error = %error, "media playback failed");
        announcer.announce(Class::Urgent, &playback_failure_message(&error.to_string()));
        window.close();
        open_externally(&path, &announcer);
    });
}

/// Keep GStreamer's implementation details out of screen-reader speech while
/// still telling the user how to resolve the common missing-decoder case.
fn playback_failure_message(error: &str) -> String {
    if error.contains("missing a plug-in") || error.contains("No suitable plugins found") {
        return "This file needs an audio or video decoder that GStreamer does not have. Install the GStreamer libav codec package: gst-libav on Arch, or gstreamer1.0-libav on Debian and Ubuntu. Opening it in your media player instead."
            .to_owned();
    }
    format!("This app cannot play that file: {error}. Opening it in your media player instead.")
}

#[cfg(test)]
mod failure_tests {
    use super::playback_failure_message;

    #[test]
    fn missing_plugin_error_names_the_codec_package() {
        let message = playback_failure_message(
            "Your GStreamer installation is missing a plug-in. No suitable plugins found",
        );
        assert!(message.contains("gst-libav"));
        assert!(message.contains("Opening it in your media player instead"));
        assert!(!message.contains("No suitable plugins found"));
    }

    #[test]
    fn other_errors_keep_the_useful_detail() {
        let message = playback_failure_message("The file is corrupt");
        assert!(message.contains("The file is corrupt"));
    }
}
