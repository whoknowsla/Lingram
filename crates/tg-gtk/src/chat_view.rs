//! Open-chat controller: history window rendering, pagination, read
//! tracking, composer with reply/edit headers, drafts, deletion, resend, and
//! the keyboard map.
//!
//! One controller instance is reused across chats; per-chat state resets on
//! open. Rows are reconciled by key so focus and Orca reading position
//! survive incremental updates.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use glib::clone;
use tg_core::actions::{
    message_menu, selection_menu, ChatAction, MenuEntry, MessageAction, MessageContext,
    SelectionAction, SelectionContext,
};
use tg_core::commands::{self as bot_commands, BotCommand};
use tg_core::composer::{Composer, ComposerHeader, DroppedHeader, EditTicket};
use tg_core::events::{EventFilter, HistoryChange, SemanticEvent};
use tg_core::history::{LiveArrival, Row, RowExtent};
use tg_core::interaction::{EscapeAction, EscapeContext, UnsentPlace};
use tg_core::links::{
    self, ChatInvite, ChatJoin, InviteChatKind, LinkAction, MessageLink, TelegramLink,
};
use tg_core::loader::{HistoryLoader, HistoryRequest, PAGE_SIZE};
use tg_core::localtime::now_unix;
use tg_core::mentions::{self, MentionCandidate};
use tg_core::permissions::{AttachRights, DiscussionJoin, SendRestriction, SendRights};
use tg_core::selection::Selection;
use tg_core::settings::step_playback_speed;
use tg_core::shortcuts::{Category, Command, Keymap};
use tg_core::types::{
    AvailableReaction, ButtonAction, Chat, ChatActionBar, ChatId, ChatKind, ChatMemberStatus,
    ChatProfile, Draft, FormattedText, ForumTopicId, MediaKind, MenuButton, Message,
    MessageContent, MessageId, MessageProperties, MessageReplyInfo, MessageSender,
    MessageThreadInfo, MessageTopic, SendingState,
};
use tg_core::Session;
use tg_i18n::t;
use tg_summary::MessageRowFacts;

use crate::announcer::{Announcer, Class};
use crate::menu::{Anchor, MenuItem, MenuLine};
use crate::sounds::{Effect, Sounds};
use crate::voice::{Player, PlayerState, Recorder};
use crate::{attach, emoji, focus, forward, media, menu, payment, poll, style};

/// Edge threshold for triggering older/newer loads.
const LOAD_THRESHOLD_PX: f64 = 800.0;
/// Read-marking debounce.
const READ_DEBOUNCE_MS: u64 = 200;
/// Draft save debounce.
const DRAFT_DEBOUNCE_MS: u64 = 1000;

/// The message box's key help. `attach` is whether the Attach button is
/// shown: without it Shift Tab goes from Emoji to the messages, and the help
/// must not promise a stop that is not there.
fn composer_key_description(send_by_enter: bool, discussion: bool, attach: bool) -> String {
    let attach = if attach { "yes" } else { "no" };
    match (send_by_enter, discussion) {
        (true, false) => t!("chat-view-composer-keys-enter", attach = attach),
        (false, false) => t!("chat-view-composer-keys-ctrl-enter", attach = attach),
        (true, true) => t!("chat-view-composer-keys-comment-enter", attach = attach),
        (false, true) => t!(
            "chat-view-composer-keys-comment-ctrl-enter",
            attach = attach
        ),
    }
}

/// Rewrites the message box's key help for the current send key, scope and
/// Attach button.
fn describe_composer(inner: &Inner) {
    inner
        .composer_view
        .update_property(&[gtk::accessible::Property::Description(
            &composer_key_description(
                inner.send_by_enter.get(),
                inner.discussion.borrow().is_some(),
                inner.attach_button.is_visible(),
            ),
        )]);
}

type CallHandler = Rc<dyn Fn(tg_core::types::UserId, bool)>;
type VideoChatHandler = Rc<dyn Fn(ChatId, tg_core::group_call::VideoChatEntry)>;

pub struct ChatView {
    pub root: gtk::Widget,
    inner: Rc<Inner>,
}

struct Inner {
    session: Arc<Session>,
    announcer: Announcer,
    sounds: Sounds,
    window: gtk::Window,

    profile_button: gtk::Button,
    /// The header's picture: the open chat's initials on its colour.
    profile_avatar: adw::Avatar,
    voice_call_button: gtk::Button,
    video_call_button: gtk::Button,
    video_chat_button: gtk::Button,
    title_button: gtk::Button,
    title_visual: gtk::Label,
    title_status_visual: gtk::Label,
    discussion_source_label: gtk::Label,
    search_button: gtk::Button,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    /// Empty-thread status: a “No comments” header, without inventing a
    /// focusable fake message row.
    empty_discussion_label: gtk::Label,
    /// Reactions for the focused message. Hidden during ordinary arrow
    /// reading and materialized only when Tab leaves the history.
    reaction_revealer: gtk::Revealer,
    reaction_list: gtk::ListBox,
    reaction_message_id: Cell<MessageId>,
    /// A bot menu and the links in the focused message: one bounded list,
    /// reached with Tab, exactly like the reaction region. Buttons and links
    /// share it because both answer "what can I activate in this message",
    /// and each row carries the role that says which it is.
    bot_revealer: gtk::Revealer,
    bot_list: gtk::ListBox,
    bot_message_id: Cell<MessageId>,
    bot_items: RefCell<Vec<BotItem>>,
    /// Commands the bots in this chat advertise, fetched once per open chat.
    bot_commands: RefCell<Vec<BotCommand>>,
    /// The `/` completion list. Autohide is off so the composer keeps focus
    /// and the user can go on typing; the composer's `ActiveDescendant`
    /// relation is what tells a screen reader which row is current.
    command_popup: gtk::Popover,
    command_list: gtk::ListBox,
    command_matches: RefCell<Vec<CompletionItem>>,
    completion_query: RefCell<Option<CompletionQueryKey>>,
    completion_generation: Cell<u64>,
    completion_loading: Cell<bool>,
    custom_emoji_labels: RefCell<std::collections::HashMap<i64, String>>,
    custom_emoji_pending: RefCell<std::collections::HashSet<i64>>,
    header_revealer: gtk::Revealer,
    header_label: gtk::Label,
    composer_view: gtk::TextView,
    /// The composer with its attach, emoji, and recorder buttons; hidden as a
    /// unit in a chat the user may not write in.
    composer_box: gtk::Box,
    /// Opens the attach menu. Hidden — and so not a tab stop — in a chat that
    /// allows no attachment at all.
    attach_button: gtk::Button,
    /// Opens the categorized Unicode emoji picker. It stays available in
    /// every writable chat, immediately between Attach and the message box.
    emoji_button: gtk::Button,
    emoji_picker: RefCell<Option<Rc<emoji::Picker>>>,
    record_button: gtk::Button,
    /// The record button's mouse tooltip, which follows its name.
    record_tooltip: style::Tooltip,
    /// Stands where the message box would be in a chat that cannot be
    /// written in: a read-only field holding the reason, so whoever tabs to
    /// the box to write finds out there why they cannot.
    restriction_field: gtk::Entry,
    /// The same reason as plain text, where a button stands in the message
    /// box's place instead and is the stop there: Join discussion, Unblock.
    restricted_label: gtk::Label,
    /// Replaces the composer when a linked discussion requires membership
    /// before posting. Unlike a status sentence, this remains operable from
    /// the keyboard and exposes the server's join-request state.
    discussion_join_button: gtk::Button,
    /// Shown in place of the message box when this person is blocked. The
    /// remedy is one keystroke away, as it is in every other Telegram
    /// client, rather than a trip to Settings.
    unblock_button: gtk::Button,
    /// The bar TDLib asks for above a conversation with someone new
    /// (`chat.action_bar`), and the chat and bar it was last drawn for.
    action_bar: gtk::Box,
    action_bar_drawn: RefCell<Option<(ChatId, ChatActionBar)>>,

    chat_id: Cell<ChatId>,
    /// Present while the reused chat controller is showing the discussion
    /// attached to a channel post. The active `chat_id` is then the linked
    /// group returned by TDLib, while these source ids make Escape a real
    /// Back operation.
    discussion: RefCell<Option<Discussion>>,
    /// The forum topic this conversation is scoped to, when it was opened
    /// from a topic list. Kept beside `discussion` rather than folded into
    /// it: a topic is not a discussion — its composer says "Message", it has
    /// no source post, and its membership is the chat's own — so the two
    /// carry different behaviour and only share the scope they produce.
    forum_topic: RefCell<Option<ForumTopicScope>>,
    /// Distinguishes two scopes inside the same chat so a late history page
    /// from one thread can never land in another.
    scope_generation: Cell<u64>,
    loader: RefCell<HistoryLoader>,
    composer: RefCell<Composer>,
    /// Rendered row keys, parallel to the ListBox children.
    keys: RefCell<Vec<String>>,
    /// The exact visual and accessible output last installed for each key.
    /// Reconciliation compares this before touching GTK so unchanged rows
    /// keep their widget subtree, focus, and AT reading position.
    rendered_rows: RefCell<RowRenderCache>,
    /// Files whose download this view follows, to keep their rows' progress
    /// current (`watch_download`).
    watched_downloads: RefCell<HashSet<tg_core::types::FileId>>,
    events_task: RefCell<Option<glib::JoinHandle<()>>>,
    /// An open forum topic's own updates (`follow_open_topic`).
    topic_task: RefCell<Option<glib::JoinHandle<()>>>,
    /// What this view hangs on things that outlive it — the preferences and
    /// the shell window — taken off again by `shutdown_view`, so a discarded
    /// surface leaves nothing behind on them.
    prefs_listener: Cell<Option<crate::prefs::ListenerId>>,
    window_active_handler: RefCell<Option<glib::SignalHandlerId>>,
    window_key_watch: RefCell<Option<gtk::EventControllerKey>>,
    header_status_timer: RefCell<Option<glib::SourceId>>,
    read_timer: RefCell<Option<glib::SourceId>>,
    draft_timer: RefCell<Option<glib::SourceId>>,
    /// Jump-back stack (`RepliesStack`).
    replies_stack: RefCell<Vec<MessageId>>,
    /// Invoked when the user closes the conversation (Escape at the
    /// composer with nothing left to unwind).
    on_close: RefCell<Option<Rc<dyn Fn()>>>,
    /// Starts a one-to-one call for the user represented by this chat.
    on_call: RefCell<Option<CallHandler>>,
    /// Acts on this chat's video chat, carrying the decision the header
    /// button was built from so the two cannot disagree.
    on_video_chat: RefCell<Option<VideoChatHandler>>,
    /// The decision the header button currently shows, so pressing it acts on
    /// exactly what was announced rather than on a freshly re-read store.
    video_chat_entry: RefCell<tg_core::group_call::VideoChatEntry>,
    /// Unseen count while reading history (newest slice not loaded).
    unseen_below: Cell<u32>,
    /// A modal dialog or context menu is up and owns Escape.
    dialog_open: Cell<bool>,
    /// Suppress draft mirroring while the app itself writes the buffer.
    programmatic_edit: Cell<bool>,
    /// Multi-select state.
    selection: RefCell<Selection>,
    /// A report walk paused on `reportChatResultMessagesRequired`: the
    /// moderators asked which messages, so the dialog closed and selection
    /// mode opened. Reporting the selection resumes *this* walk rather than
    /// starting a new one, so the questions already answered stay answered.
    pending_report: RefCell<Option<(ChatId, tg_core::report::ReportFlow)>>,
    /// Enter sends (the default) or inserts a newline.
    send_by_enter: Cell<bool>,
    /// Report visible messages as read while scrolling.
    mark_read_on_scroll: Cell<bool>,
    /// Voice playback, inline in the history: one message at a time.
    player: Player,
    /// Open/play requests currently waiting for a media download. Reserving a
    /// file id before spawning the future makes repeated activation idempotent.
    pending_media_downloads: media::PendingDownloads,
    /// The application's microphone and speaker, for the recorder and for the
    /// media windows this view opens.
    audio: crate::audio::Audio,
    /// This client's own preferences. Held rather than only listened to,
    /// because a media window both reads one — the volume it opens at — and
    /// writes it back when the user changes it.
    prefs: crate::prefs::Prefs,
    /// The rate a voice message starts at (the preference), and the rate the
    /// one in hand is playing at.
    default_speed: Cell<f64>,
    /// A recording in progress. `Some` is the whole of "we are recording".
    recorder: RefCell<Option<Recorder>>,
    /// What the open chat lets this user send.
    /// This application is already in a call (private or group). The header's
    /// call controls come off for the duration — there is exactly one call at
    /// a time, so offering to start another is a control that lies
    /// (`tg_core::call::call_controls`).
    call_in_progress: Cell<bool>,
    rights: Cell<SendRights>,
    /// What the attach menu may offer here; recomputed with `rights`.
    attach_rights: Cell<AttachRights>,
    /// Whether a key has been pressed in this view's windows since the
    /// conversation on screen was opened: once one has, the first page of
    /// its history no longer moves focus (`first_page_takes_focus`).
    keyed_since_open: Cell<bool>,
    /// The message the reader was last on in the history, 0 for none: where
    /// focus goes back to when it re-enters the history from outside
    /// (`history_return_row`).
    history_cursor: Cell<MessageId>,
    /// The scope generation a **Join discussion** request is out for: one
    /// at a time, guarded here rather than by making the focused button
    /// insensitive, which would drop its focus.
    join_in_flight: Cell<Option<u64>>,
    /// The edit whose `editMessageText` is out. A second Enter for the same
    /// edit is refused: it would ask for the same text again, and TDLib's
    /// `MESSAGE_NOT_MODIFIED` would be heard as the edit failing.
    edit_in_flight: Cell<Option<EditTicket>>,
}

/// Everything a message row needs to know about its chat.
///
/// Read once per render pass. `Chat` owns its title, photo, draft and last
/// message, so copying the whole of it out of the store for two fields —
/// once for every history change — was the wrong shape.
#[derive(Debug, Clone, Copy, Default)]
struct ChatRowContext {
    /// A group whose incoming messages name their sender.
    is_named_sender_group: bool,
    last_read_outbox_message_id: MessageId,
}

impl ChatRowContext {
    fn read(inner: &Rc<Inner>) -> ChatRowContext {
        inner
            .session
            .store
            .with_chat(inner.chat_id.get(), |chat| ChatRowContext {
                is_named_sender_group: matches!(
                    chat.kind,
                    ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false }
                ),
                last_read_outbox_message_id: chat.last_read_outbox_message_id,
            })
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RowRenderState {
    Date(String),
    Unread,
    Message(MessageRenderState),
}

/// Everything a message row shows, so a row is rebuilt only when something on
/// it changed. Only `narration` and `checked` reach assistive technology; the
/// rest is the bubble's paint.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MessageRenderState {
    sender_name: String,
    /// The peer colour of the sender's name (`tg_core::appearance`).
    sender_color: usize,
    reply_line: Option<String>,
    body: String,
    /// A small picture of the content's kind, before a media summary.
    content_icon: Option<&'static [&'static str]>,
    time: String,
    delivery: Delivery,
    comments: Option<String>,
    outgoing: bool,
    /// A service event ("joined the group"): a centred pill, not a bubble.
    service: bool,
    /// Not the first of a run from one sender, so the bubble sits close to
    /// the one above it.
    continued: bool,
    checked: Option<bool>,
    narration: String,
    /// The download under way for the message's file, as its progress bar
    /// shows it: `Some(None)` while the size is unknown.
    download: Option<Option<u8>>,
}

/// What a message's footer says after its time.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Delivery {
    /// Incoming, or a channel post: nothing to say.
    None,
    Sending,
    /// On the server, not yet read by the other side: one tick.
    Sent,
    /// Read by the other side: two ticks.
    Seen,
    /// Failed, with the words that say how to retry.
    Failed(String),
}

/// The kind of picture a media summary gets in its bubble.
fn content_icon(content: &MessageContent) -> Option<&'static [&'static str]> {
    Some(match content {
        MessageContent::Photo { .. } => &["image-x-generic-symbolic"],
        MessageContent::Video { .. }
        | MessageContent::Animation { .. }
        | MessageContent::VideoNote { .. } => &["video-x-generic-symbolic"],
        MessageContent::Audio { .. } => &["audio-x-generic-symbolic"],
        MessageContent::VoiceNote { .. } => &["audio-input-microphone-symbolic"],
        MessageContent::Document { .. } => &["x-office-document-symbolic"],
        MessageContent::Sticker { .. } => &["face-smile-symbolic"],
        MessageContent::Poll(_) => &["view-list-bullet-symbolic"],
        MessageContent::Contact(_) => &["avatar-default-symbolic"],
        _ => return None,
    })
}

#[derive(Debug, Clone)]
struct Discussion {
    source_chat_id: ChatId,
    source_message_id: MessageId,
    source_preview: String,
    topic: MessageTopic,
    reply_info: Option<MessageReplyInfo>,
    draft: Option<Draft>,
}

impl Discussion {
    fn reply_count(&self) -> i64 {
        self.reply_info
            .as_ref()
            .map(|info| info.reply_count)
            .unwrap_or(0)
    }
}

/// A forum topic the conversation is scoped to.
///
/// It carries more than the id because three things about a topic are not
/// derivable from the chat: its own draft (the forum's is a different one),
/// whether it is closed, and who created it — which together decide whether
/// there is a message box at all.
#[derive(Debug, Clone)]
struct ForumTopicScope {
    topic: MessageTopic,
    /// Kept rather than looked up: the header reads it on every refresh, and
    /// the topic list that opened it already had it.
    name: String,
    /// The topic's own draft. Falling back to the chat's would put the
    /// forum-wide draft into a topic that has one of its own.
    draft: Option<Draft>,
    is_closed: bool,
    /// Whether this account opened the topic. A closed topic accepts messages
    /// only from a topic manager or its creator.
    is_mine: bool,
    /// The topic's own read marker. The chat's belongs to the whole forum, so
    /// opening a topic at it put the unread divider and the first focus in
    /// the wrong place.
    last_read_inbox_message_id: MessageId,
    /// The topic's newest message, which is what says whether its history has
    /// reached the present. The chat's newest may be in any topic; compared
    /// with it, a topic is never caught up and live messages wait on retries.
    /// Moved forward by every new message in the topic.
    last_message_id: Cell<Option<MessageId>>,
}

#[derive(Debug, Default)]
struct RowRenderCache {
    rows: HashMap<String, RowRenderState>,
}

impl RowRenderCache {
    fn needs_render(&self, key: &str, desired: &RowRenderState) -> bool {
        self.rows.get(key) != Some(desired)
    }

    fn record(&mut self, key: &str, rendered: RowRenderState) {
        match self.rows.get_mut(key) {
            Some(slot) => *slot = rendered,
            None => {
                self.rows.insert(key.to_owned(), rendered);
            }
        }
    }

    fn retain(&mut self, desired: &HashSet<&str>) {
        self.rows.retain(|key, _| desired.contains(key.as_str()));
    }

    fn clear(&mut self) {
        self.rows.clear();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CompletionItem {
    Command(BotCommand),
    Mention(MentionCandidate),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CompletionQueryKey {
    Command(bot_commands::CommandQuery),
    Mention(mentions::MentionQuery),
}

pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    prefs: &crate::prefs::Prefs,
    audio: &crate::audio::Audio,
) -> ChatView {
    // Header order is also the keyboard contract: Profile picture → chat
    // name → call actions (when available) → Search → message history.
    // Therefore Shift+Tab from history reaches Search first, then the optional
    // call actions, name and picture.
    // The picture is the chat's avatar; the button's name and description
    // say what it does, exactly as they did when it showed words.
    let profile_avatar = style::avatar("", 40, 0);
    let profile_button = gtk::Button::builder()
        .child(&profile_avatar)
        .css_classes(["flat", "avatar-button"])
        .valign(gtk::Align::Center)
        .build();
    profile_button.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-profile-picture")),
        gtk::accessible::Property::Description(&t!("chat-view-profile-picture-description")),
    ]);
    let title_visual = gtk::Label::builder()
        .label(t!("chat-view-no-conversation"))
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["title-4"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let title_status_visual = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["chat-subtitle"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .visible(false)
        .build();
    let title_content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    title_content.append(&title_visual);
    title_content.append(&title_status_visual);
    let title_button = gtk::Button::builder()
        .child(&title_content)
        .hexpand(true)
        .halign(gtk::Align::Fill)
        .css_classes(["flat", "title-button"])
        .build();
    title_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "chat-view-title-description"
    ))]);
    let search_button = gtk::Button::builder()
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .build();
    style::icon_button(
        &search_button,
        &["system-search-symbolic", "edit-find-symbolic"],
        &t!("common-search"),
    );
    search_button.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-search-button")),
        gtk::accessible::Property::Description(&t!("chat-view-search-button-description")),
    ]);
    let voice_call_button = gtk::Button::builder()
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    style::icon_button(
        &voice_call_button,
        &["call-start-symbolic"],
        &t!("chat-view-voice-call-tooltip"),
    );
    // Its description names the changeable key (`describe_shortcuts`).
    voice_call_button.update_property(&[gtk::accessible::Property::Label(&t!(
        "chat-view-voice-call-button"
    ))]);
    let video_call_button = gtk::Button::builder()
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    style::icon_button(
        &video_call_button,
        &["camera-video-symbolic"],
        &t!("chat-view-video-call-tooltip"),
    );
    video_call_button.update_property(&[gtk::accessible::Property::Label(&t!(
        "chat-view-video-call-button"
    ))]);
    // A group's call control. Its label carries the whole state, because the
    // same button starts, joins or returns to a call depending on what TDLib
    // says is running (`tg_core::group_call::entry`).
    let video_chat_button = gtk::Button::builder()
        .label(t!("chat-view-video-chat-button"))
        .css_classes(["flat"])
        .valign(gtk::Align::Center)
        .visible(false)
        .build();

    let conversation_header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    conversation_header.add_css_class("conversation-header");
    conversation_header.append(&profile_button);
    conversation_header.append(&title_button);
    conversation_header.append(&voice_call_button);
    conversation_header.append(&video_call_button);
    conversation_header.append(&video_chat_button);
    conversation_header.append(&search_button);

    let discussion_source_label = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .css_classes(["discussion-source"])
        .build();

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["history"])
        .build();
    // Every description that names a changeable key is written from the
    // keymap, here and again whenever the user changes a shortcut
    // (`describe_shortcuts`).
    let keymap = prefs.keymap();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-history")),
        gtk::accessible::Property::Description(&tg_summary::history_key_description(&keymap)),
    ]);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .css_classes(["history-view"])
        .build();

    let empty_discussion_label = gtk::Label::builder()
        .label(t!("chat-view-no-comments"))
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .css_classes(["dim-label", "empty-note"])
        .build();
    empty_discussion_label.set_accessible_role(gtk::AccessibleRole::Status);

    let reaction_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["inline-list"])
        .build();
    reaction_list.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-reactions-region")),
        gtk::accessible::Property::Description(&t!("chat-view-reactions-region-description")),
    ]);
    let reaction_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(150)
        .propagate_natural_height(true)
        .child(&reaction_list)
        .build();
    let reaction_revealer = gtk::Revealer::builder()
        .reveal_child(false)
        .transition_type(gtk::RevealerTransitionType::None)
        .child(&reaction_scroller)
        .build();

    let bot_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["inline-list"])
        .build();
    bot_list.update_property(&[
        gtk::accessible::Property::Label(&tg_summary::bot_items_region_label()),
        gtk::accessible::Property::Description(&tg_summary::bot_items_region_description()),
    ]);
    let bot_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(200)
        .propagate_natural_height(true)
        .child(&bot_list)
        .build();
    let bot_revealer = gtk::Revealer::builder()
        .reveal_child(false)
        .transition_type(gtk::RevealerTransitionType::None)
        .child(&bot_scroller)
        .build();

    let header_label = gtk::Label::builder()
        .label("")
        .halign(gtk::Align::Fill)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["composer-context"])
        .build();
    header_label.set_accessible_role(gtk::AccessibleRole::Status);
    let header_revealer = gtk::Revealer::builder()
        .child(&header_label)
        .reveal_child(false)
        .build();

    let composer_view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    // GTK documents HelpText as the home for non-standard keyboard
    // interactions, but gtk4-rs 0.11 does not bind that property yet, so the
    // key map goes in Description — which is what Orca reads today anyway.
    composer_view.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-composer")),
        gtk::accessible::Property::Description(&composer_key_description(true, false, true)),
        gtk::accessible::Property::MultiLine(true),
    ]);
    let composer_frame = gtk::Frame::builder()
        .child(&composer_view)
        .hexpand(true)
        .css_classes(["composer-field"])
        .build();

    // Tab from the message text reaches this button, because it is the next
    // focusable widget after the composer — no interception needed, only the
    // right order in the box.
    let record_button = gtk::Button::builder()
        .valign(gtk::Align::Center)
        .css_classes(["suggested-action"])
        .build();
    let record_tooltip =
        style::icon_button(&record_button, RECORD_ICONS, &t!("chat-view-record-button"));
    record_button.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-record-button")),
        gtk::accessible::Property::Description(&tg_summary::record_button_description(&keymap)),
    ]);

    // First in the box, so the natural forward order begins Attach → Emoji.
    // Reverse hops are explicit because Attach may be absent.
    let attach_button = gtk::Button::builder()
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    style::icon_button(
        &attach_button,
        &["mail-attachment-symbolic"],
        &t!("chat-view-attach-button"),
    );
    attach_button.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-attach-button")),
        gtk::accessible::Property::Description(&tg_summary::attach_button_description(&keymap)),
        gtk::accessible::Property::HasPopup(true),
    ]);

    let emoji_button = gtk::Button::builder()
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    style::icon_button(
        &emoji_button,
        &["face-smile-symbolic"],
        &t!("chat-view-emoji-tooltip"),
    );
    emoji_button.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-emoji-button")),
        gtk::accessible::Property::Description(&tg_summary::emoji_button_description(&keymap)),
        gtk::accessible::Property::HasPopup(true),
    ]);

    // The completion list. `set_autohide(false)` is the whole trick: the
    // popover never takes the keyboard, so the user goes on typing into the
    // message box while the list narrows under it.
    let command_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    command_list.update_property(&[gtk::accessible::Property::Label(&t!(
        "chat-view-suggestions"
    ))]);
    let command_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(240)
        .propagate_natural_height(true)
        .child(&command_list)
        .build();
    let command_popup = gtk::Popover::builder()
        .autohide(false)
        .has_arrow(false)
        .position(gtk::PositionType::Top)
        .child(&command_scroller)
        .build();
    command_popup.set_parent(&composer_frame);
    command_popup.update_property(&[gtk::accessible::Property::Label(&t!(
        "chat-view-suggestions"
    ))]);

    let composer_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    composer_box.add_css_class("composer");
    composer_box.append(&attach_button);
    composer_box.append(&emoji_button);
    composer_box.append(&composer_frame);
    composer_box.append(&record_button);

    // A chat that refuses messages says so where the message box was: in a
    // field the user tabs to, or beside the button that puts it right.
    let restriction_field = restriction_field();
    let restricted_label = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .css_classes(["composer-note"])
        .build();
    restricted_label.set_accessible_role(gtk::AccessibleRole::Status);
    let discussion_join_button = gtk::Button::builder()
        .label(t!("chat-view-join-discussion"))
        .halign(gtk::Align::Center)
        .css_classes(["pill", "suggested-action", "composer-alternative"])
        .visible(false)
        .build();
    let unblock_button = gtk::Button::builder()
        .label(ChatAction::Unblock { bot: false }.label())
        .halign(gtk::Align::Center)
        .css_classes(["pill", "composer-alternative"])
        .visible(false)
        .build();

    // NOTE: containers must keep their default role — the Presentation role
    // removes their entire subtree from the accessibility tree, not just the
    // node itself. It is used below only on decorative leaf labels.
    // The bar's buttons follow the header in Tab order, before the history:
    // what TDLib offers about a stranger is read before their messages.
    let action_bar = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(6)
        .halign(gtk::Align::Center)
        .css_classes(["chat-action-bar"])
        .accessible_role(gtk::AccessibleRole::Group)
        .visible(false)
        .build();
    action_bar.update_property(&[gtk::accessible::Property::Label(&t!(
        "chat-view-action-bar"
    ))]);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("conversation");
    root.append(&conversation_header);
    root.append(&action_bar);
    root.append(&discussion_source_label);
    root.append(&scroller);
    root.append(&empty_discussion_label);
    root.append(&reaction_revealer);
    root.append(&bot_revealer);
    root.append(&header_revealer);
    root.append(&composer_box);
    root.append(&restriction_field);
    root.append(&restricted_label);
    root.append(&discussion_join_button);
    root.append(&unblock_button);

    let inner = Rc::new(Inner {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        sounds: Sounds::new(prefs, audio),
        window: window.clone(),
        profile_button: profile_button.clone(),
        profile_avatar: profile_avatar.clone(),
        voice_call_button: voice_call_button.clone(),
        video_call_button: video_call_button.clone(),
        video_chat_button: video_chat_button.clone(),
        title_button: title_button.clone(),
        title_visual,
        title_status_visual,
        discussion_source_label,
        search_button: search_button.clone(),
        list: list.clone(),
        scroller: scroller.clone(),
        empty_discussion_label,
        reaction_revealer,
        reaction_list: reaction_list.clone(),
        reaction_message_id: Cell::new(0),
        bot_revealer,
        bot_list: bot_list.clone(),
        bot_message_id: Cell::new(0),
        bot_items: RefCell::new(Vec::new()),
        bot_commands: RefCell::new(Vec::new()),
        command_popup: command_popup.clone(),
        command_list: command_list.clone(),
        command_matches: RefCell::new(Vec::new()),
        completion_query: RefCell::new(None),
        completion_generation: Cell::new(0),
        completion_loading: Cell::new(false),
        custom_emoji_labels: RefCell::new(std::collections::HashMap::new()),
        custom_emoji_pending: RefCell::new(std::collections::HashSet::new()),
        header_revealer,
        header_label,
        composer_view: composer_view.clone(),
        composer_box,
        attach_button: attach_button.clone(),
        emoji_button: emoji_button.clone(),
        emoji_picker: RefCell::new(None),
        record_button: record_button.clone(),
        record_tooltip,
        restriction_field,
        restricted_label,
        discussion_join_button: discussion_join_button.clone(),
        unblock_button: unblock_button.clone(),
        action_bar: action_bar.clone(),
        action_bar_drawn: RefCell::new(None),
        chat_id: Cell::new(0),
        discussion: RefCell::new(None),
        forum_topic: RefCell::new(None),
        scope_generation: Cell::new(0),
        loader: RefCell::new(HistoryLoader::new()),
        composer: RefCell::new(Composer::new()),
        keys: RefCell::new(Vec::new()),
        rendered_rows: RefCell::new(RowRenderCache::default()),
        watched_downloads: RefCell::new(HashSet::new()),
        events_task: RefCell::new(None),
        topic_task: RefCell::new(None),
        prefs_listener: Cell::new(None),
        window_active_handler: RefCell::new(None),
        window_key_watch: RefCell::new(None),
        header_status_timer: RefCell::new(None),
        read_timer: RefCell::new(None),
        draft_timer: RefCell::new(None),
        replies_stack: RefCell::new(Vec::new()),
        on_close: RefCell::new(None),
        on_call: RefCell::new(None),
        on_video_chat: RefCell::new(None),
        video_chat_entry: RefCell::new(tg_core::group_call::VideoChatEntry::None),
        dialog_open: Cell::new(false),
        unseen_below: Cell::new(0),
        programmatic_edit: Cell::new(false),
        selection: RefCell::new(Selection::default()),
        pending_report: RefCell::new(None),
        send_by_enter: Cell::new(true),
        mark_read_on_scroll: Cell::new(true),
        player: Player::new(announcer, audio),
        pending_media_downloads: media::PendingDownloads::default(),
        audio: audio.clone(),
        prefs: prefs.clone(),
        default_speed: Cell::new(1.0),
        recorder: RefCell::new(None),
        rights: Cell::new(SendRights::default()),
        call_in_progress: Cell::new(false),
        attach_rights: Cell::new(AttachRights::default()),
        keyed_since_open: Cell::new(false),
        history_cursor: Cell::new(0),
        join_in_flight: Cell::new(None),
        edit_in_flight: Cell::new(None),
    });

    {
        let for_insert = Rc::downgrade(&inner);
        let for_open = Rc::downgrade(&inner);
        let for_return = Rc::downgrade(&inner);
        let picker = emoji::Picker::new(
            &emoji_button,
            announcer,
            move |emoji| {
                if let Some(inner) = for_insert.upgrade() {
                    inner.composer_view.buffer().insert_at_cursor(emoji);
                }
            },
            move |open| {
                if let Some(inner) = for_open.upgrade() {
                    inner.dialog_open.set(open);
                }
            },
            // Escape goes back to the message box, so the emoji just inserted
            // can be typed after. A chat that lost its message box while the
            // picker was open has none, and the picker keeps its button.
            move || {
                let inner = for_return.upgrade()?;
                inner
                    .rights
                    .get()
                    .text
                    .then(|| inner.composer_view.clone().upcast())
            },
        );
        *inner.emoji_picker.borrow_mut() = Some(picker);
    }

    {
        // Held weakly: the preferences outlive every surface, and a listener
        // holding the view would keep a discarded one, its widgets and its
        // closed session alive for the rest of the process. Disconnected by
        // `shutdown_view` as well, so a discarded view leaves no dead
        // listener behind.
        let weak = Rc::downgrade(&inner);
        let clock = crate::clock::DrawnClock::new();
        let listener = prefs.connect_changed_until(move |settings| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            inner.send_by_enter.set(settings.send_by_enter);
            inner.mark_read_on_scroll.set(settings.mark_read_on_scroll);
            inner.default_speed.set(settings.voice_playback_speed);
            // The composer's description doubles as its instructions, so it
            // has to follow the preference too.
            describe_composer(&inner);
            describe_shortcuts(&inner);
            if clock.changed() {
                redraw_times(&inner);
            }
        });
        inner.prefs_listener.set(Some(listener));
    }

    // Every handler below is attached to a widget the view owns, so each
    // holds the view weakly: a strong one is a cycle — the widget keeps the
    // handler, the handler the view, the view the widget — and a discarded
    // surface was never freed (invariant 183).
    wire_scrolling(&inner);
    wire_discussion_join(&inner);
    wire_unblock(&inner);
    wire_conversation_header(&inner);
    for (button, video) in [(&voice_call_button, false), (&video_call_button, true)] {
        button.connect_clicked(clone!(
            #[weak]
            inner,
            move |_| {
                let Some(chat) = inner.session.store.chat(inner.chat_id.get()) else {
                    return;
                };
                let tg_core::types::ChatKind::Private { user_id } = chat.kind else {
                    return;
                };
                if let Some(handler) = inner.on_call.borrow().clone() {
                    handler(user_id, video);
                }
            }
        ));
    }
    video_chat_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |_| {
            let entry = inner.video_chat_entry.borrow().clone();
            if let Some(handler) = inner.on_video_chat.borrow().clone() {
                handler(inner.chat_id.get(), entry);
            }
        }
    ));
    wire_composer(&inner);
    wire_history_keys(&inner);
    focus::ignore_horizontal_arrows(&reaction_list);
    wire_context_menu(&inner);
    wire_focus_rescan(&inner);
    wire_key_watch(&inner, &root);
    wire_recording(&inner, &record_button, &root);
    wire_attach(&inner, &root);
    wire_emoji_navigation(&inner, &root);
    wire_bot_items(&inner);
    wire_command_completion(&inner);

    ChatView {
        root: root.upcast(),
        inner,
    }
}

impl ChatView {
    pub fn open(&self, chat_id: ChatId) {
        open_chat(&self.inner, chat_id);
    }

    /// Opens a forum topic: the same conversation, scoped so that history,
    /// drafts, search, reads and every send kind name the topic. Dropping the
    /// scope would act on the whole forum.
    pub fn open_topic(&self, chat_id: ChatId, topic: &tg_core::types::ForumTopic) {
        let my_id = self.inner.session.store.my_id();
        open_scope(
            &self.inner,
            chat_id,
            None,
            None,
            Some(ForumTopicScope {
                topic: MessageTopic::Forum(topic.info.id),
                name: tg_summary::topic_row_label(topic),
                draft: topic.draft.clone(),
                is_closed: topic.info.is_closed,
                is_mine: topic.info.creator_id == Some(tg_core::types::MessageSender::User(my_id))
                    && my_id != 0,
                last_read_inbox_message_id: topic.last_read_inbox_message_id,
                last_message_id: Cell::new(topic.last_message.as_ref().map(|message| message.id)),
            }),
        );
    }

    /// The forum topic on screen, for the shell's Escape decision: a
    /// conversation opened from a topic list goes back to that list rather
    /// than to the chat list.
    pub fn current_forum_topic_id(&self) -> Option<tg_core::types::ForumTopicId> {
        self.inner
            .forum_topic
            .borrow()
            .as_ref()
            .and_then(|scope| scope.topic.forum_topic_id())
    }

    /// The message list, for the shell's focus order.
    pub fn history_widget(&self) -> gtk::Widget {
        self.inner.list.clone().upcast()
    }

    pub fn profile_button_widget(&self) -> gtk::Widget {
        self.inner.profile_button.clone().upcast()
    }

    pub fn title_button_widget(&self) -> gtk::Widget {
        self.inner.title_button.clone().upcast()
    }

    pub fn search_button_widget(&self) -> gtk::Widget {
        self.inner.search_button.clone().upcast()
    }

    /// Follows a link Telegram gave as an object rather than an address, as
    /// a link in a message would be followed.
    pub fn follow_link(&self, link: TelegramLink) {
        follow_telegram_link(&self.inner, link);
    }

    pub fn open_message_search(&self) {
        present_message_search(&self.inner);
    }

    pub fn voice_call_button_widget(&self) -> gtk::Widget {
        self.inner.voice_call_button.clone().upcast()
    }

    pub fn video_call_button_widget(&self) -> gtk::Widget {
        self.inner.video_call_button.clone().upcast()
    }

