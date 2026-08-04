//! Chat-surface interaction policy that must not live in widget callbacks
//! (design lesson: logic in code-behind is untestable). Pure decisions over
//! observable UI state; `tg-gtk` supplies the state and performs the action.

use crate::types::MessageId;

/// What Escape does, resolved innermost-first — Unigram's rule
/// (`interaction-invariants.md §10`: "Escape unwinds innermost-first"),
/// extended with the closing step this client needs because the
/// conversation is a full surface rather than a pane inside a shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    /// Throw away the voice message being recorded. Innermost of all: a
    /// recording is running equipment, and Escape is the only key a user
    /// reaches for to stop something they did not mean to start.
    CancelRecording,
    /// Close the bot-command completion list without touching the text that
    /// is being typed.
    CloseCompletion,
    /// Clear the search query and leave the results.
    ClearSearch,
    /// Leave multi-select mode (`interaction-invariants.md §9`: selection
    /// unwinds before anything else on the chat surface).
    ClearSelection,
    /// Dismiss the composer's reply or edit header.
    CancelHeader,
    /// Return to the message the user jumped from.
    JumpBack(MessageId),
    /// Leave the history list, focus the composer.
    FocusComposer,
    /// Close the conversation and return to the chat list.
    CloseChat,
    /// Not ours to handle — let the key propagate.
    Propagate,
}

/// Observable state Escape depends on.
#[derive(Debug, Clone, Copy, Default)]
pub struct EscapeContext {
    /// A conversation is open.
    pub chat_open: bool,
    /// A modal dialog is up; it owns Escape.
    pub dialog_open: bool,
    /// The composer carries a reply or edit header.
    pub has_composer_header: bool,
    /// Keyboard focus is inside the message history.
    pub focus_in_history: bool,
    /// Top of the jump-back stack, if any.
    pub jump_origin: Option<MessageId>,
    /// Keyboard focus is in the search entry or its results.
    pub focus_in_search: bool,
    /// A search query is currently entered.
    pub search_active: bool,
    /// The history is in multi-select mode.
    pub selection_active: bool,
    /// A voice message is being recorded.
    pub recording: bool,
    /// The composer's `/` command list is showing. It sits over the message
    /// box without taking focus, so Escape has to dismiss it before it means
    /// anything else — otherwise the first Escape after typing `/` closes the
    /// whole conversation.
    pub completion_open: bool,
    /// The chat offers a message box at all. A channel the user cannot post
    /// in has none, so Escape from the history has nowhere to retreat to and
    /// closes the conversation instead of appearing to do nothing.
    pub composer_present: bool,
}

