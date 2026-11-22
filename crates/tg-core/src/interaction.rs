//! Chat-surface interaction policy that must not live in widget callbacks
//! (design lesson: logic in widget callbacks is untestable). Pure decisions
//! over observable UI state; `tg-gtk` supplies the state and performs the
//! action.

use crate::types::MessageId;

/// What Escape does, resolved innermost-first, extended with the closing
/// step this client needs because the conversation is a full surface rather
/// than a pane inside a shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeAction {
    /// Throw away the voice message being recorded. Innermost of every rung
    /// this client resolves — only a modal dialog, which is on top of it and
    /// owns Escape, comes first: a recording is running equipment, and Escape
    /// is the only key a user reaches for to stop something they did not mean
    /// to start.
    CancelRecording,
    /// Close the composer's `/` or `@` completion list without touching the
    /// text that is being typed.
    CloseCompletion,
    /// Clear the search query and leave the results.
    ClearSearch,
    /// Leave the chat list's multi-select mode, unticking every chat.
    ClearChatListSelection,
    /// Leave multi-select mode (selection unwinds before anything else on
    /// the chat surface).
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
    /// Keyboard focus is in the search entry or its results — in the window
    /// Escape was pressed in. GTK keeps a window's focus widget while the user
    /// is in another window, so in split view the shell window can still
    /// "have focus" in a search the user left for the conversation window;
    /// that remembered focus is not where the key was pressed and must not be
    /// reported here.
    pub focus_in_search: bool,
    /// A search query is currently entered.
    pub search_active: bool,
    /// The chat list is choosing several chats and keyboard focus is in it,
    /// in the window Escape was pressed in. Filled in by the shell, which
    /// owns the chat list.
    pub chat_list_selecting: bool,
    /// The history is in multi-select mode.
    pub selection_active: bool,
    /// A voice message is being recorded.
    pub recording: bool,
    /// The composer's `/` command list is showing. It sits over the message
    /// box without taking focus, so Escape has to dismiss it before it means
    /// anything else in the conversation — otherwise the first Escape after
    /// typing `/` closes the whole conversation. It stays up when focus
    /// leaves the message box (Shift+Tab to the Emoji button, say), so it is
    /// reported whether or not the box has focus; [`resolve_escape`] puts
    /// focus in the search ahead of it instead.
    pub completion_open: bool,
    /// The chat offers a message box at all. A channel the user cannot post
    /// in has none, so Escape from the history has nowhere to retreat to and
    /// closes the conversation instead of appearing to do nothing.
    pub composer_present: bool,
}

/// What one press of Escape does, given the state the surfaces report.
///
/// Innermost first, and the first rung that applies is the whole answer:
///
/// 1. a modal dialog → [`Propagate`](EscapeAction::Propagate): it is on top
///    and handles Escape itself;
/// 2. a recording → [`CancelRecording`](EscapeAction::CancelRecording);
/// 3. focus in the search entry or its results →
///    [`ClearSearch`](EscapeAction::ClearSearch) when a query is entered,
///    otherwise `Propagate`: an empty box has nothing to abandon, and the
///    key must not reach past the search to the conversation behind it —
///    a completion list left showing over the message box included, since
///    Ctrl+K moves focus into the search without closing it;
/// 4. chats being chosen in the chat list, with focus there →
///    [`ClearChatListSelection`](EscapeAction::ClearChatListSelection): the
///    check boxes come off before anything behind the list is undone;
/// 5. the composer's completion list →
///    [`CloseCompletion`](EscapeAction::CloseCompletion);
/// 6. no conversation open → `Propagate`;
/// 7. multi-select → [`ClearSelection`](EscapeAction::ClearSelection);
/// 8. a reply or edit header → [`CancelHeader`](EscapeAction::CancelHeader);
/// 9. focus in the history → [`JumpBack`](EscapeAction::JumpBack) while the
///    jump stack holds an origin, else
///    [`FocusComposer`](EscapeAction::FocusComposer), or
///    [`CloseChat`](EscapeAction::CloseChat) in a chat with no message box;
/// 10. anywhere else in the conversation → `CloseChat`.
pub fn resolve_escape(context: EscapeContext) -> EscapeAction {
    if context.dialog_open {
        return EscapeAction::Propagate;
    }
    if context.recording {
        return EscapeAction::CancelRecording;
    }
    // Searching is its own surface: Escape there abandons the search, and
    // must not reach past it into the conversation behind it — not even to a
    // completion list still showing over the message box the user left.
    if context.focus_in_search {
        return if context.search_active {
            EscapeAction::ClearSearch
        } else {
            EscapeAction::Propagate
        };
    }
    if context.chat_list_selecting {
        return EscapeAction::ClearChatListSelection;
    }
    if context.completion_open {
        return EscapeAction::CloseCompletion;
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

// ---------------------------------------------------------------------------
// Where a conversation lives
// ---------------------------------------------------------------------------

/// Where the conversation surface is presented.
///
/// By default the conversation is the content pane beside the chat list, in
/// the same window (libadwaita's `NavigationSplitView`, a widget name only).
/// **Split view** — the user-facing preference, and the `split_view`
/// setting — means the opposite of that widget: it moves the conversation
/// into a window of its own, which is a keyboard decision rather than a
/// visual one: a separate window is the only container GTK gives that Tab
/// cannot leave, so the conversation's own controls are all the focus can
/// reach until the window closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationHost {
    /// The content pane beside the chat list, in the shell's own window: the
    /// default, with the Split view preference off.
    Inline,
    /// A window of its own, holding the same conversation widget: the Split
    /// view preference on.
    SeparateWindow,
}

impl ConversationHost {
    /// The host the Split view preference asks for: on is a window of the
    /// conversation's own, off is the pane beside the chat list.
    pub fn from_preference(split_view: bool) -> ConversationHost {
        if split_view {
            ConversationHost::SeparateWindow
        } else {
            ConversationHost::Inline
        }
    }

    pub fn is_separate_window(self) -> bool {
        self == ConversationHost::SeparateWindow
    }
}

/// What opening a chat does to the shell's layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationOpen {
    /// Attach the conversation page to the split view and show it. Only the
    /// inline host has a page to attach: leaving it detached is what keeps an
    /// idle chat list free of a placeholder history in AT-SPI.
    pub attach_inline_page: bool,
    /// Present (and focus) the conversation window.
    pub present_window: bool,
}