    pub fn first_header_widget(&self) -> gtk::Widget {
        self.profile_button_widget()
    }

    /// The first of the action bar's buttons, while the bar is shown: the
    /// stop after the header's last button.
    pub fn action_bar_first_widget(&self) -> Option<gtk::Widget> {
        if !self.inner.action_bar.is_visible() {
            return None;
        }
        // A join request's note comes first and takes no focus.
        let mut child = self.inner.action_bar.first_child();
        while let Some(widget) = child {
            if widget.is::<gtk::Button>() {
                return Some(widget);
            }
            child = widget.next_sibling();
        }
        None
    }

    /// The last of the action bar's buttons, while the bar is shown: the stop
    /// before the history.
    pub fn action_bar_last_widget(&self) -> Option<gtk::Widget> {
        self.inner
            .action_bar
            .is_visible()
            .then(|| self.inner.action_bar.last_child())
            .flatten()
    }

    /// The history row focus returns to from outside the history: the
    /// message the reaction list belongs to when Shift+Tab leaves it, and
    /// otherwise the reader's own row (`history_return_row`). Falling back
    /// to the list is only for an empty history, where no concrete row
    /// exists.
    pub fn history_focus_widget(&self) -> gtk::Widget {
        let reaction_message_id = self.inner.reaction_message_id.get();
        if let Some(row) = row_for_message(&self.inner, reaction_message_id) {
            return row;
        }
        history_return_row(&self.inner).unwrap_or_else(|| self.inner.list.clone().upcast())
    }

    /// The reaction list itself, for installing the one-tab-stop policy.
    pub fn reactions_list_widget(&self) -> gtk::Widget {
        self.inner.reaction_list.clone().upcast()
    }

    /// The bot-menu and link list, for installing the one-tab-stop policy.
    pub fn bot_list_widget(&self) -> gtk::Widget {
        self.inner.bot_list.clone().upcast()
    }

    /// Where Shift+Tab out of the bot menu goes: the message the menu was
    /// built from, found by id.
    ///
    /// It cannot use the list's focus child. GTK clears that when focus
    /// leaves the history, and pressing a menu button makes the bot *edit
    /// its own message*, which rebuilds the row — so the fallback would put
    /// the user on whatever row the cursor happened to sit on. The message
    /// id survives both, because an edit does not change it.
    pub fn bot_owner_widget(&self) -> gtk::Widget {
        row_for_message(&self.inner, self.inner.bot_message_id.get())
            .unwrap_or_else(|| self.history_focus_widget())
    }

    /// Prepares the focused message's buttons and links and returns a row to
    /// focus. `None` means there is nothing to activate, and Tab skips the
    /// rung — the same contract as `reactions_focus_widget`.
    pub fn bot_focus_widget(&self) -> Option<gtk::Widget> {
        prepare_focused_bot_items(&self.inner)
    }

    /// Prepares reactions for the focused message and returns a concrete row
    /// to focus. No reactions means Tab skips straight to the composer.
    pub fn reactions_focus_widget(&self) -> Option<gtk::Widget> {
        prepare_focused_reactions(&self.inner)
    }

    /// The message entry, for the shell's focus order — `None` in a chat
    /// that offers no message box, so Tab out of the history is left to GTK
    /// rather than aimed at a hidden widget it cannot focus.
    pub fn composer_widget(&self) -> Option<gtk::Widget> {
        if self.inner.rights.get().text {
            Some(self.inner.composer_view.clone().upcast())
        } else if self.inner.discussion_join_button.is_visible() {
            Some(self.inner.discussion_join_button.clone().upcast())
        } else if self.inner.unblock_button.is_visible() {
            Some(self.inner.unblock_button.clone().upcast())
        } else {
            None
        }
    }

    /// The read-only field that says why this chat has no message box, for
    /// the shell's focus order — `None` where there is a message box, or a
    /// button in its place.
    pub fn restriction_widget(&self) -> Option<gtk::Widget> {
        Some(self.restriction_field_widget()).filter(|field| field.is_visible())
    }

    /// That field itself, for installing the one-tab-stop policy.
    pub fn restriction_field_widget(&self) -> gtk::Widget {
        self.inner.restriction_field.clone().upcast()
    }

    /// The Attach button, for the shell's focus order — `None` where the
    /// chat allows no attachment, so Tab is never aimed at a hidden widget
    /// (the rule `composer_widget` follows for the message box).
    pub fn attach_button_widget(&self) -> Option<gtk::Widget> {
        (self.inner.rights.get().text && self.inner.attach_rights.get().any())
            .then(|| self.inner.attach_button.clone().upcast())
    }

    /// The Emoji button is present in every writable chat and follows Attach
    /// (when Attach is allowed) in the composer focus order.
    pub fn emoji_button_widget(&self) -> Option<gtk::Widget> {
        self.inner
            .rights
            .get()
            .text
            .then(|| self.inner.emoji_button.clone().upcast())
    }

    pub fn is_open(&self) -> bool {
        self.inner.chat_id.get() != 0
    }

    pub fn current_chat_id(&self) -> ChatId {
        self.inner.chat_id.get()
    }

    pub fn close(&self) {
        close_view(&self.inner);
    }

    /// The conversation's share of the Escape ladder's input. The shell adds
    /// the search fields and resolves the action, because Escape spans
    /// surfaces this controller cannot see.
    pub fn escape_context(&self) -> EscapeContext {
        escape_context(&self.inner)
    }

    /// Carries out an Escape action that belongs to the conversation.
    pub fn perform_escape(&self, action: EscapeAction) {
        perform_escape(&self.inner, action);
    }

    /// Registers the "conversation closed" handler (the shell moves focus
    /// back to the chat list).
    pub fn connect_close(&self, handler: impl Fn() + 'static) {
        *self.inner.on_close.borrow_mut() = Some(Rc::new(handler));
    }

    /// The video-chat control's widget, for the conversation tab order.
    pub fn video_chat_button_widget(&self) -> gtk::Widget {
        self.inner.video_chat_button.clone().upcast()
    }

    pub fn connect_video_chat(
        &self,
        handler: impl Fn(ChatId, tg_core::group_call::VideoChatEntry) + 'static,
    ) {
        *self.inner.on_video_chat.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn connect_call(&self, handler: impl Fn(tg_core::types::UserId, bool) + 'static) {
        *self.inner.on_call.borrow_mut() = Some(Rc::new(handler));
    }

    /// Tells the conversation that this application is, or is no longer, in a
    /// call. While it is, the header offers no way to start another one — the
    /// controls are removed, not disabled, so they do not even take a tab
    /// stop. Safe to call with an unchanged value and with no chat open.
    /// Lets a surface outside this view hold the conversation's Escape while
    /// it has a dialog up. The chat list's own confirmations are presented
    /// into the same window, so without this Escape would unwind the
    /// conversation ladder behind an open alert.
    pub fn set_dialog_open(&self, open: bool) {
        self.inner.dialog_open.set(open);
    }

    pub fn set_call_in_progress(&self, in_progress: bool) {
        if self.inner.call_in_progress.replace(in_progress) == in_progress {
            return;
        }
        let chat_id = self.inner.chat_id.get();
        if chat_id == 0 {
            return;
        }
        if let Some(chat) = self.inner.session.store.chat(chat_id) {
            apply_call_controls(&self.inner, &chat);
        }
    }

    /// The window holding the conversation became active or inactive. The
    /// shell calls this for the separate conversation window, which this view
    /// was not built against and so cannot watch itself.
    pub fn window_activity_changed(&self) {
        window_activity_changed(&self.inner);
    }

    /// The conversation's current title, for a container that has to name
    /// itself — the separate conversation window's title bar, which is what a
    /// screen reader reads when that window takes focus.
    pub fn connect_title_changed(&self, handler: impl Fn(&str) + 'static) {
        self.inner.title_visual.connect_label_notify(move |label| {
            handler(label.label().as_str());
        });
    }

    /// Flushes pending state (draft) — call on window close.
    pub fn flush(&self) {
        flush_draft(&self.inner);
    }

    /// Ends the view for good: the surface it belongs to is being discarded,
    /// or the application is stopping (`shutdown_view`).
    pub fn shutdown(&self) {
        shutdown_view(&self.inner);
    }

    /// The view's state, held weakly, for a test that has to see it freed.
    #[cfg(test)]
    pub(crate) fn downgrade_state(&self) -> std::rc::Weak<impl Sized> {
        Rc::downgrade(&self.inner)
    }
}

// ---------------------------------------------------------------------------
// Opening a chat
// ---------------------------------------------------------------------------

/// Closes the conversation: flush the draft, release the TDLib chat, drop
/// the subscription, clear the view, and hand focus back to the shell.
fn close_view(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    flush_draft(inner);
    // A voice message must not keep playing, and a recording must not keep
    // running, into a conversation that is no longer on screen.
    inner.player.stop();
    cancel_recording(inner);
    inner.session.close_chat(chat_id);
    stop_conversation_work(inner);
    close_command_completion(inner);
    // Messages held for the end of their window are this conversation's;
    // said after it closes they would have nothing to belong to.
    inner.announcer.flush(Class::Incoming);

    inner.chat_id.set(0);
    inner.discussion.borrow_mut().take();
    inner.scope_generation.set(inner.scope_generation.get() + 1);
    *inner.loader.borrow_mut() = HistoryLoader::new();
    *inner.composer.borrow_mut() = Composer::new();
    inner.keys.borrow_mut().clear();
    inner.rendered_rows.borrow_mut().clear();
    clear_reaction_list(inner);
    clear_bot_list(inner);
    inner.replies_stack.borrow_mut().clear();
    inner.selection.borrow_mut().clear();
    inner.unseen_below.set(0);
    inner.history_cursor.set(0);
    inner.empty_discussion_label.set_visible(false);
    inner.discussion_source_label.set_visible(false);
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    sync_header_ui(inner);
    sync_composer_text(inner);
    apply_send_rights(inner, SendRights::default(), false);
    inner
        .title_visual
        .set_label(&t!("chat-view-no-conversation"));
    inner.title_status_visual.set_label("");
    inner.title_status_visual.set_visible(false);
    style::set_avatar(&inner.profile_avatar, "", 0);
    inner
        .title_button
        .update_property(&[gtk::accessible::Property::Label(&t!(
            "chat-view-no-conversation"
        ))]);
    inner.profile_button.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-profile-picture")),
        gtk::accessible::Property::Description(&t!("chat-view-profile-picture-closed")),
    ]);
    inner.voice_call_button.set_visible(false);
    inner.video_call_button.set_visible(false);
    inner.video_chat_button.set_visible(false);
    inner
        .list
        .update_property(&[gtk::accessible::Property::Label(&t!("chat-view-history"))]);

    // Clone out of the RefCell before calling: the handler moves focus and
    // may re-enter this controller.
    let handler = inner.on_close.borrow().clone();
    if let Some(handler) = handler {
        handler();
    }
    inner
        .announcer
        .announce(Class::Chatter, &t!("chat-view-closed"));
}

/// The open conversation's subscriptions and timers. Dropping a task's
/// handle does not stop it, nor does dropping a `glib::SourceId` remove its
/// source, so each is stopped here.
fn stop_conversation_work(inner: &Inner) {
    if let Some(task) = inner.events_task.borrow_mut().take() {
        task.abort();
    }
    if let Some(task) = inner.topic_task.borrow_mut().take() {
        task.abort();
    }
    if let Some(timer) = inner.read_timer.borrow_mut().take() {
        timer.remove();
    }
    if let Some(timer) = inner.header_status_timer.borrow_mut().take() {
        timer.remove();
    }
    if let Some(timer) = inner.draft_timer.borrow_mut().take() {
        timer.remove();
    }
}

/// Ends the view for good, for a surface that is being discarded (an
/// account signed out or removed) or an application that is stopping. The
/// draft is written and the chat released at TDLib as `close_view` does,
/// but nothing is said and focus is left alone: the user is not closing a
/// conversation, the whole surface is going. Then everything that outlives
/// the view lets go of it — the preferences, the shell window, the shell's
/// own callbacks — so the view, its widgets, its player and its closed
/// session are freed once the shell drops it (invariant 183). Safe to call
/// more than once.
fn shutdown_view(inner: &Rc<Inner>) {
    if let Some(listener) = inner.prefs_listener.take() {
        inner.prefs.disconnect(listener);
    }
    if let Some(handler) = inner.window_active_handler.take() {
        inner.window.disconnect(handler);
    }
    if let Some(keys) = inner.window_key_watch.take() {
        inner.window.remove_controller(&keys);
    }
    inner.on_close.take();
    inner.on_call.take();
    inner.on_video_chat.take();

    let chat_id = inner.chat_id.get();
    if chat_id != 0 {
        flush_draft(inner);
        inner.session.close_chat(chat_id);
    }
    inner.player.stop();
    cancel_recording(inner);
    stop_conversation_work(inner);
    close_command_completion(inner);
    // Work still out — a history page, a send, a lookup — checks the chat
    // and the scope when it lands, and finds neither.
    inner.chat_id.set(0);
    inner.scope_generation.set(inner.scope_generation.get() + 1);
}

impl Drop for Inner {
    /// The completion list was parented with `set_parent`, which nothing
    /// undoes by itself: left attached, the message box frame is finalized
    /// with a child still on it. The view holds the box, so the frame is
    /// still alive here.
    fn drop(&mut self) {
        self.command_popup.unparent();
    }
}

/// Chat name for the header, with the same empty-title fallbacks the chat
/// list uses (TDLib leaves `title` blank for deleted accounts).
fn display_title(inner: &Rc<Inner>, chat: &Chat) -> String {
    let my_id = inner.session.store.my_id();
    let mut facts = tg_summary::ChatRowFacts::default();
    if let tg_core::types::ChatKind::Private { user_id }
    | tg_core::types::ChatKind::Secret { user_id, .. } = chat.kind
    {
        facts.is_saved_messages = user_id == my_id && user_id != 0;
        if let Some(user) = inner.session.store.user(user_id) {
            facts.fallback_title = user.full_name();
        }
    }
    tg_summary::chat_display_title(chat, &facts)
}

fn conversation_title(inner: &Rc<Inner>, chat: &Chat) -> String {
    if let Some(discussion) = inner.discussion.borrow().as_ref() {
        return tg_summary::comments_title(discussion.reply_count());
    }
    // A topic's title names the forum too: the conversation is reached from
    // the topic list, and "Off topic" alone would not say where it is.
    if let Some(scope) = inner.forum_topic.borrow().as_ref() {
        return t!(
            "chat-view-topic-title",
            topic = scope.name.as_str(),
            forum = display_title(inner, chat)
        );
    }
    display_title(inner, chat)
}

fn current_topic(inner: &Rc<Inner>) -> Option<MessageTopic> {
    if let Some(discussion) = inner.discussion.borrow().as_ref() {
        return Some(discussion.topic);
    }
    inner.forum_topic.borrow().as_ref().map(|scope| scope.topic)
}

fn discussion_join_action(inner: &Rc<Inner>) -> Option<DiscussionJoin> {
    inner.discussion.borrow().as_ref()?;
    inner.session.store.discussion_join(inner.chat_id.get())
}

fn scope_send_rights(inner: &Rc<Inner>, chat: &Chat) -> SendRights {
    let rights = if inner.discussion.borrow().is_none() {
        inner.session.store.send_rights(chat.id)
    } else {
        inner.session.store.discussion_send_rights(chat.id)
    };
    // A closed topic takes messages only from a topic manager or the person
    // who opened it (`forumTopicInfo.is_closed`). Offering a message box to
    // anybody else is offering a send that the server will refuse, so the
    // box goes and the reason takes its place. Only where nothing else has
    // already refused: a reason the user can act on — join, unblock — is the
    // one to hear first.
    if rights.text {
        if let Some(scope) = inner.forum_topic.borrow().as_ref() {
            let status = inner
                .session
                .store
                .member_status(chat)
                .unwrap_or(tg_core::types::ChatMemberStatus::Member);
            if scope.is_closed && !scope.is_mine && !tg_core::topics::manages_topics(status) {
                return SendRights {
                    text: false,
                    voice: false,
                    restriction: Some(SendRestriction::TopicClosed),
                };
            }
        }
    }
    rights
}

fn scope_attach_rights(inner: &Rc<Inner>) -> AttachRights {
    let Some(chat) = inner.session.store.chat(inner.chat_id.get()) else {
        return AttachRights::default();
    };
    if inner.discussion.borrow().is_none() {
        return inner.session.store.attach_rights(chat.id);
    }
    let status = inner
        .session
        .store
        .supergroup(chat.supergroup_id)
        .map(|group| {
            tg_core::permissions::discussion_member_status(
                group.status,
                group.join_to_send_messages,
            )
        });
    tg_core::permissions::attach_rights(
        &chat.kind,
        chat.permissions,
        status,
        tg_core::permissions::PrivatePeer::default(),
    )
}

/// Draws the chat's action bar, rebuilt only when the bar itself changed.
/// It belongs to the chat, so a discussion or a topic opened inside it shows
/// none. Focus that was on a button the bar no longer has goes to the first
/// one it has now, or to the history when the bar is gone.
fn sync_action_bar(inner: &Rc<Inner>, chat: &Chat) {
    let wanted = chat
        .action_bar
        .clone()
        .filter(|_| inner.discussion.borrow().is_none() && inner.forum_topic.borrow().is_none());
    let drawn = inner.action_bar_drawn.borrow().clone();
    let current = wanted.clone().map(|bar| (chat.id, bar));
    if drawn == current {
        return;
    }
    let had_focus = inner.action_bar.focus_child().is_some();
    while let Some(child) = inner.action_bar.first_child() {
        inner.action_bar.remove(&child);
    }
    *inner.action_bar_drawn.borrow_mut() = current;
    let Some(bar) = wanted else {
        inner.action_bar.set_visible(false);
        if had_focus {
            history_focus(inner).grab_focus();
        }
        return;
    };
    let peer = chat
        .kind
        .peer_user_id()
        .filter(|id| *id != 0)
        .and_then(|id| inner.session.store.user(id));
    let first_name = peer
        .as_ref()
        .map(|user| user.first_name.clone())
        .unwrap_or_default();
    // The chat's kind says whether there is one person on the other side;
    // the store only lends their first name, and may not have it yet.
    let is_private = chat.kind.peer_user_id().is_some_and(|id| id != 0);
    let buttons = tg_core::contacts::action_bar_buttons(&bar, is_private);
    let mut labels = Vec::with_capacity(buttons.len());
    // What a bar about a join request is about, said before its buttons.
    let note = tg_summary::action_bar_note(&bar);
    if let Some(note) = &note {
        let label = gtk::Label::builder()
            .label(note)
            .wrap(true)
            .xalign(0.0)
            .build();
        inner.action_bar.append(&label);
    }
    for kind in &buttons {
        let label = kind.label(&first_name);
        let button = gtk::Button::builder()
            .label(&label)
            .css_classes(if *kind == tg_core::contacts::ActionBarButton::Dismiss {
                vec!["flat"]
            } else {
                vec!["pill"]
            })
            .build();
        let weak = Rc::downgrade(inner);
        let kind = *kind;
        button.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                run_action_bar(&inner, kind);
            }
        });
        inner.action_bar.append(&button);
        labels.push(label);
    }
    // Out of the bar: back to the header's search button, on to the history.
    let first_button = {
        let mut child = inner.action_bar.first_child();
        while let Some(widget) = child.clone() {
            if widget.is::<gtk::Button>() {
                break;
            }
            child = widget.next_sibling();
        }
        child
    };
    if let Some(first) = first_button.clone() {
        let search = inner.search_button.downgrade();
        focus::make_single_tab_stop(&first, || None, move || search.upgrade().map(Cast::upcast));
    }
    if let Some(last) = inner.action_bar.last_child() {
        let weak = Rc::downgrade(inner);
        focus::make_single_tab_stop(
            &last,
            move || weak.upgrade().map(|inner| history_focus(&inner)),
            || None,
        );
    }
    inner.action_bar.set_visible(true);
    if had_focus {
        if let Some(first) = first_button {
            first.grab_focus();
        }
    }
    // Nothing else tells a screen reader the bar is there: it is above the
    // history, where focus does not start.
    // A note is a statement, said as one before what the bar suggests.
    if inner.action_bar.is_mapped() {
        let actions = labels.join(", ");
        let shown = match note {
            Some(note) => t!(
                "chat-view-action-bar-shown-note",
                note = note,
                actions = actions
            ),
            None => t!("chat-view-action-bar-shown", actions = actions),
        };
        inner.announcer.announce(Class::Info, &shown);
    }
}

/// The history row focus belongs on (`history_return_row`), or the list
/// itself in an empty history.
fn history_focus(inner: &Inner) -> gtk::Widget {
    history_return_row(inner).unwrap_or_else(|| inner.list.clone().upcast())
}

/// One of the action bar's buttons. Each reports its own outcome; the bar
/// itself goes when TDLib says so (`updateChatActionBar`), never on a guess.
fn run_action_bar(inner: &Rc<Inner>, kind: tg_core::contacts::ActionBarButton) {
    use tg_core::contacts::ActionBarButton;
    let chat_id = inner.chat_id.get();
    let Some(chat) = inner.session.store.chat(chat_id) else {
        return;
    };
    let peer_id = chat.kind.peer_user_id().filter(|id| *id != 0);
    let inner = Rc::clone(inner);
    match kind {
        ActionBarButton::AddContact => {
            let Some(user_id) = peer_id else {
                return;
            };
            glib::spawn_future_local(async move {
                match inner.session.fetch_user(user_id).await {
                    Ok(user) => crate::contact_form::present_edit(
                        &inner.session,
                        &inner.announcer,
                        &view_window(&inner),
                        user,
                        || {},
                    ),
                    Err(error) => inner.announcer.announce(
                        Class::Urgent,
                        &t!("contacts-details-failed", error = error.to_string()),
                    ),
                }
            });
        }
        ActionBarButton::SharePhoneNumber => {
            let Some(user_id) = peer_id else {
                return;
            };
            let name = display_title(&inner, &chat);
            glib::spawn_future_local(async move {
                match inner.session.share_phone_number(user_id).await {
                    Ok(()) => inner
                        .announcer
                        .announce(Class::Info, &t!("contacts-phone-shared", name = name)),
                    Err(error) => inner.announcer.announce(
                        Class::Urgent,
                        &t!("contacts-phone-share-failed", error = error.to_string()),
                    ),
                }
            });
        }
        ActionBarButton::Block => {
            if inner.dialog_open.get() {
                return;
            }
            let title = display_title(&inner, &chat);
            let bot = peer_id
                .and_then(|id| inner.session.store.user(id))
                .is_some_and(|user| user.kind == tg_core::types::UserKind::Bot);
            let dialog = adw::AlertDialog::new(
                Some(&tg_summary::block_confirmation_heading(&title, true)),
                Some(&tg_summary::block_confirmation_body(&title, true, bot)),
            );
            dialog.add_response("cancel", &t!("common-cancel"));
            dialog.add_response("block", &ChatAction::Block { bot }.label());
            dialog.set_response_appearance("block", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            glib::spawn_future_local(async move {
                inner.dialog_open.set(true);
                let answer = dialog.choose_future(Some(&view_window(&inner))).await;
                inner.dialog_open.set(false);
                if answer != "block" {
                    return;
                }
                match inner.session.set_chat_blocked(&chat, true).await {
                    Ok(()) => inner
                        .announcer
                        .announce(Class::Info, &tg_summary::block_announcement(&title, true)),
                    Err(error) => inner.announcer.announce(
                        Class::Urgent,
                        &t!("chat-view-block-failed", error = error.to_string()),
                    ),
                }
            });
        }
        // The bar is the permission: TDLib accepts a report from it whatever
        // `chat.can_be_reported` says.
        ActionBarButton::Report => report_flow(&inner, Vec::new()),
        // TDLib's rule for the bar's unarchive: the move goes with the
        // chat's notification settings set back to the default, because the
        // automatic archiving muted the chat. A chat moved back but still
        // muted is said, not passed off as unarchived.
        ActionBarButton::Unarchive => {
            glib::spawn_future_local(async move {
                if let Err(error) = inner
                    .session
                    .move_chat_to_list(chat_id, tg_core::types::ChatListKey::Main)
                    .await
                {
                    inner.announcer.announce(
                        Class::Urgent,
                        &t!("common-error-detail", error = error.to_string()),
                    );
                    return;
                }
                match inner
                    .session
                    .reset_chat_notification_settings(chat_id)
                    .await
                {
                    Ok(()) => inner
                        .announcer
                        .announce(Class::Info, &t!("chat-list-unarchived")),
                    Err(error) => inner.announcer.announce(
                        Class::Urgent,
                        &t!(
                            "chat-view-unarchived-still-muted",
                            error = error.to_string()
                        ),
                    ),
                }
            });
        }
        ActionBarButton::Dismiss => {
            glib::spawn_future_local(async move {
                match inner.session.remove_chat_action_bar(chat_id).await {
                    Ok(()) => inner
                        .announcer
                        .announce(Class::Info, &t!("contacts-bar-dismissed")),
                    Err(error) => inner.announcer.announce(
                        Class::Urgent,
                        &t!("contacts-bar-dismiss-failed", error = error.to_string()),
                    ),
                }
            });
        }
    }
}

fn sync_conversation_header(inner: &Rc<Inner>, chat: &Chat) {
    sync_action_bar(inner, chat);
    if let Some(discussion) = inner.discussion.borrow().as_ref() {
        let title = tg_summary::comments_title(discussion.reply_count());
        let group_title = display_title(inner, chat);
        let status = t!("chat-view-discussion-in", group = group_title.as_str());
        let description = t!(
            "chat-view-discussion-description",
            post = discussion.source_preview.as_str()
        );
        inner.title_visual.set_label(&title);
        inner.title_status_visual.set_label(&status);
        inner.title_status_visual.set_visible(true);
        style::set_avatar(
            &inner.profile_avatar,
            &group_title,
            tg_core::appearance::chat_color(chat),
        );
        inner.title_button.update_property(&[
            gtk::accessible::Property::Label(&t!(
                "chat-view-title-label",
                title = title.as_str(),
                status = status.as_str()
            )),
            gtk::accessible::Property::Description(&description),
        ]);
        inner.profile_button.update_property(&[
            gtk::accessible::Property::Label(&t!(
                "chat-view-profile-picture-named",
                title = group_title.as_str()
            )),
            gtk::accessible::Property::Description(&t!(
                "chat-view-profile-picture-discussion-description"
            )),
        ]);
        inner.voice_call_button.set_visible(false);
        inner.video_call_button.set_visible(false);
        inner.video_chat_button.set_visible(false);
        return;
    }
    let title = display_title(inner, chat);
    let my_id = inner.session.store.my_id();
    if chat
        .kind
        .peer_user_id()
        .is_some_and(|user_id| user_id != 0 && user_id == my_id)
    {
        style::set_saved_avatar(&inner.profile_avatar);
    } else {
        style::set_avatar(
            &inner.profile_avatar,
            &title,
            tg_core::appearance::chat_color(chat),
        );
    }
    if let Some(photo) = &chat.photo {
        // Only the current header's small avatar is downloaded, at priority 1.
        // Profile pictures and their full-size files are never bulk-downloaded.
        let cached = inner.session.store.file(photo.small.id);
        let ready = cached
            .as_ref()
            .unwrap_or(&photo.small)
            .ready_path()
            .is_some_and(|path| std::path::Path::new(path).exists());
        if !ready {
            inner.session.prefetch_file(photo.small.id, 1);
        }
    }
    let (user_kind, presence, member_count) = match chat.kind {
        tg_core::types::ChatKind::Private { user_id }
        | tg_core::types::ChatKind::Secret { user_id, .. } => {
            let user = inner.session.store.user(user_id);
            let is_self = user_id != 0 && user_id == inner.session.store.my_id();
            (
                user.as_ref().map(|user| user.kind),
                (!is_self)
                    .then(|| user.as_ref().map(|user| user.presence))
                    .flatten(),
                0,
            )
        }
        tg_core::types::ChatKind::BasicGroup => (
            None,
            None,
            inner
                .session
                .store
                .basic_group(chat.basic_group_id)
                .map(|group| group.member_count)
                .unwrap_or(0),
        ),
        tg_core::types::ChatKind::Supergroup { .. } => (
            None,
            None,
            inner
                .session
                .store
                .supergroup(chat.supergroup_id)
                .map(|group| group.member_count)
                .unwrap_or(0),
        ),
    };
    let secret_chat = chat
        .kind
        .secret_chat_id()
        .and_then(|id| inner.session.store.secret_chat(id));
    let actions: Vec<tg_summary::HeaderAction> = inner
        .session
        .store
        .chat_actions(chat.id)
        .into_iter()
        .filter_map(|action| {
            let sender = match action.sender {
                MessageSender::User(user_id) => inner.session.store.user(user_id).map(|user| {
                    if user.first_name.trim().is_empty() {
                        user.full_name()
                    } else {
                        user.first_name
                    }
                }),
                MessageSender::Chat(sender_chat_id) => inner
                    .session
                    .store
                    .chat(sender_chat_id)
                    .map(|sender_chat| display_title(inner, &sender_chat)),
            }?;
            (!sender.trim().is_empty()).then_some(tg_summary::HeaderAction {
                sender,
                kind: action.kind,
            })
        })
        .collect();
    let status = tg_summary::conversation_header_status(
        chat.kind,
        user_kind,
        presence,
        member_count,
        chat.online_member_count,
        &actions,
        secret_chat.as_ref(),
        now_unix(),
    );
    inner.title_visual.set_label(&title);
    inner.title_status_visual.set_label(&status);
    inner.title_status_visual.set_visible(!status.is_empty());
    let accessible_title = if status.is_empty() {
        title.clone()
    } else {
        t!(
            "chat-view-title-label",
            title = title.as_str(),
            status = status.as_str()
        )
    };
    inner.title_button.update_property(&[
        gtk::accessible::Property::Label(&accessible_title),
        gtk::accessible::Property::Description(&t!("chat-view-title-description")),
    ]);
    schedule_header_status_refresh(inner, presence);
    let photo_label = t!("chat-view-profile-picture-named", title = title.as_str());
    let photo_description = if chat.photo.is_some() {
        t!("chat-view-profile-picture-opens")
    } else {
        t!("chat-view-profile-picture-none")
    };
    inner.profile_button.update_property(&[
        gtk::accessible::Property::Label(&photo_label),
        gtk::accessible::Property::Description(&photo_description),
    ]);
    apply_call_controls(inner, chat);
    apply_video_chat_entry(inner, chat);
}

/// Shows or hides the header's voice- and video-call controls, from
/// `tg_core::call::call_controls`.
///
/// Hidden rather than disabled, like every other control here that cannot
/// act: a hidden button costs no tab stop, and this one comes and goes with
/// the state of a call the user is already in.
fn apply_call_controls(inner: &Rc<Inner>, chat: &Chat) {
    let user_kind = match chat.kind {
        tg_core::types::ChatKind::Private { user_id } => {
            inner.session.store.user(user_id).map(|user| user.kind)
        }
        _ => None,
    };
    let controls = tg_core::call::call_controls(
        &chat.kind,
        inner.session.store.my_id(),
        user_kind,
        inner.call_in_progress.get(),
    );
    inner.voice_call_button.set_visible(controls.voice);
    inner.video_call_button.set_visible(controls.video);
}

/// Puts the chat's video-chat control in the state
/// `tg_core::group_call::entry` decided on.
///
/// A control that would be refused is not shown at all, so an unavailable
/// video chat costs no tab stop; and the label *is* the accessible name,
/// because the same button means four different things.
fn apply_video_chat_entry(inner: &Rc<Inner>, chat: &tg_core::types::Chat) {
    let entry = crate::group_calls::video_chat_entry(&inner.session, chat);
    match tg_summary::video_chat_entry_label(&entry, now_unix()) {
        Some(label) => {
            inner.video_chat_button.set_label(&label);
            inner
                .video_chat_button
                .update_property(&[gtk::accessible::Property::Label(&label)]);
            inner.video_chat_button.set_visible(true);
        }
        None => inner.video_chat_button.set_visible(false),
    }
    *inner.video_chat_entry.borrow_mut() = entry;
}

fn schedule_header_status_refresh(
    inner: &Rc<Inner>,
    presence: Option<tg_core::types::UserPresence>,
) {
    if let Some(timer) = inner.header_status_timer.borrow_mut().take() {
        timer.remove();
    }
    let Some(tg_core::types::UserPresence::Offline(timestamp)) = presence else {
        return;
    };
    if timestamp <= 0 {
        return;
    }
    let elapsed = now_unix().saturating_sub(timestamp);
    let delay = if elapsed < 60 * 60 {
        60 - (elapsed % 60)
    } else {
        // Once the minute-sensitive phrase has passed, hourly refreshes are
        // enough to catch day/date transitions without a permanent hot timer.
        60 * 60
    };
    let weak = Rc::downgrade(inner);
    let source = glib::timeout_add_local_once(Duration::from_secs(delay as u64), move || {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        // This one-shot source is currently firing; take its id so the
        // refresh schedules the successor instead of trying to remove the
        // source from inside its own callback.
        inner.header_status_timer.borrow_mut().take();
        let chat_id = inner.chat_id.get();
        if let Some(chat) = inner.session.store.chat(chat_id) {
            sync_conversation_header(&inner, &chat);
        }
    });
    *inner.header_status_timer.borrow_mut() = Some(source);
}

fn wire_conversation_header(inner: &Rc<Inner>) {
    inner.profile_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |_| {
            let chat_id = inner.chat_id.get();
            let Some(chat) = inner.session.store.chat(chat_id) else {
                return;
            };
            let title = display_title(&inner, &chat);
            match chat.photo.as_ref() {
                Some(photo) => media::open_profile_photo(
                    &inner.session,
                    &inner.announcer,
                    &view_window(&inner),
                    &title,
                    photo,
                ),
                None => inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-no-profile-picture")),
            }
        }
    ));

    inner.title_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |_| {
            let chat_id = inner.chat_id.get();
            let Some(chat) = inner.session.store.chat(chat_id) else {
                return;
            };
            let title = display_title(&inner, &chat);
            inner.dialog_open.set(true);
            let closing = Rc::clone(&inner);
            let upgraded = Rc::clone(&inner);
            let jumping = Rc::clone(&inner);
            let opening = Rc::clone(&inner);
            crate::chat_profile::present(
                &inner.session,
                &inner.announcer,
                &view_window(&inner),
                chat_id,
                &title,
                move |message_id| jump_to_message(&jumping, message_id, None),
                move |member_chat_id| open_chat(&opening, member_chat_id),
                move |new_chat_id| open_chat(&upgraded, new_chat_id),
                move || closing.dialog_open.set(false),
            );
        }
    ));

    inner.search_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |_| present_message_search(&inner)
    ));
}

fn present_message_search(inner: &Rc<Inner>) {
    present_narrowed_search(inner, None);
}

/// The in-chat search, narrowed to one sender or to pinned messages when
/// `narrowing` says so.
fn present_narrowed_search(
    inner: &Rc<Inner>,
    narrowing: Option<(tg_core::types::SearchNarrowing, String)>,
) {
    let chat_id = inner.chat_id.get();
    let Some(chat) = inner.session.store.chat(chat_id) else {
        return;
    };
    close_command_completion(inner);
    let title = conversation_title(inner, &chat);
    inner.dialog_open.set(true);
    let jumping = Rc::clone(inner);
    let closing = Rc::clone(inner);
    crate::chat_search::present(
        &inner.session,
        &inner.announcer,
        &view_window(inner),
        crate::chat_search::SearchScope {
            chat_id,
            topic: current_topic(inner),
            chat_title: &title,
            narrowing,
        },
        move |message_id| jump_to_message(&jumping, message_id, None),
        move || closing.dialog_open.set(false),
    );
}

fn open_chat(inner: &Rc<Inner>, chat_id: ChatId) {
    open_chat_with_message(inner, chat_id, None);
}

fn open_chat_at_message(inner: &Rc<Inner>, chat_id: ChatId, message_id: MessageId) {
    open_chat_with_message(inner, chat_id, Some(message_id));
}

fn open_chat_with_message(inner: &Rc<Inner>, chat_id: ChatId, message_id: Option<MessageId>) {
    let previous = inner.chat_id.get();
    // The same chat is already on screen only when it is shown whole. A
    // discussion or a forum topic is a scope inside it, and jumping there to
    // a message from elsewhere in the chat would search the wrong history.
    let whole_chat_open = previous == chat_id
        && inner.discussion.borrow().is_none()
        && inner.forum_topic.borrow().is_none();
    if whole_chat_open {
        match message_id {
            Some(message_id) => jump_to_message(inner, message_id, None),
            // Never into a message box the chat does not have.
            None if inner.rights.get().text => {
                inner.composer_view.grab_focus();
            }
            None => focus_history(inner),
        }
        return;
    }
    open_scope(inner, chat_id, message_id, None, None);
}