pub fn resolve_escape(context: EscapeContext) -> EscapeAction {
    if context.dialog_open {
        return EscapeAction::Propagate;
    }
    if context.recording {
        return EscapeAction::CancelRecording;
    }
    if context.completion_open {
        return EscapeAction::CloseCompletion;
    }
    // Searching is its own surface: Escape there abandons the search, and
    // must not reach past it to close a conversation open behind it.
    if context.focus_in_search {
        return if context.search_active {
            EscapeAction::ClearSearch
        } else {
            EscapeAction::Propagate
        };
    }
    if !context.chat_open {
        return EscapeAction::Propagate;
    }
    // Selection is the innermost chat-surface state: it must come off before
    // Escape starts undoing composer headers or closing the conversation.
    if context.selection_active {
        return EscapeAction::ClearSelection;
    }
    if context.has_composer_header {
        return EscapeAction::CancelHeader;
    }
    if context.focus_in_history {
        return match context.jump_origin {
            Some(origin) => EscapeAction::JumpBack(origin),
            None if context.composer_present => EscapeAction::FocusComposer,
            None => EscapeAction::CloseChat,
        };
    }
    EscapeAction::CloseChat
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> EscapeContext {
        EscapeContext {
            chat_open: true,
            composer_present: true,
            ..Default::default()
        }
    }

    #[test]
    fn recording_is_cancelled_before_every_other_rung() {
        let context = EscapeContext {
            recording: true,
            selection_active: true,
            has_composer_header: true,
            focus_in_search: true,
            search_active: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::CancelRecording);

        // …but a modal dialog still owns Escape, because it is on top.
        let context = EscapeContext {
            dialog_open: true,
            recording: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::Propagate);
    }

    /// A read-only channel has no message box, so Escape from the history
    /// must not pretend to move focus into one.
    #[test]
    fn without_a_composer_escape_closes_from_the_history() {
        let context = EscapeContext {
            focus_in_history: true,
            composer_present: false,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::CloseChat);
    }

    /// The completion list is dismissed before Escape means anything else:
    /// it is showing over the message box, and a user who typed `/` by
    /// accident must not lose the conversation getting rid of it.
    #[test]
    fn the_command_list_is_dismissed_before_the_conversation_closes() {
        let context = EscapeContext {
            completion_open: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::CloseCompletion);

        // …and once it is gone the ladder carries on where it left off.
        assert_eq!(resolve_escape(open()), EscapeAction::CloseChat);

        // Running equipment still wins, and so does a modal dialog.
        let context = EscapeContext {
            completion_open: true,
            recording: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::CancelRecording);
        let context = EscapeContext {
            completion_open: true,
            dialog_open: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::Propagate);
    }

    #[test]
    fn dialog_and_closed_chat_are_not_ours() {
        assert_eq!(
            resolve_escape(EscapeContext::default()),
            EscapeAction::Propagate
        );
        let context = EscapeContext {
            dialog_open: true,
            has_composer_header: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::Propagate);
    }

    #[test]
    fn header_is_cancelled_before_anything_else() {
        let context = EscapeContext {
            has_composer_header: true,
            focus_in_history: true,
            jump_origin: Some(7),
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::CancelHeader);
    }

    #[test]
    fn history_unwinds_jump_stack_then_moves_to_composer() {
        let context = EscapeContext {
            focus_in_history: true,
            jump_origin: Some(42),
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::JumpBack(42));

        let context = EscapeContext {
            focus_in_history: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::FocusComposer);
    }

    /// The reported behavior: after sending, focus is in the composer and a
    /// single Escape must close the conversation.
    #[test]
    fn escape_from_composer_closes_the_conversation() {
        assert_eq!(resolve_escape(open()), EscapeAction::CloseChat);
    }

    #[test]
    fn search_owns_escape_while_focused() {
        // Escape in the search box abandons the search rather than closing
        // the conversation waiting behind it.
        let context = EscapeContext {
            focus_in_search: true,
            search_active: true,
            has_composer_header: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::ClearSearch);

        // An empty search box has nothing to clear.
        let context = EscapeContext {
            focus_in_search: true,
            search_active: false,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::Propagate);

        // Searching with no chat open still clears.
        let context = EscapeContext {
            chat_open: false,
            focus_in_search: true,
            search_active: true,
            ..Default::default()
        };
        assert_eq!(resolve_escape(context), EscapeAction::ClearSearch);
    }

    #[test]
    fn selection_unwinds_before_the_composer_header() {
        let context = EscapeContext {
            selection_active: true,
            has_composer_header: true,
            focus_in_history: true,
            jump_origin: Some(3),
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::ClearSelection);

        // …but the search box still owns Escape while it has focus.
        let context = EscapeContext {
            selection_active: true,
            focus_in_search: true,
            search_active: true,
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::ClearSearch);
    }

    /// Escape from the history reaches the same end in two presses and never
    /// skips a rung.
    #[test]
    fn full_ladder_terminates_in_close() {
        let mut context = EscapeContext {
            selection_active: true,
            has_composer_header: true,
            focus_in_history: true,
            jump_origin: Some(1),
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::ClearSelection);
        context.selection_active = false;
        assert_eq!(resolve_escape(context), EscapeAction::CancelHeader);
        context.has_composer_header = false;
        assert_eq!(resolve_escape(context), EscapeAction::JumpBack(1));
        context.jump_origin = None;
        assert_eq!(resolve_escape(context), EscapeAction::FocusComposer);
        context.focus_in_history = false;
        assert_eq!(resolve_escape(context), EscapeAction::CloseChat);
    }
}