/// How a chat being opened is shown in `host`: the inline page is attached
/// only when the conversation lives beside the chat list, the window is
/// presented only when it lives in a window of its own — never both.
pub fn open_conversation(host: ConversationHost) -> ConversationOpen {
    ConversationOpen {
        attach_inline_page: host == ConversationHost::Inline,
        present_window: host == ConversationHost::SeparateWindow,
    }
}

/// What closing the conversation does. Focus returns to the chat list either
/// way — that is the whole point of Escape here, and in a separate window it
/// also means the window must not be left holding focus after it hides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationClose {
    pub detach_inline_page: bool,
    pub hide_window: bool,
    pub focus_chat_list: bool,
}

/// How the open chat is put away in `host`: the mirror of
/// [`open_conversation`], and focus goes back to the chat list from either.
pub fn close_conversation(host: ConversationHost) -> ConversationClose {
    ConversationClose {
        detach_inline_page: host == ConversationHost::Inline,
        hide_window: host == ConversationHost::SeparateWindow,
        focus_chat_list: true,
    }
}

/// What the shell does when the split-view preference changes while the app is
/// running. `None` when the host did not actually change, so a preference
/// write that touched something else never reparents a live widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConversationRelocation {
    /// The host the conversation widget must be moved into.
    pub host: ConversationHost,
    /// A conversation was open in the old host, so the new one has to be
    /// shown — otherwise switching the preference would appear to close the
    /// chat the user was reading.
    pub reopen: bool,
}

/// Whether a preference change moves the conversation widget, and whether
/// the chat that was open has to be shown again in its new host. `None`
/// when `from` and `to` are the same host. Moving the widget — out of the
/// old host and into the new one — is the caller's single placement step;
/// this only says where it goes and whether to reopen.
pub fn relocate_conversation(
    from: ConversationHost,
    to: ConversationHost,
    chat_open: bool,
) -> Option<ConversationRelocation> {
    if from == to {
        return None;
    }
    Some(ConversationRelocation {
        host: to,
        reopen: chat_open,
    })
}

// ---------------------------------------------------------------------------
// Leaving the emoji picker
// ---------------------------------------------------------------------------

/// Where focus goes when the emoji picker is dismissed with Escape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerReturn {
    /// The message box. The picker exists to put emoji into a message, so
    /// this is where the user was going next whichever way they opened it.
    MessageBox,
    /// The button the picker hangs off — the only place left when the chat
    /// has no message box to return to.
    Anchor,
}