fn open_scope(
    inner: &Rc<Inner>,
    chat_id: ChatId,
    message_id: Option<MessageId>,
    discussion: Option<Discussion>,
    forum_topic: Option<ForumTopicScope>,
) {
    let previous = inner.chat_id.get();
    if previous != 0 {
        // Said while they still belong to the conversation they came from,
        // not held into the next one.
        inner.announcer.flush(Class::Incoming);
        flush_draft(inner);
        inner.player.stop();
        cancel_recording(inner);
        inner.session.close_chat(previous);
    }
    if let Some(timer) = inner.header_status_timer.borrow_mut().take() {
        timer.remove();
    }
    close_command_completion(inner);
    if let Some(task) = inner.events_task.borrow_mut().take() {
        task.abort();
    }
    if let Some(task) = inner.topic_task.borrow_mut().take() {
        task.abort();
    }

    inner.chat_id.set(chat_id);
    *inner.discussion.borrow_mut() = discussion;
    *inner.forum_topic.borrow_mut() = forum_topic;
    // The box, and the field that stands in its place where there is none:
    // named here, where the scope is settled, and not with each chat update,
    // because a name set again can be spoken again.
    for field in [
        inner.composer_view.upcast_ref::<gtk::Widget>(),
        inner.restriction_field.upcast_ref(),
    ] {
        field.update_property(&[gtk::accessible::Property::Label(&composer_name(inner))]);
    }
    describe_composer(inner);
    let generation = inner.scope_generation.get() + 1;
    inner.scope_generation.set(generation);
    *inner.loader.borrow_mut() = HistoryLoader::new();
    *inner.composer.borrow_mut() = Composer::new();
    inner.keys.borrow_mut().clear();
    inner.rendered_rows.borrow_mut().clear();
    clear_reaction_list(inner);
    clear_bot_list(inner);
    inner.replies_stack.borrow_mut().clear();
    inner.selection.borrow_mut().clear();
    inner.unseen_below.set(0);
    // The key that opened this conversation, if one did, has been seen
    // already; only keys from here on are the user moving on.
    inner.keyed_since_open.set(false);
    inner.history_cursor.set(0);
    inner.empty_discussion_label.set_visible(false);
    if let Some(discussion) = inner.discussion.borrow().as_ref() {
        inner.discussion_source_label.set_label(&t!(
            "chat-view-discussion-source",
            post = discussion.source_preview.as_str()
        ));
        inner.discussion_source_label.set_visible(true);
    } else {
        inner.discussion_source_label.set_label("");
        inner.discussion_source_label.set_visible(false);
    }
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }

    // Subscribed before anything is read from the store, and before
    // `openChat`, which prompts TDLib to send the chat's state (online count,
    // action bar, read marks): a change published between the snapshot below
    // and a later subscription would be lost until something else changed.
    // The events wait in the subscription until the first page is in.
    let filter = if let Some(discussion) = inner.discussion.borrow().as_ref() {
        // A discussion needs the linked group's history plus interaction-info
        // updates on the source channel post (the authoritative count).
        EventFilter::Chats(chat_id, discussion.source_chat_id)
    } else {
        EventFilter::Chat(chat_id)
    };
    let mut events = inner.session.subscribe(filter);
    let open_topic_id = inner
        .forum_topic
        .borrow()
        .as_ref()
        .and_then(|scope| match scope.topic {
            MessageTopic::Forum(topic_id) => Some(topic_id),
            _ => None,
        });
    if let Some(topic_id) = open_topic_id {
        follow_open_topic(inner, chat_id, topic_id, generation);
    }

    let Some(chat) = inner.session.store.chat(chat_id) else {
        return;
    };
    let title = conversation_title(inner, &chat);
    sync_conversation_header(inner, &chat);
    load_bot_commands(inner);
    // Naming the list itself tells Orca which conversation it just entered.
    inner
        .list
        .update_property(&[gtk::accessible::Property::Label(&t!(
            "chat-view-history-named",
            title = title.as_str()
        ))]);
    inner.session.open_chat(chat_id);
    // Before the draft and before focus: a chat with no message box must not
    // put focus into one.
    apply_send_rights(inner, scope_send_rights(inner, &chat), true);

    // Draft restore before focus, so the announcement follows focus text.
    let draft = match inner.discussion.borrow().as_ref() {
        Some(discussion) => discussion.draft.clone(),
        // A topic's draft, never the forum's: they are different drafts and
        // TDLib keeps them apart.
        None => match inner.forum_topic.borrow().as_ref() {
            Some(scope) => scope.draft.clone(),
            None => chat.draft.clone(),
        },
    };
    apply_draft_to_ui(inner, draft.as_ref(), false);

    // Held weakly between events: the task waits on its subscription for as
    // long as the chat is open, and holding the view while it waits would
    // keep a discarded one alive until something happened in that chat.
    let weak = Rc::downgrade(inner);
    let task = glib::spawn_future_local(async move {
        {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if inner.scope_generation.get() != generation {
                return;
            }
            match message_id {
                Some(message_id) => initial_load_at_message(&inner, &chat, message_id).await,
                None => initial_load(&inner, &chat).await,
            }
        }
        while let Some(event) = events.recv().await {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            handle_event(&inner, event).await;
        }
    });
    *inner.events_task.borrow_mut() = Some(task);
}

/// Keeps an open forum topic's own state current. Closing, reopening and
/// deleting it arrive as `TopicUpdated`, which the conversation's chat
/// subscription does not carry and the store does not mirror (invariant
/// 73), so without this the message box stayed as the topic list had found
/// it for as long as the topic was open. Subscribed first and then read once,
/// because the list's copy may predate the subscription.
fn follow_open_topic(inner: &Rc<Inner>, chat_id: ChatId, topic_id: ForumTopicId, generation: u64) {
    let mut events = inner.session.subscribe(EventFilter::Topics(chat_id));
    let weak = Rc::downgrade(inner);
    let task = glib::spawn_future_local(async move {
        if let Some(inner) = weak.upgrade() {
            refresh_open_topic(&inner, chat_id, topic_id, generation).await;
        }
        while let Some(event) = events.recv().await {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if inner.scope_generation.get() != generation {
                return;
            }
            if let SemanticEvent::TopicUpdated { topic_id: id, .. } = event {
                if id == topic_id {
                    refresh_open_topic(&inner, chat_id, topic_id, generation).await;
                }
            }
        }
    });
    *inner.topic_task.borrow_mut() = Some(task);
}

/// Re-reads the open topic and applies what changed: its name and closed
/// state in the header, whether the message box is offered, and its newest
/// message. A deleted topic closes the conversation and says so.
async fn refresh_open_topic(
    inner: &Rc<Inner>,
    chat_id: ChatId,
    topic_id: ForumTopicId,
    generation: u64,
) {
    let result = inner.session.forum_topic(chat_id, topic_id).await;
    if inner.scope_generation.get() != generation {
        return;
    }
    let topic = match result {
        Ok(topic) => topic,
        Err(error) if crate::topics::topic_is_gone(&error) => {
            close_view(inner);
            inner
                .announcer
                .announce(Class::Urgent, &t!("chat-view-topic-deleted"));
            return;
        }
        // A timeout or a lost connection says nothing about the topic.
        Err(_) => return,
    };
    let reopened = {
        let mut scope = inner.forum_topic.borrow_mut();
        let Some(scope) = scope.as_mut() else {
            return;
        };
        let was_closed = scope.is_closed;
        scope.is_closed = topic.info.is_closed;
        scope.name = tg_summary::topic_row_label(&topic);
        if let Some(newest) = topic.last_message.as_ref().map(|message| message.id) {
            if scope
                .last_message_id
                .get()
                .is_none_or(|known| newest > known)
            {
                scope.last_message_id.set(Some(newest));
            }
        }
        was_closed && !scope.is_closed
    };
    if let Some(chat) = inner.session.store.chat(chat_id) {
        sync_conversation_header(inner, &chat);
        // Says the reason itself when the box goes.
        apply_send_rights(inner, scope_send_rights(inner, &chat), false);
    }
    if reopened {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-topic-reopened"));
    }
}

/// A channel post carries `reply_info` whenever the channel has a linked
/// discussion group, which is not the same as there being anything to do in
/// this post's comments: they may be turned off, the linked group may be one
/// this account cannot reach, or it may let this account write nothing under
/// a post nobody has commented on. `Session::comments_to_open` settles all of
/// it before anything is opened, so a refusal is one sentence and leaves the
/// user on the post. Opening the scope first would replace the conversation
/// with an empty discussion, and Escape would be the only way back out of it.
fn open_comments(inner: &Rc<Inner>, message: &Message) {
    let Some(reply_info) = message
        .reply_info
        .clone()
        .filter(|_| message.is_channel_post)
    else {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-comments-unavailable"));
        return;
    };
    let source_chat_id = message.chat_id;
    let source_message_id = message.id;
    let source_preview = tg_summary::content_summary(&message.content);
    let generation = inner.scope_generation.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let answer = inner
                .session
                .comments_to_open(source_chat_id, source_message_id)
                .await;
            // Before any answer is spoken, a refusal or a failure too: the
            // user may have left this chat while the requests were out, and
            // a sentence about a post they are no longer on is the stray
            // speech this window exists to avoid.
            if inner.chat_id.get() != source_chat_id || inner.scope_generation.get() != generation {
                return;
            }
            match answer {
                Ok(Some(info)) => {
                    inner.announcer.announce(
                        Class::Info,
                        &t!(
                            "chat-view-comments-opening",
                            comments = tg_summary::comments_label(reply_info.reply_count)
                        ),
                    );
                    open_discussion(
                        &inner,
                        source_chat_id,
                        source_message_id,
                        source_preview,
                        reply_info,
                        info,
                    );
                }
                Ok(None) => inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-comments-not-allowed")),
                Err(error) => inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-comments-failed", error = error.to_string()),
                ),
            }
        }
    ));
}

fn open_discussion(
    inner: &Rc<Inner>,
    source_chat_id: ChatId,
    source_message_id: MessageId,
    source_preview: String,
    fallback_reply_info: MessageReplyInfo,
    info: MessageThreadInfo,
) {
    let discussion = Discussion {
        source_chat_id,
        source_message_id,
        source_preview,
        topic: MessageTopic::Thread(info.message_thread_id),
        reply_info: info.reply_info.or(Some(fallback_reply_info)),
        draft: info.draft,
    };
    open_scope(inner, info.chat_id, None, Some(discussion), None);
}

fn return_from_discussion(inner: &Rc<Inner>) {
    let Some(discussion) = inner.discussion.borrow().clone() else {
        close_view(inner);
        return;
    };
    let title = tg_summary::comments_title(discussion.reply_count());
    open_scope(
        inner,
        discussion.source_chat_id,
        Some(discussion.source_message_id),
        None,
        None,
    );
    inner.announcer.announce(
        Class::Chatter,
        &t!("chat-view-comments-closed", title = title),
    );
}

async fn initial_load_at_message(inner: &Rc<Inner>, chat: &Chat, message_id: MessageId) {
    let generation = inner.scope_generation.get();
    let request = HistoryRequest {
        from_message_id: message_id,
        offset: -(PAGE_SIZE / 2),
        limit: PAGE_SIZE,
    };
    let topic = current_topic(inner);
    let messages = match inner.session.fetch_history(chat.id, topic, &request).await {
        Ok(messages) => messages,
        Err(error) => {
            tracing::warn!(%error, chat_id = chat.id, message_id, "linked message load failed");
            inner
                .announcer
                .announce(Class::Info, &t!("chat-view-linked-message-failed"));
            initial_load(inner, chat).await;
            return;
        }
    };
    if inner.chat_id.get() != chat.id || inner.scope_generation.get() != generation {
        return;
    }
    install_slice(inner, messages);

    let index = inner.loader.borrow().window.index_of(message_id);
    match index {
        Some(index) => {
            if let Some(row) = inner.list.row_at_index(index as i32) {
                if first_page_takes_focus(inner) {
                    row.grab_focus();
                }
                scroll_to_row(inner, index);
            }
        }
        None => inner
            .announcer
            .announce(Class::Info, &t!("chat-view-linked-message-gone")),
    }
    schedule_read_scan(inner);
}

/// Replaces the window with a slice fetched around one message and draws it.
///
/// Whether the slice reaches the present is settled here, against the
/// scope's newest message as it stands now (`slice_reaches_present`), not
/// left for a scroll: a slice short enough to fit the pane never scrolls,
/// and an edge never settled keeps live messages out of the list for good.
/// A scope that names no newest message is asked for a newer page instead,
/// which the loader settles.
fn install_slice(inner: &Rc<Inner>, messages: Vec<Message>) {
    let newest = scope_last_message_id(inner);
    let at_present = tg_core::loader::slice_reaches_present(&messages, newest);
    {
        let mut loader = inner.loader.borrow_mut();
        *loader = HistoryLoader::new();
        loader.window.reset_initial(messages, 0, false, at_present);
    }
    reconcile(inner, ScrollAnchor::Free);
    if !at_present && newest.is_none() {
        load_newer(inner);
    }
}

/// The application-wide services a media window is built against.
fn media_env(inner: &Rc<Inner>) -> media::MediaEnv {
    media::MediaEnv::new(&inner.announcer, &inner.audio, &inner.prefs)
}

/// The newest message of whatever this conversation is scoped to: the
/// discussion behind a channel post, or the forum topic, when there is one;
/// otherwise the chat.
///
/// It is the only thing that can say whether the history has caught up with
/// the present, so it is read fresh at every use rather than remembered —
/// `HistoryLoader::apply_newer` explains what depends on that.
fn scope_last_message_id(inner: &Rc<Inner>) -> Option<MessageId> {
    if let Some(discussion) = inner.discussion.borrow().as_ref() {
        return discussion
            .reply_info
            .as_ref()
            .map(|info| info.last_message_id)
            .filter(|id| *id != 0);
    }
    if let Some(scope) = inner.forum_topic.borrow().as_ref() {
        return scope.last_message_id.get();
    }
    inner
        .session
        .store
        .chat(inner.chat_id.get())
        .and_then(|chat| chat.last_message.map(|message| message.id))
}

async fn initial_load(inner: &Rc<Inner>, chat: &Chat) {
    let chat_id = chat.id;
    let generation = inner.scope_generation.get();
    let (last_read, last_message) = inner
        .discussion
        .borrow()
        .as_ref()
        .and_then(|discussion| discussion.reply_info.as_ref())
        .map(|info| {
            (
                info.last_read_inbox_message_id,
                (info.last_message_id != 0).then_some(info.last_message_id),
            )
        })
        .or_else(|| {
            inner.forum_topic.borrow().as_ref().map(|scope| {
                (
                    scope.last_read_inbox_message_id,
                    scope.last_message_id.get(),
                )
            })
        })
        .unwrap_or_else(|| {
            (
                chat.last_read_inbox_message_id,
                chat.last_message.as_ref().map(|message| message.id),
            )
        });
    let mut request = inner
        .loader
        .borrow_mut()
        .begin_initial(last_read, last_message);
    let mut failure = None;
    while let Some(req) = request.take() {
        let result = inner
            .session
            .fetch_history(chat_id, current_topic(inner), &req)
            .await;
        if inner.chat_id.get() != chat_id || inner.scope_generation.get() != generation {
            return; // user switched away mid-load
        }
        match result {
            Ok(messages) => {
                request = inner.loader.borrow_mut().apply_initial(&req, messages);
            }
            Err(e) => {
                tracing::warn!(error = %e, "initial history load failed");
                inner.loader.borrow_mut().abort(&req);
                failure = Some(e);
                break;
            }
        }
    }
    reconcile(inner, ScrollAnchor::Free);
    if inner.empty_discussion_label.is_visible() {
        // The invitation to write only where there is a box to write in.
        let empty = if inner.rights.get().text {
            t!("chat-view-no-comments-start")
        } else {
            t!("chat-view-no-comments")
        };
        inner.announcer.announce(Class::Info, &empty);
    }

    // Focus: first unread message if any, else the newest row; screen
    // reader announces the focused row (jump-focus rule). Not when the user
    // has moved on while the page was out: the page is shown, and focus
    // stays where they put it.
    let focus_index = inner.loader.borrow().window.initial_focus_index();
    let take_focus = first_page_takes_focus(inner);
    if let Some(index) = focus_index {
        if let Some(row) = inner.list.row_at_index(index as i32) {
            if take_focus {
                row.grab_focus();
            }
            scroll_to_row(inner, index);
        }
    } else if take_focus {
        focus_composer_place(inner);
    }
    // After focus has settled, so the newly focused widget does not cut it
    // off: without it a refused load reads as a chat with no messages.
    // Reopening the chat asks again.
    if let Some(error) = failure {
        inner.announcer.announce(
            Class::Urgent,
            &t!("chat-view-history-load-failed", error = error.to_string()),
        );
    }
    schedule_read_scan(inner);
}

// ---------------------------------------------------------------------------
// Event handling
// ---------------------------------------------------------------------------

async fn handle_event(inner: &Rc<Inner>, event: SemanticEvent) {
    let chat_id = inner.chat_id.get();
    match event {
        SemanticEvent::HistoryChanged {
            chat_id: ev_chat,
            change,
        } if ev_chat == chat_id => match change {
            HistoryChange::NewMessage(id) => on_new_message(inner, id),
            HistoryChange::SendSucceeded { old_id, new_id } => {
                inner.selection.borrow_mut().rename(old_id, new_id);
                if let Some(message) = inner.session.cached_message(chat_id, new_id) {
                    let replaced = inner
                        .loader
                        .borrow_mut()
                        .window
                        .replace_message(old_id, message);
                    if replaced {
                        reconcile(inner, ScrollAnchor::Free);
                    }
                }
                // Cue only; the row already reads "sent … Not seen".
                if view_window_is_active(inner) {
                    inner.sounds.play(Effect::Sent);
                }
            }
            HistoryChange::SendFailed {
                old_id,
                new_id,
                error,
                ..
            } => {
                if let Some(message) = inner.session.cached_message(chat_id, new_id) {
                    inner
                        .loader
                        .borrow_mut()
                        .window
                        .replace_message(old_id, message);
                    reconcile(inner, ScrollAnchor::Free);
                }
                let text = if error.is_empty() {
                    t!("chat-view-send-failed")
                } else {
                    t!("chat-view-send-failed-error", error = error.as_str())
                };
                inner.announcer.announce(Class::Urgent, &text);
            }
            HistoryChange::Deleted(ids) => on_deleted(inner, &ids),
            HistoryChange::Edited(id) => on_edited(inner, id).await,
            HistoryChange::OutboxReadStateChanged { previous, current } => {
                refresh_outgoing_rows(inner, previous, current)
            }
        },
        SemanticEvent::ChatUpdated { chat_id: ev_chat } if ev_chat == chat_id => {
            if let Some(chat) = inner.session.store.chat(chat_id) {
                sync_conversation_header(inner, &chat);
                // Permissions can change under the open chat — being muted
                // in a group must take the message box away now, not at the
                // next open.
                apply_send_rights(inner, scope_send_rights(inner, &chat), false);
                // Second-device draft: apply only when the composer is not
                // dirty *and* this conversation is the chat itself. A
                // discussion thread and a forum topic each have their own
                // draft; `chat.draft` is neither, and applied to a scoped
                // composer it would be saved and sent under that scope.
                if current_topic(inner).is_none() {
                    apply_draft_to_ui(inner, chat.draft.as_ref(), true);
                }
            }
        }
        SemanticEvent::HistoryChanged {
            chat_id: source_chat_id,
            change: HistoryChange::Edited(source_message_id),
        } if is_discussion_source(inner, source_chat_id, source_message_id) => {
            if let Some(source) = inner
                .session
                .cached_message(source_chat_id, source_message_id)
            {
                if let Some(discussion) = inner.discussion.borrow_mut().as_mut() {
                    discussion.reply_info = source.reply_info;
                }
                if let Some(chat) = inner.session.store.chat(chat_id) {
                    sync_conversation_header(inner, &chat);
                }
            }
        }
        SemanticEvent::HistoryChanged {
            chat_id: source_chat_id,
            change: HistoryChange::Deleted(ids),
        } if ids
            .iter()
            .any(|id| is_discussion_source(inner, source_chat_id, *id)) =>
        {
            close_view(inner);
            inner
                .announcer
                .announce(Class::Urgent, &t!("chat-view-discussion-source-deleted"));
        }
        _ => {}
    }
}

fn is_discussion_source(inner: &Rc<Inner>, chat_id: ChatId, message_id: MessageId) -> bool {
    inner
        .discussion
        .borrow()
        .as_ref()
        .is_some_and(|discussion| {
            discussion.source_chat_id == chat_id && discussion.source_message_id == message_id
        })
}

/// Whether a live message belongs to what is on screen.
///
/// Asked against `current_topic`, which covers both scopes: a forum's
/// `updateNewMessage` arrives for every topic in the chat, so checking only
/// the discussion scope would append other topics' messages to the one being
/// read.
fn message_belongs_to_scope(inner: &Rc<Inner>, message: &Message) -> bool {
    match current_topic(inner) {
        Some(topic) => message.topic == Some(topic),
        None => true,
    }
}

fn on_new_message(inner: &Rc<Inner>, id: MessageId) {
    let chat_id = inner.chat_id.get();
    let Some(message) = inner.session.cached_message(chat_id, id) else {
        return;
    };
    if !message_belongs_to_scope(inner, &message) {
        return;
    }
    // The topic's newest message moves whether or not the history shows it
    // yet: it is what the loader measures "caught up" against.
    if let Some(scope) = inner.forum_topic.borrow().as_ref() {
        if scope.last_message_id.get().is_none_or(|newest| id > newest) {
            scope.last_message_id.set(Some(id));
        }
    }
    let is_own = message.is_outgoing;
    let newest_loaded = inner.loader.borrow().window.newest_loaded();
    let arrival = tg_core::history::live_arrival(&message, newest_loaded, is_at_bottom(inner));

    // Incoming cue for the chat on screen, skipped for muted chats and while
    // the window is in the background.
    if !is_own && view_window_is_active(inner) {
        let muted = inner
            .session
            .store
            .chat(chat_id)
            .is_some_and(|c| c.is_muted);
        if !muted {
            inner.sounds.play(Effect::Received);
        }
    }

    let follow = match arrival {
        LiveArrival::JumpToPresent => {
            jump_to_present(inner, id);
            return;
        }
        LiveArrival::CountBelow => {
            let n = inner.unseen_below.get() + 1;
            inner.unseen_below.set(n);
            let text = t!("chat-view-new-below", count = n);
            inner.announcer.announce(Class::NewBelow, &text);
            return;
        }
        LiveArrival::Insert { follow } => follow,
    };

    let sender = inner.session.store.sender_name(&message);
    let summary = tg_summary::content_summary(&message.content);
    let pushed = inner.loader.borrow_mut().window.push_live(message);
    if pushed {
        if let Some(discussion) = inner.discussion.borrow_mut().as_mut() {
            if let Some(reply_info) = discussion.reply_info.as_mut() {
                reply_info.reply_count += 1;
                reply_info.last_message_id = id;
            }
        }
        if let Some(chat) = inner.session.store.chat(chat_id) {
            sync_conversation_header(inner, &chat);
        }
        // At the window cap the new row costs the oldest one, above the
        // reader: holding the row that was newest keeps what is on screen
        // where it was. Following the message scrolls to the bottom anyway.
        reconcile(
            inner,
            if follow {
                ScrollAnchor::Free
            } else {
                ScrollAnchor::NewestShown
            },
        );
        if follow {
            scroll_to_bottom(inner);
        }
        if !is_own {
            let text = if sender.is_empty() {
                summary
            } else {
                t!("chat-view-incoming", sender = sender, summary = summary)
            };
            inner.announcer.announce(Class::Incoming, &text);
        }
        schedule_read_scan(inner);
    }
}

fn on_deleted(inner: &Rc<Inner>, ids: &[MessageId]) {
    // The selection must never outlive the messages it names.
    inner.selection.borrow_mut().remove_deleted(ids);

    // Focus restoration rule: move focus to
    // the adjacent row and announce; never let focus fall to the window.
    let focused_key = current_focus_key(inner);
    let focused_deleted = focused_key
        .as_deref()
        .and_then(parse_message_key)
        .is_some_and(|id| ids.contains(&id));
    let focus_index = focused_key
        .as_ref()
        .and_then(|k| inner.keys.borrow().iter().position(|key| key == k));

    // Deleting the reply target flips the composer header off. Deleting the
    // message being edited ends the edit as Escape would: its draft is back
    // in the box, so the box no longer shows text that would be saved over
    // it. What that means is said once focus has settled (`edit_ended`).
    let dropped = inner.composer.borrow_mut().drop_deleted_target(ids);
    let edit_ended = dropped == Some(DroppedHeader::Edit);
    match dropped {
        None => {}
        Some(DroppedHeader::Reply) => sync_header_ui(inner),
        Some(DroppedHeader::Edit) => {
            sync_header_ui(inner);
            sync_composer_text(inner);
        }
    }

    let removed_comments = if inner.discussion.borrow().is_some() {
        let loader = inner.loader.borrow();
        ids.iter().filter(|id| loader.window.contains(**id)).count() as i64
    } else {
        0
    };
    let removed = inner.loader.borrow_mut().window.remove_messages(ids);
    if !removed {
        if edit_ended {
            say_edit_target_deleted(inner);
        }
        return;
    }
    if ids.contains(&inner.reaction_message_id.get()) {
        clear_reaction_list(inner);
        clear_bot_list(inner);
    }
    reconcile(inner, ScrollAnchor::Free);
    if removed_comments > 0 {
        if let Some(discussion) = inner.discussion.borrow_mut().as_mut() {
            if let Some(reply_info) = discussion.reply_info.as_mut() {
                reply_info.reply_count = reply_info.reply_count.saturating_sub(removed_comments);
            }
        }
        if let Some(chat) = inner.session.store.chat(inner.chat_id.get()) {
            sync_conversation_header(inner, &chat);
        }
    }
    if focused_deleted {
        let keys = inner.keys.borrow();
        let target = focus_index.unwrap_or(0).min(keys.len().saturating_sub(1));
        drop(keys);
        if let Some(row) = inner.list.row_at_index(target as i32) {
            row.grab_focus();
        } else {
            focus_composer_place(inner);
        }
        // The edit's own announcement says the message was deleted too.
        if !edit_ended {
            inner
                .announcer
                .announce(Class::Urgent, &t!("chat-view-message-deleted"));
        }
    }
    if edit_ended {
        say_edit_target_deleted(inner);
    }
}

/// The message being edited was deleted and the edit has ended. Said
/// whatever has focus — while editing, focus is in the box, not on the row —
/// and assertively: the next Enter now sends a new message rather than the
/// edit the user believes they are writing. Then the draft the box holds
/// again: a newer one from another device, applied and announced by
/// [`apply_draft_after_edit`], or else the one the edit set aside. The
/// assertive one first and the polite one after, so the second waits rather
/// than interrupting it; both after focus has moved, since speaking a newly
/// focused row interrupts what came before.
fn say_edit_target_deleted(inner: &Rc<Inner>) {
    inner
        .announcer
        .announce(Class::Urgent, &t!("chat-view-edit-target-deleted"));
    if !apply_draft_after_edit(inner) {
        let restored = inner.composer.borrow().draft();
        if let Some(draft) = restored {
            inner.announcer.announce(
                Class::Info,
                &tg_summary::draft_restored_announcement(&draft),
            );
        }
    }
}

async fn on_edited(inner: &Rc<Inner>, id: MessageId) {
    let chat_id = inner.chat_id.get();
    if !inner.loader.borrow().window.contains(id) {
        return;
    }
    let message = match inner.session.cached_message(chat_id, id) {
        Some(m) => Some(m),
        None => inner.session.get_message(chat_id, id).await.ok(),
    };
    if inner.chat_id.get() != chat_id {
        return;
    }
    if let Some(message) = message {
        if inner.loader.borrow_mut().window.update_message(message) {
            reconcile(inner, ScrollAnchor::Free);
            refresh_visible_reactions(inner, id);
            // A bot answering by editing its own message is the common case,
            // not an edge case: the menu has to follow it.
            refresh_visible_bot_items(inner, id);
        }
    }
}

// ---------------------------------------------------------------------------
// Row rendering & reconciliation
// ---------------------------------------------------------------------------

fn row_key(row: &Row) -> String {
    match row {
        Row::Message(e) => format!("m:{}", e.message.id),
        Row::DateSeparator(day) => format!("d:{day}"),
        Row::UnreadDivider => "u".to_owned(),
    }
}

fn sync_empty_discussion(inner: &Rc<Inner>) {
    let empty = inner.discussion.borrow().is_some() && inner.loader.borrow().window.is_empty();
    inner.empty_discussion_label.set_visible(empty);
}

/// The history row rendering a message, by id. `None` for id 0 and for a
/// message that is not in the rendered window.
fn row_for_message(inner: &Rc<Inner>, message_id: MessageId) -> Option<gtk::Widget> {
    if message_id == 0 {
        return None;
    }
    let key = format!("m:{message_id}");
    let index = inner.keys.borrow().iter().position(|item| item == &key)?;
    inner
        .list
        .row_at_index(index as i32)
        .map(|row| row.upcast())
}

fn parse_message_key(key: &str) -> Option<MessageId> {
    key.strip_prefix("m:").and_then(|s| s.parse().ok())
}

/// Computes everything `populate_row` installs. Keeping this separate makes
/// the reconciliation decision exact: if this value is unchanged, neither
/// the sighted presentation nor the accessible name can have changed.
fn row_render_state(
    inner: &Rc<Inner>,
    row: &Row,
    chat: ChatRowContext,
    now: i64,
) -> RowRenderState {
    match row {
        Row::DateSeparator(day) => {
            RowRenderState::Date(tg_summary::date_separator_label(*day, now))
        }
        Row::UnreadDivider => RowRenderState::Unread,
        Row::Message(entry) => {
            // The file as TDLib last described it: the message was read
            // before a download began, and `updateFile` keeps only the store
            // current.
            let live = live_media(inner, &entry.message);
            let msg = live.as_ref().unwrap_or(&entry.message);
            let facts = message_facts(inner, msg, chat, entry.is_first);
            let reply_line = msg.reply_to.as_ref().map(|_| {
                if facts.reply_sender.is_empty() {
                    t!("chat-view-bubble-reply")
                } else if facts.reply_preview.is_empty() {
                    t!(
                        "chat-view-bubble-reply-to",
                        name = facts.reply_sender.as_str()
                    )
                } else {
                    t!(
                        "chat-view-bubble-reply-to-preview",
                        name = facts.reply_sender.as_str(),
                        preview = facts.reply_preview.as_str()
                    )
                }
            });
            let body = tg_summary::content_summary(&msg.content);
            let time = tg_summary::bubble_time(msg.date, msg.edit_date > 0);
            let delivery = match &msg.sending_state {
                SendingState::Pending => Delivery::Sending,
                SendingState::Failed { can_retry, .. } => Delivery::Failed(
                    tg_summary::failed_send_footer(&inner.prefs.keymap(), *can_retry),
                ),
                SendingState::Sent if msg.is_outgoing && !msg.is_channel_post => {
                    if facts.is_read_by_recipient {
                        Delivery::Seen
                    } else {
                        Delivery::Sent
                    }
                }
                SendingState::Sent => Delivery::None,
            };
            let sender_color = msg
                .sender_user_id
                .map(tg_core::appearance::peer_color)
                .or(msg
                    .sender_chat_id
                    .map(tg_core::appearance::peer_color_of_chat_id))
                .unwrap_or(0);
            let checked = {
                let selection = inner.selection.borrow();
                selection.is_active().then(|| selection.contains(msg.id))
            };
            let comments = (msg.is_channel_post)
                .then_some(msg.reply_info.as_ref())
                .flatten()
                .map(|info| tg_summary::comments_label(info.reply_count));
            let narration = tg_summary::message_row_label(msg, &facts, now);
            RowRenderState::Message(MessageRenderState {
                sender_name: facts.sender_name,
                sender_color,
                reply_line,
                body,
                content_icon: content_icon(&msg.content),
                time,
                delivery,
                comments,
                outgoing: msg.is_outgoing,
                service: msg.is_service || matches!(msg.content, MessageContent::Service(_)),
                continued: !entry.is_first,
                checked,
                narration,
                download: msg
                    .content
                    .media()
                    .and_then(|(_, file)| file.download_progress())
                    .map(|progress| progress.percent()),
            })
        }
    }
}

/// A copy of `message` with its media file replaced by the store's, when
/// the store holds a newer state of it.
fn live_media(inner: &Rc<Inner>, message: &Message) -> Option<Message> {
    let (_, file) = message.content.media()?;
    let current = inner.session.store.file(file.id)?;
    if current == *file {
        return None;
    }
    let mut live = message.clone();
    if let Some(slot) = live.content.media_file_mut() {
        *slot = current;
    }
    Some(live)
}

/// Follows one file's download, keeping the rows of the messages carrying
/// it current, until TDLib stops downloading it. Subscribed before the
/// request that starts the download, so its first progress is not missed.
fn watch_download(inner: &Rc<Inner>, file_id: tg_core::types::FileId) {
    if file_id == 0 || !inner.watched_downloads.borrow_mut().insert(file_id) {
        return;
    }
    let mut events = inner
        .session
        .subscribe(tg_core::events::EventFilter::File(file_id));
    let weak = Rc::downgrade(inner);
    glib::spawn_future_local(async move {
        // A row that starts its watch has already read the store: a change
        // between that read and the subscription came as no event, and a
        // download that ended there would leave the row saying it is still
        // under way. Brought up to the store once, now that changes arrive.
        if let Some(inner) = weak.upgrade() {
            refresh_download_rows(&inner, file_id);
        }
        let mut started = false;
        loop {
            // Until it begins, a download is waited for only so long: one
            // asked for and then not made (a save dialog cancelled, a file
            // already on disk) must not keep its subscription for good.
            let event = if started {
                events.recv().await
            } else {
                match glib::future_with_timeout(DOWNLOAD_START_WAIT, events.recv()).await {
                    Ok(event) => event,
                    // A download TDLib has queued may begin late: it is
                    // waited for while TDLib still calls it under way, and
                    // given up only when nothing is downloading it.
                    Err(_) => {
                        let Some(inner) = weak.upgrade() else {
                            return;
                        };
                        let queued = inner
                            .session
                            .store
                            .file(file_id)
                            .is_some_and(|file| file.download_progress().is_some());
                        if !queued {
                            break;
                        }
                        started = true;
                        continue;
                    }
                }
            };
            if event.is_none() {
                break;
            }
            let Some(inner) = weak.upgrade() else {
                return;
            };
            refresh_download_rows(&inner, file_id);
            let active = inner
                .session
                .store
                .file(file_id)
                .is_some_and(|file| file.download_progress().is_some());
            // A download asked for but not yet begun has no progress yet;
            // one that had and has none now is finished, paused or failed.
            if active {
                started = true;
            } else if started
                || inner
                    .session
                    .store
                    .file(file_id)
                    .is_some_and(|file| file.is_downloading_completed)
            {
                inner.watched_downloads.borrow_mut().remove(&file_id);
                return;
            }
        }
        if let Some(inner) = weak.upgrade() {
            inner.watched_downloads.borrow_mut().remove(&file_id);
        }
    });
}

/// How long `watch_download` waits for a download to begin.
const DOWNLOAD_START_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether opening or playing `file` downloads it first: it is not on disk,
/// or TDLib's path no longer names a file there.
fn needs_download(file: &tg_core::types::FileRef) -> bool {
    file.ready_path()
        .is_none_or(|path| !std::path::Path::new(path).exists())
}

/// Redraws the rows whose message carries `file_id` against the store's
/// copy of the file. A row whose download only moved on is updated in
/// place: its name and its progress bar, never a new bar, so the screen
/// reader's own pacing of progress announcements holds.
fn refresh_download_rows(inner: &Rc<Inner>, file_id: tg_core::types::FileId) {
    let rows: Vec<(usize, Row)> = {
        let loader = inner.loader.borrow();
        loader
            .window
            .rows()
            .iter()
            .enumerate()
            .filter(|(_, row)| match row {
                Row::Message(entry) => entry
                    .message
                    .content
                    .media()
                    .is_some_and(|(_, file)| file.id == file_id),
                _ => false,
            })
            .map(|(index, row)| (index, row.clone()))
            .collect()
    };
    if rows.is_empty() {
        return;
    }
    // A download that has ended is written into the history's own copy of
    // the message, so later redraws read it from there and stop asking the
    // store for a state the message no longer lacks.
    if let Some(file) = inner
        .session
        .store
        .file(file_id)
        .filter(|file| file.download_progress().is_none())
    {
        let mut loader = inner.loader.borrow_mut();
        for (_, row) in &rows {
            if let Row::Message(entry) = row {
                let mut message = entry.message.clone();
                if let Some(slot) = message.content.media_file_mut() {
                    *slot = file.clone();
                }
                loader.window.update_message(message);
            }
        }
    }
    let chat = ChatRowContext::read(inner);
    let now = now_unix();
    for (_, row) in rows {
        let key = row_key(&row);
        let Some(index) = inner.keys.borrow().iter().position(|k| *k == key) else {
            continue;
        };
        let Some(widget_row) = inner.list.row_at_index(index as i32) else {
            continue;
        };
        let state = row_render_state(inner, &row, chat, now);
        let previous = inner.rendered_rows.borrow().rows.get(&key).cloned();
        if previous.as_ref() == Some(&state) {
            continue;
        }
        if !previous
            .as_ref()
            .is_some_and(|previous| update_download_in_place(&widget_row, previous, &state))
        {
            populate_row(inner, &widget_row, &row, &state);
        }
        inner.rendered_rows.borrow_mut().record(&key, state);
    }
}

/// Applies a download's progress to a drawn row without rebuilding it, when
/// that is all that changed. `false` when the row needs drawing again.
fn update_download_in_place(
    widget_row: &gtk::ListBoxRow,
    previous: &RowRenderState,
    next: &RowRenderState,
) -> bool {
    let (RowRenderState::Message(previous), RowRenderState::Message(next)) = (previous, next)
    else {
        return false;
    };
    let (Some(_), Some(percent)) = (previous.download, next.download) else {
        return false;
    };
    let same_otherwise = MessageRenderState {
        narration: next.narration.clone(),
        download: next.download,
        ..previous.clone()
    } == *next;
    if !same_otherwise {
        return false;
    }
    let Some(bar) = widget_row
        .child()
        .and_then(|child| child.last_child())
        .and_downcast::<gtk::ProgressBar>()
    else {
        return false;
    };
    set_download_bar(&bar, percent);
    widget_row.update_property(&[gtk::accessible::Property::Label(&next.narration)]);
    true
}

/// A download's bar: the fraction where the size is known, a pulse where it
/// is not.
fn set_download_bar(bar: &gtk::ProgressBar, percent: Option<u8>) {
    match percent {
        Some(percent) => bar.set_fraction(f64::from(percent) / 100.0),
        None => bar.pulse(),
    }
}

/// Which already-shown row reconciliation has to keep still.
///
/// A page arriving at one edge of the window moves everything at the other
/// edge. Older rows are inserted above what is on screen; a newer page that
/// fills the window cap has the same number of rows trimmed from above it
/// instead (`HistoryWindow::trim`). Either way the history slides under the
/// reader unless the offset is corrected afterwards, because GTK's list has
/// no mode that keeps the visible rows in place while others are added or
/// removed around them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScrollAnchor {
    /// Nothing above the viewport moved.
    Free,
    /// Hold the oldest row that was already shown: an older page is landing
    /// above it.
    OldestShown,
    /// Hold the newest row that was already shown: a newer page is landing
    /// below it, and may cost rows above it.
    NewestShown,
}

