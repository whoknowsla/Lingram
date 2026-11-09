//! What a key press means in a media player window.
//!
//! The media windows (`tg-gtk/src/media.rs`) are two surfaces over the same
//! transport: a video window and an audio window that additionally offers a
//! playback speed. Keeping the mapping here means the key handler and the
//! sentence the screen reader reads out of the position slider are derived
//! from one table and cannot drift, the same reason the message menu and its
//! accelerators share `actions.rs`.

/// One press of Up or Down, as a fraction of full volume.
pub const VOLUME_STEP: f64 = 0.05;

/// A bare Left or Right: the short step, for finding a word again.
pub const SEEK_STEP: f64 = 5.0;

/// Shift with Left or Right.
pub const SEEK_MINUTE: f64 = 60.0;

/// Control with Left or Right.
pub const SEEK_LONG: f64 = 300.0;

/// The keys a media window binds. Named rather than taken as GDK values so
/// this layer stays free of GTK; the caller maps its keypad variants onto
/// these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackKey {
    Space,
    Left,
    Right,
    Up,
    Down,
}

/// What the window should do about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybackCommand {
    TogglePlay,
    /// Relative seek in seconds; negative is backwards.
    Seek(f64),
    /// True raises the volume.
    Volume(bool),
    /// True is the next speed up the ladder.
    Speed(bool),
}

/// The modifiers held with a key, as far as a media window cares.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaybackModifiers {
    pub ctrl: bool,
    pub shift: bool,
    /// Alt, Super, Hyper or Meta. None of them is bound here, so a key held
    /// with any of them is someone else's — the window manager's, a
    /// mnemonic's — and never a bare seek or volume step.
    ///
    /// Not the locks: Caps Lock, Num Lock and Scroll Lock are states, not
    /// modifiers of a press, and folding them in here would make every
    /// playback key dead while one is on.
    pub other: bool,
}

impl PlaybackModifiers {
    /// Exactly Control and/or Shift, as given, and nothing else held — for a
    /// caller that knows nothing else is, such as a table of the bound keys.
    /// A key handler builds the whole struct from the event's state instead,
    /// so that Alt+Left reaches [`playback_command`] as `other` and is let
    /// through rather than read as a bare seek.
    pub fn new(ctrl: bool, shift: bool) -> PlaybackModifiers {
        PlaybackModifiers {
            ctrl,
            shift,
            other: false,
        }
    }
}

/// `None` means the window has no use for the key and must let it through —
/// a modifier combination it does not bind, or a speed change in a window
/// that has no speed control.
pub fn playback_command(
    key: PlaybackKey,
    modifiers: PlaybackModifiers,
    has_speed_control: bool,
) -> Option<PlaybackCommand> {
    let PlaybackModifiers { ctrl, shift, other } = modifiers;
    if other {
        return None;
    }
    match key {
        // A modified Space belongs to whatever else claims it; only the bare
        // key is the transport.
        PlaybackKey::Space => (!ctrl && !shift).then_some(PlaybackCommand::TogglePlay),
        PlaybackKey::Up | PlaybackKey::Down => {
            (!ctrl && !shift).then_some(PlaybackCommand::Volume(matches!(key, PlaybackKey::Up)))
        }
        PlaybackKey::Left | PlaybackKey::Right => {
            let forward = matches!(key, PlaybackKey::Right);
            let signed = |seconds: f64| if forward { seconds } else { -seconds };
            match (ctrl, shift) {
                (true, true) => has_speed_control.then_some(PlaybackCommand::Speed(forward)),
                (true, false) => Some(PlaybackCommand::Seek(signed(SEEK_LONG))),
                (false, true) => Some(PlaybackCommand::Seek(signed(SEEK_MINUTE))),
                (false, false) => Some(PlaybackCommand::Seek(signed(SEEK_STEP))),
            }
        }
    }
}

