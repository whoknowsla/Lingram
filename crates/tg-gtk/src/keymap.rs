//! Key events as the shortcut table reads them.
//!
//! Every handler of a changeable shortcut turns its key press into a
//! [`Chord`] here and asks the keymap in force (`Prefs::keymap`) whether that
//! chord is its command's. Nothing else in the GTK layer names a key a user
//! can change.

use gtk::gdk;
use gtk::prelude::*;
use tg_core::shortcuts::Chord;

/// The chord a key press is — or `None` for one held with Super, Hyper or
/// Meta, which no shortcut can have, and for a modifier pressed on its own.
///
/// Read from the event through `gdk_key_event_get_match`, which is what GTK's
/// own accelerators use: it folds a letter to lower case with Shift carried
/// as a modifier, and drops a modifier the layout consumed, so the same
/// physical chord reads the same way when it is captured in Settings and
/// when it is pressed later. GDK has no match for a lone modifier, and that
/// is no chord: falling back to the raw key value and state there would be
/// the one path that keeps a consumed modifier (Shift+1 as `exclam` *with*
/// Shift), so it is not taken. Only a handler run without a key event at all
/// — which a key controller's never is — gets the values it was handed.
pub(crate) fn chord_of(
    controller: &impl IsA<gtk::EventController>,
    key: gdk::Key,
    state: gdk::ModifierType,
) -> Option<Chord> {
    match controller
        .current_event()
        .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
    {
        Some(event) => event
            .match_()
            .and_then(|(matched_key, matched_state)| chord_from(matched_key, matched_state)),
        None => chord_from(key, state),
    }
}

/// The chord for a key value and modifier state, as a handler without the
/// event would see them. The values are taken as they stand: a caller that
/// has a key event goes through [`chord_of`], which has GDK drop the
/// modifiers the layout consumed first.
///
/// The key's name goes to [`Chord::new`] as GDK spells it ("A", "KP_1",
/// "KP_Enter"). Folding a letter to one case and a keypad key onto the key it
/// duplicates is `Chord::new`'s work, not this function's — the tests below
/// hold this crate to that contract.
pub(crate) fn chord_from(key: gdk::Key, state: gdk::ModifierType) -> Option<Chord> {
    let window_manager = gdk::ModifierType::SUPER_MASK
        | gdk::ModifierType::HYPER_MASK
        | gdk::ModifierType::META_MASK;
    if state.intersects(window_manager) {
        return None;
    }
    let name = key.name()?;
    Some(Chord::new(
        &name,
        state.contains(gdk::ModifierType::CONTROL_MASK),
        state.contains(gdk::ModifierType::ALT_MASK),
        state.contains(gdk::ModifierType::SHIFT_MASK),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::shortcuts::{Command, Keymap};

    fn control_shift() -> gdk::ModifierType {
        gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK
    }

    /// Shift turns a letter's key value upper case; both spellings are the
    /// same chord.
    #[test]
    fn a_shifted_letter_is_the_same_chord_either_way() {
        let keymap = Keymap::default();
        for key in [gdk::Key::a, gdk::Key::A] {
            let chord = chord_from(key, control_shift()).expect("chord");
            assert!(keymap.matches(Command::Attach, &chord));
            assert!(keymap.matches(Command::AnswerCall, &chord));
        }
    }

    /// Control M and Control Shift M are different commands in a video chat.
    #[test]
    fn shift_is_part_of_the_chord() {
        let keymap = Keymap::default();
        let plain = chord_from(gdk::Key::m, gdk::ModifierType::CONTROL_MASK).expect("chord");
        let shifted = chord_from(gdk::Key::M, control_shift()).expect("chord");
        assert!(keymap.matches(Command::MuteParticipant, &plain));
        assert!(!keymap.matches(Command::MuteMicrophone, &plain));
        assert!(keymap.matches(Command::MuteMicrophone, &shifted));
    }

    #[test]
    fn the_keypad_answers_for_the_keys_it_duplicates() {
        let keymap = Keymap::default();
        let one = chord_from(gdk::Key::KP_1, gdk::ModifierType::CONTROL_MASK).expect("chord");
        assert_eq!(one, Chord::new("1", true, false, false));
        let enter = chord_from(gdk::Key::KP_Enter, gdk::ModifierType::CONTROL_MASK).expect("chord");
        assert!(keymap.matches(Command::ReadText, &enter));
    }

    /// Shift Tab arrives as its own key value; with Control held it is
    /// Previous tab, not Next tab.
    #[test]
    fn control_shift_tab_is_the_previous_tab() {
        let keymap = Keymap::default();
        let next = chord_from(gdk::Key::Tab, gdk::ModifierType::CONTROL_MASK).expect("chord");
        assert!(keymap.matches(Command::NextTab, &next));
        for key in [gdk::Key::ISO_Left_Tab, gdk::Key::Tab] {
            let previous = chord_from(key, control_shift()).expect("chord");
            assert!(keymap.matches(Command::PreviousTab, &previous));
            assert!(!keymap.matches(Command::NextTab, &previous));
        }
        let left_tab_without_shift =
            chord_from(gdk::Key::ISO_Left_Tab, gdk::ModifierType::CONTROL_MASK).expect("chord");
        assert!(keymap.matches(Command::PreviousTab, &left_tab_without_shift));
    }

    /// The two window-crossing keys stay distinct: one mutes, the other walks
    /// between the call and the conversation.
    #[test]
    fn returning_to_the_call_has_a_key_of_its_own() {
        let keymap = Keymap::default();
        let back = chord_from(gdk::Key::C, control_shift()).expect("chord");
        assert!(keymap.matches(Command::ReturnToCall, &back));
        assert!(!keymap.matches(Command::MuteMicrophone, &back));
        let copy = chord_from(gdk::Key::c, gdk::ModifierType::CONTROL_MASK).expect("chord");
        assert!(!keymap.matches(Command::ReturnToCall, &copy));
        assert!(keymap.matches(Command::CopyText, &copy));
    }

    /// A handler run with no key event in progress — as here, outside any
    /// dispatch — reads the values it was handed. (The other branch, a real
    /// key event, cannot be built in a test without injecting input.)
    #[test]
    #[ignore = "requires a display"]
    fn without_a_key_event_the_handed_values_are_the_chord() {
        crate::process_globals::with_gtk(|| {
            let controller = gtk::EventControllerKey::new();
            assert!(controller.current_event().is_none());
            let chord = chord_of(&controller, gdk::Key::A, control_shift()).expect("chord");
            assert_eq!(
                chord,
                chord_from(gdk::Key::a, control_shift()).expect("chord")
            );
            assert!(Keymap::default().matches(Command::Attach, &chord));
            let state = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SUPER_MASK;
            assert_eq!(chord_of(&controller, gdk::Key::k, state), None);
        });
    }

    /// The window manager owns Super; a chord held with it is nobody's here.
    #[test]
    fn a_chord_held_with_super_is_no_chord() {
        let state = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SUPER_MASK;
        assert_eq!(chord_from(gdk::Key::k, state), None);
    }
}