/// The vertical offset of a rendered row inside the history list, or `None`
/// when that key is not on screen or has not been allocated yet.
fn row_offset(inner: &Rc<Inner>, key: &str) -> Option<f64> {
    let index = inner.keys.borrow().iter().position(|k| k == key)?;
    let row = inner.list.row_at_index(index as i32)?;
    row.compute_bounds(&inner.list).map(|b| f64::from(b.y()))
}

/// Key-based reconciliation of the ListBox against the history window.
/// Focus and scroll position survive; `anchor` names the row whose position
/// is restored after allocation.
fn reconcile(inner: &Rc<Inner>, anchor: ScrollAnchor) {
    let loader = inner.loader.borrow();
    let chat = ChatRowContext::read(inner);
    let now = now_unix();
    let desired: Vec<(String, &Row, RowRenderState)> = loader
        .window
        .rows()
        .iter()
        .map(|row| (row_key(row), row, row_render_state(inner, row, chat, now)))
        .collect();

    // Captured before the ListBox is touched: where the anchor row sits now
    // is the only thing the correction below has to reproduce.
    let anchor_key = match anchor {
        ScrollAnchor::Free => None,
        ScrollAnchor::OldestShown => inner.keys.borrow().first().cloned(),
        ScrollAnchor::NewestShown => inner.keys.borrow().last().cloned(),
    };
    let anchor_before = anchor_key
        .as_ref()
        .and_then(|key| row_offset(inner, key))
        .zip(anchor_key);

    let mut keys = inner.keys.borrow_mut();
    // Pass 1: remove rows that disappeared.
    let desired_set: HashSet<&str> = desired.iter().map(|(key, _, _)| key.as_str()).collect();
    let mut i = 0;
    while i < keys.len() {
        if !desired_set.contains(keys[i].as_str()) {
            if let Some(row) = inner.list.row_at_index(i as i32) {
                inner.list.remove(&row);
            }
            keys.remove(i);
        } else {
            i += 1;
        }
    }
    inner.rendered_rows.borrow_mut().retain(&desired_set);
    drop(desired_set);

    // Pass 2: walk desired order; insert new rows and update only rows whose
    // actual visual/a11y output changed. The render states are *moved* into
    // the cache — every one of them owns the row's narration string, and the
    // window is up to 200 rows wide.
    let desired_len = desired.len();
    for (index, (key, row, state)) in desired.into_iter().enumerate() {
        let present = keys.get(index).is_some_and(|k| *k == key);
        if present {
            let needs_render = inner.rendered_rows.borrow().needs_render(&key, &state);
            if needs_render {
                if let Some(widget_row) = inner.list.row_at_index(index as i32) {
                    let previous = inner.rendered_rows.borrow().rows.get(&key).cloned();
                    let in_place = previous.as_ref().is_some_and(|previous| {
                        update_download_in_place(&widget_row, previous, &state)
                    });
                    if !in_place {
                        populate_row(inner, &widget_row, row, &state);
                    }
                    inner.rendered_rows.borrow_mut().record(&key, state);
                }
            }
        } else {
            let widget_row = build_row(inner, row, &state);
            inner.list.insert(&widget_row, index as i32);
            inner.rendered_rows.borrow_mut().record(&key, state);
            keys.insert(index, key);
        }
    }
    // Pass 3: drop any trailing extras (duplicate keys shifted down).
    while keys.len() > desired_len {
        let index = keys.len() - 1;
        if let Some(row) = inner.list.row_at_index(index as i32) {
            inner.list.remove(&row);
        }
        keys.pop();
    }
    drop(keys);
    drop(loader);
    sync_empty_discussion(inner);

    if let Some((before, key)) = anchor_before {
        // Restore the anchor after GTK re-allocates, in the same frame
        // batch, so AT does not observe an intermediate position. Following
        // the row rather than the adjustment's own bounds is what makes this
        // work in both directions: a page that adds fifty rows and trims
        // fifty leaves `upper` where it was while moving everything on
        // screen by fifty rows' worth of height.
        let inner = Rc::clone(inner);
        glib::idle_add_local_once(move || {
            let Some(after) = row_offset(&inner, &key) else {
                return;
            };
            let vadj = inner.scroller.vadjustment();
            let limit = (vadj.upper() - vadj.page_size()).max(0.0);
            vadj.set_value((vadj.value() + after - before).clamp(0.0, limit));
        });
    }
}

fn build_row(inner: &Rc<Inner>, row: &Row, state: &RowRenderState) -> gtk::ListBoxRow {
    // In selection mode a message row *is* a check box as far as assistive
    // technology is concerned, so Orca announces "checked"/"not checked"
    // without the label having to spell it out. The accessible role is fixed
    // at construction, which is why entering or leaving selection mode
    // rebuilds the rows instead of patching them.
    let selecting = matches!(state, RowRenderState::Message(state) if state.checked.is_some());
    let widget_row = if selecting {
        gtk::ListBoxRow::builder()
            .accessible_role(gtk::AccessibleRole::Checkbox)
            .build()
    } else {
        gtk::ListBoxRow::new()
    };
    widget_row.set_widget_name(&row_key(row));
    if let Some(id) = row.message_id() {
        let weak = Rc::downgrade(inner);
        watch_row_focus(&widget_row, move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.history_cursor.set(id);
            }
        });
    }
    populate_row(inner, &widget_row, row, state);
    widget_row
}

/// Calls `on_focus` whenever `row` takes keyboard focus, however it got
/// there: arrows, a jump, a click.
fn watch_row_focus(row: &gtk::ListBoxRow, on_focus: impl Fn(&gtk::ListBoxRow) + 'static) {
    row.connect_has_focus_notify(move |row| {
        if row.has_focus() {
            on_focus(row);
        }
    });
}

/// The history row focus goes to when it comes back into the history from
/// somewhere else: the row it is on now, if it is still there; otherwise the
/// message the reader was last on, or where opening the chat put focus
/// (`HistoryWindow::return_index`). `None` only for an empty history.
///
/// Never the list's own choice: GTK clears its focus child as soon as focus
/// leaves it, and with no selection that choice is the first of up to two
/// hundred rows.
fn history_return_row(inner: &Inner) -> Option<gtk::Widget> {
    if let Some(row) = inner.list.focus_child() {
        return Some(row);
    }
    let remembered = Some(inner.history_cursor.get()).filter(|id| *id != 0);
    let index = inner.loader.borrow().window.return_index(remembered)?;
    inner.list.row_at_index(index as i32).map(Cast::upcast)
}

/// Puts focus back into the history, on [`history_return_row`]; on the list
/// itself only when it has no row at all.
fn focus_history(inner: &Inner) {
    match history_return_row(inner) {
        Some(row) => {
            row.grab_focus();
        }
        None => {
            focus::focus_list(&inner.list);
        }
    }
}

/// Writes the open conversation's times again after the clock changed: every
/// message row, and the header's last-seen time and scheduled video chat.
fn redraw_times(inner: &Rc<Inner>) {
    let Some(chat) = inner.session.store.chat(inner.chat_id.get()) else {
        return;
    };
    reconcile(inner, ScrollAnchor::Free);
    sync_conversation_header(inner, &chat);
}

/// Rebuilds every row from scratch, preserving the focused row. Used when a
/// construction-time property (the accessible role) has to change.
fn rebuild_rows(inner: &Rc<Inner>) {
    let focused = current_focus_key(inner);
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    inner.keys.borrow_mut().clear();
    inner.rendered_rows.borrow_mut().clear();
    reconcile(inner, ScrollAnchor::Free);
    if let Some(key) = focused {
        let index = inner.keys.borrow().iter().position(|k| *k == key);
        if let Some(row) = index.and_then(|i| inner.list.row_at_index(i as i32)) {
            row.grab_focus();
        }
    }
}

fn populate_row(
    inner: &Rc<Inner>,
    widget_row: &gtk::ListBoxRow,
    row: &Row,
    state: &RowRenderState,
) {
    match (row, state) {
        (Row::DateSeparator(_), RowRenderState::Date(text)) => render_date_row(widget_row, text),
        (Row::UnreadDivider, RowRenderState::Unread) => render_unread_row(widget_row),
        (Row::Message(entry), RowRenderState::Message(state)) => {
            // A download begun elsewhere (another window, another view of
            // this chat) is followed from the moment its row shows it.
            if state.download.is_some() {
                if let Some((_, file)) = entry.message.content.media() {
                    watch_download(inner, file.id);
                }
            }
            let description = if state.comments.is_some() {
                tg_summary::comments_hint(&inner.prefs.keymap())
            } else {
                String::new()
            };
            if let Some(comments_label) = render_message_row(widget_row, state, &description) {
                // Mouse users get the familiar comments target, while the
                // row remains the sole accessible/focusable node. Keyboard
                // users press C or choose Open comments from its actions.
                let message = entry.message.clone();
                let click = gtk::GestureClick::new();
                click.set_propagation_phase(gtk::PropagationPhase::Capture);
                click.connect_pressed(clone!(
                    #[weak]
                    inner,
                    move |gesture, _, _, _| {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                        open_comments(&inner, &message);
                    }
                ));
                comments_label.add_controller(click);
            }
        }
        _ => unreachable!("row render state must match its history row"),
    }
}

fn render_date_row(widget_row: &gtk::ListBoxRow, text: &str) {
    let label = gtk::Label::builder()
        .label(text)
        .css_classes(["date-pill"])
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    widget_row.set_child(Some(&label));
    widget_row.set_activatable(false);
    widget_row.update_property(&[gtk::accessible::Property::Label(text)]);
}

fn render_unread_row(widget_row: &gtk::ListBoxRow) {
    let text = t!("chat-view-unread-divider");
    let label = gtk::Label::builder()
        .label(text.as_str())
        .css_classes(["unread-divider"])
        .hexpand(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    widget_row.set_child(Some(&label));
    widget_row.set_activatable(false);
    widget_row.update_property(&[gtk::accessible::Property::Label(&text)]);
}

/// Fills a history row with one message: its narration as the row's name and
/// `description` as its description, and a bubble for the eye. Returns the
/// comments link, when the message has one, for the caller to make clickable.
fn render_message_row(
    widget_row: &gtk::ListBoxRow,
    state: &MessageRenderState,
    description: &str,
) -> Option<gtk::Label> {
    // The row is ONE accessible item (its label is the narration);
    // every label inside is presentation-only so Orca never reads the
    // visual text a second time. What follows is the bubble: where it
    // sits, its colour and its corners are paint, decided by CSS.
    // The bubble is decoration all the way down — the row carries the
    // narration and the check state — so the container is Presentation too
    // and no unnamed panels hang under the row.
    let vbox = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .css_classes(["bubble"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    vbox.add_css_class(if state.service {
        "service"
    } else if state.outgoing {
        "outgoing"
    } else {
        "incoming"
    });
    if state.continued {
        vbox.add_css_class("continued");
    }
    if state.service {
        vbox.set_halign(gtk::Align::Center);
    } else if state.outgoing {
        vbox.set_halign(gtk::Align::End);
        vbox.set_margin_start(48);
    } else {
        vbox.set_halign(gtk::Align::Start);
        vbox.set_margin_end(48);
    }

    if !state.sender_name.is_empty() {
        let sender = gtk::Label::builder()
            .label(&state.sender_name)
            .halign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["sender", style::peer_class(state.sender_color)])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        vbox.append(&sender);
    }
    if let Some(reply_line) = &state.reply_line {
        let reply = gtk::Label::builder()
            .label(reply_line)
            .halign(gtk::Align::Fill)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["reply-quote"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        vbox.append(&reply);
    }
    let body = gtk::Label::builder()
        .label(&state.body)
        .halign(if state.service {
            gtk::Align::Center
        } else {
            gtk::Align::Start
        })
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .max_width_chars(64)
        .xalign(if state.service { 0.5 } else { 0.0 })
        .justify(if state.service {
            gtk::Justification::Center
        } else {
            gtk::Justification::Left
        })
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    match state
        .content_icon
        .and_then(|icons| style::decorative_icon(icons, 16))
    {
        Some(icon) => {
            icon.add_css_class("content-icon");
            icon.set_valign(gtk::Align::Start);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.append(&icon);
            line.append(&body);
            vbox.append(&line);
        }
        None => vbox.append(&body),
    }

    if !state.service {
        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        footer.set_halign(gtk::Align::End);
        footer.append(&style::visual_label(&state.time, &["meta"]));
        match &state.delivery {
            Delivery::None => {}
            Delivery::Sending => {
                footer.append(&style::visual_label(
                    &t!("chat-view-bubble-sending"),
                    &["delivery"],
                ));
            }
            Delivery::Sent => {
                footer.append(&style::visual_label(
                    tg_summary::delivery_mark(false),
                    &["delivery"],
                ));
            }
            Delivery::Seen => {
                footer.append(&style::visual_label(
                    tg_summary::delivery_mark(true),
                    &["delivery", "seen"],
                ));
            }
            Delivery::Failed(text) => {
                let failed = style::visual_label(text, &["send-failed"]);
                failed.set_wrap(true);
                failed.set_xalign(1.0);
                footer.append(&failed);
            }
        }
        vbox.append(&footer);
    }

    let comments_label = state.comments.as_ref().map(|comments| {
        let label = gtk::Label::builder()
            .label(comments)
            .halign(gtk::Align::Fill)
            .xalign(0.0)
            .css_classes(["link", "comments-link"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        vbox.append(&label);
        label
    });

    if let Some(checked) = state.checked {
        // Visual affordance only — the row itself carries the check
        // box semantics, so the button must stay out of the focus
        // chain and out of the accessibility tree.
        let check = gtk::CheckButton::builder()
            .active(checked)
            .can_focus(false)
            .can_target(false)
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let hbox = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        hbox.append(&check);
        vbox.set_hexpand(true);
        hbox.append(&vbox);
        set_row_content(widget_row, &hbox, state.download);
        widget_row.add_css_class("selecting");
        if checked {
            widget_row.add_css_class("checked");
        } else {
            widget_row.remove_css_class("checked");
        }
        widget_row.update_state(&[gtk::accessible::State::Checked(if checked {
            gtk::AccessibleTristate::True
        } else {
            gtk::AccessibleTristate::False
        })]);
    } else {
        set_row_content(widget_row, &vbox, state.download);
        widget_row.remove_css_class("selecting");
        widget_row.remove_css_class("checked");
    }
    widget_row.set_activatable(true);
    widget_row.update_property(&[
        gtk::accessible::Property::Label(&state.narration),
        gtk::accessible::Property::Description(description),
    ]);
    comments_label
}

/// Puts the bubble in the row, with a download's progress bar under it while
/// one is under way. The bubble stays decoration; the bar is a real progress
/// bar, the one node under the row, because a list item holding one is what
/// tells the screen reader to report the download by the bar's value at its
/// own pace rather than read the row again each time its name changes.
fn set_row_content(
    widget_row: &gtk::ListBoxRow,
    bubble: &impl IsA<gtk::Widget>,
    download: Option<Option<u8>>,
) {
    let Some(percent) = download else {
        widget_row.set_child(Some(bubble));
        return;
    };
    let bar = gtk::ProgressBar::builder()
        .css_classes(["download-progress"])
        .margin_start(12)
        .margin_end(12)
        .margin_bottom(4)
        .build();
    bar.update_property(&[gtk::accessible::Property::Label(&t!(
        "content-download-bar"
    ))]);
    set_download_bar(&bar, percent);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 2);
    column.append(bubble);
    column.append(&bar);
    widget_row.set_child(Some(&column));
}

/// The field a channel the reader cannot post in shows in the message box's
/// place, for the accessibility fixture.
pub(crate) fn accessibility_fixture_restriction() -> gtk::Entry {
    let field = restriction_field();
    field.set_text(&tg_summary::send_restriction_reason(
        SendRestriction::ChannelReadOnly,
    ));
    field.set_visible(true);
    field
}

/// Message rows for the accessibility fixture, built by the same code as the
/// real history: an incoming message from a named sender, an outgoing one
/// the other side has read, and a channel post with comments.
pub(crate) fn accessibility_fixture_history(list: &gtk::ListBox, comments_hint: &str) {
    let base = MessageRenderState {
        sender_name: String::new(),
        sender_color: 0,
        reply_line: None,
        body: String::new(),
        content_icon: None,
        time: "10:15".to_owned(),
        delivery: Delivery::None,
        comments: None,
        outgoing: false,
        service: false,
        continued: false,
        checked: None,
        narration: String::new(),
        download: None,
    };
    let messages = [
        MessageRenderState {
            sender_name: "Alice".to_owned(),
            sender_color: 5,
            body: "This is a short message".to_owned(),
            narration: "Alice, 10:15, This is a short message".to_owned(),
            ..base.clone()
        },
        MessageRenderState {
            reply_line: Some("↳ Alice: This is a short message".to_owned()),
            body: "A long message can be opened in the read-only message text dialog".to_owned(),
            time: "10:16".to_owned(),
            delivery: Delivery::Seen,
            outgoing: true,
            narration: "You, 10:16, A long message can be opened in the read-only message text \
                        dialog"
                .to_owned(),
            ..base.clone()
        },
        MessageRenderState {
            body: "Release notes".to_owned(),
            content_icon: content_icon(&MessageContent::Document {
                caption: String::new(),
                file: Default::default(),
                file_name: String::new(),
            }),
            time: "10:17".to_owned(),
            comments: Some("Leave a comment".to_owned()),
            narration: "News Channel, 10:17, Release notes, Leave a comment".to_owned(),
            ..base.clone()
        },
        MessageRenderState {
            body: "Video".to_owned(),
            content_icon: content_icon(&MessageContent::Video {
                caption: String::new(),
                file: Default::default(),
                duration: 0,
                file_name: String::new(),
            }),
            time: "10:18".to_owned(),
            narration: "Bob, Video, Downloading, 40 percent, 4.0 MB of 10.0 MB, 10:18".to_owned(),
            download: Some(Some(40)),
            ..base
        },
    ];
    let date = gtk::ListBoxRow::new();
    render_date_row(&date, "Today");
    list.append(&date);
    for (index, state) in messages.iter().enumerate() {
        if index == 1 {
            let unread = gtk::ListBoxRow::new();
            render_unread_row(&unread);
            list.append(&unread);
        }
        let row = gtk::ListBoxRow::new();
        let description = if state.comments.is_some() {
            comments_hint
        } else {
            ""
        };
        render_message_row(&row, state, description);
        list.append(&row);
    }
}

fn message_facts(
    inner: &Rc<Inner>,
    msg: &Message,
    chat: ChatRowContext,
    is_first: bool,
) -> MessageRowFacts {
    let mut facts = MessageRowFacts::default();
    // Sender spoken/shown only when informative: incoming in groups,
    // first message of a group block.
    if !msg.is_outgoing && chat.is_named_sender_group && is_first {
        facts.sender_name = inner.session.store.sender_name(msg);
    }
    if let Some(reply) = &msg.reply_to {
        let loader = inner.loader.borrow();
        if let Some(target) = loader.window.get_message(reply.message_id) {
            facts.reply_sender = inner.session.store.sender_name(target);
            facts.reply_preview = if reply.quote_text.is_empty() {
                tg_summary::content_summary(&target.content)
            } else {
                reply.quote_text.clone()
            };
        } else if !reply.quote_text.is_empty() {
            facts.reply_preview = reply.quote_text.clone();
        }
    }
    if let Some(origin) = &msg.forward_origin {
        facts.forward_source = inner.session.store.forward_source_name(origin);
    }
    facts.is_read_by_recipient = msg.is_outgoing && msg.id <= chat.last_read_outbox_message_id;
    facts
}

// ---------------------------------------------------------------------------
// Focus-only reaction list
// ---------------------------------------------------------------------------

/// One row of the bot region: something in the focused message that can be
/// activated. The two kinds are kept apart rather than flattened into a
/// closure so the row can be built with the matching accessible role — a
/// button promises Space, a link promises Enter, and GTK holds the app to it.
#[derive(Clone)]
enum BotItem {
    Button(MenuButton),
    Link(MessageLink),
}

fn clear_bot_list(inner: &Rc<Inner>) {
    inner.bot_message_id.set(0);
    inner.bot_items.borrow_mut().clear();
    inner.bot_revealer.set_reveal_child(false);
    while let Some(child) = inner.bot_list.first_child() {
        inner.bot_list.remove(&child);
    }
}

/// Who sent a message, as a search can name them.
fn message_sender(message: &Message) -> Option<tg_core::types::MessageSender> {
    match (message.sender_user_id, message.sender_chat_id) {
        (Some(user_id), _) => Some(tg_core::types::MessageSender::User(user_id)),
        (None, Some(chat_id)) => Some(tg_core::types::MessageSender::Chat(chat_id)),
        (None, None) => None,
    }
}

/// The conversation's pinned messages in the search window.
fn present_pinned_messages(inner: &Rc<Inner>) {
    present_narrowed_search(
        inner,
        Some((
            tg_core::types::SearchNarrowing {
                sender: None,
                pinned: true,
            },
            t!("search-messages-pinned"),
        )),
    );
}

/// The group's or channel's recent actions, when this account may read them.
fn present_recent_actions(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    // Held from the key press, so a second press while the profile is read
    // opens no second window.
    inner.dialog_open.set(true);
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let profile = match inner.session.chat_profile(chat_id).await {
            Ok(profile) => profile,
            Err(error) => {
                inner.dialog_open.set(false);
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-recent-actions-failed", error = error.to_string()),
                );
                return;
            }
        };
        // The user moved to another chat meanwhile: nothing is said about a
        // chat they are no longer in.
        if inner.chat_id.get() != chat_id {
            inner.dialog_open.set(false);
            return;
        }
        if !profile.can_read_event_log {
            inner.dialog_open.set(false);
            inner
                .announcer
                .announce(Class::Info, &t!("chat-view-recent-actions-unavailable"));
            return;
        }
        let closing = Rc::clone(&inner);
        let opening = Rc::downgrade(&inner);
        crate::event_log::present(
            &inner.session,
            &inner.announcer,
            &view_window(&inner),
            chat_id,
            profile.supergroup_id,
            &tg_summary::profile_display_title(&profile),
            Rc::new(move |member_chat| {
                if let Some(inner) = opening.upgrade() {
                    open_chat(&inner, member_chat);
                }
            }),
            Rc::new(move || closing.dialog_open.set(false)),
        );
    });
}

/// Forwards one message to Saved Messages, quoting its author as a forward
/// does, and says where it went.
fn save_to_saved_messages(inner: &Rc<Inner>, message_id: MessageId) {
    let chat_id = inner.chat_id.get();
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let result = match inner.session.saved_messages_chat_id().await {
            Ok(saved) => {
                inner
                    .session
                    .forward_messages(saved, None, chat_id, vec![message_id], false, false)
                    .await
            }
            Err(error) => Err(error),
        };
        match result {
            Ok(1) => inner
                .announcer
                .announce(Class::Info, &t!("chat-view-saved-to-saved")),
            Ok(_) => inner
                .announcer
                .announce(Class::Urgent, &t!("forward-none", count = 1)),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("forward-failed", error = error.to_string()),
            ),
        }
    });
}

/// Sends this account's copy of a message to the same conversation, in the
/// same thread or topic.
fn send_again(inner: &Rc<Inner>, message_id: MessageId) {
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        match inner
            .session
            .forward_messages(chat_id, topic, chat_id, vec![message_id], true, false)
            .await
        {
            Ok(1) => inner
                .announcer
                .announce(Class::Info, &t!("chat-view-sent-again")),
            Ok(_) => inner
                .announcer
                .announce(Class::Urgent, &t!("chat-view-send-again-refused")),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-could-not-send", error = error.to_string()),
            ),
        }
    });
}

/// The message's identifiers and exact times, one per row; `Enter` copies a
/// row's value.
fn present_message_details(inner: &Rc<Inner>, message: &Message) {
    let sender = inner.session.store.sender_name(message);
    let forward_source = message
        .forward_origin
        .as_ref()
        .map(|origin| inner.session.store.forward_source_name(origin));
    let lines =
        tg_summary::message_details(message, Some(sender.as_str()), forward_source.as_deref());
    let parent = view_window(inner);
    let window = gtk::Window::builder()
        .transient_for(&parent)
        .modal(true)
        .title(t!("chat-view-details-title"))
        .default_width(420)
        .default_height(420)
        .build();
    inner.announcer.add_root(&window);
    focus::wire_escape(&window);
    let content = crate::widgets::dialog_content(12);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["boxed-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-details-title")),
        gtk::accessible::Property::Description(&t!("chat-view-details-keys")),
    ]);
    for (label, value) in &lines {
        let text = t!(
            "chat-view-details-line",
            label = label.as_str(),
            value = value.as_str()
        );
        crate::widgets::append_labelled_row(&list, &text, &text, true);
    }
    let values: Vec<String> = lines.into_iter().map(|(_, value)| value).collect();
    let announcer = inner.announcer.clone();
    list.connect_row_activated(move |list, row| {
        let Some(value) = usize::try_from(row.index())
            .ok()
            .and_then(|index| values.get(index))
        else {
            return;
        };
        list.clipboard().set_text(value);
        announcer.announce(Class::Chatter, &t!("common-copied"));
    });
    content.append(&list);
    let buttons = crate::widgets::button_row();
    let close = gtk::Button::with_label(&t!("common-close"));
    crate::widgets::close_on_click(&close, &window);
    buttons.append(&close);
    content.append(&buttons);
    window.set_child(Some(&content));
    window.present();
    focus::focus_list(&list);
}

/// The first web address a message's text links to: the article its Instant
/// View would show.
fn first_web_link(message: &Message) -> Option<String> {
    let text = message.formatted_text()?;
    links::message_links(text)
        .into_iter()
        .find_map(|link| match link.action {
            LinkAction::Open(url) if url.starts_with("https://") || url.starts_with("http://") => {
                Some(url)
            }
            _ => None,
        })
}

/// Everything activatable in a message, menu first: a bot's buttons are what
/// the message is *for*, while its links are incidental to the text.
fn bot_items_of(message: &Message) -> Vec<BotItem> {
    let mut items: Vec<BotItem> = message
        .reply_markup
        .buttons()
        .iter()
        .cloned()
        .map(BotItem::Button)
        .collect();
    items.extend(
        links::message_activatables(message)
            .into_iter()
            .map(BotItem::Link),
    );
    items
}

/// Materializes the bot region for the focused message and returns the row to
/// focus, or `None` when there is nothing to activate — in which case Tab
/// skips the rung entirely, exactly as it does for a message with no
/// reactions.
fn prepare_focused_bot_items(inner: &Rc<Inner>) -> Option<gtk::Widget> {
    let Some(message) = focused_message(inner) else {
        clear_bot_list(inner);
        return None;
    };
    let items = bot_items_of(&message);
    if items.is_empty() {
        clear_bot_list(inner);
        return None;
    }
    inner.bot_message_id.set(message.id);
    populate_bot_list(inner, &items);
    *inner.bot_items.borrow_mut() = items;
    inner.bot_revealer.set_reveal_child(true);
    inner
        .bot_list
        .selected_row()
        .or_else(|| inner.bot_list.row_at_index(0))
        .map(|row| row.upcast())
}

fn populate_bot_list(inner: &Rc<Inner>, items: &[BotItem]) {
    while let Some(child) = inner.bot_list.first_child() {
        inner.bot_list.remove(&child);
    }
    for item in items {
        let (text, role) = match item {
            BotItem::Button(button) => (
                tg_summary::menu_button_label(button),
                gtk::AccessibleRole::Button,
            ),
            BotItem::Link(link) => (
                tg_summary::message_link_label(link),
                gtk::AccessibleRole::Link,
            ),
        };
        // A role cannot change after construction, so the row is built with
        // the one that matches what activating it does.
        crate::widgets::append_compact_row(&inner.bot_list, &text, Some(role), true);
    }
    let first = inner.bot_list.row_at_index(0);
    inner.bot_list.select_row(first.as_ref());
}

/// Runs whatever the focused row promised. Every branch reports its outcome:
/// a bot that answers nothing still has to sound different from a button that
/// did not work.
/// The message the bot region belongs to, re-read from the history window.
///
/// Not the copy captured when the region was built: a bot that answers by
/// editing its own message changes the callback payloads under the user, and
/// pressing a button with the payload from the previous version is exactly
/// what Telegram rejects with `DATA_INVALID` — TDLib groups that error with
/// `MESSAGE_ID_INVALID` and reacts by re-fetching the message
/// (`MessagesManager::on_get_message_error`).
fn current_bot_message(inner: &Rc<Inner>) -> Option<Message> {
    let id = inner.bot_message_id.get();
    if id == 0 {
        return None;
    }
    inner.loader.borrow().window.get_message(id).cloned()
}

/// The bot a message's mini app button belongs to: the message's sender,
/// when that is a bot.
fn mini_app_bot(inner: &Rc<Inner>) -> Option<tg_core::types::UserId> {
    let message = current_bot_message(inner)?;
    // An inline result a person sent belongs to the bot it came through,
    // buttons and all; the sender is only who chose it.
    let owner = message.via_bot_user_id.or(message.sender_user_id)?;
    inner
        .session
        .store
        .user(owner)
        .filter(|user| user.kind == tg_core::types::UserKind::Bot)
        .map(|_| owner)
}

/// What a mini app opened from this conversation goes back to.
fn mini_app_host(inner: &Rc<Inner>) -> crate::web_app::MiniAppHost {
    let links = Rc::downgrade(inner);
    let modal = Rc::downgrade(inner);
    let focus_back = Rc::downgrade(inner);
    crate::web_app::MiniAppHost {
        parent: view_window(inner),
        session: Arc::clone(&inner.session),
        announcer: inner.announcer.clone(),
        open_telegram_link: Rc::new(move |link| {
            if let Some(inner) = links.upgrade() {
                open_url(&inner, &link);
            }
        }),
        set_modal: Rc::new(move |open| {
            if let Some(inner) = modal.upgrade() {
                inner.dialog_open.set(open);
            }
        }),
        restore_focus: Rc::new(move || {
            if let Some(inner) = focus_back.upgrade() {
                if let Some(row) = inner.bot_list.selected_row() {
                    row.grab_focus();
                } else {
                    focus_history(&inner);
                }
            }
        }),
    }
}

fn activate_bot_item(inner: &Rc<Inner>, index: usize) {
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    let message_id = inner.bot_message_id.get();
    // Take the action from the message as it stands now, falling back to the
    // captured list only when the message has left the window entirely.
    let item = current_bot_message(inner)
        .map(|message| bot_items_of(&message))
        .and_then(|items| items.get(index).cloned())
        .or_else(|| inner.bot_items.borrow().get(index).cloned());
    let Some(item) = item else {
        inner
            .announcer
            .announce(Class::Urgent, &t!("chat-view-button-gone"));
        return;
    };
    if message_id == 0 {
        inner
            .announcer
            .announce(Class::Urgent, &t!("chat-view-button-message-gone"));
        return;
    }
    match item {
        BotItem::Button(button) => match button.action {
            ButtonAction::Callback(data) => {
                // Payload bytes are never logged; its length is enough to tell
                // "empty payload" apart from "wrong message".
                tracing::debug!(
                    chat_id,
                    message_id,
                    data_len = data.len(),
                    "pressing callback button"
                );
                let inner = Rc::clone(inner);
                glib::spawn_future_local(async move {
                    match inner
                        .session
                        .press_callback_button(chat_id, message_id, &data)
                        .await
                    {
                        Ok(answer) => {
                            if !answer.url.is_empty() {
                                open_url(&inner, &answer.url);
                            }
                            inner.announcer.announce(
                                Class::Info,
                                &tg_summary::callback_answer_announcement(&answer.text),
                            );
                        }
                        Err(error) => inner.announcer.announce(
                            Class::Urgent,
                            &t!("chat-view-bot-no-answer", error = error.to_string()),
                        ),
                    }
                });
            }
            ButtonAction::Url(url) => open_url(inner, &url),
            ButtonAction::WebApp(url) => match mini_app_bot(inner) {
                Some(bot) => crate::web_app::open(
                    mini_app_host(inner),
                    bot,
                    crate::web_app::MiniAppSource::InlineButton {
                        chat_id,
                        url,
                        topic,
                    },
                ),
                // A post with no bot behind it to open the app for: the
                // address is still a web page.
                None => open_url(inner, &url),
            },
            ButtonAction::KeyboardWebApp { url, button_text } => match mini_app_bot(inner) {
                Some(bot) => crate::web_app::open(
                    mini_app_host(inner),
                    bot,
                    crate::web_app::MiniAppSource::KeyboardButton { url, button_text },
                ),
                None => open_url(inner, &url),
            },
            ButtonAction::Copy(text) => {
                view_window(inner).clipboard().set_text(&text);
                inner
                    .announcer
                    .announce(Class::Chatter, &t!("common-copied"));
            }
            // A reply-keyboard button is a message the user is sending, so it
            // goes through the ordinary send path and is echoed back as a row.
            ButtonAction::SendText(text) => {
                let inner = Rc::clone(inner);
                glib::spawn_future_local(async move {
                    if let Err(error) = inner.session.send_text(chat_id, topic, None, &text).await {
                        inner.announcer.announce(
                            Class::Urgent,
                            &t!("chat-view-could-not-send", error = error.to_string()),
                        );
                    }
                });
            }
            ButtonAction::User(user_id) => open_private_chat(inner, user_id),
            ButtonAction::Buy => {
                let modal_inner = Rc::clone(inner);
                let restore_inner = Rc::clone(inner);
                payment::start(
                    &view_window(inner),
                    &inner.session,
                    &inner.announcer,
                    chat_id,
                    message_id,
                    Rc::new(move |open| modal_inner.dialog_open.set(open)),
                    Rc::new(move || {
                        if let Some(row) = restore_inner.bot_list.selected_row() {
                            row.grab_focus();
                        } else if let Some(row) = row_for_message(&restore_inner, message_id) {
                            row.grab_focus();
                        } else {
                            focus_history(&restore_inner);
                        }
                    }),
                );
            }
            ButtonAction::Unsupported(_) => {
                inner
                    .announcer
                    .announce(Class::Urgent, &t!("chat-view-button-unsupported"));
            }
        },
        BotItem::Link(link) => match link.action {
            LinkAction::Open(url) => open_url(inner, &url),
            LinkAction::Email(address) => open_external(inner, &format!("mailto:{address}")),
            LinkAction::Phone(number) => open_external(inner, &format!("tel:{number}")),
            LinkAction::Mention(username) => open_public_chat(inner, &username, false, ""),
            LinkAction::Command(command) => {
                let inner = Rc::clone(inner);
                glib::spawn_future_local(async move {
                    if let Err(error) = inner
                        .session
                        .send_text(chat_id, topic, None, &command)
                        .await
                    {
                        inner.announcer.announce(
                            Class::Urgent,
                            &t!("chat-view-could-not-send", error = error.to_string()),
                        );
                    }
                });
            }
            LinkAction::MentionUser(user_id) => open_private_chat(inner, user_id),
        },
    }
}

/// Routes Telegram application links through TDLib and keeps every supported
/// destination inside Lingram. Ordinary web, mail and phone links retain the
/// desktop handler.
fn open_url(inner: &Rc<Inner>, url: &str) {
    let Some(url) = links::normalized_telegram_link(url) else {
        open_external(inner, url);
        return;
    };
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        match inner.session.telegram_link(&url).await {
            Ok(link) => follow_telegram_link(&inner, link),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-link-failed", error = error.to_string()),
            ),
        }
    });
}

/// Goes where a link TDLib has already read leads. A link Telegram hands
/// over as an object, such as a Premium payment link, comes here directly:
/// turning it back into an address loses what only the object says (an
/// autostart bot link has no address at all).
fn follow_telegram_link(inner: &Rc<Inner>, link: TelegramLink) {
    match link {
        TelegramLink::PublicChat {
            username,
            draft_text,
            open_profile,
        } => open_public_chat(inner, &username, open_profile, &draft_text),
        TelegramLink::ChatInvite { invite_link } => open_chat_invite(inner, invite_link),
        TelegramLink::Message { url } => open_message_link(inner, url),
        TelegramLink::Invoice { name } => open_named_invoice(inner, name),
        TelegramLink::WebApp {
            bot_username,
            short_name,
            start_parameter,
        } => open_named_web_app(inner, bot_username, short_name, start_parameter),
        TelegramLink::MainWebApp {
            bot_username,
            start_parameter,
        } => open_main_web_app(inner, bot_username, start_parameter),
        TelegramLink::BotStart {
            bot_username,
            start_parameter,
            autostart,
        } => start_bot(inner, bot_username, start_parameter, autostart),
        TelegramLink::PremiumFeatures => open_premium(inner),
        TelegramLink::InstantView { url, fallback_url } => {
            open_instant_view(inner, url, fallback_url)
        }
        TelegramLink::User { user_id } => open_private_chat(inner, user_id),
        TelegramLink::Unsupported { .. } => inner
            .announcer
            .announce(Class::Urgent, &t!("chat-view-link-unsupported")),
    }
}

/// Pays an invoice named by a link, through the ordinary checkout.
fn open_named_invoice(inner: &Rc<Inner>, name: String) {
    let modal = Rc::downgrade(inner);
    let focus_back = Rc::downgrade(inner);
    payment::start_invoice(
        &view_window(inner),
        &inner.session,
        &inner.announcer,
        tg_core::payment::InputInvoice::Name(name),
        Rc::new(move |open| {
            if let Some(inner) = modal.upgrade() {
                inner.dialog_open.set(open);
            }
        }),
        Rc::new(move || {
            if let Some(inner) = focus_back.upgrade() {
                focus_history(&inner);
            }
        }),
        None,
    );
}