/// The volume one step above or below `volume`, clamped to the 0.0 – 1.0
/// range every backend here understands.
///
/// `volume` is the window's own stored level, not a reading from a backend,
/// and is finite: it starts from the saved `media_volume`, which loading
/// sanitizes, and changes only to what this returns. A non-finite one is
/// read the way loading reads one, as full volume, the default.
pub fn step_volume(volume: f64, louder: bool) -> f64 {
    let current = if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    };
    // Snap onto the ladder in the direction of travel, so a value a backend
    // rounded on its own never costs a press: 83 percent goes up to 85 and
    // down to 80, and a rung already on the ladder always leaves it. The
    // tolerance is what keeps 0.85 / 0.05 = 16.999999999999996 from reading
    // as a rung below the one it is.
    const TOLERANCE: f64 = 1e-6;
    let rung = current / VOLUME_STEP;
    let next = if louder {
        (rung + TOLERANCE).floor() + 1.0
    } else {
        (rung - TOLERANCE).ceil() - 1.0
    };
    (next * VOLUME_STEP).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_arrows_step_and_modifiers_lengthen_the_seek() {
        let seek =
            |ctrl, shift, key| playback_command(key, PlaybackModifiers::new(ctrl, shift), true);
        assert_eq!(
            seek(false, false, PlaybackKey::Right),
            Some(PlaybackCommand::Seek(5.0))
        );
        assert_eq!(
            seek(false, true, PlaybackKey::Right),
            Some(PlaybackCommand::Seek(60.0))
        );
        assert_eq!(
            seek(true, false, PlaybackKey::Right),
            Some(PlaybackCommand::Seek(300.0))
        );
        // Every forward distance has its mirror image.
        for (ctrl, shift) in [(false, false), (false, true), (true, false)] {
            let Some(PlaybackCommand::Seek(back)) = seek(ctrl, shift, PlaybackKey::Left) else {
                panic!("Left is always a seek");
            };
            let Some(PlaybackCommand::Seek(forward)) = seek(ctrl, shift, PlaybackKey::Right) else {
                panic!("Right is always a seek");
            };
            assert_eq!(back, -forward);
        }
    }

    #[test]
    fn up_and_down_are_the_volume_and_take_no_modifier() {
        assert_eq!(
            playback_command(PlaybackKey::Up, PlaybackModifiers::new(false, false), true),
            Some(PlaybackCommand::Volume(true))
        );
        assert_eq!(
            playback_command(
                PlaybackKey::Down,
                PlaybackModifiers::new(false, false),
                true
            ),
            Some(PlaybackCommand::Volume(false))
        );
        assert_eq!(
            playback_command(PlaybackKey::Up, PlaybackModifiers::new(true, false), true),
            None
        );
        assert_eq!(
            playback_command(PlaybackKey::Down, PlaybackModifiers::new(false, true), true),
            None
        );
    }

    /// The video window offers no speed, so Control+Shift there must reach
    /// whatever else wants it rather than being swallowed.
    #[test]
    fn speed_exists_only_where_the_window_has_a_speed_control() {
        assert_eq!(
            playback_command(PlaybackKey::Right, PlaybackModifiers::new(true, true), true),
            Some(PlaybackCommand::Speed(true))
        );
        assert_eq!(
            playback_command(PlaybackKey::Left, PlaybackModifiers::new(true, true), true),
            Some(PlaybackCommand::Speed(false))
        );
        assert_eq!(
            playback_command(
                PlaybackKey::Right,
                PlaybackModifiers::new(true, true),
                false
            ),
            None
        );
    }

    #[test]
    fn space_plays_only_unmodified() {
        assert_eq!(
            playback_command(
                PlaybackKey::Space,
                PlaybackModifiers::new(false, false),
                true
            ),
            Some(PlaybackCommand::TogglePlay)
        );
        assert_eq!(
            playback_command(
                PlaybackKey::Space,
                PlaybackModifiers::new(true, false),
                true
            ),
            None
        );
        assert_eq!(
            playback_command(
                PlaybackKey::Space,
                PlaybackModifiers::new(false, true),
                true
            ),
            None
        );
    }

    /// Alt, Super and the rest bind nothing here: Alt+Left is not a five
    /// second seek, and Super+Space is the window manager's, not a pause.
    #[test]
    fn any_other_modifier_lets_every_key_through() {
        for key in [
            PlaybackKey::Space,
            PlaybackKey::Left,
            PlaybackKey::Right,
            PlaybackKey::Up,
            PlaybackKey::Down,
        ] {
            for (ctrl, shift) in [(false, false), (true, false), (false, true), (true, true)] {
                let modifiers = PlaybackModifiers {
                    ctrl,
                    shift,
                    other: true,
                };
                assert_eq!(playback_command(key, modifiers, true), None, "{key:?}");
            }
        }
    }

    #[test]
    fn volume_steps_stay_inside_the_range_and_on_the_ladder() {
        assert_eq!(step_volume(1.0, true), 1.0);
        assert_eq!(step_volume(0.0, false), 0.0);
        assert!((step_volume(1.0, false) - 0.95).abs() < 1e-9);
        assert!((step_volume(0.0, true) - 0.05).abs() < 1e-9);
        // A backend's own rounding must not cost a press in either
        // direction, and a rung on the ladder must always leave it.
        assert!((step_volume(0.83, true) - 0.85).abs() < 1e-9);
        assert!((step_volume(0.83, false) - 0.80).abs() < 1e-9);
        assert!((step_volume(0.85, true) - 0.90).abs() < 1e-9);
        assert!((step_volume(0.85, false) - 0.80).abs() < 1e-9);
        assert!((step_volume(f64::NAN, false) - 0.95).abs() < 1e-9);
    }
}