/// Where Escape from the emoji picker leaves focus: the message box whenever
/// the chat has one, however the picker was opened.
pub fn emoji_picker_return(message_box_available: bool) -> PickerReturn {
    if message_box_available {
        PickerReturn::MessageBox
    } else {
        PickerReturn::Anchor
    }
}

// ---------------------------------------------------------------------------
// A conversation's first page
// ---------------------------------------------------------------------------

/// Where keyboard focus stands when a conversation's first page of history
/// arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusOnArrival {
    /// Nothing has focus, or the widget that had it is no longer on screen.
    Nowhere,
    /// The history list, which the page has only just filled.
    InHistory,
    /// Anywhere else: a chat-list row, a header button, the message box.
    Elsewhere,
}

/// Whether a conversation's first page may move focus to its first unread
/// or newest message, the place opening a chat leads to.
///
/// Only while the user has not moved on. The page can take seconds to come,
/// and a user who meanwhile pressed a key — Tabbed into the message box and
/// began typing, or arrowed on through the chat list — is somewhere they
/// chose: taking focus from there sends the rest of what they type to the
/// history, whose single letters are commands. Focus that is nowhere, or
/// already in the history, has nothing to lose.
pub fn first_page_takes_focus(keyed_since_open: bool, focus: FocusOnArrival) -> bool {
    match focus {
        FocusOnArrival::Nowhere | FocusOnArrival::InHistory => true,
        FocusOnArrival::Elsewhere => !keyed_since_open,
    }
}

// ---------------------------------------------------------------------------
// A send that failed part-way
// ---------------------------------------------------------------------------

/// Where the unsent rest of a refused message is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsentPlace {
    /// Back in the message box it was sent from.
    MessageBox,
    /// The draft of the conversation it was written in, which is no longer
    /// on screen.
    Draft,
    /// The clipboard: the box and the draft both hold something else.
    Clipboard,
}

/// Decides [`UnsentPlace`]. A long text goes out as several messages one
/// after another, and the refusal can come after the user has moved on.
/// The box is the place only while it shows the conversation the text was
/// sent from and holds nothing new (no text, no reply or edit header);
/// written into another conversation's box it would be saved and sent
/// there. A conversation no longer on screen keeps it as its draft unless
/// it already has one (`draft_taken`), which is not overwritten. Anything
/// else would replace what the user wrote since, so the text goes to the
/// clipboard and nothing is lost.
pub fn unsent_place(on_screen: bool, box_free: bool, draft_taken: bool) -> UnsentPlace {
    match (on_screen, box_free) {
        (true, true) => UnsentPlace::MessageBox,
        (false, _) if !draft_taken => UnsentPlace::Draft,
        _ => UnsentPlace::Clipboard,
    }
}

// ---------------------------------------------------------------------------
// The account's tabs
// ---------------------------------------------------------------------------

/// One of the tabs along the top of an account's surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellTab {
    Chats,
    Contacts,
    Settings,
}

impl ShellTab {
    /// Every tab, in the order the tab list shows them and the tab keys
    /// walk them.
    pub const ALL: [ShellTab; 3] = [ShellTab::Chats, ShellTab::Contacts, ShellTab::Settings];