/// The bot a link names by username, read as a user only when it is one.
async fn bot_by_username(inner: &Rc<Inner>, username: &str) -> Option<tg_core::types::UserId> {
    match inner.session.search_public_chat(username).await {
        Ok(chat) => match chat.kind {
            ChatKind::Private { user_id }
                if inner
                    .session
                    .store
                    .user(user_id)
                    .is_some_and(|user| user.kind == tg_core::types::UserKind::Bot) =>
            {
                Some(user_id)
            }
            _ => {
                inner
                    .announcer
                    .announce(Class::Urgent, &t!("chat-view-link-not-a-bot"));
                None
            }
        },
        Err(error) => {
            inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-link-failed", error = error.to_string()),
            );
            None
        }
    }
}

/// A bot's named mini app. When the app asks to message the user, the
/// question comes first, with Don't allow the default.
fn open_named_web_app(
    inner: &Rc<Inner>,
    bot_username: String,
    short_name: String,
    start_parameter: String,
) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let Some(bot) = bot_by_username(&inner, &bot_username).await else {
            return;
        };
        let found = match inner.session.find_web_app(bot, &short_name).await {
            Ok(found) => found,
            Err(error) => {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("web-app-failed", error = error.to_string()),
                );
                return;
            }
        };
        // The open question first, before the server launches anything —
        // unless Telegram says this app needs none.
        if !found.skip_confirmation
            && !crate::web_app::ensure_consent(&mini_app_host(&inner), bot).await
        {
            return;
        }
        let mut allow_write_access = false;
        if found.request_write_access {
            let dialog = adw::AlertDialog::new(
                Some(&t!("web-app-write-heading")),
                Some(&t!("web-app-write-body", bot = bot_username.as_str())),
            );
            dialog.add_response("deny", &t!("web-app-deny"));
            dialog.add_response("allow", &t!("web-app-allow"));
            dialog.set_default_response(Some("deny"));
            dialog.set_close_response("deny");
            inner.dialog_open.set(true);
            allow_write_access = dialog.choose_future(Some(&view_window(&inner))).await == "allow";
            inner.dialog_open.set(false);
        }
        let dark = adw::StyleManager::default().is_dark();
        match inner
            .session
            .web_app_link_url(
                inner.chat_id.get(),
                bot,
                &short_name,
                &start_parameter,
                allow_write_access,
                dark,
            )
            .await
        {
            Ok(page) => crate::web_app::open(
                mini_app_host(&inner),
                bot,
                crate::web_app::MiniAppSource::Page(page),
            ),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("web-app-failed", error = error.to_string()),
            ),
        }
    });
}

fn open_main_web_app(inner: &Rc<Inner>, bot_username: String, start_parameter: String) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let Some(bot) = bot_by_username(&inner, &bot_username).await else {
            return;
        };
        if !crate::web_app::ensure_consent(&mini_app_host(&inner), bot).await {
            return;
        }
        let dark = adw::StyleManager::default().is_dark();
        match inner
            .session
            .main_web_app(inner.chat_id.get(), bot, &start_parameter, dark)
            .await
        {
            Ok(page) => crate::web_app::open(
                mini_app_host(&inner),
                bot,
                crate::web_app::MiniAppSource::Page(page),
            ),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("web-app-failed", error = error.to_string()),
            ),
        }
    });
}

/// Opens a bot's chat and starts it with the link's parameter — the way a
/// Premium subscription or a shop link reaches the bot that sends the
/// invoice.
fn start_bot(inner: &Rc<Inner>, bot_username: String, start_parameter: String, autostart: bool) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let Some(bot) = bot_by_username(&inner, &bot_username).await else {
            return;
        };
        let chat_id = match inner.session.private_chat_id(bot).await {
            Ok(chat_id) => chat_id,
            Err(error) => {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-link-failed", error = error.to_string()),
                );
                return;
            }
        };
        open_chat(&inner, chat_id);
        if start_parameter.is_empty() {
            return;
        }
        // The link's parameter goes to the bot as this account's /start, so
        // it is sent only after the user says so — unless TDLib says the
        // link starts the bot by itself. Cancel is the default.
        if !autostart {
            let name = tg_core::text::sanitize_spoken(&bot_username);
            let dialog = adw::AlertDialog::new(
                Some(&t!("chat-view-bot-start-heading", bot = name.as_str())),
                Some(&t!("chat-view-bot-start-body")),
            );
            dialog.add_response("cancel", &t!("common-cancel"));
            dialog.add_response("start", &t!("chat-view-bot-start-confirm"));
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            inner.dialog_open.set(true);
            let answer = dialog.choose_future(Some(&view_window(&inner))).await;
            inner.dialog_open.set(false);
            if answer != "start" {
                return;
            }
        }
        match inner
            .session
            .send_bot_start(bot, chat_id, &start_parameter)
            .await
        {
            Ok(()) => inner
                .announcer
                .announce(Class::Info, &t!("chat-view-bot-started")),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-could-not-send", error = error.to_string()),
            ),
        }
    });
}

fn open_premium(inner: &Rc<Inner>) {
    let links = Rc::downgrade(inner);
    crate::premium::present(
        &view_window(inner),
        &inner.session,
        &inner.announcer,
        Rc::new(move |link| {
            if let Some(inner) = links.upgrade() {
                follow_telegram_link(&inner, link);
            }
        }),
    );
}

/// Reads an article in Lingram's web window, rendered from its Instant
/// View; an article without one opens `fallback_url` (or itself) in the
/// browser instead.
fn open_instant_view(inner: &Rc<Inner>, url: String, fallback_url: String) {
    let links = Rc::downgrade(inner);
    crate::instant_view::open(
        &view_window(inner),
        &inner.session,
        &inner.announcer,
        url,
        fallback_url,
        Rc::new(move |url| {
            if let Some(inner) = links.upgrade() {
                open_url(&inner, &url);
            }
        }),
    );
}

fn open_public_chat(inner: &Rc<Inner>, username: &str, open_profile: bool, draft_text: &str) {
    let username = username.to_owned();
    let draft_text = draft_text.to_owned();
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let chat = match inner.session.search_public_chat(&username).await {
            Ok(chat) => chat,
            Err(error) => {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-username-failed", error = error.to_string()),
                );
                return;
            }
        };
        if !draft_text.is_empty() {
            inner
                .announcer
                .announce(Class::Info, &t!("chat-view-link-draft-unsupported"));
        }
        match (chat.kind, inner.session.store.member_status(&chat)) {
            (ChatKind::BasicGroup | ChatKind::Supergroup { .. }, Some(ChatMemberStatus::Left)) => {
                present_public_chat_join(&inner, chat).await
            }
            (
                ChatKind::BasicGroup | ChatKind::Supergroup { .. },
                Some(ChatMemberStatus::Banned { .. }),
            ) => {
                inner
                    .announcer
                    .announce(Class::Urgent, &t!("chat-view-cannot-join"));
                present_chat_profile(&inner, &chat);
            }
            _ if open_profile => present_chat_profile(&inner, &chat),
            _ => open_chat(&inner, chat.id),
        }
    });
}

fn open_private_chat(inner: &Rc<Inner>, user_id: i64) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        match inner.session.private_chat_id(user_id).await {
            Ok(chat_id) => open_chat(&inner, chat_id),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-person-failed", error = error.to_string()),
            ),
        }
    });
}

fn open_chat_invite(inner: &Rc<Inner>, invite_link: String) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let invite = match inner.session.check_chat_invite(&invite_link).await {
            Ok(invite) => invite,
            Err(error) => {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-invite-failed", error = error.to_string()),
                );
                return;
            }
        };
        if invite.chat_id != 0 {
            open_chat(&inner, invite.chat_id);
            return;
        }
        if !confirm_chat_invite(&inner, &invite).await {
            return;
        }
        match inner.session.join_chat_by_invite(&invite_link).await {
            Ok(result) => finish_chat_join(&inner, result, invite.kind),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-join-failed", error = error.to_string()),
            ),
        }
    });
}

fn open_message_link(inner: &Rc<Inner>, url: String) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        match inner.session.resolve_message_link(&url).await {
            Ok(target) if target.message_id != 0 => {
                open_chat_at_message(&inner, target.chat_id, target.message_id)
            }
            Ok(target) => {
                open_chat(&inner, target.chat_id);
                inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-linked-message-gone"));
            }
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-message-link-failed", error = error.to_string()),
            ),
        }
    });
}

async fn present_public_chat_join(inner: &Rc<Inner>, chat: Chat) {
    let profile = match inner.session.chat_profile(chat.id).await {
        Ok(profile) => profile,
        Err(error) => {
            tracing::warn!(%error, chat_id = chat.id, "loading public chat preview failed");
            ChatProfile {
                message_auto_delete_time: chat.message_auto_delete_time,
                ..ChatProfile::bare(chat.id, chat.kind, chat.title.clone())
            }
        }
    };
    let title = nonempty_chat_title(&profile.title);
    let dialog = adw::AlertDialog::new(
        Some(&t!("chat-view-join-question", title = title.as_str())),
        Some(&tg_summary::public_chat_join_preview(&profile)),
    );
    dialog.add_responses(&[
        ("cancel", t!("common-cancel").as_str()),
        ("join", t!("chat-view-join").as_str()),
    ]);
    dialog.set_default_response(Some("join"));
    dialog.set_close_response("cancel");
    dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
    inner.dialog_open.set(true);
    let response = dialog.choose_future(Some(&view_window(inner))).await;
    inner.dialog_open.set(false);
    if response != "join" {
        return;
    }
    let kind = if chat.kind.is_channel() {
        InviteChatKind::Channel
    } else {
        InviteChatKind::Group
    };
    match inner.session.join_chat(chat.id).await {
        Ok(result) => finish_chat_join(inner, result, kind),
        Err(error) => inner.announcer.announce(
            Class::Urgent,
            &t!("chat-view-join-failed", error = error.to_string()),
        ),
    }
}

async fn confirm_chat_invite(inner: &Rc<Inner>, invite: &ChatInvite) -> bool {
    let title = nonempty_chat_title(&invite.title);
    let dialog = adw::AlertDialog::new(
        Some(&t!("chat-view-join-question", title = title.as_str())),
        Some(&tg_summary::chat_invite_preview(invite)),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.set_close_response("cancel");
    if !invite.requires_subscription {
        let label = if invite.creates_join_request {
            t!("chat-view-request-to-join")
        } else {
            t!("chat-view-join")
        };
        dialog.add_response("join", &label);
        dialog.set_default_response(Some("join"));
        dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
    }
    inner.dialog_open.set(true);
    let response = dialog.choose_future(Some(&view_window(inner))).await;
    inner.dialog_open.set(false);
    response == "join"
}

fn finish_chat_join(inner: &Rc<Inner>, result: ChatJoin, kind: InviteChatKind) {
    let channel = kind == InviteChatKind::Channel;
    match result {
        ChatJoin::Joined(chat_id) => open_chat(inner, chat_id),
        ChatJoin::RequestSent => inner.announcer.announce(
            Class::Info,
            &if channel {
                t!("chat-view-join-request-sent-channel")
            } else {
                t!("chat-view-join-request-sent-group")
            },
        ),
        ChatJoin::ApprovalRequired => inner
            .announcer
            .announce(Class::Urgent, &t!("chat-view-join-needs-bot")),
        ChatJoin::Declined => inner.announcer.announce(
            Class::Urgent,
            &if channel {
                t!("chat-view-join-declined-channel")
            } else {
                t!("chat-view-join-declined-group")
            },
        ),
        ChatJoin::Unsupported(_) => inner.announcer.announce(
            Class::Urgent,
            &if channel {
                t!("chat-view-join-unsupported-channel")
            } else {
                t!("chat-view-join-unsupported-group")
            },
        ),
    }
}

fn present_chat_profile(inner: &Rc<Inner>, chat: &Chat) {
    let title = nonempty_chat_title(&chat.title);
    inner.dialog_open.set(true);
    let closing = Rc::clone(inner);
    // Editing can upgrade a basic group, which replaces the chat: the
    // conversation has to follow it, or it stays open on a deactivated id.
    let upgraded = Rc::clone(inner);
    let jumping = Rc::clone(inner);
    let opening = Rc::clone(inner);
    crate::chat_profile::present(
        &inner.session,
        &inner.announcer,
        &view_window(inner),
        chat.id,
        &title,
        move |message_id| jump_to_message(&jumping, message_id, None),
        move |member_chat_id| open_chat(&opening, member_chat_id),
        move |new_chat_id| open_chat(&upgraded, new_chat_id),
        move || closing.dialog_open.set(false),
    );
}

fn nonempty_chat_title(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        t!("chat-view-unnamed-chat")
    } else {
        title.to_owned()
    }
}

/// Hands a URI to the desktop, after deciding whether this client will.
///
/// `tg_core::launch::uri_policy` is the gate and the reason it exists is
/// narrow: TDLib validates `textEntityTypeTextUrl` but not
/// `textEntityTypeUrl`, whose URL *is the message text* and is never
/// re-checked on the server-supplied path. Without a scheme allowlist the
/// safety of this surface rests on a Telegram server behaviour nothing here
/// asserts, and TDLib's own detector accepts `ftp` by design. `file://`
/// opens local content, `smb://` and `nfs://` can trigger outbound
/// authentication, and an app-registered scheme invokes a third-party
/// handler.
///
/// Announced either way: a handler that silently does nothing is
/// indistinguishable from a key that did not register.
fn open_external(inner: &Rc<Inner>, uri: &str) {
    match tg_core::launch::uri_policy(uri) {
        tg_core::launch::UriPolicy::Open(uri) => launch_uri(inner, uri),
        tg_core::launch::UriPolicy::Confirm(uri) => {
            let inner = Rc::clone(inner);
            glib::spawn_future_local(async move {
                // The whole URI, not its host: `link_host` answers with the
                // part before the first slash, which for `javascript:` or
                // `data:` is the payload rather than a destination.
                let dialog = adw::AlertDialog::new(
                    Some(&tg_summary::open_uri_question(&uri)),
                    Some(&tg_summary::open_uri_detail(&uri)),
                );
                dialog.add_responses(&[
                    ("cancel", t!("common-cancel").as_str()),
                    ("open", t!("common-open").as_str()),
                ]);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                dialog.set_response_appearance("open", adw::ResponseAppearance::Destructive);
                inner.dialog_open.set(true);
                let response = dialog.choose_future(Some(&view_window(&inner))).await;
                inner.dialog_open.set(false);
                if response == "open" {
                    launch_uri(&inner, uri);
                } else {
                    inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-link-not-opened"));
                }
            });
        }
    }
}

fn launch_uri(inner: &Rc<Inner>, uri: String) {
    let launcher = gtk::UriLauncher::new(&uri);
    let inner = Rc::clone(inner);
    launcher.launch(
        Some(&view_window(&inner)),
        gtk::gio::Cancellable::NONE,
        move |result| match result {
            Ok(()) => inner.announcer.announce(
                Class::Info,
                &t!("chat-view-link-opened", host = links::link_host(&uri)),
            ),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-view-link-open-failed", error = error.to_string()),
            ),
        },
    );
}

/// Rebuilds the bot region in place when the message behind it is edited.
///
/// A menu-driven bot answers a press by *editing its own message*: the reply
/// markup is replaced, the focus is not, and nothing in GTK or AT-SPI marks
/// the change — so a screen reader goes on reading the buttons it cached.
/// Leaving the user to Shift+Tab out and Tab back is not a workaround, it is
/// the bug. The rows are replaced here, the cursor is put back at the same
/// place, and the new state is announced, because focus did not move and the
/// screen reader has no event of its own to report.
fn refresh_visible_bot_items(inner: &Rc<Inner>, id: MessageId) {
    if inner.bot_message_id.get() != id {
        return;
    }
    let Some(message) = inner.loader.borrow().window.get_message(id).cloned() else {
        return;
    };
    let items = bot_items_of(&message);
    if items.is_empty() {
        // The bot took its menu away. Focus cannot stay on a row that is
        // gone, so it goes back to the message the menu belonged to, found
        // by id before the list forgets it.
        let had_focus = focus_is_in_bot_list(inner);
        let owner = row_for_message(inner, id);
        clear_bot_list(inner);
        if had_focus {
            inner
                .announcer
                .announce(Class::Navigation, &t!("chat-view-bot-menu-closed"));
            match owner {
                Some(row) => {
                    row.grab_focus();
                }
                None => focus_history(inner),
            }
        }
        return;
    }

    let previous: Vec<String> = inner
        .bot_items
        .borrow()
        .iter()
        .map(describe_bot_item)
        .collect();
    let current: Vec<String> = items.iter().map(describe_bot_item).collect();
    if previous == current {
        return;
    }

    let focused_index = inner
        .bot_list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .map(|row| row.index().max(0) as usize);
    populate_bot_list(inner, &items);
    *inner.bot_items.borrow_mut() = items.clone();

    let Some(index) = focused_index else {
        // Nobody is reading it; the next Tab will find the new rows.
        return;
    };
    // The replacement menu is usually a different length, so the old position
    // is a hint, not a promise.
    let index = index.min(items.len() - 1);
    if let Some(row) = inner.bot_list.row_at_index(index as i32) {
        inner.bot_list.select_row(Some(&row));
        row.grab_focus();
    }
    inner.announcer.announce(
        Class::Navigation,
        &tg_summary::menu_updated_announcement(items.len(), &current[index]),
    );
}

/// A stable description of one row, used only to tell "the menu changed" from
/// "the same menu was re-rendered" — rebuilding an unchanged list would move
/// the reading cursor for nothing.
fn describe_bot_item(item: &BotItem) -> String {
    match item {
        BotItem::Button(button) => tg_summary::menu_button_label(button),
        BotItem::Link(link) => tg_summary::message_link_label(link),
    }
}

fn focus_is_in_bot_list(inner: &Rc<Inner>) -> bool {
    focus::is_within(&view_window(inner), &[inner.bot_list.clone().upcast()])
}

fn wire_bot_items(inner: &Rc<Inner>) {
    focus::ignore_horizontal_arrows(&inner.bot_list);
    inner.bot_list.connect_row_activated(clone!(
        #[weak]
        inner,
        move |_, row| activate_bot_item(&inner, row.index().max(0) as usize)
    ));
}

// -- Composer completion (`/` commands and `@` mentions) -----------------

fn sync_command_completion(inner: &Rc<Inner>) {
    if inner.programmatic_edit.get() {
        return;
    }
    let buffer = inner.composer_view.buffer();
    let caret = buffer.iter_at_mark(&buffer.get_insert()).offset().max(0) as usize;
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();

    if let Some(query) = bot_commands::active_query(&text, caret) {
        inner.completion_loading.set(false);
        inner
            .completion_generation
            .set(inner.completion_generation.get().wrapping_add(1));
        let commands = inner.bot_commands.borrow().clone();
        if commands.is_empty() {
            close_command_completion(inner);
            return;
        }
        let key = CompletionQueryKey::Command(query.clone());
        *inner.completion_query.borrow_mut() = Some(key);
        let matches = bot_commands::matching(&commands, &query)
            .into_iter()
            .cloned()
            .map(CompletionItem::Command)
            .collect::<Vec<_>>();
        if matches.is_empty() {
            hide_completion_rows(inner);
            inner
                .announcer
                .announce(Class::Info, &tg_summary::command_popup_announcement(0));
        } else {
            render_completion(inner, matches);
        }
        return;
    }

    if let Some(query) = mentions::active_query(&text, caret) {
        let key = CompletionQueryKey::Mention(query.clone());
        if inner.completion_query.borrow().as_ref() == Some(&key) {
            return;
        }
        *inner.completion_query.borrow_mut() = Some(key.clone());
        hide_completion_rows(inner);
        inner.completion_loading.set(true);
        let generation = inner.completion_generation.get().wrapping_add(1);
        inner.completion_generation.set(generation);
        let chat_id = inner.chat_id.get();
        let topic = current_topic(inner);
        let prefix = query.prefix.clone();
        let inner = Rc::clone(inner);
        glib::spawn_future_local(async move {
            let result = inner
                .session
                .mention_candidates(chat_id, topic, &prefix)
                .await;
            if inner.chat_id.get() != chat_id
                || inner.completion_generation.get() != generation
                || inner.completion_query.borrow().as_ref() != Some(&key)
            {
                return;
            }
            inner.completion_loading.set(false);
            match result {
                Ok(candidates) if !candidates.is_empty() => render_completion(
                    &inner,
                    candidates
                        .into_iter()
                        .map(CompletionItem::Mention)
                        .collect(),
                ),
                Ok(_) => {
                    hide_completion_rows(&inner);
                    inner
                        .announcer
                        .announce(Class::Info, &tg_summary::mention_popup_announcement(0));
                }
                Err(error) => {
                    tracing::warn!(%error, "mention completion failed");
                    hide_completion_rows(&inner);
                    inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-mentions-failed"));
                }
            }
        });
        return;
    }

    close_command_completion(inner);
}

fn render_completion(inner: &Rc<Inner>, matches: Vec<CompletionItem>) {
    let was_open = inner.command_popup.is_visible();
    let changed = *inner.command_matches.borrow() != matches;
    if changed {
        while let Some(child) = inner.command_list.first_child() {
            inner.command_list.remove(&child);
        }
        let list_name = match matches.first() {
            Some(CompletionItem::Command(_)) => t!("chat-view-suggestions-commands"),
            Some(CompletionItem::Mention(_)) => t!("chat-view-suggestions-people"),
            None => t!("chat-view-suggestions"),
        };
        inner
            .command_list
            .update_property(&[gtk::accessible::Property::Label(&list_name)]);
        inner
            .command_popup
            .update_property(&[gtk::accessible::Property::Label(&list_name)]);
        for item in &matches {
            let text = match item {
                CompletionItem::Command(command) => tg_summary::bot_command_label(command),
                CompletionItem::Mention(candidate) => {
                    tg_summary::mention_candidate_label(candidate)
                }
            };
            crate::widgets::append_compact_row(&inner.command_list, &text, None, true);
        }
        *inner.command_matches.borrow_mut() = matches;
        let first = inner.command_list.row_at_index(0);
        inner.command_list.select_row(first.as_ref());
    }
    if !was_open {
        inner.command_popup.popup();
    }
    let total = (changed || !was_open).then_some(inner.command_matches.borrow().len());
    sync_command_selection(inner, total);
}

/// Focus remains in the message box, so Orca needs an explicit navigation
/// announcement in addition to the active-descendant relation.
fn sync_command_selection(inner: &Rc<Inner>, total: Option<usize>) {
    let Some(row) = inner.command_list.selected_row() else {
        inner
            .composer_view
            .reset_relation(gtk::AccessibleRelation::ActiveDescendant);
        return;
    };
    inner
        .composer_view
        .update_relation(&[gtk::accessible::Relation::ActiveDescendant(
            row.upcast_ref(),
        )]);
    let index = row.index().max(0) as usize;
    let Some(item) = inner.command_matches.borrow().get(index).cloned() else {
        return;
    };
    let announcement = match item {
        CompletionItem::Command(command) => {
            tg_summary::command_selection_announcement(&command, total)
        }
        CompletionItem::Mention(candidate) => {
            tg_summary::mention_selection_announcement(&candidate, total)
        }
    };
    inner.announcer.announce(Class::Navigation, &announcement);
}

fn hide_completion_rows(inner: &Rc<Inner>) {
    if inner.command_popup.is_visible() {
        inner.command_popup.popdown();
    }
    inner.command_matches.borrow_mut().clear();
    inner
        .composer_view
        .reset_relation(gtk::AccessibleRelation::ActiveDescendant);
}

fn close_command_completion(inner: &Rc<Inner>) {
    inner
        .completion_generation
        .set(inner.completion_generation.get().wrapping_add(1));
    inner.completion_query.borrow_mut().take();
    inner.completion_loading.set(false);
    hide_completion_rows(inner);
}

fn completion_is_open(inner: &Rc<Inner>) -> bool {
    inner.command_popup.is_visible() || inner.completion_loading.get()
}

fn step_command_selection(inner: &Rc<Inner>, delta: i32) {
    let count = inner.command_matches.borrow().len() as i32;
    if count == 0 {
        return;
    }
    let current = inner
        .command_list
        .selected_row()
        .map(|row| row.index())
        .unwrap_or(0);
    let next = (current + delta).rem_euclid(count);
    if let Some(row) = inner.command_list.row_at_index(next) {
        inner.command_list.select_row(Some(&row));
    }
    sync_command_selection(inner, None);
}

fn accept_command_completion(inner: &Rc<Inner>) -> bool {
    if !completion_is_open(inner) {
        return false;
    }
    let index = inner
        .command_list
        .selected_row()
        .map(|row| row.index().max(0) as usize)
        .unwrap_or(0);
    let Some(item) = inner.command_matches.borrow().get(index).cloned() else {
        return false;
    };
    let buffer = inner.composer_view.buffer();
    let caret = buffer.iter_at_mark(&buffer.get_insert()).offset().max(0) as usize;
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();

    inner.programmatic_edit.set(true);
    let completed_label = match item {
        CompletionItem::Command(command) => {
            let Some(completed) = bot_commands::active_query(&text, caret)
                .and_then(|query| bot_commands::complete(&text, &query, &command))
            else {
                inner.programmatic_edit.set(false);
                close_command_completion(inner);
                return false;
            };
            replace_completion_range(&buffer, completed.replaced, &completed.inserted);
            buffer.place_cursor(&buffer.iter_at_offset(completed.caret as i32));
            command.typed()
        }
        CompletionItem::Mention(candidate) => {
            let Some(completed) = mentions::active_query(&text, caret)
                .and_then(|query| mentions::complete(&text, &query, &candidate))
            else {
                inner.programmatic_edit.set(false);
                close_command_completion(inner);
                return false;
            };
            replace_completion_range(&buffer, completed.replaced.clone(), &completed.inserted);
            // Exactly the name `tg_core::mentions::complete` inserted.
            if let Some(range) = completed.named_range() {
                apply_named_mention_tag(&buffer, candidate.user_id, range.start, range.end);
            }
            buffer.place_cursor(&buffer.iter_at_offset(completed.caret as i32));
            tg_summary::mention_candidate_label(&candidate)
        }
    };
    inner.programmatic_edit.set(false);
    let formatted = formatted_text_from_buffer(&buffer);
    inner
        .composer
        .borrow_mut()
        .set_formatted_text_from_user(formatted);
    close_command_completion(inner);
    inner.composer_view.grab_focus();
    inner.announcer.announce(
        Class::Chatter,
        &t!("chat-view-completed", item = completed_label),
    );
    schedule_draft_flush(inner);
    true
}

/// Replaces only the active `@word`/`/word` — the character range the
/// completion names. TextBuffer maintains tags on everything outside that
/// range, so completing a second item cannot erase a username-less mention
/// that was already inserted earlier in the draft.
fn replace_completion_range(buffer: &gtk::TextBuffer, replaced: Range<usize>, insertion: &str) {
    let mut from = buffer.iter_at_offset(replaced.start as i32);
    let mut to = buffer.iter_at_offset(replaced.end as i32);
    buffer.delete(&mut from, &mut to);
    buffer.insert(&mut from, insertion);
}

/// Fetches the commands the bots here advertise. Failure is silent by
/// design: no completion is the state the composer is already in, and a chat
/// with no bots must not announce anything at all.
fn load_bot_commands(inner: &Rc<Inner>) {
    inner.bot_commands.borrow_mut().clear();
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let Ok(commands) = inner.session.bot_commands(chat_id).await else {
            return;
        };
        // The chat may have changed while the request was in flight.
        if inner.chat_id.get() == chat_id {
            *inner.bot_commands.borrow_mut() = commands;
        }
    });
}

fn wire_command_completion(inner: &Rc<Inner>) {
    focus::ignore_horizontal_arrows(&inner.command_list);
    inner.command_list.connect_row_activated(clone!(
        #[weak]
        inner,
        move |_, _| {
            accept_command_completion(&inner);
        }
    ));
    let buffer = inner.composer_view.buffer();
    buffer.connect_changed(clone!(
        #[weak]
        inner,
        move |_| sync_command_completion(&inner)
    ));
    // Arrowing through the text changes which word the caret is in, so the
    // list has to follow the cursor as well as the typing.
    buffer.connect_mark_set(clone!(
        #[weak]
        inner,
        move |buffer, _, mark| {
            if mark == &buffer.get_insert() {
                sync_command_completion(&inner);
            }
        }
    ));
}

const MENTION_TAG_PREFIX: &str = "lingram-mention:";

fn apply_named_mention_tag(
    buffer: &gtk::TextBuffer,
    user_id: tg_core::types::UserId,
    start: usize,
    end: usize,
) {
    let name = format!("{MENTION_TAG_PREFIX}{user_id}");
    let table = buffer.tag_table();
    let tag = match table.lookup(&name) {
        Some(tag) => tag,
        None => {
            let tag = gtk::TextTag::builder().name(&name).build();
            table.add(&tag);
            tag
        }
    };
    buffer.apply_tag(
        &tag,
        &buffer.iter_at_offset(start as i32),
        &buffer.iter_at_offset(end as i32),
    );
}

fn mention_user_at(iter: &gtk::TextIter) -> Option<tg_core::types::UserId> {
    iter.tags().into_iter().find_map(|tag| {
        tag.name()
            .and_then(|name| name.strip_prefix(MENTION_TAG_PREFIX).map(str::to_owned))
            .and_then(|id| id.parse().ok())
    })
}

/// Reconstructs TDLib UTF-16 mention spans from TextBuffer tags. GTK keeps a
/// tag attached while text before it is edited, which is exactly the span
/// maintenance a username-less mention needs.
fn formatted_text_from_buffer(buffer: &gtk::TextBuffer) -> FormattedText {
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    let chars: Vec<char> = text.chars().collect();
    let mut entities = Vec::new();
    let mut active: Option<(tg_core::types::UserId, usize)> = None;
    let mut utf16_offset = 0usize;

    for (index, character) in chars.iter().enumerate() {
        let user_id = mention_user_at(&buffer.iter_at_offset(index as i32));
        if active.map(|(id, _)| id) != user_id {
            if let Some((id, start)) = active.take() {
                entities.push(serde_json::json!({
                    "@type": "textEntity",
                    "offset": start,
                    "length": utf16_offset - start,
                    "type": {"@type": "textEntityTypeMentionName", "user_id": id},
                }));
            }
            active = user_id.map(|id| (id, utf16_offset));
        }
        utf16_offset += character.len_utf16();
    }
    if let Some((id, start)) = active {
        entities.push(serde_json::json!({
            "@type": "textEntity",
            "offset": start,
            "length": utf16_offset - start,
            "type": {"@type": "textEntityTypeMentionName", "user_id": id},
        }));
    }
    FormattedText {
        text,
        entities: serde_json::Value::Array(entities),
    }
}

fn utf16_to_char_offset(text: &str, target: usize) -> usize {
    let mut units = 0usize;
    for (index, character) in text.chars().enumerate() {
        if units >= target {
            return index;
        }
        units += character.len_utf16();
    }
    text.chars().count()
}

fn apply_named_mentions_from_formatted(buffer: &gtk::TextBuffer, formatted: &FormattedText) {
    let Some(entities) = formatted.entities.as_array() else {
        return;
    };
    for entity in entities {
        if entity["type"]["@type"] != "textEntityTypeMentionName" {
            continue;
        }
        let user_id = entity["type"]["user_id"].as_i64().unwrap_or(0);
        let offset = entity["offset"].as_i64().unwrap_or(0).max(0) as usize;
        let length = entity["length"].as_i64().unwrap_or(0).max(0) as usize;
        if user_id == 0 || length == 0 {
            continue;
        }
        let start = utf16_to_char_offset(&formatted.text, offset);
        let end = utf16_to_char_offset(&formatted.text, offset + length);
        apply_named_mention_tag(buffer, user_id, start, end);
    }
}

fn clear_reaction_list(inner: &Rc<Inner>) {
    inner.reaction_message_id.set(0);
    inner.reaction_revealer.set_reveal_child(false);
    while let Some(child) = inner.reaction_list.first_child() {
        inner.reaction_list.remove(&child);
    }
}

fn focused_message(inner: &Rc<Inner>) -> Option<Message> {
    inner
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .and_then(|row| parse_message_key(&row.widget_name()))
        .and_then(|id| inner.loader.borrow().window.get_message(id).cloned())
}

fn prepare_focused_reactions(inner: &Rc<Inner>) -> Option<gtk::Widget> {
    let Some(message) = focused_message(inner) else {
        clear_reaction_list(inner);
        return None;
    };
    if message.reactions.is_empty() {
        clear_reaction_list(inner);
        return None;
    }
    inner.reaction_message_id.set(message.id);
    populate_reaction_list(inner, &message);
    inner.reaction_revealer.set_reveal_child(true);
    resolve_custom_reaction_labels(inner, &message);
    inner
        .reaction_list
        .selected_row()
        .or_else(|| inner.reaction_list.row_at_index(0))
        .map(|row| row.upcast())
}

fn populate_reaction_list(inner: &Rc<Inner>, message: &Message) {
    let focused_index = inner
        .reaction_list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .map(|row| row.index());
    let selected_index = inner.reaction_list.selected_row().map(|row| row.index());
    while let Some(child) = inner.reaction_list.first_child() {
        inner.reaction_list.remove(&child);
    }
    let labels = inner.custom_emoji_labels.borrow();
    for reaction in &message.reactions {
        let emoji = reaction
            .reaction_type
            .custom_emoji_id()
            .and_then(|id| labels.get(&id).cloned())
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| reaction.reaction_type.fallback_label());
        let text = tg_summary::reaction_label(&emoji, reaction.total_count, reaction.is_chosen);
        crate::widgets::append_compact_row(&inner.reaction_list, &text, None, false);
    }
    let target = selected_index.unwrap_or(0).max(0);
    let selected = inner
        .reaction_list
        .row_at_index(target)
        .or_else(|| inner.reaction_list.row_at_index(0));
    inner.reaction_list.select_row(selected.as_ref());
    if let Some(index) = focused_index {
        if let Some(row) = inner
            .reaction_list
            .row_at_index(index)
            .or_else(|| inner.reaction_list.row_at_index(0))
        {
            row.grab_focus();
        }
    }
}

fn resolve_custom_reaction_labels(inner: &Rc<Inner>, message: &Message) {
    let known = inner.custom_emoji_labels.borrow();
    let mut pending = inner.custom_emoji_pending.borrow_mut();
    let ids: Vec<i64> = message
        .reactions
        .iter()
        .filter_map(|reaction| reaction.reaction_type.custom_emoji_id())
        .filter(|id| !known.contains_key(id) && pending.insert(*id))
        .collect();
    drop(pending);
    drop(known);
    if ids.is_empty() {
        return;
    }
    let message_id = message.id;
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = inner.session.custom_emoji_labels(&ids).await;
            for id in &ids {
                inner.custom_emoji_pending.borrow_mut().remove(id);
            }
            let Ok(labels) = result else {
                return;
            };
            inner.custom_emoji_labels.borrow_mut().extend(labels);
            refresh_visible_reactions(&inner, message_id);
        }
    ));
}

fn refresh_visible_reactions(inner: &Rc<Inner>, message_id: MessageId) {
    if inner.reaction_message_id.get() != message_id || !inner.reaction_revealer.reveals_child() {
        return;
    }
    let message = inner
        .loader
        .borrow()
        .window
        .get_message(message_id)
        .cloned();
    match message {
        Some(message) if !message.reactions.is_empty() => populate_reaction_list(inner, &message),
        _ => clear_reaction_list(inner),
    }
}

fn read_state_crossed(message_id: MessageId, previous: MessageId, current: MessageId) -> bool {
    (message_id <= previous) != (message_id <= current)
}

fn refresh_outgoing_rows(inner: &Rc<Inner>, previous: MessageId, current: MessageId) {
    let loader = inner.loader.borrow();
    let rows: Vec<(usize, Row)> = loader
        .window
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            row.message().is_some_and(|message| {
                message.is_outgoing
                    && !message.is_channel_post
                    && read_state_crossed(message.id, previous, current)
            })
        })
        .map(|(i, r)| (i, r.clone()))
        .collect();
    drop(loader);
    let chat = ChatRowContext::read(inner);
    let now = now_unix();
    for (index, row) in rows {
        if let Some(widget_row) = inner.list.row_at_index(index as i32) {
            let state = row_render_state(inner, &row, chat, now);
            populate_row(inner, &widget_row, &row, &state);
            inner
                .rendered_rows
                .borrow_mut()
                .record(&row_key(&row), state);
        }
    }
}

// ---------------------------------------------------------------------------
// Scrolling, pagination, read tracking
// ---------------------------------------------------------------------------

fn wire_scrolling(inner: &Rc<Inner>) {
    let vadj = inner.scroller.vadjustment();
    vadj.connect_value_changed(clone!(
        #[weak]
        inner,
        move |adj| {
            if inner.chat_id.get() == 0 {
                return;
            }
            if adj.value() < LOAD_THRESHOLD_PX {
                load_older(&inner);
            }
            if adj.value() + adj.page_size() > adj.upper() - LOAD_THRESHOLD_PX {
                load_newer(&inner);
            }
            schedule_read_scan(&inner);
        }
    ));
}

fn load_older(inner: &Rc<Inner>) {
    let request = inner.loader.borrow_mut().begin_older();
    if let Some(request) = request {
        run_load(inner, request, true);
    }
}

fn load_newer(inner: &Rc<Inner>) {
    let request = inner.loader.borrow_mut().begin_newer();
    if let Some(request) = request {
        run_load(inner, request, false);
    }
}

fn run_load(inner: &Rc<Inner>, request: HistoryRequest, older: bool) {
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    let generation = inner.scope_generation.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = inner.session.fetch_history(chat_id, topic, &request).await;
            if inner.chat_id.get() != chat_id || inner.scope_generation.get() != generation {
                return;
            }
            match result {
                Ok(messages) => {
                    // The scope's newest message is re-read here rather than
                    // captured with the request: it is what decides whether
                    // the present has been reached, and it moves while the
                    // page is in flight.
                    let last_message = scope_last_message_id(&inner);
                    let outcome = {
                        let mut loader = inner.loader.borrow_mut();
                        if older {
                            loader.apply_older(&request, messages)
                        } else {
                            loader.apply_newer(&request, messages, last_message)
                        }
                    };
                    if outcome.delta.structural {
                        let anchor = if older {
                            ScrollAnchor::OldestShown
                        } else {
                            ScrollAnchor::NewestShown
                        };
                        reconcile(&inner, anchor);
                        schedule_read_scan(&inner);
                    }
                    // A page that added nothing moved no scrollbar, so the
                    // scroll handler will not ask again. The loader decides
                    // whether asking again is worthwhile.
                    if let Some(retry) = outcome.retry {
                        run_load(&inner, retry, older);
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "history page load failed");
                    inner.loader.borrow_mut().abort(&request);
                }
            }
        }
    ));
}

