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
use tg_core::types::{ChatId, MediaKind, Message};
use tg_core::Session;

use crate::announcer::{Announcer, Class};

/// Position polling interval for the audio player. Slow enough not to fight
/// the screen reader, fast enough for a usable slider.
const TICK_MS: u64 = 500;

/// Downloads the message's media if needed and opens the right surface for
/// it: a picture window, a video window, an audio player, or the system
/// handler for documents.
pub fn open(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    message: &Message,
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
                present_video(&parent, &announcer, &title, path)
            }
            MediaKind::Audio | MediaKind::Voice => present_audio(&parent, &announcer, &title, path),
            MediaKind::Document => open_externally(path, &announcer),
        }
    });
}

/// Hands the file to whatever the desktop registered for it. This is the
/// document path, the "Open in media player" button, and the fallback when
/// GStreamer has no decoder for the format.
fn open_externally(path: &str, announcer: &Announcer) {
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

fn present_video(parent: &gtk::Window, announcer: &Announcer, title: &str, path: &str) {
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
}

fn present_audio(parent: &gtk::Window, announcer: &Announcer, title: &str, path: &str) {
    let (window, content) = shell(parent, title);
    window.set_default_size(520, 240);

    let heading = gtk::Label::builder()
        .label(title)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-4"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&heading);

    let media = gtk::MediaFile::for_filename(path);

    let play = gtk::Button::builder().label("Play").build();
    play.update_property(&[gtk::accessible::Property::Label("Play")]);
    content.append(&play);

    // A slider is the one control a screen reader already knows how to
    // announce and drive: Left/Right seek, and its value reads as a position.
    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    scale.set_draw_value(false);
    scale.set_sensitive(false);
    const PLAYER_KEYS: &str =
        "Left and Right seek, Space plays or pauses, Escape closes the player";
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

    content.append(&external_button(&window, announcer, path));
    watch_for_failure(&media, &window, announcer, path);

    // The button follows the stream rather than predicting it: with
    // GStreamer, `play()` can fail asynchronously, and a label that lies
    // about the state is worse than no label.
    media.connect_playing_notify(glib::clone!(
        #[weak]
        play,
        move |media| {
            let label = if media.is_playing() { "Pause" } else { "Play" };
            play.set_label(label);
            play.update_property(&[gtk::accessible::Property::Label(label)]);
        }
    ));

    // The slider can only be armed once the stream knows its duration, and
    // only if the format is actually seekable.
    media.connect_prepared_notify(glib::clone!(
        #[weak]
        scale,
        #[weak]
        elapsed,
        #[strong]
        announcer,
        move |media| {
            if !media.is_prepared() {
                return;
            }
            let duration = media.duration() as f64 / 1_000_000.0;
            if duration > 0.0 {
                scale.set_range(0.0, duration);
                scale.set_sensitive(media.is_seekable());
                elapsed.set_label(&format!(
                    "0:00 of {}",
                    tg_summary::format_duration(duration as i64)
                ));
                announcer.announce(
                    Class::Info,
                    &format!("Playing, {}", tg_summary::format_duration(duration as i64)),
                );
            }
        }
    ));

    play.connect_clicked(glib::clone!(
        #[weak]
        media,
        move |_| toggle(&media)
    ));

    // Guards the slider against fighting its own periodic update.
    let syncing = Rc::new(Cell::new(false));
    scale.connect_change_value(glib::clone!(
        #[weak]
        media,
        #[strong]
        syncing,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, _, value| {
            if !syncing.get() && media.is_seekable() {
                media.seek((value.max(0.0) * 1_000_000.0) as i64);
            }
            glib::Propagation::Proceed
        }
    ));

    let tick = glib::timeout_add_local(
        std::time::Duration::from_millis(TICK_MS),
        glib::clone!(
            #[weak]
            media,
            #[weak]
            scale,
            #[weak]
            elapsed,
            #[strong]
            syncing,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                if !media.is_prepared() {
                    return glib::ControlFlow::Continue;
                }
                let duration = media.duration() as f64 / 1_000_000.0;
                let position = media.timestamp() as f64 / 1_000_000.0;
                if duration > 0.0 && (scale.adjustment().upper() - duration).abs() > 0.5 {
                    scale.set_range(0.0, duration);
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
    // The timer holds strong references to the widgets; stop it with the
    // window or it keeps the whole player alive.
    let tick = RefCell::new(Some(tick));
    window.connect_destroy(move |_| {
        if let Some(tick) = tick.borrow_mut().take() {
            tick.remove();
        }
    });

    media.play();
    window.present();
    play.grab_focus();
}

fn toggle(media: &gtk::MediaFile) {
    if media.is_playing() {
        media.pause();
    } else {
        media.play();
    }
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
        announcer.announce(
            Class::Urgent,
            &format!(
                "This app cannot play that file: {error}. Opening it in your media player instead."
            ),
        );
        window.close();
        open_externally(&path, &announcer);
    });
}
