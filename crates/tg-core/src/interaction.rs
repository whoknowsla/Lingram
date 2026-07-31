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
}

pub fn resolve_escape(context: EscapeContext) -> EscapeAction {
    if context.dialog_open || !context.chat_open {
        return EscapeAction::Propagate;
    }
    if context.has_composer_header {
        return EscapeAction::CancelHeader;
    }
    if context.focus_in_history {
        return match context.jump_origin {
            Some(origin) => EscapeAction::JumpBack(origin),
            None => EscapeAction::FocusComposer,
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
            ..Default::default()
        }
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

    /// Escape from the history reaches the same end in two presses and never
    /// skips a rung.
    #[test]
    fn full_ladder_terminates_in_close() {
        let mut context = EscapeContext {
            has_composer_header: true,
            focus_in_history: true,
            jump_origin: Some(1),
            ..open()
        };
        assert_eq!(resolve_escape(context), EscapeAction::CancelHeader);
        context.has_composer_header = false;
        assert_eq!(resolve_escape(context), EscapeAction::JumpBack(1));
        context.jump_origin = None;
        assert_eq!(resolve_escape(context), EscapeAction::FocusComposer);
        context.focus_in_history = false;
        assert_eq!(resolve_escape(context), EscapeAction::CloseChat);
    }
}