fn is_at_bottom(inner: &Rc<Inner>) -> bool {
    let vadj = inner.scroller.vadjustment();
    vadj.value() + vadj.page_size() >= vadj.upper() - 40.0
}

fn scroll_to_bottom(inner: &Rc<Inner>) {
    let scroller = inner.scroller.clone();
    glib::idle_add_local_once(move || {
        let vadj = scroller.vadjustment();
        vadj.set_value(vadj.upper() - vadj.page_size());
    });
    inner.unseen_below.set(0);
}

fn scroll_to_row(inner: &Rc<Inner>, index: usize) {
    let list = inner.list.clone();
    let scroller = inner.scroller.clone();
    glib::idle_add_local_once(move || {
        if let Some(row) = list.row_at_index(index as i32) {
            let y = row
                .compute_bounds(&list)
                .map(|b| f64::from(b.y()))
                .unwrap_or(0.0);
            let vadj = scroller.vadjustment();
            vadj.set_value(y.max(0.0).min(vadj.upper() - vadj.page_size()));
        }
    });
}

/// Debounced visible-message scan → `viewMessages`: fully visible rows
/// only, the bottom
/// partially visible row counts only when it is the final row; sent only
/// while the window is active; synthetic and unsent rows excluded.
fn schedule_read_scan(inner: &Rc<Inner>) {
    crate::timers::debounce(
        inner,
        |inner| &inner.read_timer,
        Duration::from_millis(READ_DEBOUNCE_MS),
        run_read_scan,
    );
}

fn run_read_scan(inner: &Rc<Inner>) {
    if !view_window_is_active(inner) || inner.chat_id.get() == 0 || !inner.mark_read_on_scroll.get()
    {
        return;
    }
    let vadj = inner.scroller.vadjustment();
    let (top, bottom) = (vadj.value(), vadj.value() + vadj.page_size());
    let keys = inner.keys.borrow();
    let last_index = keys.len().saturating_sub(1);
    let mut ids = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        let Some(message_id) = parse_message_key(key) else {
            continue;
        };
        let Some(row) = inner.list.row_at_index(index as i32) else {
            continue;
        };
        let Some(bounds) = row.compute_bounds(&inner.list) else {
            continue;
        };
        let (y, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
        let fully_visible = y >= top - 1.0 && y + height <= bottom + 1.0;
        let partial_last = index == last_index && y < bottom && y + height > top;
        if fully_visible || partial_last {
            let sent = inner
                .loader
                .borrow()
                .window
                .get_message(message_id)
                .is_some_and(|m| m.sending_state == SendingState::Sent);
            if sent {
                ids.push(message_id);
            }
        }
    }
    drop(keys);
    inner
        .session
        .view_messages(inner.chat_id.get(), current_topic(inner), ids);
}

fn wire_focus_rescan(inner: &Rc<Inner>) {
    // Re-run the visibility scan when the window regains focus: nothing is
    // sent or queued while it is inactive, so messages left on screen would
    // otherwise never be marked read. Held weakly, because the shell window
    // outlives every account's surface.
    let weak = Rc::downgrade(inner);
    let handler = inner.window.connect_is_active_notify(move |_| {
        if let Some(inner) = weak.upgrade() {
            window_activity_changed(&inner);
        }
    });
    *inner.window_active_handler.borrow_mut() = Some(handler);
}

/// Applies "is the user looking at this conversation" to presence and read
/// receipts.
///
/// Either window counts: in split view the conversation is in one window and
/// the chat list in another, and the shell window going inactive because the
/// user moved into the conversation must not mark the account away or stop
/// messages being read.
///
/// Only for a view on screen. Every account's surface is built against the
/// one shell window, so without this a hidden account's view set its session
/// online whenever the window was activated, and so did a discarded one,
/// through a session already closed, scheduling read scans on it too. The
/// shell keeps presence for the account on screen itself.
fn window_activity_changed(inner: &Rc<Inner>) {
    if !inner.list.is_mapped() {
        return;
    }
    let active = focus::user_is_in(&inner.window) || view_window_is_active(inner);
    inner.session.set_online(active);
    if active {
        schedule_read_scan(inner);
    }
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

/// Escape is bound once, on the window, in the capture phase: a controller
/// attached to an individual widget only sees the key when focus happens to
/// sit on that widget or a descendant, which made the ladder depend on where
/// focus had drifted. The decision itself is `tg_core::interaction`.
/// The window this conversation is actually in.
///
/// The view is built against the shell's window, but split view
/// (`tg_core::interaction::ConversationHost::SeparateWindow`) re-hosts the
/// very same widgets in a window of their own. Everything that asks "where is
/// focus", "is the user looking at this", or "what should this dialog be
/// transient for" has to mean *that* window, so it is resolved from the
/// widget tree rather than remembered. The stored window remains the fallback
/// for the moment before the view is rooted.
fn view_window(inner: &Inner) -> gtk::Window {
    inner
        .list
        .root()
        .and_downcast::<gtk::Window>()
        .unwrap_or_else(|| inner.window.clone())
}

fn view_window_is_active(inner: &Inner) -> bool {
    focus::user_is_in(&view_window(inner))
}

fn escape_context(inner: &Rc<Inner>) -> EscapeContext {
    EscapeContext {
        chat_open: inner.chat_id.get() != 0,
        dialog_open: inner.dialog_open.get(),
        has_composer_header: inner.composer.borrow().header != ComposerHeader::None,
        focus_in_history: focus_is_in_history(inner),
        jump_origin: inner.replies_stack.borrow().last().copied(),
        selection_active: inner.selection.borrow().is_active(),
        recording: inner.recorder.borrow().is_some(),
        completion_open: completion_is_open(inner),
        composer_present: inner.rights.get().text,
        // Filled in by the shell, which owns the search surface and the
        // chat list.
        focus_in_search: false,
        search_active: false,
        chat_list_selecting: false,
    }
}

fn perform_escape(inner: &Rc<Inner>, action: EscapeAction) {
    match action {
        // The shell's own rungs: the search and the chat list are not here.
        EscapeAction::Propagate
        | EscapeAction::ClearSearch
        | EscapeAction::ClearChatListSelection => {}
        EscapeAction::CloseCompletion => {
            close_command_completion(inner);
            inner
                .announcer
                .announce(Class::Chatter, &t!("chat-view-suggestions-closed"));
        }
        EscapeAction::CancelRecording => cancel_recording(inner),
        EscapeAction::ClearSelection => leave_selection(inner),
        EscapeAction::CancelHeader => {
            inner.composer.borrow_mut().cancel_header();
            sync_header_ui(inner);
            sync_composer_text(inner);
            inner.composer_view.grab_focus();
            inner
                .announcer
                .announce(Class::Chatter, &t!("chat-view-header-cancelled"));
            apply_draft_after_edit(inner);
        }
        EscapeAction::JumpBack(origin) => {
            inner.replies_stack.borrow_mut().pop();
            jump_to_message(inner, origin, None);
        }
        EscapeAction::FocusComposer => {
            inner.composer_view.grab_focus();
        }
        EscapeAction::CloseChat => {
            if inner.discussion.borrow().is_some() {
                return_from_discussion(inner);
            } else {
                close_view(inner);
            }
        }
    }
}

/// True when keyboard focus is the history list or one of its rows.
fn focus_is_in_history(inner: &Rc<Inner>) -> bool {
    focus::is_within(&view_window(inner), &[inner.list.clone().upcast()])
}

/// Notes every key pressed in the shell window or in the conversation, which
/// is all the first page of a history needs to know to leave focus alone.
/// The conversation's own root covers split view's window; the shell window
/// covers the chat list. Captured, so a key a widget then handles counts too.
/// The key that opens a chat counts as well, but `open_scope` clears the note
/// after it.
fn wire_key_watch(inner: &Rc<Inner>, root: &gtk::Box) {
    for widget in [root.upcast_ref::<gtk::Widget>(), inner.window.upcast_ref()] {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(inner);
        keys.connect_key_pressed(move |_, key, _, _| {
            use gtk::gdk::Key;
            // A modifier held on its own moves nothing.
            let modifier = matches!(
                key,
                Key::Shift_L
                    | Key::Shift_R
                    | Key::Control_L
                    | Key::Control_R
                    | Key::Alt_L
                    | Key::Alt_R
                    | Key::Super_L
                    | Key::Super_R
                    | Key::Meta_L
                    | Key::Meta_R
                    | Key::ISO_Level3_Shift
                    | Key::Caps_Lock
            );
            if !modifier {
                if let Some(inner) = weak.upgrade() {
                    inner.keyed_since_open.set(true);
                }
            }
            glib::Propagation::Proceed
        });
        widget.add_controller(keys.clone());
        if widget == inner.window.upcast_ref::<gtk::Widget>() {
            *inner.window_key_watch.borrow_mut() = Some(keys);
        }
    }
}

/// Whether the first page of the conversation just opened may move focus to
/// its first unread or newest row (`tg_core::interaction::first_page_takes_focus`).
fn first_page_takes_focus(inner: &Rc<Inner>) -> bool {
    use tg_core::interaction::FocusOnArrival;
    let focus = match gtk::prelude::GtkWindowExt::focus(&view_window(inner)) {
        None => FocusOnArrival::Nowhere,
        Some(widget) if !widget.is_mapped() => FocusOnArrival::Nowhere,
        Some(_) if focus_is_in_history(inner) => FocusOnArrival::InHistory,
        Some(_) => FocusOnArrival::Elsewhere,
    };
    tg_core::interaction::first_page_takes_focus(inner.keyed_since_open.get(), focus)
}

fn wire_composer(inner: &Rc<Inner>) {
    let buffer = inner.composer_view.buffer();
    buffer.connect_changed(clone!(
        #[weak]
        inner,
        move |buffer| {
            if inner.programmatic_edit.get() || inner.chat_id.get() == 0 {
                return;
            }
            let formatted = formatted_text_from_buffer(buffer);
            inner
                .composer
                .borrow_mut()
                .set_formatted_text_from_user(formatted);
            schedule_draft_flush(&inner);
        }
    ));

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| {
            use gtk::gdk::Key;
            let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            // While the completion list is showing it owns the keys that
            // drive it. Everything else — typing, Enter, Escape — carries on
            // meaning what it always meant, which is what lets the user
            // ignore the list and keep writing.
            if completion_is_open(&inner) {
                match key {
                    Key::Down | Key::KP_Down => {
                        step_command_selection(&inner, 1);
                        return glib::Propagation::Stop;
                    }
                    Key::Up | Key::KP_Up => {
                        step_command_selection(&inner, -1);
                        return glib::Propagation::Stop;
                    }
                    Key::Tab | Key::KP_Tab | Key::ISO_Left_Tab
                        if !shift && accept_command_completion(&inner) =>
                    {
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }
            match key {
                Key::ISO_Left_Tab | Key::Tab | Key::KP_Tab if shift => {
                    // Reactions are an optional forward-only detail stop.
                    // The stable reverse path is Emoji, Attach when allowed,
                    // then the message history.
                    focus_emoji_button(&inner);
                    glib::Propagation::Stop
                }
                // Which of Enter and Ctrl+Enter sends is the user's choice;
                // Shift+Enter always inserts a line break.
                Key::Return | Key::KP_Enter if !shift && ctrl != inner.send_by_enter.get() => {
                    submit_composer(&inner);
                    glib::Propagation::Stop
                }
                Key::Up if composer_empty_at_start(&inner) => {
                    start_edit_last(&inner);
                    glib::Propagation::Stop
                }
                // Escape is handled once, at the window (see wire_escape).
                Key::Page_Up => {
                    focus_history_edge(&inner, true);
                    glib::Propagation::Stop
                }
                Key::Page_Down => {
                    focus_history_edge(&inner, false);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    inner.composer_view.add_controller(keys);
}

fn composer_empty_at_start(inner: &Rc<Inner>) -> bool {
    let buffer = inner.composer_view.buffer();
    buffer.char_count() == 0 && inner.composer.borrow().header == ComposerHeader::None
}

fn submit_composer(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    if chat_id == 0 {
        return;
    }
    let buffer = inner.composer_view.buffer();
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    if text.trim().is_empty() {
        return;
    }
    let header = inner.composer.borrow().header.clone();
    let formatted = formatted_text_from_buffer(&buffer);
    match header {
        ComposerHeader::Edit {
            message_id,
            text: edit,
        } => {
            let Some(edited) = inner.session.edited_text(&edit, &formatted) else {
                // No-op edit: just close the header (MESSAGE_NOT_MODIFIED
                // avoidance).
                inner.composer.borrow_mut().clear_after_send();
                sync_header_ui(inner);
                sync_composer_text(inner);
                apply_draft_after_edit(inner);
                return;
            };
            // The edit this answer belongs to. By the time it comes the user
            // may have cancelled it, begun another or left the chat or
            // scope; the box then holds a draft the answer must not clear.
            // A failure is said whatever the box holds now.
            let generation = inner.scope_generation.get();
            let ticket = inner.composer.borrow().edit_ticket();
            if ticket.is_some() && inner.edit_in_flight.get() == ticket {
                inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-edit-saving"));
                return;
            }
            inner.edit_in_flight.set(ticket);
            glib::spawn_future_local(clone!(
                #[strong]
                inner,
                async move {
                    let result = inner
                        .session
                        .edit_formatted_text(chat_id, message_id, &edited)
                        .await;
                    if inner.edit_in_flight.get() == ticket {
                        inner.edit_in_flight.set(None);
                    }
                    match result {
                        Ok(()) => {
                            // Said whatever the box shows now, as a failure
                            // is: nothing else tells the user it was saved.
                            inner
                                .announcer
                                .announce(Class::Info, &t!("chat-view-edit-saved"));
                            let same_scope = inner.chat_id.get() == chat_id
                                && inner.scope_generation.get() == generation;
                            let finished = same_scope
                                && ticket.is_some_and(|ticket| {
                                    inner.composer.borrow_mut().finish_edit(ticket)
                                });
                            if finished {
                                sync_header_ui(&inner);
                                sync_composer_text(&inner);
                                apply_draft_after_edit(&inner);
                            }
                        }
                        Err(e) => {
                            inner.announcer.announce(
                                Class::Urgent,
                                &t!("chat-view-edit-failed", error = e.to_string()),
                            );
                        }
                    }
                }
            ));
        }
        header => {
            let reply_to = match header {
                ComposerHeader::Reply { message_id, .. } => Some(message_id),
                _ => None,
            };
            // Clear immediately (no optimistic rows — TDLib's pending
            // message arrives via update within milliseconds).
            inner.composer.borrow_mut().clear_after_send();
            sync_header_ui(inner);
            sync_composer_text(inner);
            glib::spawn_future_local(clone!(
                #[strong]
                inner,
                async move {
                    if let Err(failure) = inner
                        .session
                        .send_formatted_text(chat_id, topic, reply_to, &formatted)
                        .await
                    {
                        let error = failure.error.to_string();
                        let refusal = if failure.sent_parts == 0 {
                            t!("chat-view-send-failed-error", error = error)
                        } else {
                            t!(
                                "chat-view-send-failed-partly",
                                sent = failure.sent_parts,
                                parts = failure.parts,
                                error = error
                            )
                        };
                        // Keep what did not go, so nothing is lost and nothing
                        // already in the chat is sent twice — but never in a
                        // box that now belongs to another conversation, or
                        // over what the user has written since.
                        let unsent = failure.unsent;
                        let on_screen =
                            inner.chat_id.get() == chat_id && current_topic(&inner) == topic;
                        let draft_taken = topic.is_none()
                            && inner
                                .session
                                .store
                                .chat(chat_id)
                                .is_some_and(|chat| chat.draft.is_some());
                        let place = tg_core::interaction::unsent_place(
                            on_screen,
                            composer_empty_at_start(&inner),
                            draft_taken,
                        );
                        let kept = match place {
                            UnsentPlace::MessageBox => {
                                inner.programmatic_edit.set(true);
                                let buffer = inner.composer_view.buffer();
                                buffer.set_text(&unsent.text);
                                apply_named_mentions_from_formatted(&buffer, &unsent);
                                inner.programmatic_edit.set(false);
                                inner
                                    .composer
                                    .borrow_mut()
                                    .set_formatted_text_from_user(unsent);
                                t!("chat-view-send-unsent-box")
                            }
                            UnsentPlace::Draft => {
                                inner.session.set_draft(
                                    chat_id,
                                    topic,
                                    Some(Draft {
                                        reply_to_message_id: None,
                                        text: unsent,
                                    }),
                                );
                                t!("chat-view-send-unsent-draft")
                            }
                            UnsentPlace::Clipboard => {
                                inner.composer_view.clipboard().set_text(&unsent.text);
                                t!("chat-view-send-unsent-clipboard")
                            }
                        };
                        inner.announcer.announce(
                            Class::Urgent,
                            &t!("chat-view-send-failed-kept", refusal = refusal, kept = kept),
                        );
                    }
                }
            ));
        }
    }
}

fn start_edit_last(inner: &Rc<Inner>) {
    // Up in an empty composer edits the last own message
    // (`EditLastMessage`); TDLib's messageProperties decides editability.
    let chat_id = inner.chat_id.get();
    let last_own = {
        let loader = inner.loader.borrow();
        loader
            .window
            .rows()
            .iter()
            .rev()
            .filter_map(Row::message)
            .find(|m| m.is_outgoing && m.text().is_some())
            .cloned()
    };
    let Some(message) = last_own else {
        return;
    };
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let editable = inner
                .session
                .get_message_properties(chat_id, message.id)
                .await
                .is_ok_and(|p| p.can_be_edited);
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !editable {
                inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-edit-too-late"));
                return;
            }
            begin_edit_ui(&inner, &message);
        }
    ));
}

fn begin_edit_ui(inner: &Rc<Inner>, message: &Message) {
    let Some(text) = message.text() else {
        return;
    };
    let formatted = message
        .formatted_text()
        .cloned()
        .unwrap_or_else(|| tg_core::types::FormattedText::plain(text));
    // The box holds the message as Markdown where that reads back exactly,
    // otherwise as it reads; either way an unchanged edit is the message.
    let edit = inner.session.edit_text(&formatted);
    inner.composer.borrow_mut().begin_edit(message.id, edit);
    sync_header_ui(inner);
    sync_composer_text(inner);
    inner.composer_view.grab_focus();
    inner
        .announcer
        .announce(Class::Info, &tg_summary::editing_announcement(text));
}

fn begin_reply_ui(inner: &Rc<Inner>, message: &Message) {
    // No message box, no reply: focus must never be sent to a hidden widget,
    // and a reply header over nothing would be a promise of a send that
    // cannot happen.
    if !inner.rights.get().text {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-reply-not-allowed"));
        return;
    }
    let sender = inner.session.store.sender_name(message);
    let preview = tg_summary::content_summary(&message.content);
    let started = inner
        .composer
        .borrow_mut()
        .begin_reply(message.id, sender.clone(), preview);
    // An edit holds the composer, and stays: saying "Replying to" here
    // would describe a header the box does not have.
    if !started {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-reply-while-editing"));
        return;
    }
    sync_header_ui(inner);
    inner.composer_view.grab_focus();
    let text = if sender.is_empty() {
        t!("chat-view-replying-to-message")
    } else {
        t!("chat-view-replying-to", name = sender)
    };
    inner.announcer.announce(Class::Info, &text);
}

/// The message box's name with no reply or edit header: **Comment** in a
/// channel post's comments, **Message** everywhere else.
fn composer_name(inner: &Inner) -> String {
    if inner.discussion.borrow().is_some() {
        t!("chat-view-composer-comment")
    } else {
        t!("chat-view-composer")
    }
}

fn sync_header_ui(inner: &Rc<Inner>) {
    let composer = inner.composer.borrow();
    match &composer.header {
        ComposerHeader::None => {
            inner.header_revealer.set_reveal_child(false);
            inner.header_label.set_label("");
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Label(&composer_name(inner))]);
        }
        ComposerHeader::Reply {
            sender, preview, ..
        } => {
            let text = reply_header_text(sender, preview);
            inner.header_label.set_label(&text);
            inner.header_revealer.set_reveal_child(true);
            let a11y = t!("chat-view-composer-replying", header = text);
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Label(&a11y)]);
        }
        ComposerHeader::Edit { .. } => {
            inner.header_label.set_label(&t!("chat-view-editing"));
            inner.header_revealer.set_reveal_child(true);
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Label(&t!(
                    "chat-view-composer-editing"
                ))]);
        }
    }
}

/// The line above the message box while a reply is written.
fn reply_header_text(sender: &str, preview: &str) -> String {
    if preview.is_empty() {
        t!("chat-view-replying-to", name = sender)
    } else {
        t!(
            "chat-view-replying-to-preview",
            name = sender,
            preview = preview
        )
    }
}

fn sync_composer_text(inner: &Rc<Inner>) {
    let formatted = inner.composer.borrow().formatted_text();
    close_command_completion(inner);
    inner.programmatic_edit.set(true);
    let buffer = inner.composer_view.buffer();
    buffer.set_text(&formatted.text);
    apply_named_mentions_from_formatted(&buffer, &formatted);
    inner.programmatic_edit.set(false);
}

/// Returns whether the box changed (and was announced, unless the draft was
/// cleared).
fn apply_draft_to_ui(inner: &Rc<Inner>, draft: Option<&Draft>, remote: bool) -> bool {
    let changed = inner.composer.borrow_mut().apply_draft(draft, remote);
    if !changed {
        return false;
    }
    // Resolve the reply header's display strings from available data.
    let reply_id = match inner.composer.borrow().header {
        ComposerHeader::Reply { message_id, .. } => Some(message_id),
        _ => None,
    };
    if let Some(id) = reply_id {
        let target = inner
            .loader
            .borrow()
            .window
            .get_message(id)
            .cloned()
            .or_else(|| inner.session.cached_message(inner.chat_id.get(), id));
        if let Some(target) = target {
            let sender = inner.session.store.sender_name(&target);
            let preview = tg_summary::content_summary(&target.content);
            inner.composer.borrow_mut().begin_reply(id, sender, preview);
        }
    }
    sync_header_ui(inner);
    sync_composer_text(inner);
    if let Some(draft) = draft {
        inner
            .announcer
            .announce(Class::Info, &tg_summary::draft_restored_announcement(draft));
    }
    true
}

/// Once an edit has let go of the box: the draft it set aside is back as it
/// was when the edit began, but another device may have saved a newer one
/// meanwhile, which the edit kept out. The chat's draft as the store now has
/// it is applied as that device's would have been — over a draft the server
/// already had, never over one still unsaved — with its reply header and
/// "Draft" announcement. Only the chat itself has a draft the store keeps
/// current (as in the `ChatUpdated` handler); a thread's or topic's is read
/// when it opens. After any other header change the composer is dirty, so
/// this changes nothing. Returns whether the box changed.
fn apply_draft_after_edit(inner: &Rc<Inner>) -> bool {
    if current_topic(inner).is_some() {
        return false;
    }
    inner
        .session
        .store
        .chat(inner.chat_id.get())
        .is_some_and(|chat| apply_draft_to_ui(inner, chat.draft.as_ref(), true))
}

fn schedule_draft_flush(inner: &Rc<Inner>) {
    crate::timers::debounce(
        inner,
        |inner| &inner.draft_timer,
        Duration::from_millis(DRAFT_DEBOUNCE_MS),
        flush_draft,
    );
}

fn flush_draft(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    if let Some(draft) = inner.composer.borrow_mut().draft_to_flush() {
        inner
            .session
            .set_draft(chat_id, current_topic(inner), draft);
    }
}

// ---------------------------------------------------------------------------
// Voice messages: inline playback and recording
// ---------------------------------------------------------------------------

/// Plays or pauses the focused voice message without leaving the history.
///
/// This is why Space does not always mean "select": a listener reaches a
/// voice message and presses Space, and expects it to play — opening a
/// separate window first is a step nobody asks for. Multi-select is still
/// reachable on a voice message through the context menu's *Select*, and
/// Space keeps toggling once selection mode is on.
fn toggle_voice_playback(inner: &Rc<Inner>, message: &Message) {
    let token = format!("m:{}", message.id);
    if inner.player.token().as_deref() == Some(token.as_str()) {
        let state = inner.player.toggle();
        inner.announcer.announce(
            Class::Info,
            &match state {
                PlayerState::Playing => t!("chat-view-voice-playing"),
                PlayerState::Paused => t!("chat-view-voice-paused"),
                PlayerState::Idle => t!("chat-view-voice-stopped"),
            },
        );
        return;
    }

    let Some((kind, file)) = message.content.media() else {
        return;
    };
    let file_id = file.id;
    let needs_download = file.ready_path().is_none();
    let pending_download = if needs_download {
        match inner
            .pending_media_downloads
            .begin(file_id, media::DownloadPurpose::Play)
        {
            Ok(pending) => Some(pending),
            Err(purpose) => {
                inner.announcer.announce(
                    Class::Info,
                    &media::still_downloading(
                        &inner.session,
                        file_id,
                        t!("chat-view-voice-already-downloading"),
                        purpose,
                    ),
                );
                return;
            }
        }
    } else {
        None
    };
    let duration = match &message.content {
        tg_core::types::MessageContent::VoiceNote { duration, .. } => *duration,
        _ => 0,
    };
    if needs_download {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-voice-downloading"));
    }
    if needs_download {
        watch_download(inner, file_id);
    }
    let chat_id = inner.chat_id.get();
    let message_id = message.id;
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            // Keep the reservation until every success and failure path finishes.
            let _pending_download = pending_download;
            let file = match inner.session.ensure_local_file(file_id).await {
                Ok(file) => file,
                Err(e) => {
                    tracing::warn!(error = %e, "voice note download failed");
                    inner
                        .announcer
                        .announce(Class::Urgent, &t!("chat-view-voice-download-failed"));
                    return;
                }
            };
            let Some(path) = file.ready_path() else {
                inner
                    .announcer
                    .announce(Class::Urgent, &t!("chat-view-voice-unavailable"));
                return;
            };
            if inner.chat_id.get() != chat_id {
                return;
            }
            // Clears "Not played", exactly as opening it in any other client
            // does.
            if matches!(kind, MediaKind::Voice | MediaKind::VideoNote) {
                inner.session.open_message_content(chat_id, message_id);
            }
            let rate = inner.default_speed.get();
            if inner.player.play(&token, path, rate) {
                let speed = tg_summary::playback_speed_announcement(rate);
                let text = if duration > 0 {
                    t!(
                        "chat-view-voice-playing-length",
                        length = tg_summary::format_duration(duration),
                        speed = speed
                    )
                } else {
                    t!("chat-view-voice-playing-message", speed = speed)
                };
                inner.announcer.announce(Class::Info, &text);
            }
        }
    ));
}

/// Steps the playing voice message's rate. The default in Settings is left
/// alone: a rate chosen for one long message should not silently become the
/// rate every future message starts at.
fn step_voice_speed(inner: &Rc<Inner>, faster: bool) {
    if inner.player.state() == PlayerState::Idle {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-voice-none-playing"));
        return;
    }
    let current = inner.player.rate();
    match step_playback_speed(current, faster) {
        Some(rate) => {
            inner.player.set_rate(rate);
            inner
                .announcer
                .announce(Class::Info, &tg_summary::playback_speed_announcement(rate));
        }
        None => {
            let speed = tg_summary::playback_speed_announcement(current);
            inner.announcer.announce(
                Class::Info,
                &if faster {
                    t!("chat-view-voice-fastest", speed = speed)
                } else {
                    t!("chat-view-voice-slowest", speed = speed)
                },
            )
        }
    }
}

/// True when the focused row is a voice message.
fn voice_message(message: Option<&Message>) -> Option<&Message> {
    message.filter(|m| matches!(m.content, tg_core::types::MessageContent::VoiceNote { .. }))
}

fn wire_recording(inner: &Rc<Inner>, button: &gtk::Button, root: &gtk::Box) {
    button.connect_clicked(clone!(
        #[weak]
        inner,
        move |_| toggle_recording(&inner)
    ));

    // Record (Ctrl+R) anywhere in the conversation, in the capture phase, so
    // it works from the composer, the history and the button alike.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, state| {
            if pressed(&inner, Command::RecordVoice, controller, key, state) {
                toggle_recording(&inner);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    root.add_controller(keys);
}

/// Whether a key press is `command`'s shortcut in the keymap in force.
fn pressed(
    inner: &Inner,
    command: Command,
    controller: &gtk::EventControllerKey,
    key: gtk::gdk::Key,
    state: gtk::gdk::ModifierType,
) -> bool {
    crate::keymap::chord_of(controller, key, state)
        .is_some_and(|chord| inner.prefs.keymap().matches(command, &chord))
}

/// Rewrites every description in the conversation that names a changeable
/// key, so none of them goes on naming a key the user has since moved.
fn describe_shortcuts(inner: &Inner) {
    let keymap = inner.prefs.keymap();
    inner
        .list
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::history_key_description(&keymap),
        )]);
    inner
        .record_button
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::record_button_description(&keymap),
        )]);
    inner
        .attach_button
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::attach_button_description(&keymap),
        )]);
    inner
        .emoji_button
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::emoji_button_description(&keymap),
        )]);
    inner
        .voice_call_button
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::voice_call_button_description(&keymap),
        )]);
    inner
        .video_call_button
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::video_call_button_description(&keymap),
        )]);
    inner
        .video_chat_button
        .update_property(&[gtk::accessible::Property::Description(
            &tg_summary::video_chat_button_description(&keymap),
        )]);
}

/// The Record shortcut and the button are the same switch: start, then stop
/// *and send*.
fn toggle_recording(inner: &Rc<Inner>) {
    if inner.recorder.borrow().is_some() {
        finish_recording(inner);
    } else {
        start_recording(inner);
    }
}

fn start_recording(inner: &Rc<Inner>) {
    if inner.chat_id.get() == 0 {
        return;
    }
    if !inner.rights.get().voice {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-voice-not-allowed"));
        return;
    }
    // Recording while a voice message plays would put both through the same
    // speakers and into the same microphone.
    inner.player.stop();

    match Recorder::start(&crate::voice::recording_directory(), &inner.audio) {
        Ok(recorder) => {
            // A microphone lost mid-recording is said when it happens, not
            // when the user finally stops talking into it.
            let weak = Rc::downgrade(inner);
            recorder.connect_failure(move || {
                if let Some(inner) = weak.upgrade() {
                    recording_failed(&inner);
                }
            });
            *inner.recorder.borrow_mut() = Some(recorder);
            set_record_button(inner, true);
            inner.announcer.announce(
                Class::Urgent,
                &tg_summary::recording_status(&inner.prefs.keymap()),
            );
        }
        Err(reason) => inner.announcer.announce(Class::Urgent, &reason),
    }
}

fn finish_recording(inner: &Rc<Inner>) {
    let Some(recorder) = inner.recorder.borrow_mut().take() else {
        return;
    };
    set_record_button(inner, false);
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    let reply_to = match inner.composer.borrow().header {
        ComposerHeader::Reply { message_id, .. } => Some(message_id),
        _ => None,
    };
    let recording = match recorder.finish() {
        Ok(recording) => recording,
        Err(reason) => {
            inner.announcer.announce(Class::Urgent, &reason);
            return;
        }
    };
    inner.announcer.announce(
        Class::Info,
        &t!(
            "chat-view-voice-sending",
            length = tg_summary::format_duration(recording.duration)
        ),
    );
    // The reply header has been consumed by the voice message, exactly as a
    // typed reply would consume it.
    if reply_to.is_some() {
        inner.composer.borrow_mut().cancel_header();
        sync_header_ui(inner);
    }
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = inner
                .session
                .send_voice_note(
                    chat_id,
                    topic,
                    reply_to,
                    &recording.path,
                    recording.duration,
                    &recording.waveform,
                )
                .await;
            if let Err(e) = result {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-voice-send-failed", error = e.to_string()),
                );
            }
        }
    ));
}

/// The recorder's pipeline failed: nothing more is being recorded and the
/// file cannot be finished, so it is thrown away and the button goes back.
fn recording_failed(inner: &Rc<Inner>) {
    let Some(recorder) = inner.recorder.borrow_mut().take() else {
        return;
    };
    recorder.cancel();
    set_record_button(inner, false);
    inner
        .announcer
        .announce(Class::Urgent, &t!("voice-recording-interrupted"));
}

fn cancel_recording(inner: &Rc<Inner>) {
    let Some(recorder) = inner.recorder.borrow_mut().take() else {
        return;
    };
    recorder.cancel();
    set_record_button(inner, false);
    inner
        .announcer
        .announce(Class::Urgent, &t!("chat-view-recording-cancelled"));
}

/// The button says what pressing it does next, not what state it is in — a
/// screen reader reads the label, and "Recording…" would leave the user
/// guessing whether pressing it stops or restarts.
/// The record button's picture: a microphone, and while recording, send —
/// which is what pressing it then does.
const RECORD_ICONS: &[&str] = &["audio-input-microphone-symbolic"];
const RECORDING_ICONS: &[&str] = &["document-send-symbolic", "mail-send-symbolic"];

fn set_record_button(inner: &Rc<Inner>, recording: bool) {
    let label = if recording {
        t!("chat-view-record-button-stop")
    } else {
        t!("chat-view-record-button")
    };
    let icons = if recording {
        RECORDING_ICONS
    } else {
        RECORD_ICONS
    };
    style::set_button_icon(&inner.record_button, icons, &label);
    inner.record_tooltip.set(&label);
    inner
        .record_button
        .update_property(&[gtk::accessible::Property::Label(&label)]);
}

/// Moves focus onto the Attach button, or reports that there is none to move
/// to — the chat refuses every kind of attachment, so the button is hidden
/// and the caller should skip the rung entirely.
fn focus_attach_button(inner: &Rc<Inner>) -> bool {
    if !inner.attach_button.get_visible() {
        return false;
    }
    inner.attach_button.grab_focus()
}

fn focus_emoji_button(inner: &Rc<Inner>) -> bool {
    inner.emoji_button.get_visible() && inner.emoji_button.grab_focus()
}