    /// The page name the tab is registered under in the view stack.
    pub fn id(self) -> &'static str {
        match self {
            ShellTab::Chats => "chats",
            ShellTab::Contacts => "contacts",
            ShellTab::Settings => "settings",
        }
    }

    pub fn from_id(id: &str) -> Option<ShellTab> {
        ShellTab::ALL.into_iter().find(|tab| tab.id() == id)
    }

    /// The tab Next tab (`forward`) or Previous tab moves to from this one.
    /// The walk wraps, as every tabbed interface's Control Tab does: from
    /// the last tab Next tab is the first again, so the key always moves.
    pub fn step(self, forward: bool) -> ShellTab {
        let count = ShellTab::ALL.len();
        let at = ShellTab::ALL
            .iter()
            .position(|tab| *tab == self)
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % count
        } else {
            (at + count - 1) % count
        };
        ShellTab::ALL[next]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tab_keys_walk_every_tab_and_wrap() {
        let mut tab = ShellTab::Chats;
        let mut seen = vec![tab];
        for _ in 1..ShellTab::ALL.len() {
            tab = tab.step(true);
            seen.push(tab);
        }
        assert_eq!(seen, ShellTab::ALL);
        assert_eq!(tab.step(true), ShellTab::Chats);
        assert_eq!(ShellTab::Chats.step(false), tab);
        for tab in ShellTab::ALL {
            assert_eq!(tab.step(true).step(false), tab);
            assert_eq!(ShellTab::from_id(tab.id()), Some(tab));
        }
    }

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

    /// O200, in the inline host: with the `/` or `@` list showing, Ctrl+K
    /// moves focus into the shell search and the list stays up over the
    /// message box. Escape there belongs to the search the user is in, not to
    /// the list they left; it used to close the list and leave the query.
    #[test]
    fn escape_in_the_search_clears_it_while_a_completion_list_is_showing() {
        let in_search = EscapeContext {
            completion_open: true,
            focus_in_search: true,
            search_active: true,
            ..open()
        };
        assert_eq!(resolve_escape(in_search), EscapeAction::ClearSearch);

        // An empty search box still keeps the key from the conversation
        // behind it, the list over the message box included.
        let empty = EscapeContext {
            search_active: false,
            ..in_search
        };
        assert_eq!(resolve_escape(empty), EscapeAction::Propagate);

        // Clearing the search puts focus on the chat list; the list is still
        // up over the message box and is the next thing Escape takes down,
        // before the conversation itself.
        let after_clearing = EscapeContext {
            focus_in_search: false,
            search_active: false,
            ..in_search
        };
        assert_eq!(
            resolve_escape(after_clearing),
            EscapeAction::CloseCompletion
        );

        // Focus that left the message box for the Emoji button rather than
        // the search still finds the list first: the conversation must not
        // close under a list that is showing.
        let on_emoji_button = EscapeContext {
            completion_open: true,
            has_composer_header: true,
            ..open()
        };
        assert_eq!(
            resolve_escape(on_emoji_button),
            EscapeAction::CloseCompletion
        );

        // Running equipment and a dialog still come first.
        let recording = EscapeContext {
            recording: true,
            ..in_search
        };
        assert_eq!(resolve_escape(recording), EscapeAction::CancelRecording);
        let dialog = EscapeContext {
            dialog_open: true,
            ..in_search
        };
        assert_eq!(resolve_escape(dialog), EscapeAction::Propagate);
    }

    /// Split view: the conversation is a window of its own and the search is
    /// in the shell window, which keeps its focus widget in a search the user
    /// left. The shell reports focus in the search only for a key pressed in
    /// the shell window, so a query left there does not own a key pressed in
    /// the conversation window — that Escape used to clear the other window's
    /// search, or do nothing at all when the box was empty, instead of
    /// unwinding the conversation the user is in.
    #[test]
    fn a_search_left_in_the_shell_window_does_not_take_the_conversations_escape() {
        // Pressed in the conversation window, with a query left in the shell
        // window's search: what the shell reports is "not in the search".
        let query_left_behind = EscapeContext {
            search_active: true,
            focus_in_search: false,
            ..open()
        };
        assert_eq!(
            resolve_escape(EscapeContext {
                has_composer_header: true,
                ..query_left_behind
            }),
            EscapeAction::CancelHeader
        );
        assert_eq!(
            resolve_escape(EscapeContext {
                completion_open: true,
                ..query_left_behind
            }),
            EscapeAction::CloseCompletion
        );
        assert_eq!(
            resolve_escape(EscapeContext {
                selection_active: true,
                ..query_left_behind
            }),
            EscapeAction::ClearSelection
        );
        assert_eq!(
            resolve_escape(EscapeContext {
                focus_in_history: true,
                jump_origin: Some(9),
                ..query_left_behind
            }),
            EscapeAction::JumpBack(9)
        );
        assert_eq!(resolve_escape(query_left_behind), EscapeAction::CloseChat);

        // Pressed in the shell window's search while a list is still showing
        // over the message box in the conversation window: the search's.
        let in_shell_search = EscapeContext {
            focus_in_search: true,
            search_active: true,
            completion_open: true,
            has_composer_header: true,
            ..open()
        };
        assert_eq!(resolve_escape(in_shell_search), EscapeAction::ClearSearch);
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
    fn chosen_chats_are_unticked_before_anything_behind_the_list() {
        // With a conversation open and its history selecting too, Escape in
        // the chat list unwinds the list's own mode first.
        let context = EscapeContext {
            chat_list_selecting: true,
            selection_active: true,
            completion_open: true,
            ..open()
        };
        assert_eq!(
            resolve_escape(context),
            EscapeAction::ClearChatListSelection
        );
        // And with no conversation at all.
        let context = EscapeContext {
            chat_list_selecting: true,
            ..Default::default()
        };
        assert_eq!(
            resolve_escape(context),
            EscapeAction::ClearChatListSelection
        );
        // A dialog over the list answers the key itself.
        let context = EscapeContext {
            chat_list_selecting: true,
            dialog_open: true,
            ..Default::default()
        };
        assert_eq!(resolve_escape(context), EscapeAction::Propagate);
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

    #[test]
    fn the_split_view_preference_chooses_the_host() {
        assert_eq!(
            ConversationHost::from_preference(false),
            ConversationHost::Inline
        );
        assert_eq!(
            ConversationHost::from_preference(true),
            ConversationHost::SeparateWindow
        );
    }

    /// The inline host attaches its page on open and detaches it on close, so
    /// an idle chat list exposes no conversation at all; the separate window
    /// holds the same widget permanently and is shown and hidden instead.
    #[test]
    fn each_host_opens_and_closes_its_own_container() {
        let inline = open_conversation(ConversationHost::Inline);
        assert!(inline.attach_inline_page);
        assert!(!inline.present_window);

        let windowed = open_conversation(ConversationHost::SeparateWindow);
        assert!(!windowed.attach_inline_page);
        assert!(windowed.present_window);

        let inline = close_conversation(ConversationHost::Inline);
        assert!(inline.detach_inline_page);
        assert!(!inline.hide_window);

        let windowed = close_conversation(ConversationHost::SeparateWindow);
        assert!(!windowed.detach_inline_page);
        assert!(windowed.hide_window);
    }

    /// Escape ends in the chat list wherever the conversation was: a window
    /// that hides while still holding focus would leave the keyboard nowhere.
    #[test]
    fn closing_always_returns_focus_to_the_chat_list() {
        for host in [ConversationHost::Inline, ConversationHost::SeparateWindow] {
            assert!(close_conversation(host).focus_chat_list);
        }
    }

    #[test]
    fn changing_the_preference_moves_an_open_conversation() {
        assert_eq!(
            relocate_conversation(
                ConversationHost::Inline,
                ConversationHost::SeparateWindow,
                true
            ),
            Some(ConversationRelocation {
                host: ConversationHost::SeparateWindow,
                reopen: true,
            })
        );
        assert_eq!(
            relocate_conversation(
                ConversationHost::SeparateWindow,
                ConversationHost::Inline,
                true
            ),
            Some(ConversationRelocation {
                host: ConversationHost::Inline,
                reopen: true,
            })
        );
        // Nothing was open, so there is nothing to show in the new host.
        assert_eq!(
            relocate_conversation(
                ConversationHost::Inline,
                ConversationHost::SeparateWindow,
                false
            )
            .map(|move_| move_.reopen),
            Some(false)
        );
        // A preference write that did not change the host must not reparent a
        // realized widget for nothing.
        assert_eq!(
            relocate_conversation(ConversationHost::Inline, ConversationHost::Inline, true),
            None
        );
    }

    /// The reported behavior: insert an emoji, press Escape, carry on typing.
    /// Focus went to the Emoji button instead, which is one Tab away from the
    /// message box and says nothing about where the caret is.
    #[test]
    fn escape_from_the_emoji_picker_returns_to_the_message_box() {
        assert_eq!(emoji_picker_return(true), PickerReturn::MessageBox);
        // A chat with no message box has only the button to go back to.
        assert_eq!(emoji_picker_return(false), PickerReturn::Anchor);
    }

    /// Typing into the message box while the history loads, then losing the
    /// rest of the word to the history's single-key commands, was the bug.
    #[test]
    fn a_first_page_leaves_focus_where_the_user_moved_it() {
        use FocusOnArrival::*;
        assert!(!first_page_takes_focus(true, Elsewhere));
        // Nobody moved: focus on the chat row the chat was opened from, or
        // on a header button the window placed it on, goes to the history.
        assert!(first_page_takes_focus(false, Elsewhere));
        // Nothing to take it from.
        assert!(first_page_takes_focus(true, Nowhere));
        assert!(first_page_takes_focus(true, InHistory));
    }

    /// The reported case: chat A's unsent remainder landed in chat B's box,
    /// was saved as B's draft, and the next Enter sent it to B.
    #[test]
    fn an_unsent_remainder_never_lands_in_another_conversation() {
        use UnsentPlace::*;
        assert_eq!(unsent_place(false, true, false), Draft);
        assert_eq!(unsent_place(false, true, true), Clipboard);
        assert_eq!(unsent_place(true, true, false), MessageBox);
        // Typed into meanwhile: not overwritten.
        assert_eq!(unsent_place(true, false, false), Clipboard);
    }
}