/// Shift+Tab from Emoji reaches Attach when it exists, otherwise the last
/// visible message. Forward Tab is GTK's natural child order into Message.
fn wire_emoji_navigation(inner: &Rc<Inner>, root: &gtk::Box) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| {
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            if key == gtk::gdk::Key::ISO_Left_Tab
                || (matches!(key, gtk::gdk::Key::Tab | gtk::gdk::Key::KP_Tab) && shift)
            {
                if !focus_attach_button(&inner) {
                    focus_history_edge(&inner, false);
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    inner.emoji_button.add_controller(keys);

    // Like Attach, this is bound to the conversation root: the shortcut
    // cannot fire when no conversation page exists.
    let shortcut = gtk::EventControllerKey::new();
    shortcut.set_propagation_phase(gtk::PropagationPhase::Capture);
    shortcut.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, state| {
            if pressed(&inner, Command::EmojiPicker, controller, key, state)
                && inner.rights.get().text
            {
                if let Some(picker) = inner.emoji_picker.borrow().as_ref() {
                    picker.present();
                }
                glib::Propagation::Stop
            } else if inner.chat_id.get() != 0
                && !inner.dialog_open.get()
                && pressed(&inner, Command::PinnedMessages, controller, key, state)
            {
                present_pinned_messages(&inner);
                glib::Propagation::Stop
            } else if inner.chat_id.get() != 0
                && !inner.dialog_open.get()
                && pressed(&inner, Command::RecentActions, controller, key, state)
            {
                present_recent_actions(&inner);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    root.add_controller(shortcut);
}

/// Builds the `attach::Ctx` for right now. The open chat and the composer's
/// reply header both move under it, so it is never cached.
fn attach_context(inner: &Rc<Inner>) -> attach::Ctx {
    let for_modal = Rc::clone(inner);
    let for_focus = Rc::clone(inner);
    attach::Ctx {
        session: Arc::clone(&inner.session),
        window: view_window(inner),
        announcer: inner.announcer.clone(),
        chat_id: inner.chat_id.get(),
        topic: current_topic(inner),
        reply_to: inner.composer.borrow().reply_to(),
        rights: inner.attach_rights.get(),
        set_modal: Rc::new(move |open| for_modal.dialog_open.set(open)),
        // Back to the button rather than the composer: the user came from
        // somewhere and a cancelled menu should not move them.
        restore_focus: Rc::new(move || {
            if !focus_attach_button(&for_focus) {
                for_focus.composer_view.grab_focus();
            }
        }),
    }
}

fn open_attach_menu(inner: &Rc<Inner>) {
    if inner.chat_id.get() == 0 || !inner.rights.get().text || !inner.attach_rights.get().any() {
        return;
    }
    let anchor: gtk::Widget = inner.attach_button.clone().upcast();
    attach::present_menu(&anchor, attach_context(inner));
}

/// The button and its shortcut. The shortcut is bound on the conversation
/// root, which is attached to the window only while a chat is open — so the
/// key does nothing on the chat list without any state check, for the same
/// reason the button is not there either.
fn wire_attach(inner: &Rc<Inner>, root: &gtk::Box) {
    inner.attach_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |_| open_attach_menu(&inner)
    ));

    // Shift+Tab off the button goes back to the message the user came from.
    // Tab forward is left to GTK: Emoji is simply the next widget.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| {
            use gtk::gdk::Key;
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            match key {
                Key::ISO_Left_Tab => {
                    focus_history_edge(&inner, false);
                    glib::Propagation::Stop
                }
                Key::Tab | Key::KP_Tab if shift => {
                    focus_history_edge(&inner, false);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    inner.attach_button.add_controller(keys);

    let shortcut = gtk::EventControllerKey::new();
    shortcut.set_propagation_phase(gtk::PropagationPhase::Capture);
    shortcut.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, state| {
            if pressed(&inner, Command::Attach, controller, key, state) {
                open_attach_menu(&inner);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    root.add_controller(shortcut);
}

fn wire_discussion_join(inner: &Rc<Inner>) {
    inner.discussion_join_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |button| {
            let chat_id = inner.chat_id.get();
            if chat_id == 0 || inner.discussion.borrow().is_none() {
                return;
            }
            // The button stays sensitive: it holds the keyboard, and an
            // insensitive widget drops focus — after which the message box
            // the join brings could not be focused either, since that
            // follows the button's focus (`apply_send_rights`).
            let generation = inner.scope_generation.get();
            if inner.join_in_flight.get() == Some(generation) {
                return;
            }
            inner.join_in_flight.set(Some(generation));
            let button = button.clone();
            let inner = Rc::clone(&inner);
            glib::spawn_future_local(async move {
                let result = inner.session.join_chat(chat_id).await;
                if inner.join_in_flight.get() == Some(generation) {
                    inner.join_in_flight.set(None);
                }
                match result {
                    Ok(ChatJoin::Joined(_)) => inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-discussion-joined")),
                    Ok(ChatJoin::RequestSent) => {
                        // Still focused and pressable: pressing it again asks
                        // again, which TDLib answers the same way.
                        if inner.scope_generation.get() == generation {
                            let sent = t!("chat-view-discussion-request-button");
                            button.set_label(&sent);
                            button.update_property(&[gtk::accessible::Property::Label(&sent)]);
                        }
                        inner
                            .announcer
                            .announce(Class::Info, &t!("chat-view-discussion-request-sent"));
                        return;
                    }
                    Ok(ChatJoin::ApprovalRequired) => inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-discussion-needs-bot")),
                    Ok(ChatJoin::Declined) => inner
                        .announcer
                        .announce(Class::Urgent, &t!("chat-view-discussion-declined")),
                    Ok(ChatJoin::Unsupported(_)) => inner
                        .announcer
                        .announce(Class::Urgent, &t!("chat-view-discussion-join-failed")),
                    Err(error) => inner.announcer.announce(
                        Class::Urgent,
                        &t!(
                            "chat-view-discussion-join-failed-error",
                            error = error.to_string()
                        ),
                    ),
                }
                if inner.scope_generation.get() == generation {
                    if let Some(chat) = inner.session.store.chat(chat_id) {
                        apply_send_rights(&inner, scope_send_rights(&inner, &chat), false);
                    }
                }
            });
        }
    ));

    wire_shift_tab_to_history(inner, &inner.discussion_join_button);
}

/// Shift+Tab from a control standing where the message box would be — Join,
/// or Unblock — goes back to the history, which is the region before it in
/// the tab order. Captured, because the button's own handler would otherwise
/// let GTK walk to whatever happens to follow.
fn wire_shift_tab_to_history(inner: &Rc<Inner>, widget: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, state| {
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            if key == gtk::gdk::Key::ISO_Left_Tab
                || (matches!(key, gtk::gdk::Key::Tab | gtk::gdk::Key::KP_Tab) && shift)
            {
                focus_history_edge(&inner, false);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    widget.as_ref().add_controller(keys);
}

/// The conversation's own unblock. It asks the same question the chat list
/// asks before unblocking, because the answer is the same either way: this
/// person may message and call again.
fn wire_unblock(inner: &Rc<Inner>) {
    inner.unblock_button.connect_clicked(clone!(
        #[weak]
        inner,
        move |button| {
            let chat_id = inner.chat_id.get();
            let Some(chat) = inner.session.store.chat(chat_id) else {
                return;
            };
            // One at a time, and never a second dialog over the first: the
            // button stays sensitive throughout, because an insensitive
            // widget cannot hold focus and this one is where the keyboard is
            // standing.
            if inner.dialog_open.get() {
                return;
            }
            let bot = matches!(
                inner.session.store.send_rights(chat_id).restriction,
                Some(SendRestriction::Blocked { bot: true })
            );
            let title = display_title(&inner, &chat);
            let dialog = adw::AlertDialog::new(
                Some(&tg_summary::block_confirmation_heading(&title, false)),
                Some(&tg_summary::block_confirmation_body(&title, false, bot)),
            );
            dialog.add_response("cancel", &t!("common-cancel"));
            dialog.add_response("unblock", &ChatAction::Unblock { bot }.label());
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let button = button.clone();
            let inner = Rc::clone(&inner);
            glib::spawn_future_local(async move {
                // While the dialog is up it owns Escape (its close response),
                // or the window's capture-phase handler would close the whole
                // conversation behind it.
                inner.dialog_open.set(true);
                let answer = dialog.choose_future(Some(&view_window(&inner))).await;
                inner.dialog_open.set(false);
                if answer != "unblock" {
                    if button.is_visible() {
                        button.grab_focus();
                    }
                    return;
                }
                match inner.session.set_chat_blocked(&chat, false).await {
                    Ok(()) => inner
                        .announcer
                        .announce(Class::Info, &tg_summary::block_announcement(&title, false)),
                    Err(error) => {
                        inner.announcer.announce(
                            Class::Urgent,
                            &t!("chat-view-unblock-failed", error = error.to_string()),
                        );
                        // Nothing changed, so the button is still the place
                        // the user is standing.
                        if button.is_visible() {
                            button.grab_focus();
                        }
                    }
                }
                // On success `updateChatBlockList` brings the message box
                // back, and `apply_send_rights` moves focus into it — which
                // it can only see because the button still had focus here.
            });
        }
    ));

    wire_shift_tab_to_history(inner, &inner.unblock_button);
}

/// The read-only field that stands where the message box would be. An entry,
/// not a text view: its text is one line however narrow the window, so a
/// screen reader reads the whole reason on arrival and not its first line.
/// It is named after the box, which is what the user tabbed there to find,
/// and says nothing itself about being read-only, because Orca does.
fn restriction_field() -> gtk::Entry {
    let field = gtk::Entry::builder()
        .editable(false)
        .visible(false)
        .css_classes(["composer-note"])
        .build();
    field.update_property(&[gtk::accessible::Property::Label(&t!("chat-view-composer"))]);
    field
}

/// Puts focus where the message box is, or on what stands in its place, or
/// on the history where the view has neither. Never on the hidden box.
fn focus_composer_place(inner: &Inner) {
    if inner.rights.get().text {
        inner.composer_view.grab_focus();
    } else if inner.discussion_join_button.is_visible() {
        inner.discussion_join_button.grab_focus();
    } else if inner.unblock_button.is_visible() {
        inner.unblock_button.grab_focus();
    } else if inner
        .restriction_field
        .upcast_ref::<gtk::Widget>()
        .is_visible()
    {
        inner.restriction_field.grab_focus();
    } else {
        focus::focus_list(&inner.list);
    }
}

/// Applies what the chat allows: no message box at all where the user cannot
/// write, no recorder where voice notes in particular are refused. `opening`
/// is whether the conversation is only now being shown, which decides whether
/// a refusal is spoken (`tg_core::permissions::restriction_is_news`).
fn apply_send_rights(inner: &Rc<Inner>, rights: SendRights, opening: bool) {
    let previous = inner.rights.get();
    // What stands in the message box's place hands focus on when it goes:
    // to the box when it is back, or to whatever replaces it.
    let stand_ins: [gtk::Widget; 3] = [
        inner.discussion_join_button.clone().upcast(),
        inner.unblock_button.clone().upcast(),
        inner.restriction_field.clone().upcast(),
    ];
    let window = view_window(inner);
    let focused_stand_in = stand_ins
        .into_iter()
        .find(|widget| focus::is_within(&window, std::slice::from_ref(widget)));
    inner.rights.set(rights);
    if !rights.voice && inner.recorder.borrow().is_some() {
        cancel_recording(inner);
    }

    // Attachment rights are read from the store beside the send rights, so
    // the button appears and disappears with the message box it sits in.
    let attach = if rights.text {
        scope_attach_rights(inner)
    } else {
        AttachRights::default()
    };
    inner.attach_rights.set(attach);

    inner.composer_box.set_visible(rights.text);
    let had_attach = inner.attach_button.is_visible();
    inner.attach_button.set_visible(attach.any());
    // The key help names the Attach stop only while there is one. Rewritten
    // only when that changes: this runs on every chat update, and a
    // description set again can be spoken again.
    if had_attach != attach.any() {
        describe_composer(inner);
    }
    inner.emoji_button.set_visible(rights.text);
    if !rights.text {
        if let Some(picker) = inner.emoji_picker.borrow().as_ref() {
            picker.close();
        }
    }
    inner.record_button.set_visible(rights.voice);
    let blocked_bot = match rights.restriction {
        Some(SendRestriction::Blocked { bot }) => Some(bot),
        _ => None,
    };
    inner.unblock_button.set_visible(blocked_bot.is_some());
    inner.unblock_button.set_sensitive(true);
    if let Some(bot) = blocked_bot {
        let label = ChatAction::Unblock { bot }.label();
        inner.unblock_button.set_label(&label);
        inner.unblock_button.update_property(&[
            gtk::accessible::Property::Label(&label),
            gtk::accessible::Property::Description(&if bot {
                t!("chat-view-unblock-bot-description")
            } else {
                t!("chat-view-unblock-user-description")
            }),
        ]);
    }
    let join = discussion_join_action(inner);
    inner.discussion_join_button.set_visible(join.is_some());
    inner.discussion_join_button.set_sensitive(true);
    if let Some(join) = join {
        let label = match join {
            DiscussionJoin::Join => t!("chat-view-join-discussion"),
            DiscussionJoin::Request => t!("chat-view-request-discussion"),
        };
        inner.discussion_join_button.set_label(&label);
        inner.discussion_join_button.update_property(&[
            gtk::accessible::Property::Label(&label),
            gtk::accessible::Property::Description(&t!("chat-view-join-discussion-description")),
        ]);
    }
    let reason = rights.restriction.map(|restriction| {
        if join.is_some() {
            t!("chat-view-join-discussion-to-comment")
        } else {
            tg_summary::send_restriction_reason(restriction)
        }
    });
    // One stop in the message box's place: the button where there is one to
    // press, otherwise the field holding the reason.
    let has_button = join.is_some() || blocked_bot.is_some();
    inner
        .restriction_field
        .set_visible(reason.is_some() && !has_button);
    inner
        .restricted_label
        .set_visible(reason.is_some() && has_button);
    let reason = reason.unwrap_or_default();
    // Only a new reason: every chat update comes through here, and setting
    // the text again would move the reading position back to the start.
    if inner.restriction_field.text() != reason {
        inner.restriction_field.set_text(&reason);
    }
    inner.restricted_label.set_label(&reason);
    if tg_core::permissions::restriction_is_news(opening, previous, rights) {
        inner.announcer.announce(Class::Info, &reason);
    }
    // Focus must never be left inside a widget that has just gone away. A
    // conversation that is closing leaves it to the shell, which is about to
    // put it in the chat list.
    if !rights.text && inner.composer_view.has_focus() {
        focus_history_edge(inner, false);
    } else if inner.chat_id.get() != 0
        && focused_stand_in.is_some_and(|widget| !widget.is_visible())
    {
        focus_composer_place(inner);
    }
}

// ---------------------------------------------------------------------------
// History keyboard map
// ---------------------------------------------------------------------------

fn wire_history_keys(inner: &Rc<Inner>) {
    // Enter opens the attached media; on a plain reply it jumps to the
    // quoted original instead.
    inner.list.connect_row_activated(clone!(
        #[weak]
        inner,
        move |_, row| {
            let Some(id) = parse_message_key(&row.widget_name()) else {
                return;
            };
            let Some(message) = inner.loader.borrow().window.get_message(id).cloned() else {
                return;
            };
            if matches!(message.content, MessageContent::Poll(_)) {
                open_poll(&inner, &message);
                return;
            }
            if matches!(message.content, MessageContent::Contact(_)) {
                open_contact_chat(&inner, &message);
                return;
            }
            if let Some((_, file)) = message.content.media() {
                if needs_download(file) {
                    watch_download(&inner, file.id);
                }
                media::open(
                    &inner.session,
                    &media_env(&inner),
                    &inner.pending_media_downloads,
                    &view_window(&inner),
                    &message,
                    inner.default_speed.get(),
                );
                return;
            }
            if message.is_channel_post && message.reply_info.is_some() {
                open_comments(&inner, &message);
                return;
            }
            if let Some(target) = message.reply_to.as_ref().map(|r| r.message_id) {
                jump_to_message(&inner, target, Some(id));
            }
        }
    ));

    // Capture phase: `gtk::ListBox` binds Space and Return to "activate the
    // cursor row" at class level, and class bindings would otherwise run
    // first — Space would open the message instead of ticking its check box.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, state| {
            use gtk::gdk::Key;
            let focused = controller
                .widget()
                .and_downcast::<gtk::ListBox>()
                .and_then(|list| list.focus_child())
                .and_downcast::<gtk::ListBoxRow>();
            let message = focused
                .as_ref()
                .and_then(|row| parse_message_key(&row.widget_name()))
                .and_then(|id| inner.loader.borrow().window.get_message(id).cloned());
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            let control_or_alt = state.intersects(
                gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK,
            );
            // The list's own keys first. None of them can be given to a
            // shortcut (`tg_core::shortcuts::accepts`), so the order here
            // decides nothing.
            match key {
                Key::Up | Key::KP_Up | Key::Down | Key::KP_Down => {
                    // Reactions belong to the row they were opened from;
                    // ordinary arrow reading hides that auxiliary region.
                    // Not a return: an arrow held with Control or Alt may
                    // be a shortcut, and a plain one finds none below and is
                    // left to the list.
                    clear_reaction_list(&inner);
                }
                // Space held with Control or Alt may be a shortcut (Control
                // Space starts selection mode); it is read from the keymap
                // below.
                Key::space | Key::KP_Space if !control_or_alt => {
                    let Some(message) = message else {
                        return glib::Propagation::Proceed;
                    };
                    // Selection mode keeps its promise: once check boxes are
                    // on screen, Space ticks them and nothing else. Outside
                    // it Space plays, and never starts selecting by itself:
                    // that is the selection key's, so Space on a voice
                    // message cannot mean two things.
                    if inner.selection.borrow().is_active() {
                        toggle_selection(&inner, message.id);
                    } else if let Some(voice) = voice_message(Some(&message)) {
                        toggle_voice_playback(&inner, voice);
                    } else {
                        inner.announcer.announce(
                            Class::Info,
                            &tg_summary::selection_mode_hint(&inner.prefs.keymap()),
                        );
                    }
                    return glib::Propagation::Stop;
                }
                // Shift alone: with Control or Alt the arrow may be a shortcut.
                Key::Left | Key::KP_Left | Key::Right | Key::KP_Right
                    if shift && !control_or_alt =>
                {
                    step_voice_speed(&inner, matches!(key, Key::Right | Key::KP_Right));
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
            // Then the history's changeable shortcuts, read from the keymap
            // in force at the moment of the key press.
            let Some(chord) = crate::keymap::chord_of(controller, key, state) else {
                return glib::Propagation::Proceed;
            };
            let history = Category::History.commands();
            let Some(command) = inner.prefs.keymap().command_among(&chord, &history) else {
                return glib::Propagation::Proceed;
            };
            if history_command(&inner, command, message) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    inner.list.add_controller(keys);
}

/// Runs one of the history's shortcuts on the focused message — or, where it
/// acts on the selection, on the selection. Returns whether it did anything;
/// a key that does nothing here is left for GTK.
fn history_command(inner: &Rc<Inner>, command: Command, message: Option<Message>) -> bool {
    match command {
        Command::ReadText => {
            let Some(message) = message else {
                return false;
            };
            present_message_text(inner, &message);
            true
        }
        Command::SelectMessages => {
            if inner.selection.borrow().is_active() {
                leave_selection(inner);
            } else if let Some(message) = message {
                // Entered with the message the user is on ticked, as the
                // menu's Select does: that is the one they meant.
                toggle_selection(inner, message.id);
            } else {
                return false;
            }
            true
        }
        Command::Delete => {
            // In selection mode Delete acts on the whole selection, which is
            // what the check boxes led the user to expect.
            let ids = act_on(inner, message.as_ref());
            if ids.is_empty() {
                return false;
            }
            delete_flow(inner, ids);
            true
        }
        Command::Forward => {
            let ids = act_on(inner, message.as_ref());
            if ids.is_empty() {
                return false;
            }
            forward_flow(inner, ids);
            true
        }
        Command::SaveFile => {
            let Some(message) = message.filter(|message| message.content.media().is_some()) else {
                return false;
            };
            save_flow(inner, message);
            true
        }
        Command::Reply => {
            let Some(message) = message else {
                return false;
            };
            // The menu offers Reply only where `messageProperties` allows it
            // (`actions::message_menu`); the key asks the same question, or
            // it would start a reply the server then refuses to send.
            let inner = inner.clone();
            glib::spawn_future_local(async move {
                let chat_id = inner.chat_id.get();
                let repliable = inner
                    .session
                    .get_message_properties(chat_id, message.id)
                    .await
                    .is_ok_and(|p| p.can_be_replied);
                if inner.chat_id.get() != chat_id {
                    return;
                }
                if repliable {
                    begin_reply_ui(&inner, &message);
                } else {
                    inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-reply-refused"));
                }
            });
            true
        }
        Command::Edit => {
            let Some(message) = message.filter(|message| message.is_outgoing) else {
                return false;
            };
            let inner = inner.clone();
            glib::spawn_future_local(async move {
                let chat_id = inner.chat_id.get();
                let editable = inner
                    .session
                    .get_message_properties(chat_id, message.id)
                    .await
                    .is_ok_and(|p| p.can_be_edited);
                if editable && inner.chat_id.get() == chat_id {
                    begin_edit_ui(&inner, &message);
                } else {
                    inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-edit-refused"));
                }
            });
            true
        }
        Command::RetrySend => {
            let Some(message) =
                message.filter(|message| tg_core::actions::can_retry_send(&message.sending_state))
            else {
                return false;
            };
            resend(inner, message.id);
            true
        }
        Command::CopyText => {
            let ids = act_on(inner, message.as_ref());
            if ids.is_empty() {
                return false;
            }
            copy_flow(inner, ids, || {});
            true
        }
        Command::OpenComments => {
            let Some(message) =
                message.filter(|message| message.is_channel_post && message.reply_info.is_some())
            else {
                return false;
            };
            open_comments(inner, &message);
            true
        }
        // Escape is handled once, at the window (see wire_escape).
        Command::JumpToNewest => {
            jump_to_present_bottom(inner);
            true
        }
        _ => false,
    }
}

fn present_message_text(inner: &Rc<Inner>, message: &Message) {
    if inner.dialog_open.get() {
        return;
    }
    let chat_id = message.chat_id;
    let message_id = message.id;
    let text = tg_summary::selectable_message_text(message);
    // Held from the key press, so a second Ctrl+Return while the server is
    // asked cannot open a second window.
    inner.dialog_open.set(true);
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        // Reading is allowed whatever the flag says — a sighted reader sees a
        // protected message's text too — but copying out of it is not
        // (`messageProperties.can_be_saved`). A failed read counts as "not
        // savable": the dialog still opens, only without its copy.
        let copyable = inner
            .session
            .get_message_properties(chat_id, message_id)
            .await
            .is_ok_and(|properties| properties.can_be_saved);
        if inner.chat_id.get() != chat_id {
            inner.dialog_open.set(false);
            return;
        }
        let refused = {
            let announcer = inner.announcer.clone();
            move || announcer.announce(Class::Info, &tg_summary::not_savable_sentence(1))
        };
        let closing = Rc::clone(&inner);
        crate::message_text::present(
            &view_window(&inner),
            &inner.announcer,
            &text,
            (!copyable).then(|| Box::new(refused) as Box<dyn Fn()>),
            move || {
                closing.dialog_open.set(false);
                if closing.chat_id.get() != chat_id {
                    return;
                }
                let index = closing.loader.borrow().window.index_of(message_id);
                match index.and_then(|index| closing.list.row_at_index(index as i32)) {
                    Some(row) => {
                        row.grab_focus();
                    }
                    None => focus_history(&closing),
                }
            },
        );
    });
}

/// Moves focus into the history from beside it, onto the first or last
/// message on screen (`tg_core::history::visible_message_row`). With none on
/// screen — nothing allocated yet — it goes where any return to the history
/// goes (`focus_history`), never to the list's first row.
fn focus_history_edge(inner: &Rc<Inner>, first_visible: bool) {
    let vadj = inner.scroller.vadjustment();
    let (top, bottom) = (vadj.value(), vadj.value() + vadj.page_size());
    let extents: Vec<RowExtent> = inner
        .keys
        .borrow()
        .iter()
        .enumerate()
        .map(|(index, key)| {
            let bounds = inner
                .list
                .row_at_index(index as i32)
                .and_then(|row| row.compute_bounds(&inner.list));
            match bounds {
                Some(bounds) => RowExtent {
                    top: f64::from(bounds.y()),
                    height: f64::from(bounds.height()),
                    is_message: key.starts_with("m:"),
                },
                // Not laid out: nowhere on screen, and never chosen.
                None => RowExtent {
                    top: 0.0,
                    height: 0.0,
                    is_message: false,
                },
            }
        })
        .collect();
    let target = tg_core::history::visible_message_row(&extents, top, bottom, first_visible)
        .and_then(|index| inner.list.row_at_index(index as i32));
    match target {
        Some(row) => {
            row.grab_focus();
        }
        None => focus_history(inner),
    }
}

fn resend(inner: &Rc<Inner>, message_id: MessageId) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            match inner.session.resend_message(chat_id, message_id).await {
                Ok(()) => inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-resending")),
                Err(e) => inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-resend-failed", error = e.to_string()),
                ),
            }
        }
    ));
}

/// Delete flow: TDLib's message properties decide whether "delete for
/// everyone" is offered; rows disappear only on the server-confirmed
/// `updateDeleteMessages` (never optimistically). With several messages the
/// options are intersected — "for everyone" is offered only when it is true
/// of every one of them.
fn delete_flow(inner: &Rc<Inner>, ids: Vec<MessageId>) {
    if ids.is_empty() {
        return;
    }
    let chat_id = inner.chat_id.get();
    // The row the reader is on says "Message deleted" itself when it goes
    // (`on_deleted`); any other deletion is confirmed here, or it would be
    // silent.
    let reader_on_deleted = focus_is_in_history(inner) && ids.contains(&inner.history_cursor.get());
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let properties = combined_properties(&inner, chat_id, &ids).await;
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !properties.can_be_deleted() {
                inner.announcer.announce(
                    Class::Info,
                    &t!("chat-view-delete-refused", count = ids.len()),
                );
                return;
            }
            let heading = t!("chat-view-delete-question", count = ids.len());
            let dialog =
                adw::AlertDialog::new(Some(&heading), Some(&t!("chat-view-delete-cannot-undo")));

            // The moderator's three extras, offered in the same dialog: they
            // are what somebody deleting spam wants in the same breath, and
            // each is a box they can leave alone.
            let extras = build_delete_extras(&inner, chat_id, &ids, &properties, &dialog);

            dialog.add_response("cancel", &t!("common-cancel"));
            if properties.can_be_deleted_only_for_self {
                dialog.add_response("me", &t!("chat-view-delete-for-me"));
            }
            if properties.can_be_deleted_for_all_users {
                dialog.add_response("all", &t!("chat-view-delete-for-everyone"));
                dialog.set_response_appearance("all", adw::ResponseAppearance::Destructive);
            }
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            // While the dialog is up it owns Escape (its close response).
            inner.dialog_open.set(true);
            let response = dialog.choose_future(Some(&view_window(&inner))).await;
            inner.dialog_open.set(false);
            let revoke = match response.as_str() {
                "all" => true,
                "me" => false,
                _ => return,
            };
            if let Err(e) = inner
                .session
                .delete_messages(chat_id, ids.clone(), revoke)
                .await
            {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-delete-failed", error = e.to_string()),
                );
                return;
            }
            // Row removal + focus handling happen on updateDeleteMessages.
            if !reader_on_deleted {
                inner.announcer.announce(
                    Class::Info,
                    &t!("chat-view-deleted-count", count = ids.len()),
                );
            }
            if let Some(extras) = extras {
                run_delete_extras(&inner, chat_id, &ids, extras).await;
            }
        }
    ));
}

/// The senders of a selection, and the check boxes a moderator may tick.
struct DeleteExtrasUi {
    senders: Vec<MessageSender>,
    delete_all: Option<gtk::CheckButton>,
    ban: Option<gtk::CheckButton>,
    report_spam: Option<gtk::CheckButton>,
}

/// Adds the moderator check boxes to a delete dialog, or nothing at all where
/// none of the three applies.
fn build_delete_extras(
    inner: &Rc<Inner>,
    chat_id: ChatId,
    ids: &[MessageId],
    properties: &MessageProperties,
    dialog: &adw::AlertDialog,
) -> Option<DeleteExtrasUi> {
    let chat = inner.session.store.chat(chat_id)?;
    let my_id = inner.session.store.my_id();
    let senders: Vec<MessageSender> = {
        let loader = inner.loader.borrow();
        let mut senders: Vec<MessageSender> = Vec::new();
        for id in ids {
            let message = loader.window.get_message(*id)?;
            // TDLib splits the sender into two fields; either one identifies
            // it, and `setChatMemberStatus` takes the union.
            let sender = match message.sender_chat_id {
                Some(sender_chat_id) => MessageSender::Chat(sender_chat_id),
                None => MessageSender::User(message.sender_user_id?),
            };
            if !senders.contains(&sender) {
                senders.push(sender);
            }
        }
        senders
    };
    // Every sender must be somebody else: sweeping or banning oneself is not
    // what this dialog is for.
    let others_only = !senders.is_empty()
        && senders
            .iter()
            .all(|sender| *sender != MessageSender::User(my_id));
    let allowed = tg_core::moderation::delete_extras(
        &chat.kind,
        inner
            .session
            .store
            .member_status(&chat)
            .unwrap_or(tg_core::types::ChatMemberStatus::Member),
        others_only,
        properties.can_report_supergroup_spam,
    );
    if !allowed.any() {
        return None;
    }

    let name = match senders.first() {
        Some(MessageSender::User(user_id)) => inner
            .session
            .store
            .user(*user_id)
            .map(|user| user.full_name())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| t!("chat-view-this-sender")),
        Some(MessageSender::Chat(sender_chat_id)) => inner
            .session
            .store
            .with_chat(*sender_chat_id, |chat| chat.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| t!("chat-view-this-sender")),
        None => t!("chat-view-this-sender"),
    };
    let (sweep_label, ban_label, report_label) =
        tg_summary::delete_extra_labels(&name, senders.len());

    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let check = |label: &str, description: &str| {
        let check = gtk::CheckButton::with_label(label);
        check.update_property(&[gtk::accessible::Property::Description(description)]);
        box_.append(&check);
        check
    };
    let delete_all = allowed.delete_all.then(|| {
        check(
            &sweep_label,
            &t!("chat-view-delete-extra-sweep-description"),
        )
    });
    // How much "delete all" would remove, for one sender: Telegram's count
    // is approximate, so it is said as "about", and left out when unknown.
    if let (Some(check), [sender]) = (&delete_all, senders.as_slice()) {
        let check = check.downgrade();
        let sender = *sender;
        let session = Arc::clone(&inner.session);
        glib::spawn_future_local(async move {
            let narrowing = tg_core::types::SearchNarrowing {
                sender: Some(sender),
                pinned: false,
            };
            // The whole chat, not the topic in view: the sweep it counts
            // (`deleteChatMessagesBySender`) deletes from the whole chat.
            let Ok(page) = session
                .search_chat_messages(chat_id, None, "", None, 1, narrowing)
                .await
            else {
                return;
            };
            if page.total_count < 0 {
                return;
            }
            if let Some(check) = check.upgrade() {
                check.set_label(Some(&t!(
                    "chat-view-delete-extra-sweep-count",
                    label = sweep_label.as_str(),
                    count = page.total_count
                )));
            }
        });
    }
    let ban = allowed
        .ban
        .then(|| check(&ban_label, &t!("chat-view-delete-extra-ban-description")));
    let report_spam = allowed.report_spam.then(|| {
        check(
            &report_label,
            &t!("chat-view-delete-extra-report-description"),
        )
    });
    dialog.set_extra_child(Some(&box_));
    Some(DeleteExtrasUi {
        senders,
        delete_all,
        ban,
        report_spam,
    })
}

/// Runs whichever extras were ticked, each as its own request.
///
/// Each is reported separately for the same reason the rights and the tag are
/// in the member editor: they are separate writes, and one failing does not
/// undo the others. The announcement names what actually happened.
async fn run_delete_extras(
    inner: &Rc<Inner>,
    chat_id: ChatId,
    ids: &[MessageId],
    extras: DeleteExtrasUi,
) {
    let ticked =
        |check: &Option<gtk::CheckButton>| check.as_ref().is_some_and(|check| check.is_active());
    let sweep = ticked(&extras.delete_all);
    let ban = ticked(&extras.ban);
    let report = ticked(&extras.report_spam);
    if !sweep && !ban && !report {
        return;
    }

    let mut swept = sweep;
    let mut banned = ban;
    let mut failures: Vec<String> = Vec::new();
    for sender in &extras.senders {
        if sweep {
            if let Err(error) = inner
                .session
                .delete_chat_messages_by_sender(chat_id, *sender)
                .await
            {
                swept = false;
                failures.push(t!(
                    "chat-view-delete-extra-sweep-failed",
                    error = error.to_string()
                ));
            }
        }
        if ban {
            let status = tg_core::types::ChatMemberStatus::Banned {
                banned_until_date: 0,
            };
            if let Err(error) = inner
                .session
                .set_chat_member_status(chat_id, *sender, status)
                .await
            {
                banned = false;
                failures.push(t!(
                    "chat-view-delete-extra-ban-failed",
                    error = error.to_string()
                ));
            }
        }
    }

    let mut reported = report;
    if report {
        let supergroup_id = inner
            .session
            .store
            .chat(chat_id)
            .map(|chat| chat.supergroup_id)
            .unwrap_or(0);
        if let Err(error) = inner
            .session
            .report_supergroup_spam(supergroup_id, ids)
            .await
        {
            reported = false;
            failures.push(t!(
                "chat-view-delete-extra-report-failed",
                error = error.to_string()
            ));
        }
    }

    let done = tg_summary::delete_extras_announcement(swept, banned, reported);
    if failures.is_empty() {
        if !done.is_empty() {
            inner.announcer.announce(Class::Info, &done);
        }
        return;
    }
    // A partial result is urgent: the user believes they have dealt with
    // somebody, and half of it did not happen.
    inner
        .announcer
        .announce(Class::Urgent, &delete_extras_report(done, &failures));
}

/// What a moderator's extras failed to do, after what they did do if
/// anything. The failures are clauses, so they are joined with "; " and
/// always follow a lead-in: a sentence never starts on a lower-case clause.
fn delete_extras_report(done: String, failures: &[String]) -> String {
    let failures = failures.join("; ");
    if done.is_empty() {
        t!("chat-view-delete-extras-none", failures = failures)
    } else {
        t!(
            "chat-view-delete-extras-partial",
            done = done,
            failures = failures
        )
    }
}

/// Intersection of `messageProperties` over several messages: an action is
/// offered only when every message allows it.
async fn combined_properties(
    inner: &Rc<Inner>,
    chat_id: ChatId,
    ids: &[MessageId],
) -> MessageProperties {
    let mut combined: Option<MessageProperties> = None;
    for id in ids {
        let properties = inner
            .session
            .get_message_properties(chat_id, *id)
            .await
            .unwrap_or_default();
        combined = Some(match combined {
            None => properties,
            Some(previous) => MessageProperties {
                can_be_edited: previous.can_be_edited && properties.can_be_edited,
                can_be_deleted_only_for_self: previous.can_be_deleted_only_for_self
                    && properties.can_be_deleted_only_for_self,
                can_be_deleted_for_all_users: previous.can_be_deleted_for_all_users
                    && properties.can_be_deleted_for_all_users,
                can_be_replied: previous.can_be_replied && properties.can_be_replied,
                can_be_forwarded: previous.can_be_forwarded && properties.can_be_forwarded,
                can_be_copied: previous.can_be_copied && properties.can_be_copied,
                can_be_pinned: previous.can_be_pinned && properties.can_be_pinned,
                can_be_saved: previous.can_be_saved && properties.can_be_saved,
                can_get_link: previous.can_get_link && properties.can_get_link,
                can_get_message_thread: previous.can_get_message_thread
                    && properties.can_get_message_thread,
                can_report_chat: previous.can_report_chat && properties.can_report_chat,
                can_report_reactions: previous.can_report_reactions
                    && properties.can_report_reactions,
                can_report_supergroup_spam: previous.can_report_supergroup_spam
                    && properties.can_report_supergroup_spam,
            },
        });
    }
    combined.unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Selection mode
// ---------------------------------------------------------------------------

/// The messages an action applies to: the whole selection when selection mode
/// is on and non-empty, otherwise just the focused message.
fn act_on(inner: &Rc<Inner>, focused: Option<&Message>) -> Vec<MessageId> {
    let selection = inner.selection.borrow();
    if selection.is_active() && !selection.is_empty() {
        return selection.ids();
    }
    drop(selection);
    focused.map(|m| vec![m.id]).into_iter().flatten().collect()
}

fn toggle_selection(inner: &Rc<Inner>, id: MessageId) {
    let was_active = inner.selection.borrow().is_active();
    let now_selected = inner.selection.borrow_mut().toggle(id);
    if was_active {
        // Only the one row changed: patch its check state in place so the
        // reading position never moves.
        let key = format!("m:{id}");
        let index = inner.keys.borrow().iter().position(|k| *k == key);
        let entry = {
            let loader = inner.loader.borrow();
            loader
                .window
                .index_of(id)
                .and_then(|i| loader.window.rows().get(i).cloned())
        };
        if let (Some(index), Some(entry)) = (index, entry) {
            if let Some(row) = inner.list.row_at_index(index as i32) {
                let chat = ChatRowContext::read(inner);
                let state = row_render_state(inner, &entry, chat, now_unix());
                populate_row(inner, &row, &entry, &state);
                inner
                    .rendered_rows
                    .borrow_mut()
                    .record(&row_key(&entry), state);
            }
        }
    } else {
        // Entering selection mode changes every row's accessible role.
        rebuild_rows(inner);
    }
    let count = inner.selection.borrow().len();
    inner.announcer.announce(
        Class::Info,
        &if now_selected {
            t!("chat-view-selected", count = count)
        } else {
            t!("chat-view-deselected", count = count)
        },
    );
}

/// TDLib's own gate on every report entry point in this conversation.
fn chat_can_be_reported(inner: &Rc<Inner>, chat_id: ChatId) -> bool {
    inner.session.store.chat(chat_id).is_some_and(|chat| {
        tg_core::report::can_report_chat(
            chat.can_be_reported,
            chat.is_saved_messages(inner.session.store.my_id()),
        )
    })
}

/// Opens the report walk for these messages, resuming one the moderators
/// paused for a selection if there is one for this chat.
fn report_flow(inner: &Rc<Inner>, ids: Vec<MessageId>) {
    let chat_id = inner.chat_id.get();
    let Some(chat) = inner.session.store.chat(chat_id) else {
        return;
    };
    let paused = inner
        .pending_report
        .borrow_mut()
        .take()
        .filter(|(paused_chat, _)| *paused_chat == chat_id)
        .map(|(_, flow)| flow);
    // A parked walk resumes only from the page that asked for messages;
    // anything else starts afresh rather than reshaping a request.
    let flow = match paused {
        Some(mut flow) => {
            if flow.with_messages(ids.clone()) {
                flow
            } else {
                tg_core::report::ReportFlow::new(ids)
            }
        }
        None => tg_core::report::ReportFlow::new(ids),
    };
    let title = display_title(inner, &chat);
    inner.dialog_open.set(true);
    let resuming = Rc::clone(inner);
    let closing = Rc::clone(inner);
    crate::report::present(
        &inner.session,
        &inner.announcer,
        &view_window(inner),
        chat_id,
        chat.kind,
        &title,
        flow,
        Some(Rc::new(move |flow| {
            // The moderators want specific messages. Park the walk, turn the
            // history into check boxes, and say so — nothing about the
            // rebuilt rows announces itself.
            resuming.pending_report.replace(Some((chat_id, flow)));
            if resuming.selection.borrow_mut().activate() {
                rebuild_rows(&resuming);
            }
            resuming
                .announcer
                .announce(Class::Urgent, &tg_summary::report_choose_messages());
            focus_history(&resuming);
        })),
        Rc::new(move || {
            closing.dialog_open.set(false);
            focus_history(&closing);
        }),
    );
}

fn leave_selection(inner: &Rc<Inner>) {
    if !inner.selection.borrow_mut().clear() {
        return;
    }
    rebuild_rows(inner);
    inner
        .announcer
        .announce(Class::Info, &t!("chat-view-selection-cleared"));
}

/// Copies the messages' text once the server has said every one of them may
/// be saved. `messageProperties.can_be_saved` is false in a protected-content
/// chat and for self-destructing content, and a clipboard copy is a copy the
/// clipboard manager keeps after the message is gone — so the check lives
/// here, where every copy path passes, and not only in the menu that offers
/// it. `on_copied` runs only when something was copied.
fn copy_flow(inner: &Rc<Inner>, ids: Vec<MessageId>, on_copied: impl FnOnce() + 'static) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let chat_id = inner.chat_id.get();
        let properties = combined_properties(&inner, chat_id, &ids).await;
        if inner.chat_id.get() != chat_id {
            return;
        }
        if !properties.can_be_saved {
            inner
                .announcer
                .announce(Class::Info, &tg_summary::not_savable_sentence(ids.len()));
            return;
        }
        if copy_messages(&inner, &ids) {
            on_copied();
        }
    });
}

/// Saves a message's file once the server has said it may be saved; the
/// same gate as [`copy_flow`], for the same reason.
fn save_flow(inner: &Rc<Inner>, message: Message) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        let chat_id = inner.chat_id.get();
        let savable = inner
            .session
            .get_message_properties(chat_id, message.id)
            .await
            .is_ok_and(|properties| properties.can_be_saved);
        if inner.chat_id.get() != chat_id {
            return;
        }
        if !savable {
            inner
                .announcer
                .announce(Class::Info, &tg_summary::not_savable_sentence(1));
            return;
        }
        if let Some((_, file)) = message.content.media().filter(|(_, f)| needs_download(f)) {
            watch_download(&inner, file.id);
        }
        media::save(
            &inner.session,
            &inner.announcer,
            &inner.pending_media_downloads,
            &view_window(&inner),
            &message,
        );
    });
}

fn copy_messages(inner: &Rc<Inner>, ids: &[MessageId]) -> bool {
    let loader = inner.loader.borrow();
    let text: Vec<String> = ids
        .iter()
        .filter_map(|id| loader.window.get_message(*id))
        .map(|message| match message.text() {
            Some(text) => text.to_owned(),
            None => tg_summary::content_summary(&message.content),
        })
        .filter(|t| !t.is_empty())
        .collect();
    drop(loader);
    if text.is_empty() {
        return false;
    }
    inner.list.clipboard().set_text(&text.join("\n\n"));
    inner.announcer.announce(
        Class::Chatter,
        &if ids.len() == 1 {
            t!("common-copied")
        } else {
            t!("chat-view-copied-messages", count = text.len())
        },
    );
    true
}

fn forward_flow(inner: &Rc<Inner>, ids: Vec<MessageId>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 || ids.is_empty() {
        return;
    }
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let properties = combined_properties(&inner, chat_id, &ids).await;
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !properties.can_be_forwarded {
                inner.announcer.announce(
                    Class::Info,
                    &t!("chat-view-forward-refused", count = ids.len()),
                );
                return;
            }
            leave_selection(&inner);
            forward::present(
                &inner.session,
                &inner.announcer,
                &view_window(&inner),
                chat_id,
                ids,
            );
        }
    ));
}

// ---------------------------------------------------------------------------
// Context menu (Menu key, Shift+F10, right click)
// ---------------------------------------------------------------------------

/// The history's message menu, from the keyboard or a secondary click, with
/// the list helper every other list uses: a click on no row — below the last
/// message, say — opens nothing, where it used to open the menu of whichever
/// message had focus, or of the first row.
fn wire_context_menu(inner: &Rc<Inner>) {
    // Held weakly: the controllers belong to the list, which `inner` owns.
    let weak = Rc::downgrade(inner);
    menu::wire_list_context_menu(&inner.list, move |point| {
        if let Some(inner) = weak.upgrade() {
            open_context_menu(&inner, point);
        }
    });
}

/// Builds the menu for the current focus, fetching the permissions first so
/// nothing is offered that TDLib would refuse.
fn open_context_menu(inner: &Rc<Inner>, point: Option<(f64, f64)>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    let focused_row = inner
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| inner.list.row_at_index(0));
    let focused = focused_row
        .as_ref()
        .and_then(|row| parse_message_key(&row.widget_name()))
        .and_then(|id| inner.loader.borrow().window.get_message(id).cloned());
    if focused.as_ref().map(|message| message.id) != Some(inner.reaction_message_id.get()) {
        clear_reaction_list(inner);
        clear_bot_list(inner);
    }

    // A populated selection gets the bulk menu; anything else acts on the
    // focused message.
    let selection_ids = {
        let selection = inner.selection.borrow();
        (selection.is_active() && !selection.is_empty()).then(|| selection.ids())
    };

    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let (lines, label, available_reactions) = match &selection_ids {
                Some(ids) => {
                    let properties = combined_properties(&inner, chat_id, ids).await;
                    let has_text = {
                        let loader = inner.loader.borrow();
                        ids.iter()
                            .filter_map(|id| loader.window.get_message(*id))
                            .any(|m| m.text().is_some() || !m.content.caption().is_empty())
                    };
                    let context = SelectionContext {
                        count: ids.len(),
                        can_forward_all: properties.can_be_forwarded,
                        can_delete_all: properties.can_be_deleted(),
                        can_copy_any: has_text && properties.can_be_saved,
                        // `combined_properties` already intersects the flag
                        // over the whole selection, which is the "every
                        // message qualifies" rule `can_report_selection`
                        // states.
                        can_report_all: tg_core::report::can_report_selection(
                            chat_can_be_reported(&inner, chat_id),
                            &[properties],
                        ),
                    };
                    (
                        selection_lines(&selection_menu(&context), ids.len()),
                        t!("chat-view-selection-menu", count = ids.len()),
                        Vec::new(),
                    )
                }
                None => {
                    let Some(message) = focused.clone() else {
                        return;
                    };
                    let (properties, available_reactions) = tokio::join!(
                        inner.session.get_message_properties(chat_id, message.id),
                        inner
                            .session
                            .message_available_reactions(chat_id, message.id),
                    );
                    let properties = properties.unwrap_or_default();
                    let mut available_reactions = available_reactions.unwrap_or_default();
                    // TDLib guarantees a chosen reaction can always be
                    // removed, even if chat settings no longer offer it for
                    // new additions. Keep those choices in the picker.
                    for chosen in message
                        .reactions
                        .iter()
                        .filter(|reaction| reaction.is_chosen)
                    {
                        if matches!(chosen.reaction_type, tg_core::types::ReactionType::Paid)
                            || available_reactions
                                .iter()
                                .any(|item| item.reaction_type == chosen.reaction_type)
                        {
                            continue;
                        }
                        available_reactions.push(AvailableReaction {
                            label: chosen.reaction_type.fallback_label(),
                            reaction_type: chosen.reaction_type.clone(),
                            needs_premium: false,
                        });
                    }
                    let context = MessageContext {
                        properties,
                        is_pinned: message.is_pinned,
                        has_text: message.text().is_some(),
                        has_caption: !message.content.caption().is_empty(),
                        media: message.content.media().map(|(kind, _)| kind),
                        has_poll: matches!(message.content, MessageContent::Poll(_)),
                        has_reply_target: message.reply_to.is_some(),
                        sending_state: Some(message.sending_state.clone()),
                        can_react: !available_reactions.is_empty(),
                        comment_count: (message.is_channel_post
                            && properties.can_get_message_thread)
                            .then(|| message.reply_info.as_ref().map(|info| info.reply_count))
                            .flatten(),
                        can_report: tg_core::report::can_report_message(
                            chat_can_be_reported(&inner, chat_id),
                            &properties,
                        ),
                        contact: contact_card(&inner, &message),
                        has_web_link: first_web_link(&message).is_some(),
                        in_saved_messages: inner.session.store.chat(chat_id).is_some_and(|chat| {
                            chat.is_saved_messages(inner.session.store.my_id())
                        }),
                        // `forwardMessages` takes forum topics, not comment
                        // threads, so a copy cannot be sent again into one.
                        can_send_here: inner.rights.get().text
                            && !matches!(current_topic(&inner), Some(MessageTopic::Thread(_))),
                        can_search_sender: message_sender(&message).is_some()
                            && inner.session.store.chat(chat_id).is_some_and(|chat| {
                                matches!(
                                    chat.kind,
                                    ChatKind::BasicGroup | ChatKind::Supergroup { .. }
                                )
                            }),
                    };
                    (
                        message_lines(&message_menu(&context), &inner.prefs.keymap()),
                        t!("chat-view-message-menu"),
                        available_reactions,
                    )
                }
            };
            if inner.chat_id.get() != chat_id || lines.is_empty() {
                return;
            }

            let anchor = match point {
                Some((x, y)) => Anchor::Point(x, y),
                None => match &focused_row {
                    Some(row) => Anchor::Widget(row.upcast_ref::<gtk::Widget>()),
                    None => Anchor::Point(0.0, 0.0),
                },
            };
            // The popover owns Escape while it is up.
            inner.dialog_open.set(true);
            let closing = Rc::clone(&inner);
            let acting = Rc::clone(&inner);
            let selection_ids = selection_ids.clone();
            let focused = focused.clone();
            let available_reactions = available_reactions.clone();
            menu::present(
                &inner.list,
                anchor,
                lines,
                &label,
                move |id| match &selection_ids {
                    Some(ids) => run_selection_action(&acting, id, ids),
                    None => {
                        if let Some(message) = &focused {
                            run_message_action(&acting, id, message, &available_reactions);
                        }
                    }
                },
                move || {
                    closing.dialog_open.set(false);
                    // Focus returns to the row the menu was opened from.
                    if let Some(row) = closing.list.focus_child().and_downcast::<gtk::ListBoxRow>()
                    {
                        row.grab_focus();
                    }
                },
            );
        }
    ));
}

fn message_lines(entries: &[MenuEntry<MessageAction>], keymap: &Keymap) -> Vec<MenuLine> {
    menu::lines(entries, |action| MenuItem {
        id: action.id().to_owned(),
        label: action.label(),
        accelerator: action.accelerator(keymap),
    })
}

fn selection_lines(entries: &[MenuEntry<SelectionAction>], count: usize) -> Vec<MenuLine> {
    menu::lines(entries, |action| MenuItem {
        id: action.id().to_owned(),
        label: action.label(count),
        accelerator: None,
    })
}

fn run_message_action(
    inner: &Rc<Inner>,
    id: &str,
    message: &Message,
    available_reactions: &[AvailableReaction],
) {
    match id {
        "reply" => begin_reply_ui(inner, message),
        "edit" => begin_edit_ui(inner, message),
        "react" => present_reaction_picker(inner, message, available_reactions.to_vec()),
        "open-comments" => open_comments(inner, message),
        "show-original" => {
            if let Some(target) = message.reply_to.as_ref().map(|r| r.message_id) {
                jump_to_message(inner, target, Some(message.id));
            }
        }
        "forward" => forward_flow(inner, vec![message.id]),
        "delete" => delete_flow(inner, vec![message.id]),
        "select" => toggle_selection(inner, message.id),
        "copy" => copy_flow(inner, vec![message.id], || {}),
        "copy-link" => copy_link(inner, message.id),
        "open-media" => {
            if let Some((_, file)) = message.content.media().filter(|(_, f)| needs_download(f)) {
                watch_download(inner, file.id);
            }
            media::open(
                &inner.session,
                &media_env(inner),
                &inner.pending_media_downloads,
                &view_window(inner),
                message,
                inner.default_speed.get(),
            );
        }
        "open-poll" => open_poll(inner, message),
        "save-to-saved" => save_to_saved_messages(inner, message.id),
        "send-again" => send_again(inner, message.id),
        "details" => present_message_details(inner, message),
        "search-from-sender" => {
            if let Some(sender) = message_sender(message) {
                let name =
                    tg_core::text::sanitize_spoken(&inner.session.store.sender_name(message));
                let name = if name.trim().is_empty() {
                    t!("chat-view-this-sender")
                } else {
                    name.trim().to_owned()
                };
                present_narrowed_search(
                    inner,
                    Some((
                        tg_core::types::SearchNarrowing {
                            sender: Some(sender),
                            pinned: false,
                        },
                        t!("search-messages-from", name = name.as_str()),
                    )),
                );
            }
        }
        "instant-view" => {
            if let Some(url) = first_web_link(message) {
                open_instant_view(inner, url, String::new());
            }
        }
        "save-media" => save_flow(inner, message.clone()),
        "retry" => resend(inner, message.id),
        "pin" | "unpin" => set_pinned(inner, message.id, id == "pin"),
        "report" => report_flow(inner, vec![message.id]),
        "open-contact-chat" => open_contact_chat(inner, message),
        "add-contact" => add_card_contact(inner, message),
        "copy-phone-number" => copy_card_phone(inner, message),
        other => tracing::debug!(action = other, "unhandled message action"),
    }
}

/// What the menu may do with a contact card, from the store's knowledge of
/// the person it names.
fn contact_card(inner: &Rc<Inner>, message: &Message) -> Option<tg_core::actions::ContactCard> {
    let MessageContent::Contact(card) = &message.content else {
        return None;
    };
    let my_id = inner.session.store.my_id();
    let can_add = card.user_id != 0
        && inner
            .session
            .store
            .user(card.user_id)
            .is_some_and(|user| tg_core::contacts::can_add(&user, my_id));
    Some(tg_core::actions::ContactCard {
        on_telegram: card.user_id != 0,
        can_add,
        has_phone: !card.phone_number.trim().is_empty(),
    })
}

/// Enter on a contact card: the conversation with the person it names, or,
/// for a number nobody on Telegram has, what the card says.
fn open_contact_chat(inner: &Rc<Inner>, message: &Message) {
    let MessageContent::Contact(card) = &message.content else {
        return;
    };
    if card.user_id == 0 {
        inner.announcer.announce(
            Class::Info,
            &t!(
                "chat-view-contact-not-on-telegram",
                name = card.full_name(),
                phone = tg_summary::phone_number_display(&card.phone_number)
            ),
        );
        return;
    }
    let inner = Rc::clone(inner);
    let user_id = card.user_id;
    glib::spawn_future_local(async move {
        match inner.session.private_chat_id(user_id).await {
            Ok(chat_id) => open_chat(&inner, chat_id),
            Err(error) => inner.announcer.announce(
                Class::Urgent,
                &t!("contacts-open-failed", error = error.to_string()),
            ),
        }
    });
}

/// Saves the person a card names, through the same form the profile uses,
/// starting from the names the card was sent with.
fn add_card_contact(inner: &Rc<Inner>, message: &Message) {
    let MessageContent::Contact(card) = &message.content else {
        return;
    };
    let inner = Rc::clone(inner);
    let card = card.clone();
    glib::spawn_future_local(async move {
        let mut user = match inner.session.fetch_user(card.user_id).await {
            Ok(user) => user,
            Err(error) => {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("contacts-details-failed", error = error.to_string()),
                );
                return;
            }
        };
        if !card.first_name.trim().is_empty() {
            user.first_name = card.first_name.clone();
            user.last_name = card.last_name.clone();
        }
        let returning = Rc::downgrade(&inner);
        crate::contact_form::present_edit(
            &inner.session,
            &inner.announcer,
            &view_window(&inner),
            user,
            move || {
                if let Some(inner) = returning.upgrade() {
                    if let Some(row) = inner.list.focus_child() {
                        row.grab_focus();
                    }
                }
            },
        );
    });
}

fn copy_card_phone(inner: &Rc<Inner>, message: &Message) {
    let MessageContent::Contact(card) = &message.content else {
        return;
    };
    let number = tg_summary::phone_number_display(&card.phone_number);
    inner.list.clipboard().set_text(&number);
    inner
        .announcer
        .announce(Class::Info, &t!("chat-view-phone-copied", phone = number));
}

fn open_poll(inner: &Rc<Inner>, message: &Message) {
    if !matches!(message.content, MessageContent::Poll(_)) {
        return;
    }
    inner.dialog_open.set(true);
    let closing = Rc::clone(inner);
    poll::present(
        &inner.session,
        &inner.announcer,
        &view_window(inner),
        inner.chat_id.get(),
        message,
        Rc::new(move || {
            closing.dialog_open.set(false);
            focus_history(&closing);
        }),
    );
}

fn present_reaction_picker(
    inner: &Rc<Inner>,
    message: &Message,
    available: Vec<AvailableReaction>,
) {
    if available.is_empty() {
        inner
            .announcer
            .announce(Class::Info, &t!("chat-view-reactions-unavailable"));
        return;
    }
    let window = gtk::Window::builder()
        .transient_for(&view_window(inner))
        .modal(true)
        .title(t!("chat-view-react-title"))
        .default_width(360)
        .default_height(420)
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-view-react-list")),
        gtk::accessible::Property::Description(&t!("chat-view-react-list-description")),
    ]);
    for (index, reaction) in available.iter().enumerate() {
        let chosen = message
            .reactions
            .iter()
            .any(|existing| existing.is_chosen && existing.reaction_type == reaction.reaction_type);
        let text = if chosen {
            t!("chat-view-react-chosen", reaction = reaction.label.as_str())
        } else {
            t!(
                "chat-view-react-available",
                reaction = reaction.label.as_str()
            )
        };
        let label = gtk::Label::builder()
            .label(&reaction.label)
            .halign(gtk::Align::Start)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(12)
            .margin_end(12)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let row = gtk::ListBoxRow::builder().child(&label).build();
        row.set_widget_name(&index.to_string());
        row.update_property(&[gtk::accessible::Property::Label(&text)]);
        list.append(&row);
    }
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .build();
    window.set_child(Some(&scroller));

    let message_id = message.id;
    let chat_id = message.chat_id;
    list.connect_row_activated(clone!(
        #[strong]
        inner,
        #[weak]
        window,
        move |_, row| {
            let index: usize = row.widget_name().parse().unwrap_or(usize::MAX);
            let Some(reaction) = available.get(index).cloned() else {
                return;
            };
            let remove = inner
                .loader
                .borrow()
                .window
                .get_message(message_id)
                .is_some_and(|latest| {
                    latest.reactions.iter().any(|existing| {
                        existing.is_chosen && existing.reaction_type == reaction.reaction_type
                    })
                });
            window.close();
            glib::spawn_future_local(clone!(
                #[strong]
                inner,
                async move {
                    match inner
                        .session
                        .set_message_reaction(chat_id, message_id, &reaction.reaction_type, remove)
                        .await
                    {
                        Ok(()) => inner.announcer.announce(
                            Class::Chatter,
                            &if remove {
                                t!(
                                    "chat-view-reaction-removed",
                                    reaction = reaction.label.as_str()
                                )
                            } else {
                                t!(
                                    "chat-view-reaction-added",
                                    reaction = reaction.label.as_str()
                                )
                            },
                        ),
                        Err(error) => inner.announcer.announce(
                            Class::Urgent,
                            &t!("chat-view-reaction-failed", error = error.to_string()),
                        ),
                    }
                }
            ));
        }
    ));

    focus::wire_escape(&window);
    focus::ignore_horizontal_arrows(&list);
    inner.dialog_open.set(true);
    window.connect_close_request(clone!(
        #[strong]
        inner,
        move |_| {
            inner.dialog_open.set(false);
            glib::Propagation::Proceed
        }
    ));
    window.present();
    focus::focus_list(&list);
}

fn run_selection_action(inner: &Rc<Inner>, id: &str, ids: &[MessageId]) {
    match id {
        "forward-all" => forward_flow(inner, ids.to_vec()),
        "delete-all" => delete_flow(inner, ids.to_vec()),
        "copy-all" => {
            // Selection mode ends once a bulk copy lands; keeping the check
            // boxes up after the work is done only adds a step.
            let after = Rc::clone(inner);
            copy_flow(inner, ids.to_vec(), move || {
                after.selection.borrow_mut().clear();
                rebuild_rows(&after);
            });
        }
        "report-all" => report_flow(inner, ids.to_vec()),
        "clear-selection" => leave_selection(inner),
        other => tracing::debug!(action = other, "unhandled selection action"),
    }
}

fn copy_link(inner: &Rc<Inner>, message_id: MessageId) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            match inner.session.message_link(chat_id, message_id).await {
                Ok(link) if !link.is_empty() => {
                    inner.list.clipboard().set_text(&link);
                    inner
                        .announcer
                        .announce(Class::Chatter, &t!("chat-view-link-copied"));
                }
                _ => inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-no-public-link")),
            }
        }
    ));
}

fn set_pinned(inner: &Rc<Inner>, message_id: MessageId, pin: bool) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = if pin {
                let choices = inner
                    .session
                    .store
                    .chat(chat_id)
                    .map(|chat| {
                        tg_core::actions::pin_choices(
                            &chat.kind,
                            chat.is_saved_messages(inner.session.store.my_id()),
                        )
                    })
                    .unwrap_or_default();
                let Some((notify, only_for_self)) = ask_pin(&inner, choices).await else {
                    return;
                };
                inner
                    .session
                    .pin_message(chat_id, message_id, notify, only_for_self)
                    .await
            } else {
                inner.session.unpin_message(chat_id, message_id).await
            };
            match result {
                Ok(()) => inner.announcer.announce(
                    Class::Info,
                    &if pin {
                        t!("chat-view-message-pinned")
                    } else {
                        t!("chat-view-message-unpinned")
                    },
                ),
                Err(e) => inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-view-pin-failed", error = e.to_string()),
                ),
            }
        }
    ));
}

/// The pin question, where the chat has one to ask: whether to notify a
/// group's members, or whether to pin only for this account in a chat with
/// one person. `None` when the user cancelled; where nothing is asked, the
/// message is pinned as Telegram pins it there.
async fn ask_pin(inner: &Rc<Inner>, choices: tg_core::actions::PinChoices) -> Option<(bool, bool)> {
    if !choices.asks_anything() {
        return Some((false, false));
    }
    let dialog = adw::AlertDialog::new(Some(&t!("chat-view-pin-heading")), None);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let notify = choices.notify.then(|| {
        let check = gtk::CheckButton::with_label(&t!("chat-view-pin-notify"));
        check.set_active(true);
        content.append(&check);
        check
    });
    let only_for_self = choices.only_for_self.then(|| {
        let check = gtk::CheckButton::with_label(&t!("chat-view-pin-only-for-me"));
        content.append(&check);
        check
    });
    dialog.set_extra_child(Some(&content));
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("pin", &t!("core-message-pin"));
    dialog.set_response_appearance("pin", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("pin"));
    dialog.set_close_response("cancel");
    inner.dialog_open.set(true);
    let answer = dialog.choose_future(Some(&view_window(inner))).await;
    inner.dialog_open.set(false);
    (answer == "pin").then(|| {
        (
            notify.is_some_and(|check| check.is_active()),
            only_for_self.is_some_and(|check| check.is_active()),
        )
    })
}

// ---------------------------------------------------------------------------
// Jumps
// ---------------------------------------------------------------------------

fn jump_to_message(inner: &Rc<Inner>, target: MessageId, origin: Option<MessageId>) {
    if let Some(origin) = origin {
        inner.replies_stack.borrow_mut().push(origin);
    }
    let index = inner.loader.borrow().window.index_of(target);
    if let Some(index) = index {
        // Keyboard-first client: jump focus = announcement (the AT-gated
        // focus rule collapses to "always focus" here, documented).
        if let Some(row) = inner.list.row_at_index(index as i32) {
            row.grab_focus();
            scroll_to_row(inner, index);
        }
        return;
    }
    // Target outside the window: load a slice around it.
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    let generation = inner.scope_generation.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let request = HistoryRequest {
                from_message_id: target,
                offset: -(PAGE_SIZE / 2),
                limit: PAGE_SIZE,
            };
            let Ok(messages) = inner.session.fetch_history(chat_id, topic, &request).await else {
                inner
                    .announcer
                    .announce(Class::Info, &t!("chat-view-original-unavailable"));
                return;
            };
            if inner.chat_id.get() != chat_id || inner.scope_generation.get() != generation {
                return;
            }
            install_slice(&inner, messages);
            let index = inner.loader.borrow().window.index_of(target);
            match index {
                Some(index) => {
                    if let Some(row) = inner.list.row_at_index(index as i32) {
                        row.grab_focus();
                        scroll_to_row(&inner, index);
                    }
                }
                None => {
                    inner
                        .announcer
                        .announce(Class::Info, &t!("chat-view-original-deleted"));
                }
            }
            schedule_read_scan(&inner);
        }
    ));
}

/// Replaces the window with the newest page and puts `focus_message` on
/// screen. Focus goes to it only from the history, whose rows the new page
/// replaces: after a send from the message box focus stays in the box, or
/// the next letters typed would run the history's single-key commands.
fn jump_to_present(inner: &Rc<Inner>, focus_message: MessageId) {
    let chat_id = inner.chat_id.get();
    let topic = current_topic(inner);
    let generation = inner.scope_generation.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let request = HistoryRequest {
                from_message_id: 0,
                offset: 0,
                limit: PAGE_SIZE,
            };
            let Ok(messages) = inner.session.fetch_history(chat_id, topic, &request).await else {
                return;
            };
            if inner.chat_id.get() != chat_id || inner.scope_generation.get() != generation {
                return;
            }
            // Asked before the rows go: a focused row that is replaced takes
            // the answer with it.
            let take_focus = focus_is_in_history(&inner);
            {
                let mut loader = inner.loader.borrow_mut();
                *loader = HistoryLoader::new();
                loader.window.reset_initial(messages, 0, false, true);
            }
            reconcile(&inner, ScrollAnchor::Free);
            inner.unseen_below.set(0);
            scroll_to_bottom(&inner);
            if take_focus {
                let index = inner.loader.borrow().window.index_of(focus_message);
                match index.and_then(|index| inner.list.row_at_index(index as i32)) {
                    Some(row) => {
                        row.grab_focus();
                    }
                    None => focus_history(&inner),
                }
            }
            schedule_read_scan(&inner);
        }
    ));
}

fn jump_to_present_bottom(inner: &Rc<Inner>) {
    let newest_loaded = inner.loader.borrow().window.newest_loaded();
    if newest_loaded {
        scroll_to_bottom(inner);
        let last = inner.keys.borrow().len().saturating_sub(1);
        if let Some(row) = inner.list.row_at_index(last as i32) {
            row.grab_focus();
        }
        return;
    }
    let last_id = inner.loader.borrow().window.last_message_id().unwrap_or(0);
    jump_to_present(inner, last_id);
}

fn current_focus_key(inner: &Rc<Inner>) -> Option<String> {
    inner
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .map(|row| row.widget_name().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why the history remembers its reader's row itself: GTK clears a
    /// list's focus child as soon as focus leaves it, and a list with no
    /// selection then names its first row — the oldest of up to two hundred
    /// — as where focus belongs.
    #[test]
    #[ignore = "requires a display"]
    fn a_list_forgets_its_row_when_focus_leaves_but_the_history_does_not() {
        crate::process_globals::with_gtk(|| {
            let window = gtk::Window::new();
            let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let list = gtk::ListBox::builder()
                .selection_mode(gtk::SelectionMode::None)
                .build();
            let rows: Vec<gtk::ListBoxRow> = (0..3)
                .map(|index| {
                    let row = gtk::ListBoxRow::new();
                    row.set_child(Some(&gtk::Label::new(Some(&format!("row {index}")))));
                    list.append(&row);
                    row
                })
                .collect();
            let remembered = Rc::new(Cell::new(None::<i32>));
            for row in &rows {
                let remembered = Rc::clone(&remembered);
                watch_row_focus(row, move |row| remembered.set(Some(row.index())));
            }
            let button = gtk::Button::with_label("elsewhere");
            column.append(&list);
            column.append(&button);
            window.set_child(Some(&column));
            window.present();
            let context = glib::MainContext::default();
            while context.iteration(false) {}

            assert!(rows[2].grab_focus());
            while context.iteration(false) {}
            assert_eq!(list.focus_child().as_ref(), Some(rows[2].upcast_ref()));
            assert!(button.grab_focus());
            while context.iteration(false) {}

            assert_eq!(list.focus_child(), None);
            assert_eq!(
                focus::list_focus_widget(&list),
                rows[0].clone().upcast::<gtk::Widget>()
            );
            assert_eq!(remembered.get(), Some(2));
            window.destroy();
        });
    }

    /// A session whose database directory cannot be made: the bootstrap
    /// refuses it before TDLib is given any parameters, so nothing here signs
    /// in or reaches the network. The scratch directory goes with the guard.
    fn session_without_an_account(name: &str) -> (tg_core::private_files::Scratch, Arc<Session>) {
        tg_core::td_disable_logging();
        let scratch = tg_core::private_files::Scratch::new(name);
        let taken = scratch.join("taken");
        tg_core::private_files::create_new_file(&taken).expect("a file in the scratch");
        let session = Session::start(
            &tg_core::config::ApiCredentials {
                api_id: 1,
                api_hash: String::new(),
            },
            taken.join("database"),
        );
        (scratch, session)
    }

    /// A chat that cannot be written in has a read-only field where the
    /// message box would be, holding the reason, and says nothing on being
    /// opened. A box that goes while the chat is open is still spoken.
    #[test]
    #[ignore = "requires a display"]
    fn a_read_only_chat_holds_its_reason_in_a_field_instead_of_speaking_it() {
        crate::process_globals::with_gtk(|| {
            let (_scratch, session) = session_without_an_account("chat-view-read-only");
            let window = gtk::Window::new();
            let announcer = Announcer::new(&window);
            let prefs = crate::prefs::Prefs::in_memory();
            let audio = crate::audio::Audio::new(&prefs);
            let view = build(&session, &announcer, &window, &prefs, &audio);
            window.set_child(Some(&view.root));
            window.present();
            let context = glib::MainContext::default();
            while context.iteration(false) {}

            let inner = &view.inner;
            inner.chat_id.set(7);
            let refused = |restriction| SendRights {
                text: false,
                voice: false,
                restriction: Some(restriction),
            };
            let shown = |widget: &gtk::Widget| widget.is_visible();
            let field = view.restriction_field_widget();
            let label: gtk::Widget = inner.restricted_label.clone().upcast();
            let mut wrong = Vec::new();
            let mut check = |holds: bool, what: &str| {
                if !holds {
                    wrong.push(what.to_owned());
                }
            };

            apply_send_rights(inner, refused(SendRestriction::ChannelReadOnly), true);
            check(
                announcer.last_said(Class::Info).is_none(),
                "opening a read-only channel is silent",
            );
            check(
                view.restriction_widget().as_ref() == Some(&field),
                "the field is a tab stop",
            );
            check(view.composer_widget().is_none(), "there is no message box");
            check(!shown(&label), "the reason is not there twice");
            check(
                inner.restriction_field.text() == "Only admins can post in this channel",
                "the field holds the reason",
            );
            check(!inner.restriction_field.is_editable(), "it is read-only");
            check(field.grab_focus(), "it takes focus");
            check(
                focus::is_within(&window, std::slice::from_ref(&field)),
                "focus is in it",
            );

            // The channel lets the user write: the box takes the field's
            // place, and the focus that was in it.
            apply_send_rights(inner, SendRights::default(), false);
            check(
                view.restriction_widget().is_none(),
                "no field beside a message box",
            );
            check(
                focus::is_within(&window, &[inner.composer_view.clone().upcast()]),
                "focus follows into the message box",
            );
            check(
                announcer.last_said(Class::Info).is_none(),
                "a box that comes back says nothing here",
            );

            // And then takes it away again, with the chat open.
            apply_send_rights(inner, refused(SendRestriction::GroupMuted), false);
            check(
                announcer.last_said(Class::Info).as_deref()
                    == Some("Sending messages is turned off in this group"),
                "a box that goes in an open chat is spoken",
            );

            // A block has its button there, which is the one stop.
            apply_send_rights(
                inner,
                refused(SendRestriction::Blocked { bot: false }),
                true,
            );
            check(
                view.restriction_widget().is_none(),
                "no field beside the unblock button",
            );
            check(shown(&label), "the reason stands beside the button");
            check(
                view.composer_widget().as_ref() == Some(inner.unblock_button.upcast_ref()),
                "the unblock button is the stop",
            );

            view.shutdown();
            window.destroy();
            context.block_on(session.close());
            assert!(wrong.is_empty(), "not so: {wrong:#?}");
        });
    }

    /// A surface that is discarded — its account signed out or removed — has
    /// to take its conversation view with it: the widget tree, the voice
    /// player, the sound cues and the closed session. Every handler the view
    /// puts on its own widgets used to hold the view, and the view holds the
    /// widgets, so nothing of it was ever freed.
    #[test]
    #[ignore = "requires a display"]
    fn a_discarded_conversation_view_is_freed() {
        crate::process_globals::with_gtk(|| {
            let (_scratch, session) = session_without_an_account("chat-view-teardown");

            // The shell window, which outlives every surface built on it.
            let window = gtk::Window::new();
            let announcer = Announcer::new(&window);
            let prefs = crate::prefs::Prefs::in_memory();
            let audio = crate::audio::Audio::new(&prefs);
            let window_controllers = window.observe_controllers().n_items();
            let view = build(&session, &announcer, &window, &prefs, &audio);
            window.set_child(Some(&view.root));
            let context = glib::MainContext::default();
            while context.iteration(false) {}

            let inner = Rc::downgrade(&view.inner);
            let root = view.root.downgrade();
            // What `Shell::discard_view` does: the surface is shut down, it
            // leaves the window, and its owner lets go of it.
            view.shutdown();
            window.set_child(None::<&gtk::Widget>);
            drop(view);
            while context.iteration(false) {}
            let held = inner.strong_count();
            let widgets_alive = root.upgrade().is_some();
            let controllers_left = window.observe_controllers().n_items();

            // Closed before asserting, so a failure does not leave a TDLib
            // client running into the process's exit.
            window.destroy();
            context.block_on(session.close());

            assert_eq!(held, 0, "the discarded conversation view is still held");
            assert!(
                !widgets_alive,
                "the discarded conversation's widgets are still alive"
            );
            assert_eq!(
                controllers_left, window_controllers,
                "the discarded view left a key watch on the shell window"
            );
        });
    }

    #[test]
    fn render_cache_skips_identical_output_and_forgets_removed_rows() {
        let mut cache = RowRenderCache::default();
        let unread = RowRenderState::Unread;
        assert!(cache.needs_render("u", &unread));

        cache.record("u", unread.clone());
        assert!(!cache.needs_render("u", &unread));
        assert!(cache.needs_render("u", &RowRenderState::Date("Today".into())));

        cache.retain(&HashSet::new());
        assert!(cache.needs_render("u", &unread));
    }

    #[test]
    fn the_message_box_names_its_send_key() {
        assert!(composer_key_description(true, false, true).starts_with("Enter sends, Shift Enter"));
        assert!(composer_key_description(false, true, true)
            .starts_with("Control Enter sends a comment"));
        tg_i18n::with_language("tr", || {
            assert!(composer_key_description(true, false, true).starts_with("Enter gönderir"));
            assert!(composer_key_description(false, true, true)
                .ends_with("Esc kanal gönderisine döner"));
        });
    }

    /// Where the chat allows no attachments the Attach button is hidden, so
    /// the key help does not send the reader looking for it.
    #[test]
    fn the_message_box_names_attach_only_when_it_is_there() {
        for (send_by_enter, discussion) in
            [(true, false), (false, false), (true, true), (false, true)]
        {
            let with = composer_key_description(send_by_enter, discussion, true);
            let without = composer_key_description(send_by_enter, discussion, false);
            assert!(
                with.contains("Shift Tab reaches Emoji then Attach, and Page Up"),
                "{with}"
            );
            assert!(
                without.contains("Shift Tab reaches Emoji, and Page Up"),
                "{without}"
            );
            assert!(!without.contains("Attach"), "{without}");
        }
        tg_i18n::with_language("tr", || {
            let without = composer_key_description(true, false, false);
            assert!(
                without.contains("Shift Tab Emoji düğmesine gider, Page Up"),
                "{without}"
            );
            assert!(!without.contains("Ekle"), "{without}");
        });
    }

    #[test]
    fn the_reply_header_names_the_sender_and_the_message() {
        assert_eq!(reply_header_text("Ali", ""), "Replying to Ali");
        assert_eq!(reply_header_text("Ali", "Photo"), "Replying to Ali: Photo");
        tg_i18n::with_language("tr", || {
            assert_eq!(reply_header_text("Ali", ""), "Ali yanıtlanıyor");
            assert_eq!(
                reply_header_text("Ali", "Fotoğraf"),
                "Ali yanıtlanıyor: Fotoğraf"
            );
        });
    }

    #[test]
    fn a_partial_moderation_says_what_happened_then_what_did_not() {
        let failures = [
            t!("chat-view-delete-extra-ban-failed", error = "FLOOD_WAIT"),
            t!("chat-view-delete-extra-report-failed", error = "TIMEOUT"),
        ];
        assert_eq!(
            delete_extras_report(String::new(), &failures),
            "None of the extras went through: they were not removed: FLOOD_WAIT; the spam report was not sent: TIMEOUT"
        );
        assert_eq!(
            delete_extras_report(
                "Also deleted their other messages".to_owned(),
                &failures[..1]
            ),
            "Also deleted their other messages. But they were not removed: FLOOD_WAIT"
        );
        tg_i18n::with_language("tr", || {
            let failure = t!("chat-view-delete-extra-ban-failed", error = "FLOOD_WAIT");
            assert_eq!(
                delete_extras_report(
                    "Ayrıca diğer mesajları silindi".to_owned(),
                    std::slice::from_ref(&failure)
                ),
                "Ayrıca diğer mesajları silindi. Ancak gruptan çıkarılmadı: FLOOD_WAIT"
            );
            assert_eq!(
                delete_extras_report(String::new(), &[failure.clone(), failure]),
                "Ek işlemlerin hiçbiri yapılamadı: gruptan çıkarılmadı: FLOOD_WAIT; \
                 gruptan çıkarılmadı: FLOOD_WAIT"
            );
        });
    }

    #[test]
    fn counted_sentences_choose_their_plural() {
        assert_eq!(t!("chat-view-new-below", count = 1), "1 new message below");
        assert_eq!(t!("chat-view-new-below", count = 4), "4 new messages below");
        assert_eq!(
            t!("chat-view-delete-question", count = 1),
            "Delete message?"
        );
        assert_eq!(
            t!("chat-view-delete-question", count = 3),
            "Delete 3 messages?"
        );
        assert_eq!(
            t!("chat-view-delete-refused", count = 2),
            "These messages cannot be deleted"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(t!("chat-view-new-below", count = 4), "Aşağıda 4 yeni mesaj");
            assert_eq!(
                t!("chat-view-delete-question", count = 1),
                "Mesaj silinsin mi?"
            );
            assert_eq!(
                t!("chat-view-delete-question", count = 3),
                "3 mesaj silinsin mi?"
            );
            assert_eq!(
                t!("chat-view-forward-refused", count = 1),
                "Bu mesaj iletilemez"
            );
            assert_eq!(
                t!("chat-view-selection-menu", count = 2),
                "Seçili 2 mesaj için işlemler"
            );
        });
    }

    #[test]
    fn only_messages_crossing_the_outbox_watermark_change_seen_state() {
        assert!(read_state_crossed(10, 5, 15));
        assert!(!read_state_crossed(4, 5, 15));
        assert!(!read_state_crossed(20, 5, 15));
        assert!(read_state_crossed(10, 15, 5));
        assert!(!read_state_crossed(10, 15, 15));
    }
}
