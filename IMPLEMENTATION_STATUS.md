# Implementation Status

First functional milestone (roadmap Phases 0–3, text messaging scope).
Architecture follows `~/git/Unigram/implementation_docs/` (rust-architecture.md
ADRs); divergences are listed at the bottom.

## Feature status

| Feature | Status | Where |
|---|---|---|
| tdjson FFI, single receive thread, `@extra` correlation | Done | `crates/td-client` |
| Ordered native shutdown: all account clients reach `authorizationStateClosed`, then the TDLib receive thread and tg-core workers are joined before process destructors | Done + allocator-stress/native lifecycle checks | `crates/td-client`, `tg-core/src/session/`, `tg-gtk/src/{accounts,main}.rs` |
| Session bootstrap (`setTdlibParameters`, options, per-session DB dir) | Done | `tg-core/src/reducer.rs` |
| Auth state machine + screens (phone default, code, secondary QR, email code, 2FA password/recovery, registration) | Done + live QR/recovery Orca pass required | `tg-core/src/types.rs`, `tg-core/src/session/`, `tg-gtk/src/auth.rs` |
| Reducer/store + semantic invalidation events (ADR-2/3) | Done | `tg-core/src/{store,reducer,events}.rs` |
| Ordered chat-list index + `loadChats` retry contract | Done | `tg-core/src/store.rs`, `session/` |
| Chat list UI (incremental remove+insert, in-place refresh) | Done | `tg-gtk/src/chat_list.rs` |
| History window: separators, 900 s grouping, unread divider, 200-row cap | Done + property-style tests | `tg-core/src/history.rs` |
| Pagination (older/newer, 800 px thresholds, single-flight, short-result loop) | Done | `tg-core/src/loader.rs`, `tg-gtk/src/chat_view.rs` |
| Read tracking (200 ms debounce, partial-visibility rule, active-window gate, focus-gain rescan) | Done | `tg-gtk/src/chat_view.rs` |
| Send text (markdown via `execute(parseMarkdown)`, entity-preserving split) | Done | `tg-core/src/{session,composer}.rs` |
| Reply / edit (Up-to-edit, `messageProperties` gating) | Done | `tg-gtk/src/chat_view.rs` |
| Delete (properties-driven revoke choice, server-confirmed removal only) | Done | same |
| Failed send recovery (`resendMessages`, F5, assertive announcement) | Done | same |
| Drafts (debounced save, flush on close, remote apply when not dirty, draft in chat-list preview + narration) | Done | `tg-core/src/composer.rs`, `tg-gtk` |
| Chat search: local chats, server title matches, public @usernames (message a stranger) | Done | `tg-core/src/search.rs`, `tg-gtk/src/search.rs` |
| In-chat message search: debounced TDLib search, normal/secret-chat pagination, result-count announcements, history jump on activation | Done | `tg-core/src/session/`, `tg-gtk/src/chat_search.rs` |
| Conversation header: keyboard-ordered profile picture, chat information, and message-search actions; private presence or group member/online counts; named live chat actions; progressive embedded/small/full photo loading with progress and cancel/retry; Ctrl+F opens in-chat search | Done + manual Orca pass required | `tg-core/src/{types,session,reducer}.rs`, `tg-summary`, `tg-gtk/src/{chat_view,chat_profile,media}.rs` |
| Send/receive sound cues (Unigram's audio, embedded) | Done | `tg-gtk/src/sounds.rs` |
| Desktop notifications for every account: TDLib group/update mirror, privacy fallback, stale/open-chat/startup/reconnect suppression, withdrawal, account-aware activation | Implemented + desktop integration pass required | `tg-core/src/{types,store,reducer,events,session}.rs`, `tg-gtk/src/{notifications,app}.rs` |
| Secret chats: `createNewSecretChat` from a private chat row, `updateSecretChat` state in the store, key-exchange state as the row preview and header status, no message box until `Ready`, encryption-key fingerprint, self-destruct timer | Implemented + manual Orca pass required | `tg-core/src/{types,store,reducer,session,secret,permissions}.rs`, `tg-summary`, `tg-gtk/src/{chat_list,chat_profile,secret}.rs` |
| Message actions menu (Menu key / Shift+F10 / right click), properties-gated | Done | `tg-core/src/actions.rs`, `tg-gtk/src/menu.rs` |
| Message reactions: TDLib-driven picker, add/remove, `updateMessageInteractionInfo`, focus-only counted reaction list | Done | `tg-core/src/{types,session,reducer}.rs`, `tg-gtk/src/chat_view.rs` |
| Channel post comments/discussions: live Leave a comment/count action, linked-group `getMessageThread` resolution, scoped history/search/read/draft/send operations, non-member posting and join/request handling, Escape back to the source post | Implemented + live discussion/Orca pass required | `tg-core/src/{types,session,reducer,events,permissions}.rs`, `tg-summary`, `tg-gtk/src/{chat_view,chat_search,attach}.rs` |
| Chat-list actions (Menu key / Shift+F10 / right click): archive, pin, mute, mark read, a Call submenu (voice and video call for a person, the video-chat entry for a group or channel), delete; Main/Archive navigation | Done; Call submenu implemented + Orca/keyboard pass required | `tg-core/src/{actions,call}.rs`, `tg-gtk/src/{chat_list,menu,app}.rs` |
| Forwarding (chat picker with search, "without quoting" option) | Done | `tg-gtk/src/forward.rs`, `session.forward_messages` |
| Multi-select (Space toggles, rows become check boxes, bulk forward/delete/copy) | Done | `tg-core/src/selection.rs`, `tg-gtk/src/chat_view.rs` |
| Pin/unpin, copy message link | Done | `tg-gtk/src/chat_view.rs` |
| Media: optional libmpv music/video with automatic in-window GStreamer fallback; GStreamer voice playback/recording; explicit accessible transport controls; photo viewer, documents via the system handler, Save as | Implemented + live media/Orca pass required | `tg-gtk/src/{media,mpv,voice}.rs` |
| Typed media content (photo/video/audio/voice/round/document/animation) with duration, size and unplayed state | Done | `tg-core/src/types.rs`, `tg-summary` |
| Keyboard-only operation (Enter send, Shift/Ctrl+Enter newline, Up-to-edit, r/e/Delete/F5/Ctrl+C on rows, PageUp/Down composer↔history, Escape unwind, Ctrl+End jump to present) | Done | `tg-gtk/src/chat_view.rs` |
| Selectable message text (Ctrl+Enter opens a focused, read-only text view with normal selection/copy and focus restoration) | Implemented + open-chat Orca pass required | `tg-summary`, `tg-gtk/src/{chat_view,message_text}.rs` |
| Orca accessibility (row narration via tg-summary, `gtk_accessible_announce`, Announcer policy matrix, focus-after-delete rule, draft-restored announcement, connection hysteresis) | Done | `tg-summary`, `tg-gtk/src/announcer.rs` |
| Online state follows window focus | Done | `tg-gtk/src/{app,chat_view}.rs` |
| Tabs (Chats / Settings) as a real AT-SPI tab list, Ctrl+1 / Ctrl+2 | Done | `tg-gtk/src/app.rs` |
| Chats shell starts list-only; conversation page attaches on open and detaches on close; navigation menu opens Main/Archive/Saved Messages | Done + idle-shell live AT-SPI verification | `tg-gtk/src/app.rs`, `session.saved_messages_chat_id` |
| Settings as a category list that opens each category as its own page (back button, Escape, Alt+Left), loaded from TDLib or the device list on every open | Done | `tg-gtk/src/settings/mod.rs` |
| Keyboard shortcuts: Settings > Keyboard shortcuts lists four categories and their shortcuts; a capture editor that ignores refused keys in silence, says a chord once, confirms with Enter, restores the default on Enter alone and cancels on Escape; taken keys named before confirming; Reset all with a confirmation; every changeable handler, description and menu accelerator reads the live keymap | Implemented + Orca/keyboard pass required | `tg-core/src/shortcuts.rs`, `tg-summary/src/shortcuts.rs`, `tg-gtk/src/{keymap,prefs}.rs`, `tg-gtk/src/settings/shortcuts.rs` |
| Multi-account: up to 4 accounts, one TDLib client each, registry on disk, radio account list + Add Account in the navigation menu, sign-out removes the account | Implemented + Orca/second-account pass required | `tg-core/src/accounts.rs`, `tg-gtk/src/accounts.rs`, `app.rs`, `auth.rs` |
| Voice messages: inline play/pause with Space, Shift+Left/Right steps the rate through 0.25×–2×, spoken, default rate in Settings | Done | `tg-gtk/src/voice.rs`, `chat_view.rs`, `tg-core/src/settings.rs` |
| Voice recording: Ctrl+R starts, Ctrl+R sends, Escape cancels; also a *Record voice message* button one Tab from the composer | Done | `tg-gtk/src/voice.rs`, `chat_view.rs`, `session.send_voice_note` |
| Private voice/video calls: separate incoming/outgoing window, foreground presentation, start from the header, the chat list's Call submenu or `Alt+V` / `Alt+Shift+V` on a focused row or open conversation, accept/decline/end, answer (`Ctrl+Shift+A`) and decline (`Ctrl+Shift+D`) while ringing from the main, conversation or call window, live mute (`Ctrl+Shift+M`), camera toggle, device selectors/defaults, TDLib signaling, NTgCalls media, Unigram call sounds; no screen sharing | Implemented + two-party/Orca pass required | `tg-core/src/{types,store,reducer,events,session,settings}.rs`, `tg-gtk/src/{calls,call_native,sounds}.rs`, `settings/calls.rs` |
| Group calls (video chats): header control that starts, joins, returns to or schedules a chat's call; accessible call window with a participant list, mute (`Ctrl+Shift+M`), raise hand, admin mute/allow, invite-link copy, screen sharing (`Ctrl+Shift+S`), leave and end-for-everyone; no incoming video | Implemented + multi-party/Orca pass required | `tg-core/src/{types,store,reducer,events,session,group_call}.rs`, `tg-summary`, `tg-gtk/src/{group_calls,call_native,chat_view,app}.rs` |
| Attach: photo, file, or a new poll — button immediately before Emoji in the composer order, Ctrl+Shift+A from anywhere in the conversation (except while a call rings, when it answers — invariant 95), captions with a live length check, compressed/unchanged toggle, gated per chat permission | Implemented + open-chat Orca pass required | `tg-core/src/{permissions,poll,actions,session}.rs`, `tg-gtk/src/attach.rs` |
| Composer emoji picker: button after Attach, Ctrl+Shift+E activation, eight Unigram categories, one bounded arrow-navigable emoji list, announced Ctrl+Left/Right category switching, caret insertion | Implemented + open-chat Orca/keyboard pass required | `tg-summary`, `tg-gtk/src/{emoji,chat_view}.rs` |
| Received polls: typed updates, row summaries, Enter/context-menu open, one-stop radio/check-box option list, visible results and keyboard voting | Implemented + live poll/Orca pass required | `tg-core/src/{types,reducer,session,actions}.rs`, `tg-summary`, `tg-gtk/src/{poll,chat_view}.rs` |
| Bots and composer completion: inline-keyboard menus and message links as one Tab-reached list with real button/link roles, callback presses answered aloud, `/` command completion and TDLib-filtered `@` mentions in one non-focus-stealing popup; username-less choices preserve `textEntityTypeMentionName` through drafts/sends | Implemented + open-chat Orca pass required | `tg-core/src/{commands,mentions,links,types,session}.rs`, `tg-summary`, `tg-gtk/src/chat_view.rs` |
| Bot invoice checkout: `inlineKeyboardButtonTypeBuy`, Telegram Stars, seller order/shipping fields, HTTPS Stripe/SmartGlocal card tokenization, cancel-default review and token-only `sendPaymentForm` | Implemented + live Premium bot/Orca pass required; web-only providers remain unavailable | `tg-core/src/payment.rs`, `session/`, `types.rs`, `tg-summary`, `tg-gtk/src/{payment,chat_view}.rs` |
| Telegram application links: `@username`, ID mentions, `t.me`/`telegram.me`/`telegram.dog`, and `tg:` public-chat, message, and invite links stay in-app; private invites show accessible information plus Join/Request to join, linked messages receive a focused history slice, and unsupported Telegram deep-link types are announced without opening a browser | Implemented + live invite/link/Orca pass required | `tg-core/src/{links,session}.rs`, `tg-summary`, `tg-gtk/src/chat_view.rs` |
| No message box in a chat that refuses messages (read-only channel, muted group, restricted user, left/banned), with the reason spoken | Done | `tg-core/src/permissions.rs`, `tg-gtk/src/chat_view.rs` |
| Blocking a person: Block/Unblock on the private chat row and in the chat profile, a confirmation in both directions, `chat.block_list` + `updateChatBlockList` in the store, and a blocked conversation that offers the unblock where its message box was | Implemented + open-chat Orca pass required | `tg-core/src/{block,types,store,reducer,actions,permissions}.rs`, `session/`, `tg-summary`, `tg-gtk/src/{chat_list,chat_profile,chat_view}.rs` |
| Settings — profile, notifications per scope (incl. pinned), privacy rules **with per-person exceptions**, two-step verification, blocked users, storage & network, auto-download, folders, sticker sets, auto-delete timer, devices + idle TTL, connected websites, proxies | Done | `tg-core/src/account.rs`, `tg-gtk/src/settings/` |
| Local preferences (sound cues, verbosity tier, theme, text size, send key, read-on-scroll, split view, application-wide audio devices), persisted | Done | `tg-core/src/settings.rs`, `tg-gtk/src/prefs.rs` |
| Interface language: every sentence from Project Fluent catalogs (English, complete Turkish), Settings > Language under each language's own name, the system locale until a choice is made, English fallback for anything missing, applied by Restart now; Telegram told the same language through TDLib | Implemented + Turkish Orca pass required | `tg-i18n`, `tg-gtk/src/settings/language.rs`, `tg-gtk/src/restart.rs`, `tg-core/src/reducer.rs` |
| Split view: the conversation in a window of its own, Tab confined to it, Escape closes it and returns to the chat list | Implemented + Orca pass required | `tg-core/src/interaction.rs`, `tg-gtk/src/app.rs`, `settings/local.rs` |
| A call runs beside the app: separate window, Escape returns to Lingram, Ctrl+Shift+C returns to the call, and no second call can be started while one runs | Implemented + Orca pass required | `tg-core/src/call.rs`, `tg-gtk/src/calls.rs`, `group_calls.rs`, `chat_view.rs` |
| Application-wide microphone and speaker: one Settings choice applied to calls, voice-message playback and recording, media windows and sound cues | Implemented + device-switch Orca pass required | `tg-gtk/src/audio.rs`, `settings/audio.rs`, `voice.rs`, `sounds.rs`, `media.rs`, `call_native.rs` |
| New Group / New Channel from the navigation menu: name, description, auto-delete timer, optional members from the contact list, Create disabled until the draft is valid | Implemented + live creation/Orca pass required | `tg-core/src/chat_admin.rs`, `tg-core/src/session/chat_admin.rs`, `tg-gtk/src/chat_create.rs`, `tg-gtk/src/app.rs` |
| Editing a group or channel from its profile: name, description, public/private with live link checking, chat history for new members, the fourteen member permissions, Sign Messages, invite link, restricted saving, delete for everyone; sections absent where the user has no right; basic group upgraded before a write only a supergroup accepts | Implemented + live edit/Orca pass required | `tg-core/src/chat_admin.rs`, `tg-core/src/session/chat_admin.rs`, `tg-gtk/src/chat_edit.rs`, `tg-gtk/src/chat_profile.rs` |
| Call verification emoji (`callStateReady.emojis`) as a button label, spoken on connect, copyable with Telegram's explanation | Implemented + live call/Orca pass required | `tg-summary`, `tg-gtk/src/calls.rs` |
| The other side's microphone and camera state in a private call, from NTgCalls' remote-source callback | Implemented + live call pass required | `tg-gtk/src/call_native.rs`, `tg-gtk/src/calls.rs`, `tg-core/src/call.rs` |
| Ctrl+M mutes or unmutes the focused video-chat participant; participant mute changes announced at the verbose tier | Implemented + live group-call pass required | `tg-core/src/group_call.rs`, `tg-gtk/src/group_calls.rs` |
| Call device choosers are expandable menu buttons, not combo boxes | Implemented + keyboard pass required | `tg-gtk/src/calls.rs` |
| Announcement verbosity tiers wired to the policy matrix | Done | `tg-gtk/src/announcer.rs` |
| CI release workflow (tag push, fmt/clippy/test gates, secrets, artifact) | Done | `.github/workflows/release.yml` |
| Deterministic account-free AT-SPI regression fixture and pull-request workflow | Implemented + locally verified under Xvfb; CI repeats it for pull requests | `tg-gtk/src/atspi_fixture.rs`, `scripts/check-atspi.sh`, `.github/workflows/accessibility.yml` |

Test suite: 334 unit tests across td-client/tg-core/tg-summary/tg-gtk (window
invariants, divider placement, split/draft round-trips, chat-list ordering,
event routing, narration order, the Escape ladder, service-message text,
empty-title fallbacks, search sectioning and query normalization, media
parsing and summaries, the action-menu gating matrix, selection bookkeeping,
settings persistence, the notification/privacy round trips, the send-rights
matrix, the playback-speed ladder, the voice-note waveform packing, reaction
parsing/request shapes, counted reaction narration, chat-action gating, call
state/media parsing, signaling queue bounds, device fallback, libmpv API/load
ordering and audio-device mapping, structured GStreamer codec failures, emoji category
inventory/navigation, native FFI layout and receive-thread shutdown, and I420 video
conversion, the account registry and its menu model, the attach-rights and
attach-menu gating, poll validation and received-poll parsing/narration,
email/recovery authorization-state parsing, notification-event routing,
bot-command and mention completion,
message-link extraction and internal routing decisions, Telegram invite/join
request shapes and preview narration, bot-menu narration, user-presence
summaries, and conversation-header action/member-count summaries, the
video-chat entry-point matrix, group-call mute states, participant ordering
and narration, channel-comment parsing/wording/action gating, discussion
request scoping, two-chat event routing, and linked-group membership rules,
the sign-out-versus-shutdown decision behind `authorizationStateClosed`, the
split-view host/open/close/relocation plans, the private-call control matrix,
and the emoji picker's return target, the day-ordinal round trip of the
local-time helper, and atomic settings replacement).
`cargo clippy --workspace --all-targets` is warning-free.

## Accessibility invariants (learned from AT-SPI tree inspection)

These were verified by dumping the live accessible tree unless an item says a
manual open-chat pass is still required; breaking one is a silent,
screen-reader-only regression, so they are stated here explicitly.

1. **One accessible node per row.** A row's `Label` property is the whole
   narration from `tg-summary`. Every widget *inside* a row must carry
   `AccessibleRole::Presentation`, or Orca reads the row narration and then
   reads each visual label again — which is how a chat row ended up reciting
   an entire channel post after its own summary.
2. **Never put `Presentation` on a container that holds meaningful
   descendants.** In GTK 4 the role removes the *whole subtree*, not just the
   node; applying it to layout boxes made the sidebar and the conversation
   pane vanish from the tree entirely. It is used only on decorative leaves.
3. **A `Status` region's accessible name must stay its live text.** Giving the
   connection label a fixed name made Orca announce "Connection status"
   instead of the state that changed. On GTK 4.14 — Ubuntu 24.04's, the
   oldest supported — the Status role is *name-prohibited*
   (`gtkatcontext.c`), so there the live text reaches AT-SPI only through the
   Text interface; 4.22 also exposes it as the name. A check must read both
   (`status_text` in `scripts/check_atspi.py`), or it cannot pass on the CI
   runner — which is why the Accessibility workflow had failed on every run.
4. **Rows must never be nameless.** `chat_display_title` falls back from
   `chat.title` to the interlocutor's name to "Deleted account"/"Unnamed
   chat"; TDLib leaves the title empty for deleted accounts, which produced
   rows that spoke only a message preview and a date.
5. **Render a bounded window.** TDLib delivers the entire cached chat list as
   individual position updates; the list materializes `PAGE` rows and grows on
   scroll. An earlier version compared the insert position against the current
   row count, which let each insert raise the limit and opened all 295 chats
   into the accessibility tree at once.
6. **A list is one tab stop.** `gtk::ListBox` puts every row in the focus
   chain, so Tab walked the chat list row by row. Tab/Shift+Tab are
   intercepted (`tg-gtk/src/focus.rs`) and move between regions — search,
   chat list, history, composer — while arrows move within a list. Left and
   Right are swallowed inside the lists: they reached
   `adw::NavigationSplitView`, which treats them as pane navigation and so
   appeared to open the focused chat as if Enter had been pressed.
7. **Escape is bound once, on the window, in the capture phase.** Per-widget
   handlers only fire when focus happens to sit on that widget, which made the
   unwind ladder depend on focus drift. The decision itself is pure and tested
   in `tg_core::interaction`.
8. **Focus a row, never the list.** `grab_focus()` on a `gtk::ListBox` focuses
   the box and leaves its cursor row unset; Up/Down then find no cursor,
   `keynav-failed` fires, and focus leaves the list instead of walking it.
   `focus::focus_list` focuses the selected or first row instead.
9. **Selection state belongs to the row's accessible role.** In selection mode
   a message row is built with `AccessibleRole::Checkbox` and its `Checked`
   state, so Orca announces "checked"/"not checked" itself; the visible check
   button is `Presentation` and outside the focus chain. The role is fixed at
   construction, which is why entering or leaving the mode rebuilds the rows.
10. **The initial focus must be claimed after the list fills.** GTK gives
    start-up focus to the first focusable widget — the search box — and the
    chat list arrives seconds later over the network. Focus is therefore taken
    when the first rows appear, and only if the user has not chosen otherwise
    (an empty search box counts as "not chosen"), followed by an announcement
    so a screen reader that was still building its view of the window sees the
    landing.
11. **The history list needs its key controller in the capture phase.**
    `gtk::ListBox` binds Space and Return to "activate the cursor row" as
    class-level bindings, which run before bubble-phase controllers — Space
    would open a message instead of ticking its check box.

12. **A role is a promise about the keyboard.** GTK states it plainly: a role
    commits the widget to the keyboard interaction that role implies. Two
    places here broke that promise and were rebuilt:
    - `adw::ComboRow` puts combobox semantics on a *list row* whose popover
      opens only when the row is activated, so Enter is handled by the list
      and Alt+Down — the combination every toolkit binds to "open the list" —
      reaches nothing. Choices now use `gtk::DropDown`, the widget GTK
      documents for the combobox role.
    - `AdwActionRow::set_activatable_widget` makes that widget
      **non-focusable** so the row can be the single tab stop. On a button
      that is the intended pattern; on a combobox it means the control can
      never be reached, so choice rows do not use it.
13. **`GtkDropDown` names itself after its selected item**, overwriting any
    label property on every change. A stable name comes from the
    `labelled-by` relation to a real label widget — the same relation GTK
    documents for form fields, and what the settings dialogs use for their
    entries.
14. **A libadwaita row exposes its title and subtitle as label children.**
    Verified in the tree: an `adw::ActionRow` appears as a `list item` named
    "Account" containing labels "Account" and "Your name, username, …", so
    the text is met twice. Rows whose whole point is to be *read* — the
    settings category list — are therefore built by hand, one node whose name
    is the full sentence with `Presentation` labels inside, exactly as
    invariant 1 requires. Rows that exist to hold a *control* keep using
    libadwaita, where the control is the thing being announced.
15. **A category is a place you go, not a thing that unfolds.** The settings
    categories were expanders, which meant the page's length changed under the
    reading cursor and the whole surface was one enormous list. They are now
    an `adw::NavigationView`: a short list of nine rows, each pushing a page.
    Escape pops the page, and the shell checks that *before* the chat-surface
    Escape ladder, or Escape in Settings would close a conversation on the
    other tab. Returning to the list re-focuses a row (invariant 8), and the
    page announces its own name, since nothing else tells a screen reader the
    surface changed.
16. **Space on a voice message plays it.** The alternative — Enter, a window,
    a Play button — is three steps for the thing a listener does most, so in
    the history Space plays or pauses a focused voice message. It still means
    "select" everywhere else, and it means "select" on a voice message too
    once selection mode is on, because rows are check boxes by then and
    invariant 9 says the role's promise is binding. Starting multi-select
    *from* a voice message is the context menu's *Select*.
17. **A chat that refuses messages must not show a message box.** An edit
    field that silently discards everything typed into it is worse than no
    field, and there is no visual cue to warn a screen-reader user. The
    composer and the recorder are hidden together, a `Status` label states the
    reason from `tg-summary`, and the Escape ladder is told there is no
    composer so Escape from the history closes the chat instead of appearing
    to do nothing. The decision is pure and tested
    (`tg_core::permissions::send_rights`), ported from Unigram's
    `CanSendBasicMessages` — notably, an administrator of a *broadcast
    channel* still needs the explicit post right.
18. **A GStreamer bus can be watched or polled, never both.** The recorder
    watches the bus for `level` messages to build the waveform, and must drop
    that watch before waiting for end-of-stream — a live watch swallows the
    very message the wait is for, turning a millisecond flush into the full
    timeout. And `Bus::add_watch_local` returns a guard whose `Drop` removes
    the watch: discarding it with `let _ =` silently disables every late
    error report. The wait for end-of-stream also reads the `level` messages
    the watch had not dispatched, and a voice note's duration is the sum of
    those messages' own `duration` fields — the audio the encoder was given
    — not the wall-clock time since `start`, which also counted the
    microphone's start-up (the wall clock stands in only when no level
    message came). The wait is still on the main loop, bounded at two
    seconds (`FINISH_TIMEOUT`).
19. **No selected chat means no conversation subtree.** A placeholder
    conversation still exposes its history, composer and recorder to Orca,
    even if its heading says that nothing is open. The split view therefore
    has no content page at startup or after closing a chat; selecting a chat
    attaches the page, and closing it detaches the page before focus returns
    to a concrete chat-list row. Live AT-SPI inspection confirmed the idle
    tree contains the navigation menu and one Chat list, with no Message
    history, "No conversation open", or Record voice message node.
20. **Reactions are silent until the user asks for them** *(widget contract and
    pure narration mechanically checked; open-chat keyboard/Orca pass still
    required)*. Unigram appends
    every reaction to the message row's automation name, which makes arrowing
    through a busy history repeat bookkeeping on every visit. Lingram keeps
    `message_row_label` reaction-free. Tab from a message with reactions
    reveals one bounded Reactions list stop; its rows say emoji, count and
    whether the current user chose it, Up/Down moves inside, and Shift+Tab
    returns to the exact message row. Inner visual labels are Presentation so
    each reaction is still one accessible node.
21. **The conversation header has a stable reverse focus path** *(code and
    pure narration mechanically checked; open-chat keyboard/Orca pass still
    required)*. Shift+Tab from the composer bypasses the optional reactions
    detail and focuses the last visible message. Further Shift+Tab presses
    reach Search messages, then the video and voice call actions when the chat
    is a callable private chat, the clickable chat name, and Profile picture.
    Each is a real button with an action-specific name/description; message
    search and profile-detail results remain one accessible node per row.
22. **Profile pictures open progressively without blocking the window** *(TDLib
    request shapes, event routing, and source selection mechanically checked;
    live keyboard/Orca pass still required)*. The current chat's small file is
    primed at priority 1. Opening the viewer immediately exposes one named image
    from the full cache file, small cache file, or embedded minithumbnail, in
    that order. The full file downloads at priority 16 and replaces the preview
    in place; an explicit retry uses priority 32. Progress, cancel, and retry
    have named accessible controls, while cancellation leaves the preview
    available. File updates are filtered by file id, so their high-frequency
    progress does not refresh chat or message lists. No historical profile-photo
    bytes are fetched in bulk, and ordinary cache clearing retains Telegram's
    profile-photo file type as Unigram does.
23. **An account is a whole surface, not a parameter** *(inactive-stack
    exclusion verified by the AT-SPI fixture; the account menu's own Orca pass
    is still required)*. Every widget below the shell is built against one
    `Arc<Session>`. The shell keeps those surfaces parented in a `gtk::Stack`
    and switches its visible child; removing and later reparenting a realized
    surface makes GTK try to assign its accessible roles a second time. An
    account that is not on screen has no chat list, history, composer or
    recorder in AT-SPI at all — the same rule as invariant 19, applied one
    level up. Two consequences that
    are easy to get wrong:
    - **Nothing per-account may be bound to the window.** Escape, Ctrl+1/2,
      Ctrl+F and the `nav.*` places actions hang off the surface root, because
      a window-level controller belonging to a hidden account keeps firing and
      a second account's `win.chat-list` would silently overwrite the first's.
      Only the account switcher, Add Account, close and activation are on the
      window.
    - **A background account may not speak or take focus.** The sign-in,
      connection-state and chat-list-populated handlers all check that their
      surface is mapped: every cached surface is rooted by the stack, but only
      its visible child is mapped. Without that gate an account syncing in the
      background would announce "Signed in, chat list" over the account the
      user is reading, and pull focus out of it.
24. **The sign-in screen of an added account has a visible way out.** It
    replaces the whole shell, so the navigation menu that would switch back is
    not on screen; without a Cancel the user is trapped. The button names its
    destination ("Cancel and return to Ada Lovelace") and Escape does the same,
    bound on the sign-in subtree rather than the window so it cannot reach the
    chat-surface ladder. The first account gets no Cancel, because it has
    nowhere to return to.
25. **Attach and Emoji have a stable composer focus order.**
    `attach_button_widget` returns `None` when the chat allows no photo, file
    or poll, exactly as `composer_widget` does for a read-only chat, so Tab is
    never aimed at a hidden widget. Emoji exists in every writable chat. The
    cycle is fixed: history (or an optional detail list) → Attach when allowed
    → Emoji → message box. Shift+Tab reverses that exact path, so the first
    stop from the message box is always Emoji and the next is Attach when it
    exists. The controls are children in that order; only reverse hops need
    interception.
26. **Ctrl+Shift+A is bound on the conversation root, not the window.** The
    conversation page is attached only while a chat is open, so the shortcut
    is inert on the chat list without any "is a chat open" check — the same
    mechanism that keeps the composer out of the idle accessibility tree.
    Verified live: with no chat open the tree contains no Attach, Record voice
    message, or Message history node, and the only button is the navigation
    menu. While a private call is ringing the same key answers it instead:
    the call's handler captures at the window, above this one (invariant 95).
27. **A poll is refused before it is sent, never after.** TDLib would reject a
    malformed poll with an error arriving after the dialog had closed, which a
    screen-reader user has no way to connect back to what they typed. The
    Create response stays disabled and a `Status` label names the earliest
    problem (`tg_core::poll::PollDraft::validate`, worded by
    `tg_summary::poll_problem_message`). Two answers that read identically are
    refused for the same reason: they are indistinguishable when spoken.
28. **The file chooser is the desktop's own.** `gtk::FileDialog` is
    portal-backed, already known to Orca and already keyboard-complete;
    a hand-built browser would mean reimplementing that accessibility worse.
    It cannot carry extra fields, so the caption is a second dialog — the
    same split Unigram makes between the picker and `SendFilesPopup`.
29. **Photo and File are one chooser and two TDLib content types.**
    `inputMessagePhoto` compresses and renders inline; `inputMessageDocument`
    sends the original bytes. Both entries are kept because the outcome
    differs, and the choice is changeable after picking: the send dialog
    carries Unigram's `IsFilesSelected` as a *Send as file* switch, offered
    only where the chat permits both modes and the file could plausibly be
    compressed — a dead switch would be a lie about what will happen.
30. **A caption is optional and never becomes a writing task.** Send stays
    available with the field empty. Over-length is caught here rather than by
    TDLib, whose rejection would arrive after the dialog closed: the count is
    UTF-16 code units against `message_caption_length_max`, reported by a
    `Status` label with Send disabled.
31. **A bot menu and a message's links are one focus region, and the row
    role is what distinguishes them.** Buttons are built as
    `AccessibleRole::Button`, links as `AccessibleRole::Link`, so a screen
    reader says which it is and the keyboard promise each role makes is kept
    — rather than the label having to say "button" itself. The region follows
    the reaction contract exactly: Tab from a message reveals it, `None`
    means the rung is skipped, and Shift+Tab returns to the same message.
    Order is menu first, then links: the buttons are what a bot's message is
    *for*, the links are incidental to its text.
32. **A link is named by what it will do, not by what it says.** Bots write
    "Click here to join our channel", so `message_link_label` appends the
    host — but only when the label does not already contain it, because
    "example.com, example.com" is worse than either half.
33. **The `/` and `@` completion popup never takes the keyboard, so every selection is
    announced.** The popover is built with `autohide(false)` so focus stays
    in the message box and the user can keep typing or ignore the list
    entirely. **Orca does not follow `ActiveDescendant` for this list** —
    confirmed by the owner: arrowing worked and Tab completed the right
    command or person, but nothing was spoken. The announcement is therefore what
    reads the list; the relation is still published because other assistive
    technologies use it. The count rides the first utterance rather than
    being a separate event before it.
    This is the general lesson: **a list driven from a widget that keeps
    focus is silent unless the app speaks it.**
34. **A bot menu is re-read at press time, never from the copy that was
    displayed.** A menu-driven bot answers a press by editing its own
    message, which replaces every callback payload. Pressing a button with
    the payload from the version on screen is what Telegram rejects as
    `DATA_INVALID` — TDLib groups that error with `MESSAGE_ID_INVALID` and
    responds by re-fetching the message
    (`MessagesManager::on_get_message_error`), which is the tell that it is a
    stale-message error and not a malformed payload.
35. **A menu that changes under the user is rebuilt in place and announced.**
    Focus does not move when a bot swaps its buttons, so nothing in GTK or
    AT-SPI marks the change and a screen reader goes on reading the rows it
    cached. `refresh_visible_bot_items` replaces the rows on
    `updateMessageEdited`, restores the cursor to the same position (clamped —
    the replacement is usually a different length), and announces the new
    size plus the row now under the cursor. An unchanged menu is left alone,
    because rebuilding it would move the reading cursor for nothing; a menu
    the bot withdrew returns focus to the message list rather than leaving it
    on a row that is gone.
36. **`Class::Navigation` is exempt from every announcement gate, on
    purpose.** Rate-limiting it would swallow items during fast arrowing,
    de-duplicating it would silence a return to the row just left, and hiding
    it at the quiet tier would leave the list unreadable rather than merely
    terse. It is High priority so an arrow key interrupts the previous item,
    which is how a screen reader reads every other list. Use it only for
    "where the keyboard just moved" when the screen reader cannot work that
    out for itself.
37. **The completion list is its own Escape rung, above closing the chat.**
    It sits over the message box without focus, so without a rung the first
    Escape after typing `/` would close the whole conversation
    (`resolve_escape`, tested). Order: dialog → recording → search (while
    focus is in it) → completion → selection → … The search comes first
    because Ctrl+K moves focus into it without closing the list, and Escape
    belongs to the surface the user is in; an empty search box keeps the
    key, list included. The list stays up when focus leaves the message box
    (Shift+Tab to Emoji), so it is reported whether or not the box has
    focus, and still comes before closing the chat (O200, 140).
38. **Tab completes, Enter still sends.** The completion binds only Up, Down
    and Tab, and only while it is showing; Enter, typing and every other key
    go on meaning exactly what they meant, which is what lets the list be
    ignored rather than negotiated with.
39. **The account list is a radio group, so its labels never say "current".**
    The menu items carry `checked`/`checkable`, which a screen reader announces
    itself; `tg_summary::account_menu_label` therefore returns the account's
    name alone, falling back to "Account 2, +1555…" and "Account 2, not signed
    in" only when there is nothing better to say.
40. **The conversation title's accessible name includes its live subtitle.**
    Private chats append Telegram's exact/coarse presence state; groups and
    channels append member/subscriber and online counts. A current chat action
    replaces that ordinary subtitle, and group actions name up to two people
    plus the remaining count, following Unigram. The visible subtitle and the
    title button's accessible name come from the same `tg-summary` function.
    These updates deliberately do not fire a live announcement: Unigram keeps
    typing visual-only, and Lingram's announcement policy leaves typing chatter
    off by default. Focusing the title always reads the current combined state.
41. **A notification snapshot is synchronization, not a burst of new
    messages.** TDLib replays `updateActiveNotifications` at startup and after
    reconnect. The reducer replaces its mirrored snapshot and emits one
    `NotificationsSynchronized` event; the GTK shell marks every current key
    as already seen and withdraws removed keys. Only later per-notification
    updates can create desktop alerts. The active chat is suppressed only
    while its account is on screen and the window is active, while secret or
    preview-disabled payloads never expose sender/message text.
42. **A secret chat that is not `Ready` has no message box** *(code and
    reasoning; needs an Orca pass with a real secret chat)*. The state lives
    only in `updateSecretChat`, so `Store::send_rights` resolves it before
    the chat permissions and returns `SecretChatPending` or
    `SecretChatClosed`. The composer, the Attach button and the record button
    all hang off `SendRights`, so none of them becomes a tab stop on a chat
    whose send would fail — the rule that already governs read-only channels.
43. **A secret chat's key exchange is spoken where the user already is.**
    Unigram draws a banner over the composer (`ChatView.UpdateSecretChat`);
    there is no banner here, so the same sentence is the chat row's preview
    (a secret row never speaks message content) and the conversation header's
    status, which the title button's accessible name includes. The header
    form omits the peer's name because the title is read immediately before
    it; the row form includes it because the row is read alone.
44. **Shift+Tab out of the bot menu returns by message id, not by cursor**
    *(reported from use; fix is code and reasoning, needs an Orca pass)*. The
    reverse hop used `history_focus_widget`, which asks the history list for
    its focus child. GTK clears that as soon as focus leaves the list, and
    pressing a menu button makes the bot edit its own message, which rebuilds
    the row — so the fallback landed on whatever row the cursor sat on,
    usually a different message. `bot_owner_widget` looks the row up from
    `bot_message_id` instead; an edit does not change a message id, so the
    target survives both. The reaction list already did this, which is why
    only the bot menu misbehaved.
45. **A timer set on another device is shown, not rounded away** *(unit
    tested)*. `self_destruct_options_for` inserts the chat's current
    `message_auto_delete_time` into the offered list in order when it is not
    already there. Unigram's per-chat popup offers only off/day/week outside
    a secret chat, while Telegram's own auto-delete settings go up to a year,
    so a phone can easily leave a value this list does not contain. Selecting
    the nearest entry instead would read "Off" to a screen reader while
    messages were still being deleted.
46. **The delete dialog's "Also delete for {name}" is a real check box.** It
    is `adw::AlertDialog`'s extra child, so it carries the Checkbox role and
    its own checked state, and Orca announces the toggle. It appears only
    where TDLib honours a revoke (`permissions::delete_offers_revoke`), and
    the chat is re-fetched *before* the dialog is built so the offer is made
    from a current `can_be_deleted_for_all_users`. The confirmation
    afterwards states which of the two happened.
47. **The encryption key is text, not a picture.** Unigram's `IdenticonPopup`
    draws a 192-pixel identicon beside the hex fingerprint. Only the hex is
    built here — it carries exactly the same bytes, an image cannot be
    compared without sight — and it is grouped four bytes at a time so it can
    be checked by ear, in a selectable `TextView` with a Copy button. A
    pending chat has no key yet and the dialog says so rather than showing an
    empty box.
48. **Comments are a scope, not a jump into the whole discussion group**
    *(TDLib request shapes and pure decisions mechanically checked; live
    keyboard/Orca pass required)*. A channel post's count stays inside its one
    message-row narration, with the decorative visual comments label marked
    Presentation. `c`, Enter on a plain post, and the context menu resolve
    `getMessageThread`; every subsequent history, search, read, draft and send
    request carries `messageTopicThread`. Escape returns to the exact source
    post. A linked group with `join_to_send_messages == false` keeps the
    Comment field even while the account is not a member; otherwise a real
    Join/Request button replaces it and becomes the next tab stop.
42. **Poll option roles are fixed when the dialog is built.** A multiple-choice
    poll uses check boxes and a single-choice poll uses radio buttons; a closed
    or otherwise unvotable poll uses ordinary read-only rows. Enter/Space
    changes the checked state, arrows move inside the one list stop, and Tab
    reaches Vote/Close. Changing a role at runtime is forbidden for the same
    reason selection-mode message rows are rebuilt.
43. **The automated AT-SPI check is account-free and never injects input.**
    `LINGRAM_ATSPI_FIXTURE=1` builds a bounded deterministic tree with the
    critical chat/header/history/poll contracts. `scripts/check-atspi.sh`
    launches it under Xvfb and asserts names, roles, states, descriptions,
    one-node narration, unnamed focusables and total node count. A local run
    verified all contracts across the fixture's 105 exposed nodes, including
    backend-independent media transport names and descriptions. Real
    keyboard behavior and Orca speech still require the owner's manual pass.
44. **The audio device is an application choice, not a call choice.** One
    microphone and one speaker in Settings > Audio reach every path that
    plays or records: calls (NTgCalls), voice messages and cues (GStreamer
    elements built by `audio.rs`), libmpv music/video, and the GStreamer video
    fallback. What is persisted is the platform's own identifier — a
    PulseAudio node name, or an ALSA PCM where there is no sound server — and
    each backend descriptor is derived from it (`pulse/` or `alsa/` for
    libmpv). Settings files written when this was a call-only setting are
    migrated by reading the id back out of NTgCalls' descriptor. A remembered
    device that is not plugged in keeps its place in the list, named "not
    connected", and playback falls back to the system default rather than
    failing.
45. **A call re-resolves its devices for as long as it runs.** Settings
    changed mid-call, a headset plugged in, the current device unplugged: each
    re-reads NTgCalls' enumeration and re-pushes microphone and speaker into
    the running engine (`Coordinator::follow_audio_devices`,
    `NativeLibrary::refresh_devices`). Ported from Telegram Desktop, which
    pushes every resolved-id change into the live tgcalls instance
    (`calls_call.cpp`, `Call::setupMediaDevices`) and re-enumerates instead of
    trusting a snapshot (`media_audio.cpp`). Their per-call override of the
    global device is deliberately not ported: Lingram has one application
    device, and the call window's own device buttons affect only the call in
    hand.
46. **A media backend is never the keyboard surface** *(control names,
    descriptions and render-leaf exclusion mechanically checked; real
    libmpv/GStreamer playback and Orca speech still require the owner's
    manual pass)*. Both backends are driven by Lingram-owned Play/Pause and
    position controls with stable audio/video names and shortcut descriptions.
    The libmpv `GtkGLArea` and GStreamer picture are non-focusable Presentation
    leaves. Initial focus lands on Play/Pause, Space toggles, Left/Right seek,
    and Escape closes. Switching backend cannot replace the controls or move
    focus into rendered video.
47. **A call window chooses its devices with a menu button, not a combo box**
    *(widget and role choice reasoned from GTK's own contract; the keyboard
    pass is the owner's)*. `gtk::DropDown` changes its value as the arrow keys
    move through it, so reaching the fourth device from the keyboard really
    switches the microphone three times on the way — mid-call. The chooser is
    a `gtk::MenuButton` over a stateful radio `GMenu` (`calls::device_choice`),
    which commits nothing until an item is activated, exposes `has popup` and
    an expanded state, and gives each item the radio role and checked state.
    The button's own label *is* the answer ("Microphone: Built-in Audio"), so
    the current device is read without opening anything. Settings keeps
    `gtk::DropDown` (invariant 15): there, changing the value *is* the answer,
    and nothing is running that a passing selection could disturb.
48. **The call's verification emoji are surfaced and spoken.**
    `callStateReady.emojis` is Telegram's whole man-in-the-middle check, and it
    is worthless if the user never learns it is there. The four emoji become
    the label of a button in the call window (so tabbing reads them), are
    announced once as `Class::Info` when the call is established, and open a
    selectable, copyable field with Telegram's explanation — the same shape as
    the secret chat's key fingerprint. They are joined with spaces, not run
    together as Unigram draws them: run together a screen reader reads one
    unpronounceable token.
49. **The other side's mute state is reported, because nothing else can show
    it.** A private call has no participant list, so a peer who mutes is
    indistinguishable from a broken connection. NTgCalls turns the peer's
    tgcalls `MediaStateMessage` into a remote-source change
    (`ntg_on_remote_source_change`; `p2p_call.cpp` emits
    `{0, micState, Microphone}`), which becomes `NativeEvent::RemoteMedia`, an
    `Info` announcement and a `Status` line in the call window. Repeats are
    dropped — tgcalls re-sends the media state on every renegotiation. A group
    call deliberately uses TDLib's `updateGroupCallParticipant` instead: the
    engine knows only synchronization sources, and TDLib names the person.
50. **Ctrl+M acts on the participant the cursor is on.** The video-chat
    participant list is the only place a group call names people, so it is
    where a moderator acts. `group_call::mute_shortcut` derives the action
    from the same TDLib facts as `participant_actions`, so the key and the
    menu can never disagree; on your own row it falls through to your own
    microphone, and a refusal is spoken rather than silent. Ctrl+**Shift**+M
    stays your own microphone in both call windows. Participants muting and
    unmuting each other is announced at `Class::Chatter` — silent at the
    default tier, because a twenty-person call would otherwise talk over
    everything, and the list already reads each person's state.
51. **A group or channel is created and edited from decisions, not from the
    form** *(pure layers tested; the widget tree and Orca pass are the
    owner's)*. `tg_core::chat_admin` owns who may edit what
    (`edit_sections`, ported from Unigram's `CanChangeInfo` /
    `CanInviteUsers` / `CanRestrictMembers`), what makes a public link valid
    (`username_problem`, Unigram's `IsValidUsername`), and which TDLib writes
    a save actually needs and in what order (`plan`). Three consequences:
    a section the user may not change is **absent**, not disabled; a link that
    has not come back available from `checkChatUsername` is refused before the
    window closes rather than after; and a basic group is upgraded to a
    supergroup *before* the username or history-visibility write that needs
    it, with every later request addressed to the new chat id.

    Four things that look like details and are not, all found in review:
    **"public" is `usernames.active_usernames`, never `editable_username`** —
    Unigram's `HasActiveUsername` reads the former, and the two disagree on a
    disabled name or a collectible one, which would have hidden the history
    row on private chats and shown it on public ones. Clearing the editable
    link when another active one remains does not make the chat private, and
    the surface says so. **The Edit entry point is gated on a section being
    visible, not on holding a right**: an administrator of a public channel
    whose only right is `can_invite_users` holds a right and would still meet
    an empty page. **An upgrade moves every surface behind the window**: the
    old chat is deactivated, so the profile closes and the conversation
    reopens at the id TDLib returned. **A partial save re-reads the state
    before Save is offered again**, or a retry after a successful upgrade
    would plan a second one against the already-upgraded chat and never reach
    the write the user came back to fix. **When that re-read fails too, Save
    stays offered and reads the chat again before it plans anything**
    (`Editor::stale`), so the draft is kept rather than lost to closing and
    reopening. **While a save or deletion is out, the window refuses the
    first close and says a second one leaves now**
    (`chat-edit-saving-close-again`): TDLib holds a request until the network
    answers it, and a modal window that refused for good held the whole
    application; a write left running still reports its outcome. **Escape in
    the editor belongs to a popover first**, then pops a subpage, then closes
    — one capture controller (`wire_back_escape`), not the editor's own
    beside `focus::wire_escape`. Titles are refused over `TITLE_MAX_LENGTH`
    (128 characters after trimming, as TDLib's `clean_name` counts them):
    TDLib does not refuse a longer one but cuts it and saves the rest, so the
    limit is said instead, as `topics::topic_name_problem` does for topic
    names (O198). `Session::create_chat` refuses a channel asked for with
    members as `TdError::InvalidArgument`, before anything is created:
    `createNewSupergroupChat` takes no member list, and Unigram invites a
    channel's people as a later step (O349; no GTK path offers it).


## Verified against a live TDLib

Cold start creates the session DB, negotiates `setTdlibParameters`
(TDLib 1.8.66), and reaches `authorizationStateWaitPhoneNumber`. On a signed-in
account the accessible tree was dumped over AT-SPI and confirms: chat rows
expose exactly the narration and no duplicate text children, message rows and
date separators are one node each, service messages read as human text, the
list is capped at one page, and the conversation title control/composer are
named.
The signed-in idle Chats surface was also checked after detaching the
conversation page: only the navigation/search/chat-list surface remains in the
tree until a chat is chosen. The latest pass additionally confirmed that
Profile picture, Search messages, Message history, Record voice message,
Reactions and Available reactions all remain absent at idle, while focus lands
on a concrete chat row.
Escape's ladder is covered by unit tests, is bound at the window in the
capture phase, and was confirmed working by the user.

The outgoing private-call signaling and microphone capture path has been
exercised against a live account. That pass exposed and fixed automatic speaker
selection incorrectly meaning "the first enumerated output" instead of the
current PulseAudio/PipeWire default. A later live call exposed a second, worse
one: calls were audible in one direction only — the other side could hear this
client, this client heard silence. The cause was the playback media
description carrying the speaker in the slot named `speaker`; NTgCalls enables
incoming audio only when the *first* audio slot is filled
(`stream_manager.cpp`, `optimizeSources`), so the call negotiated no incoming
audio at all and reported no error. Fixed in `audio_device_for`, with the
device enumerated for each direction now logged. A live two-party pass is
still needed to confirm the fix and to exercise video calls. Not yet exercised against a live account: the message/chat actions menus,
multi-select, media surfaces, the new reaction picker/list, the selectable
message-text view, or the new open-chat header/search/profile keyboard path. Their decisions
(what the menus offer, how the selection behaves, what a row narrates) are
unit-tested in `tg_core::actions`, `tg_core::selection` and `tg-summary`; the
GTK wiring around them has been reviewed but not driven by a real key press,
because AT-SPI exposes no activation action on a `gtk::ListBoxRow` and
injecting synthetic key events would steal the user's focus.

## Credentials

Single module: `crates/tg-core/src/config.rs`. Resolution: compile-time env
(GitHub Secrets in release builds) → process env → `.env` from a fixed list
(`LINGRAM_ENV_FILE`, `$XDG_CONFIG_HOME/lingram/.env`, the executable's
directory, and the workspace root in debug builds only), each refused unless
this user owns it and nobody else can write to it. When none exists, an empty
`.env` is created at the XDG path with mode `0600` and loading fails naming it.

No credential is compiled into the repository any more. The pair that was —
the `DEV_ENV_FILE` literal, present in every revision since `4bb231e` — is
still in the git history. The repository has been private since it was
created and never published, so the pair was not replaced and the history was
not rewritten (that would rewrite a collaborator's branches and remove
nothing from their clone). **Before the repository is ever made public, the
history must be scrubbed first**; the exact commands are in `secrep.md` H-1.
Release builds take the pair from the repository's Actions secrets. What this
section used to say — that `.env` being gitignored kept the values out of CI
and artifacts — was true of the file and false of the values.

`ApiCredentials` redacts `Debug`; nothing logs payloads (td-client traces
`@type` only, the announcer logs an announcement's class and length; TDLib
file log verbosity 1, stderr not redirected).

## Deliberate divergences from the docs

1. **No separate `td-types` crate.** ADR-1 option 2 types live in
   `tg-core::types` over `serde_json::Value`. The `TdFunction` trait seam for
   the ADR-1 option-3 generator exists in `td-client`. Splitting the crate is
   mechanical when the generated layer lands (Phase 4 gate).
2. **`gtk::ListBox` instead of `ListView`+`ListStore`.** The 200-row history
   cap, output-aware row render cache, and windowed chat list keep widget
   churn bounded; unchanged history rows retain their GTK subtree during
   reconciliation. ListBox gives simpler, robust focus/AT behavior. Revisit
   for virtualization in Phase 4+.
3. **Message payload cache.** ADR-2 says "events carry ids, re-read the
   store"; the store therefore keeps a bounded (2048) cache of live-update
   messages so consumers can re-read payloads without a TDLib round trip.
   Fallback for cache misses: `getMessage`.
4. **`have_full` chat-list flag is written by the requester** (loadChats 404
   observer), not the reducer — a documented monotonic-flag exception to
   ADR-3's single-writer rule.
5. **Jump focus always focuses the target row** instead of Unigram's
   AT-listening gate: this is a keyboard-first client, focus *is* the
   navigation model. The AT-detection gate can be added when a
   pointer-centric mode exists.
6. **`messageProperties`.** The docs describe `Message.CanBeEdited` etc.;
   TDLib ≥ 1.8.33 moved these to `getMessageProperties`, which is what the
   delete/edit flows call (still "read the flags, never hardcode").
7. **Single reused chat controller** (state reset per chat) instead of
   ADR-5's LRU-3 live controllers; scroll-anchor persistence per chat is not
   yet implemented.
8. **Delivery state is narrated last, not first.** Unigram announces
   "Unread" as the *second* segment of an own message, before the reply
   context and the text itself (`MessageBubble.xaml.cs:402`), while "Read"
   comes last. This client says the message, then the time, then "Seen" or
   "Not seen", so content always precedes bookkeeping and the two states are
   symmetric.
9. **Unigram's modified tdjson is not reproduced** — stock `@extra`
   correlation, as the lifecycle doc itself mandates.
10. **Downloads are synchronous per file, not a global subscription registry.**
    `subsystem-media-files.md` sketches a `FileRegistry` with per-file
    `watch` channels; opening a photo or a voice message awaits
    `downloadFile(synchronous: true)` instead, and the store keeps a plain
    mirror of `updateFile` for cache hits. The profile-picture viewer adds one
    narrowly filtered `FileUpdated(file_id)` subscription so it can expose
    Unigram-style progress while its full image awaits the same synchronous
    request. Concurrent consumers of an ordinary file share a per-file gate
    and re-check TDLib's cache after waiting, so two fast activations cannot
    issue two synchronous requests. The chat view also reserves a downloading
    media id before yielding to GTK; activating it again is announced and does
    not create a second player when the first request completes. The
    verify-then-use and delete-then-refetch rules are kept. A general
    progress-bearing registry becomes worthwhile with a downloads screen,
    which this milestone does not have.
11. **Bulk actions intersect `messageProperties` client-side.** TDLib has no
    batch properties call, so "delete for everyone" over a selection is
    offered only when every message allows it — the same result Unigram's
    popup computes, one round trip per message.
12. **Media playback is libmpv-first for music/video and GStreamer-first for
    voice.** libmpv is optional and dynamically loaded, so it broadens codec
    support without becoming a startup dependency; its video frames render in
    a `GtkGLArea` rather than a foreign window. A missing library or playback
    failure switches the same surface to GStreamer. Voice messages, recording,
    device monitoring and cues stay on the stable speech-oriented GStreamer
    path. Lingram owns every transport control, keeping play/pause and seeking
    in the accessible focus chain whichever backend is active. Files are still
    played only after TDLib completes them; Unigram's partial-download path is
    not reproduced. Structured GStreamer discovery/missing-plugin messages
    drive codec guidance; after both backends fail the system media player is
    the final fallback and a standing explicit button.
13. **Settings are ten categories in a list, each opening as a page**, not
    Unigram's nested navigation of ~30 sub-pages and not the expanders this
    client had first. One short list to arrow through, Enter to open, Back
    (header button, Escape, or Alt+Left) to return. Inside a category the rows
    are libadwaita rows, which carry their own labels, roles and states; the
    category rows themselves are hand-built, because libadwaita rows expose
    their title and subtitle as label children (invariant 14).
14. **Privacy exceptions are read-modify-write, and order matters.** TDLib
    evaluates its privacy rule list in order, so the per-person exceptions are
    written before the catch-all; the reverse order leaves every exception
    dead. Changing the broad answer re-reads the current rules first, so
    exceptions set on another device survive.
15. **Voice messages use GStreamer directly, not `gtk::MediaFile`.**
    `GtkMediaFile` exposes no playback rate, and rate is the whole of what a
    listener wants from a voice message. The audio player is therefore legacy
    `playbin` with a forced, speech-tuned `scaletempo` (without it 1.5× also
    raises the pitch, which for speech is the difference between faster and
    unusable), and a rate change is a flushing seek at the current position.
    GStreamer 1.28.4's `playbin3` aborted the process inside `decodebin3` when
    voice and short-cue pipelines overlapped, so sent/received cues use the
    same stable backend rather than `GtkMediaFile`. Normal music instead uses
    libmpv so its codec coverage and controls match video; voice remains here
    because the speech-tuned filter and recording pipeline are GStreamer work.
16. **Voice notes are recorded to Ogg Opus, mono, 48 kHz, 32 kbit/s** —
    what Telegram voice notes are; anything else arrives at other clients as a
    file attachment rather than a playable message. The waveform other clients
    draw is built from GStreamer `level` peaks and packed into Telegram's
    5-bit format (`tg_core::waveform`), so a message sent from here does not
    look broken to the person receiving it. Recordings live in
    `~/.cache/lingram/voice/` rather than a temporary file, because TDLib
    uploads from the path it was given and the file has to outlive the send.
17. **Ctrl+R is start / stop-and-send, not Unigram's start / stop / discard /
    pause quartet** (`interaction-invariants.md §10`). Ctrl+D and Ctrl+P have
    no place on a keyboard-first surface where Escape already means "undo the
    innermost thing", so recording is a single toggle with Escape to cancel,
    and Escape's ladder gained recording as its innermost rung.
18. **Message reactions are not appended to the message row narration.**
    Unigram's `ReactionButton.GetAutomationName` contributes every reaction to
    `MessageBubble.GetAutomationName`; Lingram follows the owner's requested
    keyboard model instead: ordinary history narration stays unchanged, and a
    separate Tab-reached list exposes the same emoji/count/chosen information.
    Reaction availability itself still follows Unigram exactly by querying
    `getMessageAvailableReactions` for the focused message rather than using a
    fixed emoji table.
19. **Private calls use a separate, fully named application window.** TDLib
    signaling stays in the reducer/store pipeline, while NTgCalls runs on a
    worker thread and publishes copied buffers only. Incoming calls expose the
    caller, voice/video type, live status, and real Accept/Decline buttons;
    active calls expose End, Mute/Unmute (also Ctrl+Shift+M), camera and
    externally labelled `gtk::DropDown` device controls. GTK presentation is
    the foreground request; Wayland compositors retain final authority over
    focus-stealing prevention. The idle AT-SPI tree was mechanically checked
    after adding calls and still contains no detached call or conversation
    controls. A real two-account call and Orca pass remain required.
20. **An unknown account directory is adopted, never deleted.** Unigram's
    `LifetimeService` deletes any session directory with no `UserId` recorded
    (`Services/LifetimeService.cs:102-241`). Lingram adopts it as an
    unauthorized account instead: an `accounts.json` that goes missing or fails
    to parse must not cost the user a message database. The registry is
    rebuilt from the directories on disk in that case, and identities refill
    from `getMe` on the next sign-in. The cost is that abandoning an
    add-account leaves a slot in the menu — which is why Cancel removes it
    explicitly (invariant 24).
21. **Account preferences stay global, account settings stay per-account.**
    Unigram gives every session its own settings container. Here
    `tg-core/src/settings.rs` (theme, text size, verbosity, playback speed,
    send key) is one file for the installation, because these are
    accessibility and input preferences of the *person*, not of a Telegram
    account; `tg-core/src/account.rs` values remain per-session and are still
    read back from TDLib on every open.
22. **A reply keyboard is exposed on the message that introduced it, not as
    a floating bar.** TDLib marks the chat's current keyboard with
    `updateChatReplyMarkup`, and other clients paint it permanently over the
    message box. Here `replyMarkupShowKeyboard` is read from the message it
    arrived on and its buttons join that message's own button/link region.
    The buttons are all reachable, and anchoring them to the message that
    explains them is easier to understand by ear than a bar with no context
    — but a keyboard whose message has scrolled far away is harder to find
    again, which is the cost. Pressing one sends its text, which is what the
    keyboard does anyway.
23. **Caption entities are not modelled, so a link inside a photo caption is
    not reachable.** `MessageContent` stores captions as plain strings; only
    `messageText` keeps its entity array, and `message_links` needs it.
24. **The account cap is 4, and it is a product decision, not a TDLib one.**
    TDLib places no limit on how many client ids a process may create; the
    receive thread routes by client id. Unigram hides Add Account at four
    (`Views/Host/RootPage.xaml.cs:459`) and `MAX_ACCOUNTS` matches it.
25. **Desktop notification presentation stays in `tg-gtk`, not a fifth
    `tg-notify` crate.** TDLib notification groups and keys are domain state in
    the reducer/store, while the actual `gio::Notification` and its activation
    action belong to the one `adw::Application`. A separate presentation crate
    would either depend on GTK/GIO or duplicate account-shell ownership; the
    documented behavior and store-before-event rule are preserved.

26. **The GStreamer video fallback's audio is routed by moving its stream,
    not by configuring it.** libmpv and every pipeline this app builds are
    pointed at the chosen speaker directly. `gtk::MediaFile` is the exception:
    its pipeline is
    private to GTK, which exposes no audio-device property, and libpulse does
    not read a `PULSE_SINK` environment variable (checked against the
    installed library, not assumed). So after that fallback starts, the app
    asks the sound server — through `pactl`, already used to read the system
    default — to move the GStreamer sink-inputs belonging to *this process*
    onto the chosen device, retrying a few times because the stream appears
    well after playback starts. Streams belonging to any other process are
    never touched: moving them could reroute the screen reader itself. Nor
    are a call's, which come from NTgCalls' own sound-server client and play
    where the call window sent them. Where no
    PulseAudio-compatible server exists the GStreamer fallback keeps following
    the system default.

27. **A group call is audio only, and offers no local-only participant
    controls.** The video-chat surface joins, speaks, listens, mutes, raises a
    hand and — for an administrator — mutes others and ends the call, all of
    which are server-side facts TDLib carries. It also shares this user's own
    screen (invariant 67), which is the one visual affordance here that points
    *outward*: the user shows a sighted participant what they cannot describe.
    Four of Unigram's group-call affordances remain deliberately absent:

    - **Incoming video.** A participant grid is a purely visual affordance;
      the client's only user drives it by ear. `joinVideoChat` is sent with
      `is_my_video_enabled: false` — a screen share is a separate presentation
      connection and does not change that — and the incoming-video endpoints
      are never subscribed to, so nothing another participant sends is
      rendered.
    - **RTMP streams, live stories and recording.** These are broadcast
      surfaces built on `getGroupCallStreamSegment`, a separate media path
      from the RTC one implemented here.
    - **"Mute for me" and per-participant volume.** Both are *local mixing*
      decisions: TDLib stores the value and the client is expected to apply it
      to the received stream. The loaded media engine (NTgCalls 2.2.5) exposes
      no per-source volume in its C API, so a control for either would report a
      change nothing carries out. `group_call::participant_actions` therefore
      never offers them.
    - **A speaking indicator for the local user.** `is_speaking` reaches the
      store through `updateGroupCallParticipant` and is narrated, but this
      client never calls `setGroupCallParticipantIsSpeaking`, because NTgCalls'
      C API has no audio-level callback to drive it from. Participants whose
      own client reports them still read as "speaking".

28. **A group call reaches TDLib through a payload exchange, not signaling.**
    A one-to-one call streams `updateNewCallSignalingData` both ways; a group
    call does not. The engine produces a join *offer* (`ntg_create`), TDLib
    exchanges it for the server's answer (`joinVideoChat`), and the answer goes
    back into the engine (`ntg_connect`). So `GroupEngine` reports its offer as
    a `NativeEvent::JoinPayload` and then waits: it cannot join by itself, and
    the `audio_source_id` TDLib requires exists only inside that offer's JSON
    (`ssrc`), which is why it is parsed out rather than generated.

29. **A running call never falls back to another device, and is never handed
    a device it is already on.** Starting a call must open *something*, so
    `DeviceInventory::resolve` substitutes the system default and then the
    first device in the list when the chosen one is missing. Applying that
    same rule to a call already running is what turned one PulseAudio blip
    into a lost conversation: a USB headset's capture node left the list for
    about a second, the live call was re-resolved onto the laptop's built-in
    microphone array, and it stayed there — the node came back under the
    fallback rather than the preference, and nothing spoke, because from the
    app's point of view nothing had failed.

    `call_native::next_device` is the mid-call rule and answers `None` for
    "stay where you are": a named device that is absent is waited for rather
    than replaced, and a device already in use is not pushed again. Only a
    preference that follows the system default re-resolves freely, because
    there the system default *is* the choice. Both coordinators record what
    the engine was last handed (`applied_microphone`/`applied_speaker`) rather
    than inferring it from the preference, since the two stop agreeing the
    moment hardware moves.

    Two costs sit behind the same rule. A device push is not free — it rebuilds
    capture *and* playback, audibly — and `audio.rs` debounces the monitor by
    `DEVICE_SETTLE` (500 ms) because a card changing profile removes and adds
    several nodes over a few hundred milliseconds, so acting on each message
    means resolving against a list that is still mid-change. And the check for
    "is this coordinator even in a call?" comes *first*, before re-reading the
    engine's device list: that enumeration walks cameras as well as sound
    cards, and hardware changes reach every account's coordinator.

30. **Call devices are opened mono at 48 kHz** (`CALL_SAMPLE_RATE`,
    `CALL_CHANNELS`). Telegram's voice path is mono end to end — that is what
    Opus carries — so a stereo device description only adds conversion at both
    ends: PulseAudio duplicates every sample of a mono microphone (a USB
    headset's `mono-fallback` node is one) on the way in so the engine can mix
    it back down, and the reverse on playback, on a thread with 10 ms to fill.

31. **Invoice checkout is implemented despite the feature matrix's P3 “skip”
    default, because a real Premium-bot purchase exposed the gap.** The design
    follows Unigram's behavior: `getPaymentForm` from the carrying message,
    order/shipping collection when requested, a separate card-credential step,
    an explicit transaction review, and `sendPaymentForm`. Raw card number and
    security code are zeroized and go only to the provider over HTTPS; TDLib
    receives the provider token. `paymentProviderOther` remains a deliberate
    limitation: its page must run inside a web view that receives
    `payment_form_submit`, and this GTK4 build has no WebKit 6 runtime. Opening
    that page in an ordinary browser would strand the callback and falsely
    imply that Lingram could finish the charge.

32. **Process shutdown is an ownership boundary, not an abrupt return from
    `main`.** Every account sends TDLib `close` and waits for
    `authorizationStateClosed`; only then does the process stop and join its
    sole `td_receive` thread, followed by the Tokio workers. Native call
    engines likewise join their worker after `ntg_destroy`, and their callback
    userdata is reclaimed only after that destruction completes. This order is
    required because glibc begins C/C++ process destructors while other threads
    are still live: returning with active TDLib schedulers made allocator
    metadata damage surface later as `free(): chunks in smallbin corrupted` or
    `corrupted double-linked list` during unrelated TLS/thread cleanup.
    NTgCalls output ownership follows its pinned C++ implementation too:
    `new[]` results use the DSO's `operator delete[]`, while only the
    `strdup`-allocated error string uses `free`.

33. **`authorizationStateClosed` is not a sign-out.** TDLib reports the same
    state when a client is closed at shutdown, when one is retired
    deliberately, and when the user logs out; the account registry acts on the
    last of those by *deleting the account's database directory*. Reading
    every `Closed` as a sign-out is what silently removed second accounts on
    quit — the observed symptom being an `accounts.json` left holding one
    slot with `user_id: 0` and every other numbered directory gone. The
    decision now goes through `tg_core::accounts::closed_is_sign_out`, which
    requires positive evidence: a sticky `logged_out` flag the reducer sets
    when it sees `authorizationStateLoggingOut`. It has to be sticky and set
    by the reducer, because the authorization state is published over a
    `watch` channel that keeps only the latest value — a consumer not
    scheduled between `LoggingOut` and `Closed` sees only the latter.
    `Registry::add` also creates the database directory, so a slot added and
    abandoned before its client starts is not dropped by `reconcile`.

34. **Split view is a keyboard decision, not a visual one.** With it on, the
    conversation is re-hosted in a window of its own
    (`tg_core::interaction::ConversationHost`), because a separate window is
    the only container GTK offers that Tab cannot walk out of: everything the
    conversation owns is reachable and nothing else is, until Escape closes it
    and returns to the chat list. Consequences that are easy to get wrong and
    are all handled in `app.rs`:

    - The widget is moved **only when the preference changes**, never per
      chat. Reparenting a realized subtree is safe here (verified under Xvfb:
      page child ↔ window content, twice, with `G_DEBUG=fatal-criticals`), but
      it is not something to do on every open.
    - Escape and Ctrl+F are bound on **both** hosts. A controller on the
      account surface never sees a key pressed in another window.
    - Declared tab-stop neighbours outside the conversation are dropped in
      split view (`leave_conversation` returns `None`), so GTK cycles within
      the window instead of grabbing focus in a window the user cannot see.
    - `chat_view` resolves *its own* window from the widget tree
      (`view_window`) rather than the shell window it was built against;
      focus tests, dialog parents, clipboard and "is the user here" all
      depend on it, and presence follows either window being active.
    - The conversation window is **not** an `ApplicationWindow`: a window
      added to the application keeps it alive until destroyed, and this one is
      only ever hidden, so Lingram would never quit.
    - `Announcer` announces from the active toplevel (`add_root`). GTK emits
      an announcement from one accessible node, and an announcement made in
      the window the user just left is an announcement they may never hear.
      The call windows register the same way.

35. **A call is a window, not a mode — and not a dialog either.** Reading and
    answering messages during a call is ordinary use, so the call window is
    never modal, Escape there returns to Lingram (bubble phase, so a device
    combobox or a participant menu still owns Escape while open) and says the
    call is still running, and Ctrl+Shift+C comes back to it. What *is*
    removed for the duration is the ability to start another call:
    `tg_core::call::call_controls` takes the header's voice and video controls
    away while either coordinator holds a call, hidden rather than disabled so
    they cost no tab stop.

    Both call windows are also deliberately **not** `transient_for` the main
    window, which they were until the window manager was taken into account.
    A transient window is a *dialog of its parent* as far as the desktop is
    concerned: it is kept above that parent and most window managers leave it
    out of the Alt+Tab list altogether. That turned "a window, not a mode"
    into a claim the desktop contradicted — the only way back into the call
    was Ctrl+Shift+C, and the call window sat on top of everything else. As
    an ordinary top-level of the application it is reached and left the way
    every other window is, and Ctrl+Shift+C becomes the convenience it was
    meant to be rather than the only door.

36. **A dynamically loaded native library is loaded once for the process, and
    never unloaded.** Both bindings — NTgCalls (`call_native.rs`) and libmpv
    (`mpv.rs`) — resolve their function table behind a `OnceLock` and keep it
    for the life of the process.

    Measured on this machine, with `measure_ntgcalls_binding_cost` and
    `measure_libmpv_binding_cost` (both `#[ignore]`d; they need the optional
    runtimes):

    * NTgCalls, eight bindings — one private-call and one video-chat
      coordinator for each of the four accounts — **23.0 ms** per instance
      against **2.6 ms** shared. Most of that is the device enumeration, not
      the `dlopen`: the opens overlap, so each is only a refcount bump. About
      20 ms of start-up, once.
    * libmpv **28 ms per media file**. This one is much larger than it looks,
      and measuring it needs care: each `Player` owned the table, so the last
      one closing dropped the reference count to zero and *really* unloaded a
      library that pulls the whole of FFmpeg in with it — 222 ms for eight
      open/close cycles, against 24 ms once and then nothing. A first attempt
      at this measurement held a reference throughout and reported 12 µs,
      which is the cost of a refcount bump and not of anything the old code
      did.

    The second reason is not a measurement: `dlclose` on the last reference
    would unload a media engine whose own worker threads may still be winding
    down — the same race against native teardown that shutdown ordering
    exists to avoid everywhere else in this application. Neither table keeps
    its `dlopen` handle, which also makes both of them plain function
    pointers, so the `unsafe impl Send`/`Sync` promises they used to need are
    gone.

37. **Native callback polling belongs to the call, not to the coordinator.**
    Both coordinators drain their engine's callbacks from a `glib` timeout on
    the main loop. Installing that timeout at construction meant it ran at
    33 ms and 50 ms for the life of the application, per account, finding no
    engine to read: about two hundred no-op main-loop wake-ups a second on a
    four-account install. It is now started where an active call is installed
    and returns `Break` on the first tick with none.

    `measure_idle_call_polling` puts the CPU cost of those eight timers at
    **1.9 ms per five idle seconds**, against 17 µs with none — about 0.04 %
    of one core. So this is not a CPU saving worth the name, and it should
    not be described as one. What it removes is roughly two hundred wake-ups
    a second on an otherwise idle main loop, which is a question about how
    deeply a laptop can idle rather than about how much work it does; that
    part is unmeasured, because there is no power-measurement tooling on the
    development machine. The change stands on being correct — a coordinator
    with no call has nothing to poll.

38. **The update pipeline reads chats without copying them.** `Chat` owns its
    title, photo, draft and last message, so `Store::chat` is a deep copy —
    and the reducer was making one per read-state update, per row refresh,
    and once more for every chat-list event naming a chat that is not even
    on screen. `Store::with_chat` / `with_user` borrow under the read lock
    for the callers that want a field or two, and `StoreWriter::update_chat`
    lets a closure report what changed from inside the single write lock.
    Their closures must not block and must not read the store again: they
    run with a `RwLock` read guard held.

    Keep the size of this honest. Measured over 20 000 reads of a 300-chat
    store, heaptrack counts **five allocations per copying read against one
    per borrowing read** — title, positions, message text, content type and
    entities — and the call goes from about 88 ns to 22 ns. It is real
    allocator churn on the busiest path in the client, and it is also only
    tens of nanoseconds per update: worth doing, not worth calling a latency
    win. The scaffolding that produced those numbers is not kept, because it
    had to carry a copy of the superseded code to compare against.

39. **Activating a running Lingram raises its window; it does not build a
    second one.** `GApplication` delivers a second launch of the same
    application id to the primary instance as another `activate`, and the
    handler built a whole new shell each time — a second window, with a
    second equally live accessibility tree for the same account. The account
    manager was already idempotent; the window now is too.

40. **The files this client owns are replaced atomically.** `settings.json`
    and `accounts.json` are rewritten on every change and read back with
    "unreadable means start over" semantics, so a truncated write silently
    costs the user every preference, or the names and active choice of every
    account. `tg_core::persist::write_atomic` writes a sibling temporary,
    `fsync`s it and renames it over the target, so a reader sees the whole
    of one version or the whole of the previous one.

41. **libmpv needs `LC_NUMERIC=C`, and GTK takes it away.** `mpv_create`
    refuses on any other numeric locale — "Non-C locale detected. This is not
    supported." — and returns null, while GTK sets the process locale from
    the environment during its own start-up. The two together meant that on
    every machine whose `LANG` is not `C` or `POSIX` — nearly all of them —
    libmpv could not be created at all, the optional backend reported itself
    unavailable, and playback spent its entire life on the GStreamer
    fallback while looking like it was working as designed.

    It hid well: the fallback is exactly what a machine without libmpv is
    supposed to do, and the announcement says so politely. The audio-only
    unit test passed throughout, because it never calls `gtk::init` and so
    never leaves the `C` locale; only the OpenGL renderer test, which does,
    reproduced it. Only `LC_NUMERIC` moves — dates, collation and messages
    keep the user's locale, and Rust's own formatting is locale-independent.

    **Restoring it once was not enough, and that is the sharper half of this
    invariant.** The first fix ran `force_c_numeric_locale` inside the
    `OnceLock` that binds libmpv, on the reasoning that the locale is set at
    start-up and stays put. It does not: `setlocale` is process global and
    anyone may move it, `gtk::init` moves it whenever it runs, and a GTK
    initialised *after* libmpv was first bound puts `LC_NUMERIC` straight
    back. Because the guard had already fired, nothing restored it, and every
    later `mpv_create` failed for the rest of the session — the same silent
    slide onto the GStreamer path, now permanent and unreachable by any
    retry.

    libmpv reads the locale only when a handle is created, so the check
    belongs immediately before `mpv_create` and now runs there on every
    player. The common case costs a read: `setlocale(category, NULL)` only
    queries, and the write happens solely when something really has changed
    the category back, which keeps this away from the thread-safety hazard
    `setlocale` otherwise is. `a_locale_moved_after_the_first_player_is_put_back`
    is the regression test, and it is deliberately not `#[ignore]`d: the whole
    failure is that nothing visible goes wrong.

42. **`ChatPermissions` models the whole TDLib object, not the subset
    "may I post here" needs.** `setChatPermissions` replaces the object
    wholesale, so a flag this client did not read back would be quietly reset
    to false the first time anything else was changed. The same reason gives
    `ChatMemberStatus::Administrator` its `can_change_info`,
    `can_restrict_members` and `can_invite_users` rights: without them the
    edit surface cannot tell an administrator who may rename the chat from one
    who may not, and Unigram gates every row on exactly those. `can_edit_tag`
    is modelled and round-tripped without appearing on the permissions page,
    exactly as Unigram carries it: it is a Saved Messages concept with no row
    of its own, and sending the default for it would revoke it the first time
    any other permission changed.

43. **Sign Messages lives on the channel's edit page, not on an
    administrators page.** Unigram puts it on `SupergroupAdministratorsPage`,
    which is one of several member-management surfaces this client does not
    have (administrators, members, blocked users, the event log, linked chat,
    topics, colours and boosts are all absent). Rather than leave a
    channel-wide setting unreachable, it sits with the other channel-wide
    settings. Everything else on those pages remains a known gap.

44. **A new channel opens its own settings straight after creation.** Unigram
    navigates from `NewChannelPopup` to `SupergroupEditTypePage`
    (`NewChannelViewModel.Create`), because a channel nobody can find is not
    finished being created. Lingram opens the chat and then the edit window,
    which is where the public/private choice lives.

45. **The create form offers a description for a group as well as a channel.**
    `createNewBasicGroupChat` has no room for one, so it is written with a
    following `setChatDescription`. Unigram offers it only for channels; a
    group description is real Telegram state that the profile already shows,
    and there is no second place in this client to set it.

46. **`messageSupergroupChatCreate` is a channel's creation message too.**
    TDLib has no `messageChannelChatCreate`: a channel and a supergroup share
    the constructor, and only the message's own `is_channel_post` separates
    them — which is exactly what Unigram reads
    (`MessageService.UpdateSupergroupChatCreate`, `ActionCreateChannel` vs
    `ActionCreateMega`). Content parsing therefore has a context-carrying
    form, `MessageContent::parse_in`, and `Message::parse` uses it; a
    creation message parsed with no context still says "group", which is what
    a newly created channel used to announce in its own history.

47. **The member picker is built from conversations, not from the address
    book.** Telegram's own clients pick new members from contacts, but an
    account that has never added a contact still has people it talks to, and
    offering it an empty list is offering it nothing. `Session::member_candidates`
    merges the users behind the loaded private chats with `getContacts`, and
    `tg_core::people::member_candidates` is the pure ordering: conversations
    first (they are why the list exists), then contacts with no conversation
    (so an address book is never lost by preferring history), yourself and
    deleted accounts never, each person once. Bots stay — Telegram allows
    adding them — and groups and channels never appear, because a chat cannot
    be a member of a chat. A failed `getContacts` degrades to the conversation
    list and says so rather than emptying the picker.

48. **Superseded: the navigation menu is a `GtkMenuButton` again** (commit
    4ae112c). The swap below was reverted because the plain button lost the
    account radio group's own presentation, the owner found the
    `GtkMenuButton` read better, and the stray "collapsed" it was meant to
    remove turned out to come from `GtkDropDown`, not from this control: a
    `GtkMenuButton` is expandable only while its popover is open, and then
    it reports *expanded*. The AT-SPI fixture carries the real navigation
    menu, opens and dismisses it once, and `check_atspi.py` refuses any
    expandable node that is not a combo box. Other menus still go through
    `menu.rs`'s plain button and popover. The original reasoning, kept for
    the record: **The navigation menu is a plain button with its own popover, not a
    `GtkMenuButton`.** A `GtkMenuButton` publishes *two* nested accessible
    nodes: an outer `button` that carries the expandable/expanded state and,
    inside it, the `toggle button` that actually takes focus. Verified against
    GTK 4.22 over AT-SPI: the control announces its own name twice
    (`button 'Navigation menu Navigation menu'` wrapping
    `toggle button 'Navigation menu Navigation menu'`) and, once its popover
    has been built, reports an expanded state on a node the user never lands
    on — which a screen reader reads as a stray "collapsed" around entries
    that expand nothing. A `gtk::Button` driving a `gtk::PopoverMenu` gives
    one `button [FOCUSABLE]` and the same `menu` / `menu item` children, which
    is what `menu.rs` has always done for every other menu in this app.

49. **The chat information window is tabbed, and the tab set is a decision,
    not a layout.** `tg_core::profile::profile_tabs` decides what exists:
    Information always, Members only where the chat has members *and* the
    server will list them (`supergroupFullInfo.can_get_members`; a basic
    group's members arrive inside its full info, so there is nothing to ask),
    Media everywhere. A tab that could only ever say "not available" is a tab
    stop that costs a keystroke for nothing — the same rule the composer and
    the attach button follow.

50. **One Media tab with a filter, where Unigram has a tab per media kind.**
    Unigram builds a tab per `SearchMessagesFilter` and *hides the ones whose
    count is zero* (`ProfileTabsViewModel.LoadTabs`), so its tab list changes
    shape between chats and between visits. Here the tab list is stable and
    the kind is a value in a chooser, so the user learns one place instead of
    hunting a list that moves. The filters are Unigram's set plus the two
    halves of its combined media tab. There is no dedicated TDLib request for
    shared media in either client: it is `searchChatMessages` with an empty
    query and a filter.

    The chooser is a `gtk::DropDown`, which changes value as the arrows move
    through it — so reaching the eighth filter issues eight requests. Each
    load is generation-stamped for the same reason `chat_edit`'s username
    check is: a slow answer for a filter the user has already left must not
    overwrite the one on screen.

51. **A profile row that carries an identifier copies it on Enter, and says
    so.** Usernames, phone numbers, invite links and a bio are the rows
    someone is asked to pass on, and copying is the only thing anyone does
    with them. `tg_summary::ProfileRow::copy` decides which rows those are,
    and `narration()` appends "press Enter to copy" — an unannounced keyboard
    promise is a keyboard promise nobody uses. Rows that are facts rather
    than identifiers (a type, a member count, a last-seen time) are
    `activatable(false)`, because a row that silently does nothing on Enter
    is worse than one that is plainly inert.

52. **Shared media is `searchChatMessages` even in a secret chat — the
    opposite of in-chat search.** The two TDLib requests split on the
    *query*, not on the chat: `searchSecretMessages` documents "If empty,
    searchChatMessages must be used instead", and `searchChatMessages`
    refuses a secret chat only "with a non-empty query". Shared media is
    always an empty query, so routing secret chats to the secret request —
    which is right for `Session::search_chat_messages` — is what TDLib
    rejects here. `Session::chat_media` therefore passes `secret = false`
    unconditionally, and a test pins the shape.

53. **A paged list stops on page exhaustion, never on a total.**
    `chatMembers.total_count` is documented as *approximate*, so comparing it
    against what has been loaded can decide a list is finished while members
    remain — and the Load more row that would have fetched them is never
    offered. A full page is the only evidence that another may exist.

54. **The Load more row is removed only once its replacement has arrived.**
    Dropping it before the request is answered strands the list on a
    transient failure: the cursor is still valid, but nothing on screen can
    ask again. (`chat_search.rs` still removes it first; that is a
    pre-existing instance of the same bug, left alone here rather than
    widened into this change.)

55. **Paged profile lists are capped, not windowed.** AGENTS.md asks for long
    lists to stay windowed so the accessibility tree stays bounded, and a
    channel with a hundred thousand subscribers would otherwise grow it
    without limit. `MAX_ROWS` stops offering Load more at 500 and the status
    says so. A cap rather than a sliding window on purpose: a window that
    dropped rows behind the user would silently remove something they had
    already reached, which for a screen reader is worse than being told the
    list stops here.

56. **The member picker subscribes before it loads.** `loadChats` only
    signals completion — the chats arrive as updates, and the reducer applies
    those on its own task — so scanning `Store` the moment the response
    resolves races the reducer and quietly offers a short list. The same rule
    the chat list itself follows. Settled means every list is full or has
    what was asked for; because an account with fewer chats than that never
    reaches it, a quarter-second of quiet counts as settled too, or a small
    account would stall for the whole deadline every time.

    That wait runs on the tg-core runtime rather than wherever the caller is,
    and the distinction is not cosmetic: the GTK main loop awaits session
    futures directly on the GLib context, and `tokio::time` panics off a
    Tokio runtime — "there is no reactor running", verified against a bare
    executor. `Session::close` is bounded the same way for the same reason.
    A session future that needs a timer has to spawn it and await the handle.

57. **The media window's key map is a table in `tg-core`, not two key
    handlers.** `playback::playback_command` maps Space, the arrows and their
    keypad twins onto one command set for both player windows: Left/Right
    seek five seconds, Shift a minute, Control five minutes, Up/Down step the
    volume, and Control+Shift steps the playback speed. The speed rung is
    conditional — the video window has no speed control, so the table returns
    nothing there and the combination reaches whatever else wants it rather
    than being swallowed by a window that cannot honour it. The same table
    feeds `tg_summary::player_keys`, which is what the position slider's
    `Description` says, so the sentence the screen reader reads cannot drift
    from what the keys do. Speed moved off Shift because Shift is a seek now;
    it keeps the drop-down it always had.

58. **Volume is the player's, not the sound server's.** Each player window
    owns a `Cell<f64>` in the 0.0 – 1.0 range and pushes it at whichever
    backend is loaded, because a level chosen before a libmpv failure has to
    survive the fallback to GStreamer, and `voice::Player` rebuilds its
    pipeline for every stream. libmpv counts in percent and `playbin` is
    built with `soft-volume`, so both are per-stream gains: nothing here
    touches the machine's own output level, which the screen reader shares.
    The step is announced as `Class::Navigation` for the same reason the
    completion list is — holding an arrow key must speak every step, and the
    rate limit on `Info` would swallow all but the first.

59. **A window that captures keys must let a popup it contains have them
    back.** The player windows bind their arrows in the capture phase at the
    window, so they see keys aimed at the speed drop-down's own popup list
    before the list does — and a `GtkDropDown` popup is parented to the
    drop-down itself, so it is inside the window, not beside it. Without
    `focus_is_within`, arrowing through the speed list would change the
    volume and Space would play instead of opening it. This is general: any
    capture-phase controller on a window has to exempt the widget the
    keyboard is actually inside.

60. **`reply_info` is not permission to open comments;
    `messageProperties.can_get_message_thread` is.** TDLib gives a channel
    post reply information whenever the channel has a linked discussion
    group, which is not the same as this post accepting comments — the post
    may have them turned off, or the linked group may be one this account
    cannot reach. So `open_comments` asks for the properties first and
    announces "Comments are not allowed on this post" rather than opening
    anything, which is the rule the context menu already followed through
    `MessageContext::comment_count`; the C shortcut and the row's comments
    link did not, and opened an empty discussion the user could not post in
    and could only leave with Escape. The "Opening N comments" announcement
    moved after the gate, so it no longer promises a scope that will not
    open.

61. **A window that speaks has to register with the `Announcer`.**
    `gtk_accessible_announce` emits from one node and a screen reader follows
    the focused window, so an announcement made from the shell window while
    the user is in another toplevel is an announcement in the wrong window.
    The call windows, split view's conversation and the chat create/edit
    windows all call `Announcer::add_root`; the four media windows built by
    `media::shell` never did, and every one of them speaks — the volume step,
    the playback speed, "Playing, 3:20", the profile picture's download
    progress, and every playback failure. `shell` now takes the announcer and
    registers, which is why the parameter is not optional: a window that
    cannot speak from itself has no business being built by this helper.

62. **Escape belongs to a popup while the popup is up.** `media::shell` binds
    Escape in the capture phase at the window, which is ahead of the shortcut
    a `GtkPopover` installs on itself, so the first Escape out of the speed
    list closed the whole player instead of the list.
    `focus_is_inside_popover` walks the focus widget's parents and stands
    aside when one is a popover. The rule generalises to every
    capture-phase Escape in this codebase.

63. **Unblocking a bot says "Unblock bot", where Unigram says "Restart Bot".**
    Unigram's label is honest about what its handler does: `DialogViewModel.
    Unblock` unblocks a bot *and* calls `Start()`, sending `/start`. This
    client only unblocks, so it promises only that — a button that says
    "restart" and sends nothing is the kind of quiet lie the rest of this
    surface is built to avoid. The block direction keeps Unigram's own
    wording split ("Block bot" / "Block user"), because that costs nothing.

64. **Only the main block list is written, and only from a one-to-one chat.**
    TDLib's `setMessageSenderBlockList` takes any `MessageSender` and either
    `blockListMain` or `blockListStories`. Stories do not exist in this
    client, so `blockListStories` is parsed (it must not be mistaken for a
    real block — a stories block leaves messaging alone) but never written.
    And the sender is always the `messageSenderUser` behind a private or
    secret chat, as Unigram's `ToggleIsBlocked` resolves it; blocking a
    group's sender is a different surface, reached from a message, that
    neither this client nor its chat rows offer.

63. **The unblock stands where the message box stood, and is that chat's
    composer tab stop while it does.** A blocked private chat has no message
    box (`Store::send_rights` answers `SendRestriction::Blocked` before it
    consults chat permissions), so Tab out of the history would otherwise
    reach nothing — the same hole the discussion Join button fills.
    `ChatView::composer_widget` therefore returns the unblock when it is
    visible, initial focus falls back to it, and when the block is lifted the
    focus moves to the message box that replaces it: the button the user is
    standing on is about to disappear. Its Shift+Tab is bound, like the join
    button's, because a lone button after a list has no natural way back.

64. **Every in-window dialog has to hold that window's Escape, including the
    ones a *different* surface opens.** `adw::AlertDialog` is presented inside
    its parent window, so a capture-phase Escape on that window sees the key
    first and unwinds behind the open question. The conversation already had
    `dialog_open` for its own alerts; the chat list's confirmations
    (block, delete, start secret chat) are presented into the same window and
    now report through `ChatList::connect_modal`, which the shell hands to
    `ChatView::set_dialog_open`. The chat information window keeps its own
    flag for the same reason — its Escape closes the whole window, so an
    unguarded confirmation there loses both the answer and the window.

65. **A control that a dialog will return to must stay focusable across it.**
    Making the pressed button insensitive before presenting a confirmation
    reads as defensive, but an insensitive widget cannot hold focus: GTK drops
    it, the dialog has nowhere to give it back, and in the conversation's case
    `apply_send_rights` then sees no focused unblock and leaves the user
    nowhere when the message box returns. Re-entrancy is guarded by the
    dialog flag instead, which costs no focus.

66. **A control sent to a call in progress is reported, never fatal — and the
    engine, not the request, says what the microphone is doing.** Both halves
    are ported from tgcalls (`~/git/tgcalls`, `src/call.rs`, `src/p2p.rs`),
    which makes its mid-call operations swallow the engine's error
    (`Call::mute` is `let _ = self.ntg.mute(…).await`, `P2PCall::end` warns and
    continues) and exposes the engine's own `media_state()` instead of the
    state it asked for.

    Before this, `Command::Mute` and `Command::Devices` propagated with `?` out
    of `run_engine`/`run_group_engine`, which became `NativeEvent::Error` and
    ended the call — so a headset unplugged mid-call, which
    `follow_audio_devices` re-pushes on every hotplug, could drop a live
    conversation. And the surface flipped the mute label and announced
    "Microphone muted" before the engine had answered, so a refused mute left
    the user transmitting while being told they were silent. The worst instance
    was the forced administrator mute (invariant 27's rule): "Muted by an
    administrator" was announced `Class::Urgent` whether or not the microphone
    had actually gone quiet.

    Now `apply_media_control` runs the request, reads `ntg_get_state` back, and
    publishes `NativeEvent::MediaApplied` carrying the *engine's* answer; a
    failure publishes `NativeEvent::ControlFailed` and the call continues. The
    mute button, the camera button, their announcements and the server write
    (`toggleGroupCallParticipantIsMuted`) all wait for `MediaApplied`, so this
    client cannot tell the room it is muted while its microphone is live, nor
    say "Camera off" over a camera still transmitting. Only setup (create,
    connect, key exchange, the first source push) and the connection-state
    callback end a call.

    **Success and failure are decided by the read-back, not the return code.**
    A request that reports success can leave the microphone live, and one that
    reports failure may have taken effect anyway; deciding from the return code
    would announce a failure and then the state it supposedly failed to reach,
    in that order. So a request is a failure when the engine's own state does
    not match what it asked for, whatever it returned. The return code decides
    only where the read-back cannot: an older library with no `ntg_get_state`,
    or a request naming nothing that call describes — a device swap, since
    `ntg_get_state` reports mute and camera, not which microphone is open.
    Where nothing can establish the outcome and the request failed, no
    `MediaApplied` is published at all and the surface keeps what it had rather
    than inventing a state. `MediaApplied` carries only the fields the request
    named, so a mute cannot flip a camera label nobody touched.

    `ntg_get_state` and `ntg_get_version` are resolved with `optional_symbol`,
    so a library without them still loads and only loses the feature. Their
    signatures were read out of the pinned build's DWARF rather than a header;
    `probe_engine_reports_its_version_and_media_state` is the `--ignored`
    round trip against the installed library that checks the reading was right.

67. **Screen sharing is captured through a shell command, because the engine's
    own desktop source is refused on this platform.** Two answers from the
    pinned build decide the design, both pinned by
    `probe_presentation_offers_its_own_source_and_starts_a_capturer`:

    - `ntg_set_stream_sources` with a `NTG_DESKTOP` screen answers
      **`-204: Unsupported platform for desktop capture`**. It is a
      compile-time gate, not a capture failure — the libwebrtc inside the same
      binary does carry `ScreenCapturerX` and PipeWire symbols — and
      `ntg_get_media_devices` enumerates no screens either (`sizeScreen` is 0).
    - `ntg_init_presentation` before the call's own connection is up answers
      **`-306: Presentation connection requires RTC connection`**.

    So the screen is captured with `NTG_SHELL`, which NTgCalls runs through
    `boost::process::shell` and reads raw frames from. That is not a way around
    the refusal: it is the engine's primary video path, the one tgcalls builds
    every one of its own video sources on (`Media::video`, `Media::av`,
    `src/media.rs`). The command is `ffmpeg -f x11grab`, scaled to 1280x720 at
    30 fps — the resolution is the part worth spending on, since the point of
    sharing a screen here is that somebody on the other end can *read* it.

    The second answer is why `screen_share_entry` takes `connected`: the
    control does not exist until the RTC connection is up, or pressing it would
    produce a failure the user hears for no reason.

    `screen_sharing_support()` refuses a Wayland session (x11grab would capture
    only XWayland surfaces — silently, and this ffmpeg build offers no PipeWire
    capture device) and a missing ffmpeg, and `GroupEngine::can_share_screen`
    folds that in, so the button is absent rather than present-and-failing.

    The lifecycle is Unigram's `RejoinScreenSharing`/`EndScreenSharing`
    (`VoipGroupCall.cs`): the engine emits a presentation offer with its own
    synchronization source, `startGroupCallScreenSharing` trades it for the
    server's answer, and the answer goes back through `ntg_connect` with its
    presentation flag set. The gate is Unigram's `CanEnableVideo` verbatim —
    `groupCall.can_enable_video`, and an administrator's mute takes screen
    sharing away with the microphone, because a participant who may not speak
    may not present either.

    Three rules the accessibility of it turns on:

    - **The button and the announcement wait for the engine**, exactly as the
      microphone does (invariant 66): `NativeEvent::PresentationStarted` is
      what says the screen is out, not the request.
    - **Stopping is always offered and never blocked.** `sharing` is cleared on
      the way out rather than on the engine's answer, and
      `endGroupCallScreenSharing` is sent even when the engine's own stop
      failed. A stop that could fail closed would leave a screen shared with no
      way to take it back. The two halves of the stop are run *independently*,
      not chained: the capture source is taken out of the description even when
      `ntg_stop_presentation` refuses, or the ffmpeg capturer would be left
      running against a connection that is going away — the failure that most
      needs the removal is exactly the one a chain would skip. And because the
      surface has already said the screen is private, a stop that really did
      fail is its own control (`Control::StopScreenShare`) with its own
      sentence: the screen may still be going out, and leaving the call is the
      certain way out.
    - **The shortcut is gated like the button.** Ctrl+Shift+S re-runs
      `screen_share_entry` rather than assuming, or it would negotiate a share
      in a call whose control is deliberately absent — on Wayland, before the
      RTC connection, or while an administrator holds this microphone shut.
    - **A presentation answer is bound to the call that asked for it.**
      `startGroupCallScreenSharing` is awaited, and in that window the user can
      leave and join another video chat, or rejoin this one; either way the
      engine behind `active` is a different one with a different synchronization
      source. The answer therefore carries the call id *and* a
      `share_generation`, since rejoining the same chat keeps the id. An answer
      that no longer belongs is dropped and the server share it created is ended
      — as is a share the server accepted but the engine then failed to
      connect, which would otherwise sit there advertising a blank stream until
      the call ended.
    - **Both directions are `Class::Urgent`**, including the stop. A screen
      going out to other people is the only state in this window with a
      consequence outside it, and "it stopped" is what tells the user their
      screen is private again — which is also why a call that ends mid-share
      says so on the way out.

    `toggleGroupCallScreenSharingIsPaused` is deliberately not sent. Unigram
    wires it to its capturer's `Paused` event and then comments the wiring out,
    because frame drops raise it as readily as a real pause; there is nothing
    here that could raise it more honestly.

68. **A diagnostic test that takes a process-global resource takes the lock
    first.** `cargo test` runs every test of a binary in one process on threads
    of its own, and three of the things the `#[ignore]`d diagnostics reach for
    are one per process: the default `MainContext`, libmpv, and NTgCalls. Two
    such tests overlapping fails whichever loses the race, with nothing wrong in
    the code under test — and because it is a race, the failure moves between
    tests and reads like flakiness rather than the collision it is.
    `process_globals::lock` serialises them.

    One of the three cannot be serialised, and had to be designed around
    instead. `gtk::init` acquires the default main context and *deliberately
    leaks* the acquisition (gtk4's `rt.rs` says so, citing gtk-rs issue 186), so
    once any test in the binary initialises GTK no other thread can ever take
    that context again. `calls::idle_cost` used to acquire it; it now builds its
    own `MainContext` and attaches its timers there with
    `glib::timeout_source_new`, which measures the same thing — what N repeating
    sources cost a running loop — without competing for a context it never
    needed. Note that `SourceId::remove` looks a source up in the *default*
    context, so sources attached elsewhere are removed through `Source::destroy`.

    `mpv::attach_tick` came out of the same collision. `glib::timeout_add_local`
    always attaches to `MainContext::default()` whichever context the caller is
    on, so every player's timers landed on a process-wide global and outlived
    the player: whoever iterated that context next ran a closure belonging to a
    thread that had gone, which is a `ThreadGuard` panic rather than a missed
    frame. Attaching to `MainContext::ref_thread_default` instead keeps each
    player's timers with the loop that owns it — the application's behaviour is
    unchanged, since there the two are the same context.

69. **A report is a walk the server owns, and the window opens only when it
    asks something.** `reportChat` is not one request: the first call carries
    no option, and TDLib answers with what it still needs — a choice from a
    list *it* supplies, a written comment, or a selection of messages — and the
    same request is repeated until it comes back `reportChatResultOk`. None of
    the categories, their wording or the depth of the tree are known to this
    client, which is why `tg_core::report` models the walk and not a fixed set
    of reasons; hardcoding Telegram's current list is the same mistake as
    hardcoding `messageProperties`.

    Four consequences, three of them ported from Unigram's
    `ReportChatPopup.xaml.cs`:

    - **The first question is asked before any window exists.** Unigram keeps
      its popup collapsed until the answer needs the user (`_collapsed`), and
      `report::present` does the same by sending the first request and only
      then building a window. A report the server accepts outright, or that
      immediately asks for a message selection, therefore never opens and
      closes a window under the user — which to a screen reader is a whole
      context switch announced for nothing. The wait itself is announced
      instead, because nothing on screen changes during it.
    - **Back is history, not a request.** Every answered page is kept, so
      stepping back re-shows a page the server already sent. Re-sending would
      be a second report attempt, and the moderators would receive two.
    - **`reportChatResultMessagesRequired` leaves the dialog and comes back.**
      It is the one answer the window cannot satisfy: the messages have to be
      picked in the conversation. The half-finished walk is parked in
      `ChatView`'s `pending_report` (keyed by chat id), selection mode opens,
      and reporting the selection resumes *that* walk — so the moderators'
      questions are answered once. A surface with no selection to make (a chat
      row, a profile) passes no resume callback and says where the messages
      have to be chosen instead of closing on nothing.
    - **The comment is refused when it is too long, never truncated.** TDLib
      caps `reportChat.text` at 1024 characters; silently cutting a report in
      half would send something the user did not write, so Send is disabled and
      the `Status` label says by how much it is over. `clamp_report_text` at
      the session boundary is a guard against a caller that skipped the check,
      not the policy.

    The entry points are TDLib's own flags and nothing else: `chat.can_be_reported`
    for the chat row, the profile button and the whole conversation, and
    `messageProperties.can_report_chat` on top of it for a message. A selection
    needs every message to qualify (Unigram's `CanReportSelectedMessages`),
    which `combined_properties` already produces by intersecting the flag.

70. **A member's status is written whole, so it has to be modelled whole.**
    `setChatMemberStatus` replaces the status object, exactly as
    `setChatPermissions` replaces the permissions object (invariant on the
    chat editor). `ChatMemberStatus` used to carry five of TDLib's seventeen
    administrator rights, which was correct while it was only ever read and
    silently destructive the moment it was written back: a right this client
    read but did not write would be revoked the first time anything else about
    that administrator changed, and the only symptom is a moderator who
    quietly cannot do their job any more. Every field is modelled now, with
    one documented omission — `chatMemberStatusMember.member_until_date`,
    which the schema says is *ignored* in `setChatMemberStatus`.

    Four rules follow, all in `tg_core::moderation` and all ported from
    Unigram rather than invented:

    - **A right that is not applicable to this chat is written `false`, never
      carried over.** Unigram's promote masks every one of them (`channel &&
      _canEditMessages`, `!channel && _canPinMessages`), because a draft built
      against one chat kind would otherwise send TDLib a right the chat cannot
      honour. `applicable_rights` answers with *nothing* for a basic group —
      the schema says its administrators hold all applicable rights, so that
      editor is a confirmation, not a screenful of inert check boxes.
    - **An administrator left holding nothing is a demotion.** Unigram's
      `hasNoRights` turns the write into `chatMemberStatusMember`, which is
      what the server does with it anyway; leaving it as an administrator with
      an empty menu would be a lie about what they can do.
    - **A restriction that takes nothing away is not a restriction.** TDLib
      would store one granting the chat defaults and the member would read as
      "restricted" for no reason, so it collapses back to an ordinary member.
    - **Ownership goes only to someone who already holds every right.**
      Unigram's precondition, which is really Telegram's: ownership is never
      the first privilege somebody is given. `canTransferOwnership` is asked
      *before* the password, because two of TDLib's three refusals are "come
      back later" and finding that out after typing a password is the wrong
      order.

    The gating predicates are `ProfileMembersTabPage.xaml.cs`'s three
    `_Loaded` methods line for line. They read shorter here only because
    `ChatMemberStatus::rights` reports an owner as holding everything, which
    is what TDLib's description of `chatMemberStatusCreator` says it is. One
    exception is worth remembering: **promotion is deliberately not gated on
    `can_be_edited`** — Unigram leaves it ungated too, the server decides, and
    the editor it opens is read-only in that case.

71. **The event log is read by arrowing down it, so one row is one sentence.**
    TDLib has fifty-three `chatEventAction` variants carrying whole
    `chatBackground`, `emojiStatus` and `chatLocation` objects.
    `ChatEventAction` is a deliberate narrowing: each variant keeps exactly
    what its sentence says, the message-carrying events keep their whole
    `Message` so the row can read it, and an action this client does not model
    keeps its `@type` and still produces a line — a gap in a log is worse than
    a vague line, because the user cannot tell it is there.

    Three things about the surface:

    - **It pages by event id, not by offset**, so a log that grows while it is
      being read neither skips nor repeats an entry. It also signals the end
      by returning *nothing* rather than by a flag, so a short page is not the
      end and only an empty one is.
    - **A promotion or a restriction is named by its direction** — promoted,
      dismissed, restricted, lifted, removed, added back — never as two lists
      of rights. TDLib hands over an old and a new status; reading both out is
      how a log becomes unreadable, and the direction is the only part anybody
      acts on.
    - **The one actionable line carries its action.** A message the aggressive
      anti-spam filter deleted is the sole entry point for
      `reportSupergroupAntiSpamFalsePositive`; those rows offer it and every
      other row says it can be read but not acted on, rather than opening an
      empty menu.

72. **A moderator's extras belong in the delete dialog, not in a menu.**
    Unigram puts "delete everything else from them", "remove them" and "report
    as spam" in `DeleteMessagesPopup`, because they are what somebody clearing
    spam wants in the same breath. Two lines the surface must not blur: all
    three need a supergroup (`deleteChatMessagesBySender` and
    `reportSupergroupSpam` are supergroup requests, and a basic group's
    administrator cannot ban), and none is offered where any selected message
    is this account's own. Reporting is *not* a moderator's privilege — any
    member may tell the administrators something is spam, and TDLib says so
    per message through `can_report_supergroup_spam`.

    Each extra is its own request, so the announcement is built from what
    actually succeeded rather than from what was ticked, and a partial result
    is `Urgent`: the user believes they have dealt with somebody and half of it
    did not happen.

73. **A forum is a scope, not a second kind of conversation.** TDLib models a
    forum's topics as a `MessageTopic` on almost every request the
    conversation already makes — history, drafts, search, reads and every send
    kind — which is exactly the seam channel comments built. So
    `MessageTopic::Forum` sits beside `MessageTopic::Thread` and nothing forks:
    **a request that drops the scope acts on the whole forum**, the same
    failure comments were built to avoid.

    Three routing details are silent when wrong, which is why each is a
    separate line in the code rather than an inferred default:
    `getForumTopicHistory` rather than `getMessageThreadHistory` (the ids are
    not the same kind of thing, so `MessageTopic::thread_id` is an `Option`
    now), `messageSourceForumTopicHistory` in `viewMessages` (a wrong source
    does not fail — it marks the wrong history read), and
    `chat.view_as_topics` kept apart from `supergroup.is_forum`, because a
    forum *can* be read as one flat history and that is the reader's choice.

    Seven rules the surface follows:

    - **The topic list is a rung, not a place.** It is a page in the split
      view's content slot, so the Escape ladder keeps its shape: conversation
      unwinds to the topic list, topic list unwinds to the chat list. Escape is
      bound on the list rather than the window, so this surface's own dialogs
      still own it while they are up.
    - **A topic scope is kept beside the discussion scope, not folded into
      it.** A topic is not a discussion — its composer says "Message", it has
      no source post, its membership is the chat's own — and the two share only
      the `MessageTopic` they produce.
    - **`Store` does not mirror topics.** It is the reducer's mirror of chats
      and messages and the reducer is its only writer (ADR-2/3), so the two
      forum updates become one id-only `TopicUpdated` and the list re-reads
      that row and patches it in place. A topic the list has never seen means
      one was created — or one beyond the loaded page, or outside the current
      search, moved — and it reloads rather than guessing where TDLib would
      order it. The reload keeps the reader on the topic they were on
      (invariant 114).
    - **The General topic is not an ordinary topic**, and a topic's creator is
      not an ordinary member. General is never deleted and never renamed, it is
      the only one that can be *hidden*, and hiding it is a request that takes
      no topic id. A creator may edit and close their own topic without
      `can_manage_topics` — the schema says so on both requests, and treating
      it as an administrator-only action would take a control away from the
      person who opened the topic.
    - **Delete follows `can_delete_messages`, not `can_manage_topics`.**
      *Divergence from Unigram*, whose `ForumView.xaml.cs` gates Delete on
      `CanManageTopics`. `deleteForumTopic` names `can_delete_messages`, and
      TDLib refuses anyone without it before asking the server ("Not enough
      rights to delete the topic", `ForumTopicManager::delete_forum_topic`)
      unless they opened the topic. `topics::topic_menu` offers Delete to an
      administrator holding the right, or to an administrator for a topic
      they opened; members never see it (O401).
    - **A closed topic has no message box for anybody it refuses.** A topic
      with `forumTopicInfo.is_closed` takes messages only from whoever opened
      it and from topic managers; for everyone else the composer is replaced
      by `SendRestriction::TopicClosed` ("This topic is closed", Unigram's
      `TopicClosedByAdmin`), announced like every other restriction. It
      applies only where the membership would otherwise allow writing, so an
      actionable reason (Join, Unblock) is still the one heard first. The
      case used to return `SendRights::default()`, which allows everything:
      that is the empty view's state, never a refusal.
    - **The end of the topic list is the server's empty page**, counted
      before the hidden-General filter: a page the filter emptied is not the
      last. Closing the list drops everything a load in the air carried
      (generation bumped, queued load and focus target cleared); a reload
      keeps an opening's or a save's focus target, while a "Load more" in the
      air gives way to where focus is now (114).

74. **TDLib's JSON interface sends `int64` as a *string*, and a "null means
    all" field is not the same as an all-false object.** Two review findings,
    one root: a request or a parse that looks right and silently returns
    nothing.

    `chatEvent.id` and `forumTopic.order` are `int64`, so `as_i64()` yields
    `None` and the value becomes 0. For an ordering key that is a wrong sort;
    for an *id* it is a broken cursor — every "Load older actions" asked for
    the newest page again. `types::parse_int64` accepts both encodings, and
    every new int64 field goes through it.

    `getChatEventLog.filters` documents "pass **null** to get chat events of
    all types". An all-false `chatEventLogFilters` is the opposite request —
    it asks for none of them — so the unfiltered log came back empty. The
    filter is an `Option` now, and "everything" is `None` rather than a
    default-constructed object. The lesson generalises: an optional TDLib
    object whose absence means *all* must be modelled as absent, never as a
    zeroed value.

75. **Every whole-object write has the same trap, and topics found a third
    one.** `setChatPermissions`, `setChatMemberStatus` and now
    `setForumTopicNotificationSettings` all replace the object entirely.
    Muting a topic by sending two of `chatNotificationSettings`' sixteen
    fields answered "no" to sound, previews, story notifications and
    pinned/mention behaviour at the same time. The fix is the rule, not the
    patch: **read the current object back and change the fields you mean**,
    which `set_forum_topic_muted` does by editing the JSON it just fetched —
    no modelling of fields this client never reads, and nothing silently
    cleared.

    Two more from the same family, both in moderation:

    - **A promotion starts from what the *actor* holds**, intersected. TDLib
      accepts only a subset of the promoting account's own privileges and
      rejects the whole request otherwise. Making a check box insensitive is
      not enough — a disabled box that is still ticked is still sent.
    - **A restriction round-trips its membership and its expiry.** Writing
      `is_member: true` unconditionally silently adds a restricted non-member
      back to the group, and defaulting the duration chooser to *Forever*
      turned any re-saved temporary restriction permanent. The chooser gains
      a "leave unchanged" entry, offered only when there is an expiry to
      keep, and it is then the default.

76. **A list that reloads must invalidate what is already in flight, before
    it decides it is busy.** The topic list, the member list and the event log
    each bumped their generation *after* an early return on `loading`, so a
    request already in the air stayed "current" and its answer repopulated a
    list the user had left — the members of the previous filter under the new
    chooser value, or the previous query's events. The generation now moves
    first, unconditionally, and a load asked for while another is in flight is
    remembered and started when that one lands (it cannot be cancelled).
    Generation-stamping is only half of the pattern; this is the other half.

    Two keyboard rules the same review caught, both in the topic list.
    **Paging keeps the reading position**: the "Load more" row the user
    activated is removed, so an unconditional `focus_list` threw them back to
    the first topic after every page; focus goes to the first row of the new
    page instead. And **the list is bounded**, like the Members and Recent
    actions surfaces, so the AT-SPI tree stays a size a screen reader can
    cross.

77. **"There is something newer than the read marker" is not "the newest
    slice is loaded."** The initial history load anchors at the last-read
    message and asks for half a page either side of it, so a slice that
    reaches the present and one that stops seventy-five messages short look
    identical by that test — both contain messages newer than the marker.
    `HistoryLoader::apply_initial` latched `newest_loaded` on it anyway, and
    `begin_newer` then refused every page for the life of the conversation:
    with about a hundred unread, the reader arrowed down twenty-five messages
    and the history simply stopped, until the chat was closed and reopened
    with the marker advanced. It is unreachable with twenty-five unread or
    fewer, which is why it survived.

    Unigram asks the answerable question instead — `IsEndReached` compares
    the last loaded message against `chat.LastMessage`
    (`DialogViewModel.cs:702-721`) — and so does `reached_present` now. The
    scope's newest message is re-read at every use rather than remembered,
    because it moves, and `chat_view::scope_last_message_id` is the one place
    that resolves it for a chat or the discussion behind a channel post.

    Two rules follow, both about how far the answer is trusted:

    - **A short page is repeated, not believed.** The schema says the number
      of returned messages "is chosen by TDLib and can be smaller than the
      specified limit", so a page that extended nothing is not the end of the
      history — and nothing else will ask again, because pagination is driven
      by the scroll adjustment and a page that added no rows moved nothing.
      `PageOutcome::retry` repeats the identical request, bounded by
      `EDGE_MAX_ATTEMPTS`, with the budget reset by every fresh ask and every
      page that actually landed.
    - **The newest edge still has to settle.** `newest_loaded` also decides
      whether a live message may be inserted (`push_live`), so leaving it
      false forever would trade a frozen history for a silent one. Reaching
      the scope's newest message closes it at once; a scope that cannot name
      one falls back to the older rule — nothing newer arrived — but only
      once the repeats are spent. The oldest edge deliberately does not latch
      that way: it gates requests only, so leaving it open costs one more ask
      rather than a silent history.

78. **A page landing at one edge of the window moves everything at the
    other.** Reconciliation corrected the scroll offset from the
    adjustment's own `upper`, which describes only the growth case, so it did
    nothing once the window hit its 200-row cap and `HistoryWindow::trim`
    started dropping a row from the far end for every row added. A newer page
    then left `upper` where it was while moving the whole history up by fifty
    rows' worth of height — the reader's row scrolled out of view, and the
    viewport landed close enough to the end to ask for another page
    immediately, and another. Invariant 77 is what made this reachable: the
    conversation used to stall long before two hundred rows.

    `ScrollAnchor` names the already-shown row that has to stay still —
    the oldest for an older page, the newest for a newer one, each surviving
    its own trim direction — and the offset is corrected by how far *that row*
    moved. Following the row rather than the adjustment's bounds is what makes
    it work in both directions.

79. **A preference that is stepped by a held-down key is recorded, not
    broadcast.** Player volume is one: `Prefs::update` runs every listener,
    and those listeners are written for a settings page — reloading the CSS
    provider, re-setting the colour scheme, rewriting an accessible
    description — so five per cent of volume would restyle the window and
    rewrite an AT property, twenty times on the way from full to silent.
    Nothing reads the volume live; a player takes it when it opens. So
    `Prefs::record` persists without notifying, and `PlayerCore` owns both
    ends of it: the level a media window opens at, and the write-back when
    Up or Down changes it. A volume chosen once is the volume the next file
    opens at, which is what every other player on the desktop does.

80. **A menu of one item is where `GtkPopoverMenu`'s focus wrapping stops.**
    Every popover menu wraps its items in a `GtkScrolledWindow` that is
    itself focusable. With two or more items GTK wraps from the last item
    back to the first and nobody reaches that scroller; with one item there
    is nothing to wrap to, so Down leaves the item for the scroller — Orca
    says "scroll pane", the arrows scroll a menu that does not scroll, no
    direction leads back to the item, and Escape is the only way out. Found
    on the members list's non-administrator menu, whose single entry is
    *Open chat*, and reproduced on GTK 4.22 with plain GTK widgets and no
    Lingram code. `menu::keep_focus_in_menu` takes the scroller out of the
    focus chain right after the popover is parented, and every context menu
    goes through it because they all go through `menu::present`; the two
    `GtkMenuButton` menus (the navigation menu, and a call's device
    choosers, which hold a single entry when no device is enumerated) get it
    through `menu::keep_focus_in_button_menu`. The scroller keeps its place
    in the accessibility tree — `Presentation` on a container would take the
    items with it (invariant 2) — it only stops taking focus, which costs
    nothing, since arrowing between items scrolls a long menu on its own.

81. **No remote string reaches a filesystem path or a URI handler
    unvalidated.** (`secrep.md` H-3, M-9, M-10.) Three places hand the
    desktop something a sender chose, and each goes through `tg_core` first.
    - *A save name.* `text::sanitize_file_name` reduces every candidate —
      `document.file_name`, `video.file_name`, and `audio.title`, which has
      no filename semantics at all — to one path component, maps TDLib's own
      forbidden set and every control character to `_`, and falls back to a
      per-kind default. TDLib's `clean_filename` guards only its own cache
      path; the names it hands the API have been through
      `strip_empty_characters`, which touches neither `/`, `..` nor NUL. The
      save announcement speaks the **whole destination path**, because it is
      the only account of where a file went. *Divergence:* Unigram asks TDLib
      (`getSuggestedFileName`); this client sanitizes locally and
      synchronously, since the dialog needs the name to be built and the rule
      is small enough to test exhaustively.
    - *A downloaded file.* `launch::file_risk` ports Telegram Desktop's
      `IsExecutableName` and `IsIpRevealingName` lists, extended with the
      interpreted-script and Windows extensions that run here through a
      shebang handler or Wine. A risky file asks first, with **Cancel** as
      the default and close response, naming the extension; with no window to
      hang the question off it is refused and Save is suggested. The launch
      announcement is `Info`, not `Chatter`, which is silent at the default
      tier. *Divergence:* Unigram launches unguarded because UWP's `Launcher`
      refuses executable types itself; `gio::AppInfo::launch_default_for_uri`
      refuses nothing, so the rule comes from the other reference client.
    - *A link.* `launch::uri_policy` opens `http`, `https`, `mailto` and
      `tel`, reads a scheme-less host from TDLib's URL detector as `https`,
      and asks about anything else, naming the **whole** URI — `link_host`
      would read a `javascript:` payload out as if it were a destination.
      TDLib validates `textEntityTypeTextUrl` but not `textEntityTypeUrl`,
      whose URL *is* the message text, so the allowlist is what stands
      between a sender and the desktop's scheme handlers.

82. **Remote text is cleaned where it becomes a label, not where it is still
    a document.** (M-12, L-31.) `text::sanitize_spoken` removes the bidi
    controls (U+202A–U+202E, U+2066–U+2069, U+200E/U+200F, U+061C), the
    zero-width characters, U+FEFF and every C0/C1 control except the tab and
    newline the narration itself uses. Names, titles, bios, captions, poll
    text, topic names and event-log text are cleaned as they enter the store.
    The message body is the deliberate exception: `FormattedText` entities
    are UTF-16 offsets into its exact code units, so removing a character at
    parse time would move every link, mention and bold span after it. It is
    cleaned in `tg-summary` (`compose_summary`, `selectable_message_text`)
    where it stops being a document. TDLib strips a right-to-left override
    only from file names, and none of the isolates anywhere; the screen
    reader is this user's only channel, so a name that reorders what it
    speaks has no second signal to be caught by.

    A desktop notification's body is escaped for a related reason, and only
    where it will be parsed. GLib's freedesktop backend puts the body into
    `Notify` verbatim, and a server advertising `body-markup` — MATE's,
    Plasma's, xfce4-notifyd, dunst, mako — parses it: `a < b` can arrive
    empty, and a sender's `<a href>` becomes a link. GNOME's
    `org.gtk.Notifications` and the portal show it as written, and escaping
    there would have Orca read "amp" for every ampersand.
    `notifications::probe_body_format` repeats GLib's own backend choice
    (`GNOTIFICATION_BACKEND`, then portal → gtk → freedesktop by priority)
    over the session bus and asks the freedesktop server for its
    capabilities — Telegram Desktop's rule for the same capability.

83. **Privacy rules are the whole-object rule's fourth instance** (M-6;
    invariant 75 is the rule). `setUserPrivacySettingRules` replaces the rule
    list, and `PrivacyRules` models five of TDLib's eleven kinds. The other
    six — allowing or restricting bots, chat members and contacts, and
    allowing premium users — were dropped by the first edit made here,
    silently re-exposing last-seen or calls to people excluded from another
    device. `PrivacyRules::carried` keeps each unmodelled rule verbatim, and
    the outgoing list is rebuilt exceptions → carried → catch-all, because
    TDLib applies the first rule that matches and a carried exception must
    still come before the broad answer.

84. **An account's database is retired only after its client has confirmed
    closing, and its number is never handed out again.** (H-5, M-7, M-8,
    L-27, L-28.) Four defects compounded on one path, so the rules are stated
    together.
    - `Session::close` answers whether `authorizationStateClosed` was
      *observed*. On a timeout the record and the directory both stay and the
      next launch reconciles: deleting files a live TDLib still holds is the
      likeliest way for a delete to fail half-way.
    - `Registry::retire_directory` renames the directory out of the numeric
      namespace before deleting it — one atomic step — so a delete that fails
      leaves nothing `reconcile` would adopt back as a signed-in account.
      `sweep_retired` clears what is left at start-up.
    - `next_id` is persisted in `accounts.json` and only moves forward.
      Derived from the surviving ids, it recycled a removed account's number
      onto the next added slot, which then presented the old account.
    - Removal is a shell event (`AccountManager::connect_account_removed`):
      the surface is discarded, its notification watcher stopped, and the
      account actually active is shown — a `showing` with no view behind it
      is stale, not "already showing". A sign-out is announced `Urgent`
      while the record can still name it, and a slot back at the phone-number
      page forgets the cached display name and phone number.
    - `Session::close` drops a client's update route only once `Closed` is
      confirmed. An unconfirmed client keeps it, so
      `TdRuntime::shutdown_global` still sends it a final `close` and waits
      before joining the receive thread; dropping it on timeout joined the
      thread under a live TDLib (O333). At quit a stuck client now costs two
      bounded waits of 5 s each.
    - `Registry::remove` writes the counter before the directory moves and
      refuses, changing nothing, when it cannot: a registry with no counter
      on disk derives the next number from the directories, so a retirement
      whose write failed handed the number back after a restart. Retiring and
      setting aside share one free-name rename (`rename_to_free_name`) in
      which anything at a name takes it, a dangling symlink included, and a
      name taken meanwhile moves on to the next; the retired name's clock
      stamp is not what makes it unique. Only canonical decimal names
      (`Registry::directory`'s spelling) are account directories.
    - A removal never leaves a slot on a closed client (O427, O428).
      `AccountManager::removal` closes the client before it knows whether
      the account goes. When it does not (`Removal::Kept`: no confirmed
      close, or a directory that could not be retired) the slot gets a fresh
      client over the old folder at once (`start_fresh_client`, as
      `set_aside_database` does), and the shell rebuilds the surface and its
      notification watcher through `connect_session_replaced`. An account
      that another removal left the last one while its client was closing
      (`Registry::remove` answers `Ok(None)`) is `Removal::BecameLast`: a
      signed-out one is emptied like any last slot (`empty_last_slot`), a
      cancelled add-account slot gets a fresh client from `remove`.

85. **The database key lives in the platform secret store, filed by database
    directory.** (H-2.) With an empty `database_encryption_key`, `td.binlog`
    holds the MTProto authorization key and the key to `db.sqlite` in the
    clear, and two-step verification does not protect a session that already
    exists. `tg-core/src/keystore.rs` keeps 32 random bytes through `oo7`
    (Secret Service, or the portal), keyed by the directory rather than the
    account id so a renumbered registry cannot pair one database with
    another's key, and `reducer::bootstrap_client` resolves it before
    `setTdlibParameters`. Migration needs no new login: an existing database
    opens with the empty key it has, and `setDatabaseEncryptionKey`
    re-encrypts it in place. The key is stored *before* that call, so an
    interrupted migration converges — a stored key TDLib refuses falls back
    to the empty key and the second half runs again with the same key. (In
    practice TDLib does not refuse that key: `Binlog::init` re-encrypts an
    unencrypted binlog it is opened with a key for, and `TdDb` re-keys
    `db.sqlite` to match, so the stored key finishes the migration on its
    own; the fallback is for a key TDLib genuinely rejects.) This
    is Unigram's own design (the Windows credential vault), not a divergence.
    Where there is no secret store nothing changes and it is said:
    `Session::storage_protection`, a Settings > Privacy and security row, and
    one `Urgent` announcement per process.

86. **A secret is serialized into a buffer this process wipes.** (M-13,
    L-18.) A `Zeroizing<String>` protects nothing once `json!` has copied it
    into a `Value` and `CString` has copied that again. `TdHandle::send_secret`
    serializes into a `Zeroizing<Vec<u8>>`, appends the terminator itself
    rather than letting `CString` make a copy, and takes the request by value
    so every string in it is wiped before it drops. Every request carrying a
    password, a recovery code or an ownership-transfer password goes through
    it. The SmartGlocal card body is built the same way; only what hyper and
    rustls copy while writing is out of reach (89). `CardInput` and
    `ValidatedCard` derive no `Debug` — `Zeroizing`'s delegates to the inner
    value — and `ProxyKind` redacts its own.

87. **Everything this client creates on disk is private from the moment it
    exists.** (M-11.) `tg_core::private_files` creates directories `0700` and
    files `0600` *at creation*, never by a later `chmod`, so there is no
    window in which they are readable: the data directory, every account
    directory, `persist::write_atomic` (which covers `accounts.json`, holding
    phone numbers, and `settings.json` at once, since `rename` keeps the
    temporary file's mode), and the voice-recording directory. GStreamer's
    `filesink` has no mode property, so `Recorder::finish` narrows the
    recording itself. The `.env` loader refuses a file this user does not own
    or that anyone else can write (`is_privately_owned`).
    The data directory and the voice-recording directory go through
    `ensure_private_dir` even when they already exist, as every account
    directory does: narrowed to `0700` when an older version, a restore or a
    wide umask left them wider, and a data directory another user owns is
    refused — Lingram exits naming it (`main.rs`, O531). Until `finish`, the
    recording directory is what protects a recording. `ensure_private_dir`
    checks and narrows through one `O_DIRECTORY` handle; `create_file` and
    `restrict` refuse a symlink at the path (`O_NOFOLLOW`); `read_private`
    reads at most 1 MiB. `persist::write_atomic` never removes a file
    already at a temporary name (it may be a live writer's, from another PID
    namespace) but tries the next, at most 16, and syncs the parents of
    directories it had to create. Once the rename has succeeded a failed
    directory sync is logged, not returned: every reader already sees the
    new contents, and `Prefs::update_and_save` would otherwise undo in
    memory a choice the file holds.

88. **A native callback never unwinds into C.** (L-31.) NTgCalls calls back
    from its media threads with what a remote peer sent and libmpv from its
    render thread, and since Rust 1.81 a panic crossing `extern "C"` aborts
    the process — safe, and still a way for one malformed event to end a
    call and the application with it. Every callback body runs through
    `ffi::guard`, which drops that event, answers a fallback to the C side
    and logs. The frame callback adopts a poisoned lock rather than
    `expect`ing it: its slots hold only the latest frame, which the next one
    replaces whole.

89. **Payment tokenization trusts the parsed address, follows no redirect, and
    uses the system's trust roots.** (H-4, L-30.) TDLib gates SmartGlocal's
    server-supplied `tokenize_url` with raw `begins_with`/`ends_with` string
    tests, which a query string or a fragment satisfies, and the request body
    is the full card number and security code. `smart_glocal_endpoint` checks
    the *parsed* host — the domain or a dot-separated subdomain of it — and
    the exact path. The HTTP client follows no redirect, since a 307 or 308
    would re-send the card past that check, and is `https_only`. reqwest uses
    `rustls-tls-native-roots`: a root the distribution or an administrator
    distrusts stops being trusted when the system updates, not when this
    binary is next rebuilt. The SmartGlocal address must also use HTTPS's
    default port and carry no user information. Card number and security
    code reach reqwest as the zeroizing buffer itself
    (`bytes::Bytes::from_owner`), Stripe's too: its form is percent-encoded
    by hand into one buffer instead of `.form()`. One shared client, on the
    tg-core runtime. A provider's answer is read up to 64 KiB, and its
    refusal reason is `sanitize_spoken`-filtered, folded onto one line and
    cut to 200 characters before it is shown and spoken.

90. **The release workflow publishes what users download, so nothing in it
    runs by a name someone else can move.** (M-14.) Every action is pinned to
    a commit SHA with its version in a trailing comment, and Dependabot
    proposes updates after a seven-day cooldown. The Rust toolchain comes from
    the runner's `rustup` rather than a branch-pinned action, and the release
    is created with the runner's own `gh`. The jobs are split by what they
    hold: TDLib is compiled with a read-only token and no secrets; the build
    job sees the credentials only in the one step that bakes them in, and has
    no write token; the one job with `contents: write` compiles and runs
    nothing of the project's. A release **never restores TDLib from the
    Actions cache**: a tag build can restore any cache written on the
    default branch, and code running in a job there can write one. The
    accessibility workflow saves its entry straight after building TDLib,
    before any crate's build script or procedural macro runs, so what that
    job compiles later cannot replace the entry under its key (O761); but
    every build script in `Cargo.lock` still runs in a default-branch job,
    and a cache entry one of them wrote would ship its `libtdjson.so` in the
    tarball. `cargo audit --deny warnings` gates the release and runs
    weekly against an unchanged lockfile. Its only exceptions are in
    `.cargo/audit.toml`, each informational, with no fix available, a
    reason and a condition for removal; a vulnerability is fixed in
    `Cargo.lock`, never ignored. The first (2026-10-21, owner's
    decision): zbus 5's zvariant, zbus_names and zvariant_derive,
    unmaintained since zbus 6 absorbed them, until an oo7 release on zbus 6.
    An ignore is only as permanent as the crate it names: each entry ends in
    a comment naming its crate (`"RUSTSEC-…", # crate`), and the audit
    workflow's "Every ignored advisory still applies" step fails when that
    crate has left `Cargo.lock` or an entry names none, because `cargo audit`
    never reports an ignore that has stopped matching. The zbus-family
    ignores therefore leave in the change that drops their crates.
    `audit.yml` runs cargo-audit on a pinned toolchain (1.99.1, bumped with
    cargo-audit); the project's own workflows still float on the newest
    stable. The release also checks what it builds: the tag must equal the
    `tg-gtk` crate version, checked before the build, because the binary
    reports that version in Settings and to Telegram; the credentials build
    must differ by digest from the one built without them, which proves cargo
    recompiled the `option_env!` reads; `libtdjson.so` carries no search
    path beyond `$ORIGIN` (99), like the binary; and the tarball carries
    `LICENSE` (GPL-3.0), a missing one failing the build. `rust-version`
    (`[workspace.package]`, inherited by every member; 1.97) is the toolchain
    the workspace is built and tested with locally: CI's newer clippy then
    refuses standard-library items that toolchain lacks
    (`incompatible_msrv`), and a dependency that needs a newer Rust raises it
    in the same change.

91. **Nothing sent before `setTdlibParameters` may be awaited before it.**
    Until the parameters arrive TDLib answers only a few test requests;
    everything on its pre-authentication list — `setOption`, `getOption`,
    the proxy and language-pack requests — is parked unanswered until the
    database is open (`Td::run_request` queues it, `Td::init` runs it). The
    security bootstrap awaited its three `setOption`s before sending the
    parameters, so every account waited on an answer that needed the
    parameters first: the window opened with nothing behind it, nothing was
    logged, the keyring was never asked and no database was touched. The
    options must still *arrive* first — `Td::init` applies queued options
    before the managers and the MTProto header are built, while one sent
    after the parameters waits until those exist — so `send_initial_options`
    sends them detached, and `TdHandle::send_detached` hands a request to
    TDLib before it returns, making the order of the calls the order TDLib
    sees. `reducer::tests::the_start_up_options_do_not_hold_back_the_parameters`
    drives a real TDLib client through it.

92. **The GTK main loop is not a Tokio runtime, and the secret store and a
    dying TDLib client both assume one.** Cancelling an account being added
    did nothing at all: the sign-in surface disappeared from the stack and
    the shell never came back to the account the user had left. Two separate
    causes on the one path, both of which end a `glib::spawn_future_local`
    future silently — a panic there kills that future and nothing else, so
    there is no crash and no log line to go on. First, `oo7` reaches the
    Secret Service through `zbus`, built here with its Tokio backend and no
    `async-io`, so everything `zbus` starts internally is a `tokio::task`
    spawn, which *panics* off a runtime instead of returning an error;
    `AccountManager::remove` awaited `keystore::forget` on the GTK thread and
    died on its first poll, before the registry record was dropped and before
    the shell was notified. So no entry point in `keystore` is an `async fn`
    any more: each returns a `'static` future from `on_runtime`, which puts
    the work on the tg-core runtime and leaves only the waiting to the caller
    — the contract `Session::close` already had. Second, `Session::close`
    awaited the `close` request *outside* its own `CLOSE_TIMEOUT`, and a
    client retired before its `setTdlibParameters` lands never answers it
    (invariant 91), so the bound never got a chance to run. The send now sits
    inside the timed region; giving up there keeps the account and its
    database, which the next launch reconciles.
    `keystore::tests::secret_store_work_runs_on_the_core_runtime_whatever_awaits_it`
    covers the first with `spawn_blocking`, which panics in the same place as
    `zbus` and needs no D-Bus — a test that talked to the real keyring could
    put an unlock prompt in front of anyone running `cargo test`.

93. **TDLib will not re-encrypt the database of a client that has not signed
    in.** `setDatabaseEncryptionKey` appears in none of TDLib's three
    exemption lists — `Td::is_preinitialization_request`,
    `Td::is_preauthentication_request`, `is_authentication_request` — so
    `Td::request` answers it `401 Unauthorized` until
    `auth_manager_->is_authorized()`, which is `authorizationStateReady`
    (`Td.cpp:365`, handler at `Requests.cpp:2046`). `bootstrap_client` sent it
    immediately after `setTdlibParameters`, which is the one moment no client
    is authorized yet, so the migration failed and the app said so out loud:
    "Not encrypted: the database could not be encrypted (TDLib error 401:
    Unauthorized)", spoken `Urgent`. Worse, it did not heal — the key was
    written to the secret store first, so every later launch found it,
    watched TDLib refuse it against a database that was still unencrypted,
    reopened with the empty key and re-ran the same refused migration. An
    account added and signed into through this client therefore *never* got
    an encrypted binlog, which is the whole of invariant 85.
    `bootstrap_client` now waits for `AuthState::Ready` before it writes the
    key or sends the request; the sign-in screen is part of that wait, not a
    failure of it, and only a closed client or a dead reducer ends it.
    `StorageProtection` stays `Unknown` — "Checking…" — meanwhile, rather than
    publishing a verdict the client is not yet able to reach. Costs a
    signed-in account nothing: it is `Ready` in the same breath.
    `reducer::tests::the_start_up_options_do_not_hold_back_the_parameters`
    asserts the 401 against a real TDLib, because the rule is TDLib's and
    those lists are the only place it is written down;
    `the_migration_waits_through_the_sign_in_screen` and
    `a_client_that_goes_away_never_migrates` cover the wait itself.

94. **A `GtkListBoxRow` is activatable unless something says otherwise, and
    `row-activated` is the only way most of these lists answer Enter.**
    `GtkListBoxRow:activatable` defaults to `TRUE`, so a row built as
    `gtk::ListBoxRow::builder().child(&label).build()` answers Enter and a row
    built with `.activatable(false)` silently does not — `row-activated` never
    fires, and the list's handler is dead. Consolidating the row builders into
    `widgets::append_labelled_row` passed `false` for the callers that had
    been relying on the default, which took Enter away from the topic list,
    the members list, the recent-actions log and every "Load more" row in
    them, while the member row's own accessible name went on saying "press
    Enter to copy username". Nothing could see it: `scripts/check-atspi.sh`
    reads roles, names and states, and activation is none of those. The five
    call sites now pass `true` explicitly, and
    `widgets::tests::a_narration_row_still_answers_enter` — a display test,
    `#[ignore]`d like the other GTK ones — pins all five row shapes. The rule
    is the one invariant 12 states from the other side: a role is a promise
    about the keyboard, and so is a name that tells the user what Enter does.

95. **A ringing call owns Ctrl+Shift+A and Ctrl+Shift+D, and only while it
    rings.** Unigram answers and rejects from anywhere in the app
    (`MainPage.xaml.cs`, `ShortcutCommand.CallAccept` / `CallReject`), and
    its call keys overlap chat keys on purpose — they win only while a call
    exists. Lingram does the same with the keys the owner asked for:
    Ctrl+Shift+A is also Attach, so the gate is exact.
    `tg_core::call::awaits_answer` holds for an incoming call TDLib still
    reports as `Pending` that has not been answered *here*: Accept and
    Decline both set `ActiveCall::answered` before their request goes out,
    because until TDLib's update lands the call still reads as ringing, and a
    second press would send `acceptCall` twice or accept the call just
    declined. Outside that window the keys fall through to whatever they
    meant before.

    Both keys are changeable (invariant 96); the gate is the same whatever
    they are. The handlers capture at the window, which is what gives the call
    priority over Attach on the conversation root below it. They are on the
    call window itself and, through the shell (`app::install_call_keys`), on
    the main window and split view's conversation window — the latter had no
    call keys at all before, so Ctrl+Shift+M and Ctrl+Shift+C now work there
    too. The shell asks *every* account's coordinators — the private call's,
    then the video chat's — in account order, because a call rings on the
    account it was made to, not the one on screen. A video chat answers the
    shell's Mute and Return to the call as well
    (`group_calls::Coordinator::handle_shell_key`); until it did, the
    video-chat window's Escape promised a way back that only a private call
    kept, and Mute from the main window was silence. The key is announced ("Accepting call", "Call declined")
    wherever it is pressed: from another window, the call window's status
    line changing is not something the user can hear. Accepting also moves
    the call window's focus from the button being hidden to Mute, or focus
    would be left on a control that no longer exists.

96. **A changeable shortcut is read from the keymap at the moment of the key
    press, and named only by `tg-summary` from that keymap.** The table is
    `tg_core::shortcuts` — twenty-five commands in four categories, each with
    a default, a *place* (the main window, the call window, the video-chat
    window) and a *layer* (always, or during a call), all declared in one
    table entry (invariant 120) — and the user's changes
    are `AppSettings::shortcuts`, only the differences, keyed by a stable
    command id. `Prefs::keymap` caches the resolved table and rebuilds it only
    when a shortcut changes; every handler converts its event with
    `keymap::chord_of`, which goes through `gdk_key_event_get_match` — GTK's
    own accelerator reading — so a chord captured in Settings and the same
    chord pressed later compare equal (Shift carried as a modifier, a letter
    folded to lower case, the keypad folded onto the keys it duplicates).
    Nothing else in the GTK layer names a key the user can change: the
    history list's description, the record, attach, emoji and call buttons,
    the comments hint, the failed-send footer, the message menu's
    accelerators and the "call still running" announcement are all built from
    the keymap, and the conversation rewrites its descriptions whenever a
    preference changes. A description that still said "Control R" after
    recording moved would be a control that lies. The navigation keys —
    arrows, Tab, Enter, Space, Escape, Page Up/Down, the Menu key, the
    players' arrow map — stay fixed: they are what the roles promise.

97. **A key that would break typing or moving cannot be a shortcut, and a
    key that is taken is taken — and said.** `shortcuts::accepts` refuses a
    modifier alone, Space, Backspace, Tab, Escape, Insert (the screen
    reader's modifier), the Menu key, Shift+F10 and a bare Enter everywhere.
    Anywhere a text field may have focus — every command outside the message
    history — a shortcut also needs Control or Alt or a function key
    (Unigram's `TryGetShortcut` rule), and may not be a caret key, Enter,
    Delete, or a text field's own Control key (select all, copy, paste, cut,
    undo, redo, Control Shift U for Unicode entry, Control period and
    semicolon for GTK's emoji chooser). The history is a list where nothing
    is typed, so plain keys stay allowed there; only its cursor keys need
    Control or Alt. Super never counts: the window manager owns it.

    Assigning a chord another command holds moves it and leaves that command
    with none, Unigram's `Update` rule; `Overrides::assign` returns who lost
    it, the editor names them *before* Enter, and the loss is announced after.
    "Holds" means the same layer within reach. Everything in the main window
    is one place — the handlers nest, and a window-level capture sees a key
    before the history list below it — so Reply on Control K would take
    Search chats' key rather than silently never fire. Call commands are a
    layer of their own: they may share a chord with an everyday command and
    win while there is a call (invariant 95's Ctrl+Shift+A, on purpose), and
    the editor says so instead of refusing. Resolution gives the user's own
    choices first claim, so a later version's new default can never take a
    chord the user already moved.

98. **The shortcut editor is a window, because it is a mode.** While it is
    open every key is the editor's — Tab and Enter included, so its buttons
    are for the pointer and never take focus — and a separate window is what
    tells the screen reader the mode began and ended; nothing behind it can
    react to a key meant for it. The rules are `shortcuts::Capture`: a
    refused key is ignored without a word (the prompt states the rule once,
    because nothing will afterwards); a chord is said exactly once, a key
    repeat being the same chord; Enter confirms it, or with nothing held
    restores the default; Escape cancels. The prompt and the chord go out as
    `Class::Navigation`, which no gate may drop, and the prompt waits for the
    window to become active, or the window's own arrival is spoken over it.
    The chord label is deliberately not a `Status`: a live region changing
    with the chord would say it a second time. Leaving the editor puts focus
    back on the row it came from, which by then reads the key in force, and
    leaving a category page lands on the category's row.

The eleven that follow come from the second security audit
(`~/security-audit-skill/lingram/run-1/REPORT.md`, findings #1–#18). Each is
a control that already existed at one point and was bypassed at a sibling.

99. **A shipped binary searches its own directory for libraries and no
    other.** (#1.) `.cargo/config.toml` applies to every profile, so the
    `$ORIGIN/../..` entries meant for `target/debug` were linked into the
    release binary, and whoever could write to the install directory's
    grandparent — a shared `/tmp` — ran code in Lingram before `main`,
    through `DT_NEEDED` and the bare-soname `dlopen`s. `build-support/dev-rpath.rs`,
    the build script of the three crates that link TDLib, now emits `$ORIGIN`
    in every Linux profile — `.cargo/config.toml` is gone, because a
    `target.<cfg>.rustflags` entry is silently dropped whenever `RUSTFLAGS`,
    `CARGO_ENCODED_RUSTFLAGS` or `build.rustflags` is set — and adds the build
    tree, canonical and absolute, only to unoptimized dev builds
    (`PROFILE=debug` and `OPT_LEVEL=0`; a profile meant to ship inherits from
    `release`). `TDJSON_LIB_DIR` is validated (`build-support/tdjson.rs`), and
    the release workflow refuses a binary whose `RUNPATH` is anything but
    `$ORIGIN`.

100. **Markdown is the composer's convention, not the transport's.** (#2.)
     `Session::send_text` — a bot's reply-keyboard label, a bot command —
     sends verbatim; only `send_formatted_text`, the composer's path, parses.
     A bot label `[a](https://x)` otherwise became a hidden link in a
     message sent under this user's name, which ordinary narration never
     voices.

101. **Every file a player opens is a received attachment.** (#3.) libmpv
     runs with `access-references=no` and `load-unsafe-playlists=no`, FFmpeg
     is held to local protocols, and a redirect is a failure: a playlist or
     manifest inside an attachment otherwise made libmpv fetch a
     sender-chosen address outside TDLib's proxy, disclosing the user's
     address and the moment they pressed Enter. The GStreamer side — the
     voice player, the discoverer and GTK's hidden `GtkMediaFile` pipeline —
     gets the same rule from the registry: `voice::ensure_gstreamer` drops
     the HLS, DASH, Smooth Streaming and SDP demuxers to rank `NONE`, so
     `decodebin` never plugs them.

102. **Whether a notification carries text is the chat's decision, not the
     group's.** (#4.) A message in a secret chat arrives in an ordinary
     `notificationGroupTypeMessages` group; `notificationGroupTypeSecretChat`
     only ever holds the invitation. `NotificationItem::permits_preview`
     takes the chat kind, and an unresolved chat is treated as secret.

103. **An exception editor offers everyone it may write.** (#5, #17.) The
     privacy picker's universe is contacts ∪ the server's list
     (`account::exception_candidates`), and Save writes ticked ∪ (list −
     offered) (`account::apply_exception_edit`), so a whole-vector write
     cannot delete a non-contact nobody unticked. A failed read — of the
     rules or of the contacts — writes nothing and is said urgently; a
     defaulted read written back was a deletion.

104. **`can_be_saved` is enforced where the copy is made, not where it is
     offered.** (#6, #18.) Copy in the menu, Ctrl+C, Ctrl+S, Save in the
     menu and a selection's Copy all pass through `copy_flow`/`save_flow`,
     which re-read `messageProperties` and refuse with a spoken reason. The
     Ctrl+Return text window is the one deliberate divergence from the
     audit's advice to withhold it: a sighted reader sees a protected
     message's text, so this user may read it too — the window opens, but
     its copy and cut signals and actions are stopped and its description
     says so. Nothing in it stays selected either (invariant 112). Opening a
     protected *document* externally is left alone for the same reason:
     refusing would make it unreadable here.

105. **Remote strings are spoken clean wherever they become a label.** (#7,
     #10; invariant 82 is the rule.) Service-message titles, forward
     signatures, reply quotes, button labels, file names, audio titles,
     quiz explanations, invite names and descriptions and bot commands are
     cleaned at parse time, and the label builders in `tg-summary` clean
     again, so a field added later still passes one of the two.

106. **A file's risk is its name *or* the type the desktop resolves.** (#8.)
     A name with no extension, or one the desktop does not know, is typed
     by sniffing, and bytes that look like HTML open in the browser.
     `open_externally` asks `launch::file_risk` and
     `launch::content_type_risk` over GIO's resolved content type; an
     unreadable type is asked about. Payment terms and verification pages
     must be `http`/`https` (`launch::is_web_url`) or are refused.

107. **A label reveals a link's target only by *being* an address on that
     host.** (#9.) `label_reveals_target` compares the label's own host with
     the link's; `https://bank.example/evil.example/` contains the
     attacker's host and was voiced as the bank.

108. **A sign-out empties the slot it announces as emptied.** (#11.) The
     last account used to keep its directory — every download, since
     `files_directory` is empty — and its keystore item for the next
     sign-in. It is now retired and forgotten like any other, the directory
     recreated empty; a failure is said (`account_files_kept_announcement`)
     because the deletion was already announced.

109. **Asynchronous answers are bound to the attempt that asked.** (#12,
     #13, #14.) A chat-wide draft applies only when no thread or topic scope
     is open. A `joinVideoChat` answer carries `join_generation` and is
     dropped for an attempt that is over, taking back a join the server
     admitted for a call the user left. An administrator's mute is sent to
     the engine whatever the last confirmed state, and "Muted by an
     administrator" is said only when the engine reports quiet — otherwise
     the mute is re-sent once and the live microphone is said urgently.

110. **Pictures are measured before they are decoded.** (#15, #16.) The
     in-process viewers read the header (`tg_core::image`) and refuse
     anything over 50 megapixels, or anything they cannot measure, handing
     it to the desktop viewer instead: the decoder allocates for the
     declared pixel count, and the process it kills holds every account.
     Separately, `settings::action_row` sets `use_markup(false)`, because
     its titles are remote names and Pango markup blanked an `&` and made
     an `<a href>` a link outside `uri_policy`.
     The gate reads a header the way its decoder does, or not at all.
     Beyond 131 it fails closed on a TIFF width or length entry whose count
     is not 1 (libtiff's `TIFFReadDirEntryLong` answers `ErrCount`; with
     more values the field is an offset); on a JPEG `FF 00` pair or a second
     SOI before the frame header (libjpeg's `next_marker` discards `FF 00`
     and scans on, so taking it for a segment jumped over a frame header
     libjpeg would find) and on a segment length below 2; on a BMP whose DIB
     header size gdk-pixbuf does not know (12, the OS/2 core header, has
     16-bit sizes; 40, 52, 56, 64, 108 and 124 have 32-bit ones); on a simple
     WebP without libwebp's own checks (VP8: a shown keyframe, start code
     `9d 01 2a`, chunk ≥ 10; VP8L: signature `0x2f`, version 0, chunk ≥ 5);
     and on an animated WebP whose chunks do not tile the RIFF body exactly.
     APNG frames are not counted: no in-process loader decodes them, and
     `fcTL` regions lie inside the IHDR canvas. Both in-process viewers
     measure and decode on a worker thread (`gio::spawn_blocking`;
     `gdk_texture_new_from_filename` and `gdk_texture_new_from_bytes` are
     documented thread-safe), and only the finished texture reaches a widget
     (O557): the message photo viewer (`media::decode_picture`) and the
     profile-picture viewer, its preview, its small and full pictures and the
     chat photo's minithumbnail (`media::decode_picture_bytes`) included.
     Each window is presented once its first picture is decoded, so it opens
     with it and says what it said before, in the same order. A profile
     picture decoded after its window closed, after the full picture was
     shown, or after its download was cancelled is dropped.

111. **A camera toggle is confirmed against the confirmed state, not the
     request.** The capture description handed to the engine is built from
     the request, so the request has to move first; the button and "Camera
     on/off" wait for `MediaApplied` (invariant 65). Comparing that answer
     with the request — which had already moved — found no change, so with a
     media engine running the camera was never announced and its button never
     relabelled. `tg_core::call::CameraState` keeps both halves: `applied`
     reports a change against the last confirmed state, `refused` (on a
     failed `Devices` control) puts the request back so a hotplug push does
     not repeat it, and the camera button's accessible name now moves with
     its visible label. Whether a toggle is in flight is counted
     (`in_flight`), not inferred from request ≠ confirmed: two toggles before
     the first answer left the two equal, the first answer was taken for a
     device push and moved the request back, and the next hotplug push
     re-enabled a camera the user had turned off (O182).

112. **Protected text cannot be selected.** On X11 a selection *is* a copy:
     GtkTextBuffer publishes every selection to the PRIMARY clipboard, where
     a middle click pastes it into any application, and a selection can be
     dragged out. Closing the copy signals and actions left both open in the
     message-text window. For a message with `can_be_saved` false the window
     now collapses any selection the moment it forms — before the buffer's
     own `mark-set` handler updates the selection clipboards — and says once
     why. Telegram's clients disable selection for protected content too; the
     caret still moves, so reading is untouched.

113. **Auto-download shows what was written, not a preset.** *Divergence
     from "server settings are read back":* TDLib takes
     `setAutoDownloadSettings` but has no request that returns it, only
     presets. The switches used to be drawn "on" whatever was true. They now
     show the answer this client last wrote and the server accepted
     (`AppSettings::auto_download`, per account and network), the medium
     preset until there is one, and stay insensitive when neither is known.
     Unigram keeps the same local record (`SettingsService.AutoDownload`). A
     refused write puts the switch back.

114. **A paged list keeps the reader's place across its own loads.** "Load
     more" removes the row it was activated from, and a reload removes every
     row, so focus left on either is focus nowhere. Members, Media, Recent
     actions and the topic list record where focus goes before the request —
     the first new row, the person or topic acted on, the topic just saved —
     and put it there when the page lands. A load nobody on the list asked
     for moves nothing: the topic list no longer pulls focus out of its
     search box after each result, nor resets to the top when a topic beyond
     the loaded page is updated. Message search keeps its "Load more" row
     until the page is in hand, so a failed request can be retried. The same
     reason sends focus, after a Settings write that changes a list (a device
     logged out, a person unblocked, a proxy put in use), to that section's
     header before the category is read back.

115. **The system's default audio device comes from the device monitor.**
     Resolving "System default" for a call ran `pactl get-default-*` and
     waited for it on the main loop, at every call start and every hotplug
     during a call; a slow sound server froze the window and the call
     controls with it. PulseAudio's GStreamer provider marks its default
     devices `is-default` (verified against `pactl` on PipeWire's pulse
     layer), `audio.rs` records them at every device-list reload, and a new
     default notifies the coordinators like any other device change.

116. **A forum topic is read against its own markers.** Its read marker and
     newest message are the topic's (`forumTopic.last_read_inbox_message_id`,
     `last_message`), not the forum's: the chat's belong to the whole forum,
     so the unread divider and first focus landed wrongly, and the chat's
     newest message — in any topic — kept a topic from ever counting as
     caught up. The topic's newest moves with every new message in it. Opening
     the same chat while a topic or discussion scope is on screen opens the
     whole chat rather than jumping inside that scope.

117. **Shortcuts ask what the menu asks.** Reply on its key re-reads
     `messageProperties.can_be_replied`, like Edit, Delete, Forward, Copy and
     Save already did, and a reply never starts in a chat with no message
     box — focus would go to a hidden widget (invariant 25).

118. **A background account's sign-in screen moves no focus.** Its state
     watcher focuses the page's input only while the surface is mapped
     (the rule invariant 23's other watchers follow); switching to an account
     that is not signed in focuses that input instead. A late answer to a
     submit moves focus only onto the page still showing: every handler that
     re-focuses after its `await` asks `auth::on_screen` (surface mapped,
     stack still on the page the request was made from), because
     `gtk_widget_grab_focus` does not check mapping (O454).

119. **A refusal says its own cause.** Adding people to a chat classifies
     each `addChatMember` failure (`moderation::add_member_refusal`, after
     Unigram's `AlertsService.ShowAddUserAlert`) and names people by cause:
     a full group, a spam limit or a removed member is not their privacy
     setting.

120. **A shortcut is declared once, and the declaration is the whole of
     it.** Every command is one entry of the `commands!` table in
     `tg_core::shortcuts`: its stable id, its Settings category, its default
     accelerator, the windows it is heard in, its layer and its key policy —
     every field required. The enum, `Command::ALL` and every per-command
     answer are generated from that entry, so a command cannot be missing
     from the table order or from the Settings page (built from
     `Category::commands`), and the compiler then asks for its name in
     `tg_summary::shortcut_command_label`. Layer and key policy are declared,
     not derived from the category: Voice call and Video call are listed
     under Calls but heard whenever there is no call, so they are the
     everyday command of a shared chord, not the call's. The editor's
     wording reads those two declarations (`heard_only_during_calls`,
     `takes_plain_keys`), never the category.

121. **A chat is called the same way from its row, its key and its
     header.** `call::call_offer` gives a chat's call from the same rules as
     the header — `call_controls` for a person, `group_call::entry` for a
     group or channel — and the chat list's Call submenu
     (`call::call_choices`) and the two start-call keys
     (`call::call_shortcut`) both read it. The keys act on the focused chat
     row, else the conversation on screen; the conversation window's keys
     only on its conversation, because the main window keeps a focused row
     while another window has the keyboard. The submenu and the keys
     resolve the chat when they act, not when the menu opened. A person's
     call leaves the submenu during a call, as it leaves the header; a
     group's entry stays, because it is the way back into the video chat.
     Video call on a group is refused aloud: no camera goes into a video
     chat (invariant 27). Every
     refusal names its cause (Saved Messages, a bot, a deleted account, a
     person not loaded yet, a secret chat, no video chat and no right to
     start one). Defaults are Alt V for voice and Alt Shift V for video, the
     owner's choice: V for voice, Shift adds the camera.

     One call at a time, of either kind, is decided in one place: the
     header's buttons, the submenu and the keys all go through the shell's
     `start_call`, the only code that sees both coordinators, and
     `call::call_shortcut` refuses a second call — a person during a video
     chat, a video chat started or joined during either kind — by saying a
     call is in progress and bringing the running call's window up. Going
     back into the joined video chat and a scheduled one's start or
     reminder are not second calls. Before this the header's video-chat
     button could join a video chat during a private call, because each
     coordinator checked only its own.

     The keys are bound below the window in both hosts — on the account
     surface and on the conversation widget — never on a window, where
     `install_call_keys` captures. A call's own command on a shared chord
     (Mute, Answer) is then taken first. On the same widget GTK would run
     the newest controller first and stop at the first that handles the key
     (`gtk_widget_run_controllers`), so in split view a start-call key
     sharing Mute's chord took it from an active call. Show chats, Show
     settings and both search keys are bound the same way; the search keys
     had been on the conversation window itself, with the same fault, and
     the tab keys had not been heard in split view's conversation window at
     all.

     The submenu slides in over the menu, GTK's default. Nested popover
     submenus (`GTK_POPOVER_MENU_NESTED`) close the whole menu when the
     submenu closes (`cascade-popdown`; observed on GTK 4.22), so Left would
     throw the user out. GTK's sliding submenu goes back only from its title
     row, and its Escape closes everything; `menu::return_from_submenu`
     makes Left and Escape on any of a submenu's items go back one level by
     activating that title row — GTK's own way back, which clears both rows'
     expanded state and puts focus on the entry the submenu was opened from.

122. **A database that will not open says why, and offers a way out that
     loses nothing.** An encrypted database whose key the password store no
     longer holds — the owner's, after a login keyring was replaced — was
     opened with the empty key, refused by TDLib ("401 Wrong database
     encryption key", `TdDb.cpp`), reported as "not encrypted at rest", and
     the client then sat at `authorizationStateWaitTdlibParameters` behind
     "Connecting to Telegram…" for good. Now `bootstrap_client` publishes a
     `DatabaseState`: a refusal is classified (`keystore::refusal`) as no key
     on record, a key that does not unlock it, a password store that is not
     running, locked or unreadable — each said in plain words, the D-Bus
     detail kept for the log — or TDLib's own error. The sign-in screen shows
     it in place of the wait: focus goes to **Try again**, whose description
     is the reason (announced instead when focus is already there, so it is
     said once), and which sends the parameters again; TDLib keeps a refused
     client waiting for them (`Td::init`), pinned against the real TDLib in
     the reducer test. **Set aside and sign in again** closes the client,
     waits for TDLib to confirm, renames the folder to `<id>.set-aside`
     (`-2`, `-3` …; outside the numeric namespace so nothing adopts it, and
     not `removed-*` so the sweep never deletes it), and starts the slot over;
     the kept path is announced. Signing in recovers what Telegram keeps;
     secret chats and downloads stay in the folder until its key turns up.

     A key that is in the store but cannot be read is no longer an absent
     key: `keystore::settle` returns `Unavailable` (locked) where it used to
     return `Absent`, which opened an encrypted database with the empty key —
     and would have filed a fresh key over the unreadable one had the
     database still been unencrypted.

123. **A wrong phone number is corrected, not abandoned.** TDLib takes
     `setAuthenticationPhoneNumber` at the phone step and, with no query
     pending, at every step after one — code, email address, email code,
     two-step password, registration (`td_api.tl`;
     `AuthState::can_change_phone_number`). Each of those pages has **Change
     phone number**, described with the number in use (TDLib's
     `authenticationCodeInfo.phone_number` on the code page, what was typed
     elsewhere), after Unigram's "Edit number" (`AuthorizationCodeViewModel`).
     It only shows the phone page again, with the number still in the field
     and focus on it; TDLib stays at the step it was on, so **Back without
     changing the number** returns there. While the number is being
     corrected the state watcher leaves the phone page up; sending a number
     clears that *before* the request, because TDLib's next step can arrive
     before its answer and must be shown, and a refused number puts it back
     — only when no state has been routed since the request (`routed`,
     counting Keep too): put back after a newer step was shown, it made the
     watcher skip every later step (O453).
     Escape is unchanged: it still cancels adding an account. Verified on the
     test data centre through AT-SPI — code page, back, back again, and a
     different number reaching a fresh code page.

124. **The look is paint over an unchanged tree.** Lingram now looks like a
     messaging app to a sighted reader — Telegram-coloured avatars with
     initials, messages as bubbles on a tinted wall (one's own on the right in
     the accent colour, ticks for delivered and read), date, unread and
     service pills, icon buttons for attach, emoji, record, search and calls,
     a sign-in card under a drawn mark, icon tiles on the Settings categories
     — and none of it changes what a screen reader finds or where Tab goes.
     The rules that keep it so:
     - **Decoration is Presentation, and a decorative container is too.**
       `crates/tg-gtk/src/style.rs` builds every avatar, icon, tile and mark
       with the Presentation role. Where a row's whole child is decoration —
       the chat row, the message bubble, the selection wrapper, the Settings
       category row, the play button's picture-and-word, the sign-in brand —
       the *container* is Presentation as well. GTK then drops the subtree,
       which is what those rows want: the row's narration is its only node,
       not a nest of unnamed panels (six per chat row, before). This is the
       one sanctioned exception to "never Presentation on a container", and
       it holds only for containers with nothing focusable or named inside.
       `scripts/check_atspi.py` asserts it: seven decorated rows, built by
       the real builders (`chat_list::row_content`,
       `chat_view::accessibility_fixture_history`,
       `settings::categories_fixture`), must have no child nodes at all.
     - **Pictures never replace names.** A button that shows an icon instead
       of words has its name set explicitly first (`style::set_button_icon`),
       and keeps its words when the icon theme lacks the icon. Every name is
       the same string as before. Tooltips are paint only: `style::Tooltip`
       answers `query-tooltip` itself and ignores keyboard-mode queries,
       because `gtk_widget_set_tooltip_text` feeds the accessible
       description — observed on GTK 4.22 through AT-SPI, a tooltip becomes
       the description of a control that has none (an explicit one still
       wins), which is speech the control did not have.
     - **Colours follow the desktop.** The stylesheet uses libadwaita's named
       colours, so light, dark, high contrast and the accent all follow the
       system; the few that must differ by mode (bubble fills, sender-name
       colours, the wall) come from a palette reloaded on the style manager's
       `dark` and `high-contrast` signals. High contrast adds a real edge to
       every bubble, field and card and removes all dimming. Sender names are
       tested to reach 4.5:1 against their bubble in both modes, and so is
       the reaction badge's white glyph on its red (`lg_reaction_fg`); the
       settings tiles' white symbolic icons reach a graphic's 3:1 and turn
       black — 4.5:1 or better on every tile — in high contrast, as the
       avatar initials do. Focus rings are never removed: a focused message
       gets a ring round its bubble in addition to the row's own, drawn
       beside the bubble's elevation rather than instead of it, and the
       accent-filled selected chat row draws its ring in the accent's
       foreground so it does not vanish.
     - **Colour is Telegram's.** `tg_core::appearance` gives a peer TDLib's
       default accent colour, `id % 7` counted from the user, basic-group or
       channel id (td `AccentColorId`), so an avatar here is the colour it is
       on the person's phone. Photos are not shown: a chat list of pictures
       would mean downloading and decoding every visible chat's picture, and
       the header's prefetch is the only download that policy allows today.
     - **The text size works again.** The Appearance "Message text size"
       rule was `listbox row { … }`, but GTK 4 names a list box's node
       `list`, so it matched nothing and the preference never changed
       anything. It now names what the preference promises, by style class:
       the message history, the chat lists and the reaction/bot list under
       the history. Everything in the stylesheet that touches text is
       relative, so it scales bubbles, badges and times with it.
     - **A day ordinal names its own date everywhere.** `midday_of` was UTC
       noon, which from UTC+12 eastwards is already the next local day, so
       date separators — narration included — said a day late there. It is
       now local noon (UTC noon less the local offset).
     - **Visual-only facts stay facts the narration already says.** The chat
       row's short time, muted icon, online dot, unread, mention and reaction
       badges and the preview's "You:" / "Draft:" / sender prefix are all
       already in its narration (`tg_summary::chat_row_preview_parts` decides
       the prefix from the same facts as "From you:"); the bubble's clock,
       "edited" and ticks are in the message's. Nothing is shown that is not
       said.
125. **Wording is a catalog, and one language holds for the whole run.**
     *Divergence from Unigram.* Unigram reads its strings from TDLib's
     language packs (`LocaleService.GetString` → `getLanguagePackString`,
     localization target `unigram`) with `Strings.resw` behind them. Those
     packs are the official apps' string tables, keyed by their own
     identifiers and fetched per account at run time; none of this client's
     sentences — its narration, its key descriptions, its announcements — are
     in them, and a third-party client cannot add any. So the wording lives
     in `crates/tg-i18n/locales/<code>/*.ftl` (Project Fluent), compiled into
     the binary, and code asks for it with `t!("id", name = value)`.
     - **TDLib is still told the language.** `send_language_options` sets
       `localization_target` (`unigram`), `language_pack_id` (the interface
       language) and a `language_pack_database_path` shared by every
       account, before `setTdlibParameters`. TDLib puts `lang_pack` and
       `lang_code` into `initConnection` only once a target is set
       (`MtprotoHeader.cpp`), so before this the server never learned the
       user's language: bots, country names, emoji keyword search and
       Telegram's service texts now follow it. The old Data and storage >
       Language row set `language_pack_id` alone, which TDLib refused with
       "Option localization_target needs to be set first"; it is gone.
     - **Which language.** `tg_i18n::resolve`: the choice saved in
       `settings.json` (`language`) if it still ships, else the system's
       locale names in gettext order (`LANGUAGE`, `LC_ALL`, `LC_MESSAGES`,
       `LANG`, matched on the language alone), else English. An explicit
       choice is also written to `LANGUAGE` before GTK starts, so GTK's and
       libadwaita's own words agree with the window. The accessibility
       fixture is English unless `LINGRAM_LANGUAGE` names another.
     - **A change applies at the next start**, by design: the interface is
       built once, and re-labelling every widget in place would be a
       registration in every builder for the sake of a setting changed once.
       A half-translated window is worse for a screen-reader user than a
       restart. Settings > Language says the language that waits, and offers
       Restart now: the shell's own close path, a normal quit, then `exec` of
       the same program once every account and thread has shut down
       (`restart.rs`). It refuses while a call window is open, and says why.
     - **English is the fallback at every step**: an unknown code, a message
       the active catalog lacks, or one it cannot format (a variable the
       caller did not give) all yield the English sentence.
     - **The catalogs are tested against the code.** `tg-i18n`'s tests find
       every `t!` call in the workspace and check that the message exists,
       that every language translates every message and formats it cleanly,
       that no translation reads a variable the call does not pass, and that
       no message is unused. Identifiers are therefore always literals.
     - **The tree is the same in every language.** `scripts/check-atspi.sh`
       runs the fixture twice: in English, asserting every name as before,
       and with `LINGRAM_LANGUAGE=tr`, asserting the same bounds (every
       focusable named, no stray expandable) and that no name a real builder
       gives is still English. Both runs walk the same roles in the same
       order; only the words differ.
     - **Sentences, not fragments.** Turkish word order and suffixes differ
       from English, so a sentence is one message with variables, plurals are
       the catalog's selectors, and translated text is never case-folded or
       sliced (Turkish `I`/`İ`; a month name cut at three bytes). In Turkish
       a name never takes a case ending, because the ending follows vowels
       the catalog cannot know: "{ $name } adlı kişiyi engelle".
     - **What the user types is data, names are wording.** A path, a command
       or a package name the user has to type exactly reaches the sentence as
       a variable (`settings-calls-unavailable-subtitle` `$script`,
       `media-missing-plugins` `$arch_package`/`$debian_package`), so no
       translation can alter it; `call-native-library-missing` takes
       `$library`, `$script` and `$variable`, filled from the loader's own
       constants (`call_native::LIBRARY_FILE`, `LIBRARY_VARIABLE`,
       `SETUP_SCRIPT`, the last also what Settings > Calls names), so the
       sentence names the file the loader looks for and the variable it
       reads. Product names (Lingram,
       Telegram, GStreamer, NTgCalls) stay in the sentence, because Turkish
       attaches suffixes to them ("Lingram'ı") that a variable cannot carry.
       Keys written out in a sentence (Up and Down, Enter, Escape, Space,
       Menu, Shift F10) are ones `shortcuts::accepts` never gives a shortcut;
       a key the user can change always comes in as `$chord`.

126. **The 2026-10-30 review: what every answer from TDLib is allowed to
     mean.** The owner's review (`ocr_findings.txt`, 474 findings) was
     verified finding by finding and fixed; the false ones were left with the
     evidence. The rules below are what the fixes now hold.
     - **Requests are ordered, bounded and owned.** `Session::spawn_send`
       hands the request to TDLib on the caller's thread, so fire-and-forget
       requests arrive in call order. Every wait for the reducer to apply an
       update TDLib already sent (`wait_for_store`, `wait_for_chat`) is
       bounded at 10 s, runs on the tg-core runtime and is cancelled with its
       caller. A pending td-client request belongs to its client:
       `unregister_client` or that client's `authorizationStateClosed`
       releases it as `ClientClosed`, and once `shutdown_global` begins
       nothing reaches `td_send`. Amends 32: an engine's `Drop` raises a stop
       flag before joining, so the join waits for one step plus `ntg_stop`.
     - **An answer missing what it must carry is an error, not a default.**
       A link, an id, a join payload, an invite URL, a member status, a
       report option id: absent, empty or out of range is `TdError::Decode`
       (or, for a report, an unknown answer), never `0`, `""` or an ordinary
       member. `forwardMessages` refuses single messages with `null` in their
       place, so the count forwarded is what is announced. A long message
       refused part-way returns what did not go (`SendFailure::unsent`), and
       only that is put back in the message box.
     - **Events that only say "re-read" are coalesced.** `FileUpdated`,
       `CallSignalingData` and `GroupCallParticipantsChanged` keep at most one
       unread event per file, call or group-call id per subscriber
       (`events::Subscription`, O208); signaling is drained with
       `call_signals_after` from the consumer's own cursor. Chat folders come
       only from `updateChatFolders` (`Store::chat_folders`): TDLib has no
       request that lists them. `NotificationsSynchronized` carries its
       snapshot.
     - **An account's directory and slot.** The directory is made `0700`
       (narrowed if wider, refused if someone else owns it) before every
       `setTdlibParameters`. `Registry::remove` retires the directory before
       dropping the record, `Registry::add` refuses a slot whose directory
       cannot be created, and ids are counted in `u64` and never recycled.
       While an account's client is being let go of (`AccountManager::closing`)
       no client starts for it, and a slot whose client never confirmed
       closing is not retired this run. Store and cache locks recover from
       poisoning.

127. **A setting is read before it is drawn, and written one change at a
     time.** Every read-modify-write of a notification scope, a privacy
     setting, an auto-download network or the default auto-delete timer, and
     the page's own read of it, goes
     through one queue per setting (`settings::Serial`); a read queued before
     a flip does not redraw over it (`Generation`), and a failed write
     redraws from the server or the recorded value, never from a guessed
     opposite. A server-backed control is insensitive until read and says
     "Could not be read" otherwise; a server value missing from its list is
     offered as itself, never drawn as a neighbour (extends 113). Privacy
     rules are written back in the server's order; `AllowContacts` keeps its
     place there and is not a catch-all (everyone but contacts goes on to the
     rules after it), only `AllowAll` and `RestrictAll` end the reachable
     list. The exception: a per-person list the user added someone to goes
     first, as Unigram writes it, so that person is not decided by a broader
     rule before it. `settings.json` is
     read field by field, an unreadable file moved aside before defaults are
     used. A dialog allows one write in flight, guarded by a flag rather than
     insensitive buttons so focus stays put, and closes before it announces
     its outcome: `Announcer::target` never picks a hidden window.
     A whole-object write is refused until the object was read:
     `ScopeSettings::to_json` and `AutoDownload::to_json` answer `None`
     without a read-back, and the setters return an error rather than invent
     the fields this client does not model (notification sound, story
     settings, upload bitrate, call data saving). The auto-download preset is
     read only from an answer carrying `medium`. A privacy exception list
     split over several server rules keeps every rule in its place, each
     naming the people it named who are still on the list; merging them at
     the first place let a later always-allow person ahead of the rules
     between (O148).

128. **Rights, as TDLib itself reads them.**
     - `can_manage_chat` has no check box but is carried through an edit,
       written as TDLib derives it (true with any other right), and an
       administrator holding nothing else is not demoted by a save that
       changed nothing; Dismiss is the way to demote one. A promotion is
       capped by the actor's rights when it is written, not only where the
       editor starts (70).
     - A kept restriction expiry that has run out, or is within TDLib's
       30-second "forever" window, is neither offered nor written back. A
       removed member is not offered Restrict, whose write would lift the
       ban. Restricted-and-left (`is_member: false`) is outside the chat,
       like `Left`, for the composer, the discussion exception and Join.
     - Auto-delete follows `can_change_info_and_settings`: a group's
       chat-wide `can_change_info` grants it to members and administrators.
       An administrator may create topics wherever members may.
     - A public link follows TDLib's `is_valid_username` (a letter first, no
       trailing or doubled underscore), and a malformed one never plans the
       irreversible basic-group upgrade.
     - Deleting a supergroup or channel is `leaveChat` alone: TDLib refuses
       `deleteChatHistory` once the account has left. A basic group is left,
       then its history removed.

129. **A menu offers only what would be done.** Retry needs
     `messageSendingStateFailed.can_retry`; the chat list's Call submenu
     hides a video-chat entry the call keys would answer as busy; Block and
     Start secret chat wait for the account's own id and the peer's kind; a
     sent report is final (no Back, no reshaped request) and resumes from a
     parked walk only on the page that asked for messages. A forum topic
     update for a row not in the list reloads only when
     `topics::update_needs_reload` places it among the loaded rows, and a
     re-read removes a row only on 404, `TOPIC_ID_INVALID` or
     `TOPIC_DELETED`, after checking it is still the same forum (amends the
     topic-list rule of 73).

130. **History, composer and spoken text** (amend 77, 81, 82).
     - A scope that names its newest message never latches `newest_loaded` on
       empty pages; `HistoryLoader` applies only the answer of its
       `in_flight` request. Cancelling an edit puts the draft back.
       Completion accepted inside a word replaces its rest only when the
       completion contains it; a stale query completes nothing; nobody with
       neither a name nor a username is offered.
     - Save names trim leading dots and whitespace together, and truncation
       shortens the stem, keeping an extension of up to 16 characters.
     - `sanitize_spoken` also removes U+00AD, U+180E, U+2060–206F,
       U+FFF9–FFFB and tag characters outside a U+1F3F4 flag sequence;
       U+2028/2029 become a newline; the zero-width joiner is kept only
       between pictographs.
     - Spoken text names keys as `tg_summary::chord_spoken` does ("Control
       Enter", "Shift Tab"); "Ctrl+…" is only for text shown on screen.
       Catalog directories are bare ISO 639 codes, enforced by `build.rs`.
     - Duplicate poll answers are compared as they are heard (case, invisible
       characters, runs of spaces); invisible-only text is blank.

131. **Untrusted bytes and launches** (amends the image gate of 110 and 81).
     A GIF is measured by its largest frame, walked to its trailer inside the
     probe; animation frames (GIF, WebP `ANMF`) count together against
     `MAX_PIXELS`; a TIFF with a duplicate or unread-type width or height
     tag fails closed; a zero dimension is refused. `launch::web_url`
     returns the trimmed address, which is what is launched; `host:port`
     with no scheme is `https`; a name ending in dots or spaces does not
     hide its extension. The SmartGlocal card body is serialized from
     borrowed strings into one preallocated, zeroized buffer; a price whose
     parts overflow refuses the form; only the order fields the invoice asks
     for are sent.

132. **Calls and players.** A presentation opened by `ntg_init_presentation`
     that never reaches the wire is closed (NTgCalls refuses the next share
     while one exists). `need_rejoin` while joined rejoins in place with a
     new engine. Each outgoing private-call attempt is numbered, and
     `createCall` answers act only on their own attempt. A camera read-back
     that still shows the old state while a toggle is in flight is a device
     push sent before it, and leaves the request alone. The `GLArea` render
     draws into `GL_FRAMEBUFFER_BINDING`, never 0, on every render; a libmpv
     render context alive at drop leaks the core rather than calling
     `mpv_terminate_destroy`. `GtkMediaFile` routing moves only this
     process's GStreamer sink-inputs (client named after the application,
     never a call's) that appeared after the pre-play listing. The
     notification allow-list is keyed by desktop id, and notifications wait
     for the body-format probe.

133. **Shell lifetime, keys and pacing.** A surface-scoped `Prefs` listener
     uses `connect_changed_until` and is disconnected with the surface.
     Display tests run through `process_globals::with_gtk`, on one GTK
     thread. `wire_escape` stands aside while focus is inside a popover (62).
     The announcer holds the latest `Connection` transition and corrects it
     at the window's end, throttles `NewBelow` and coalesces `Incoming`
     bursts into one utterance; held `Incoming` speech is said at once when
     its conversation closes or changes (it names no chat) and withdrawn on
     an account switch. Two-step recovery with an empty new password
     asks first, Cancel the default. GTK's Control slash and backslash
     (select and unselect all) stay a text field's; Control Shift A, which
     GTK also binds to unselect-all, is deliberately left to Attach and
     Answer.

134. **Settings: a failed read is said, and a write waits its turn**
     (amends 127, 133). A failed read of a server setting always writes its
     failure line (`settings-read-failed`) on the row, not only while the
     control has never been answered, unless a newer change is queued (that
     change's write decides); when it was the read-back after a refused
     write it is also announced `Urgent` (`settings::read_back_failed`),
     because the control still shows the refused value. A control that has
     been answered is never turned insensitive again: one turned insensitive
     under the reading cursor drops focus. `setInactiveSessionTtl` and the
     `getActiveSessions` read that carries the limit share one
     `settings::Serial` (`Serial::answer` awaits a queued read), so a reload
     cannot draw the old limit over a just-chosen one, and an answer without
     `inactive_session_ttl_days` says so on the row. Removing a proxy is
     confirmed first (Unigram's `DeleteProxyConfirm`), like logging out other
     devices and disconnecting all websites. Settings > Account refuses a
     username or bio change, like a name change, until this visit's profile
     read has landed. The Language and Shortcuts pages' `Prefs` listeners
     use `connect_changed_until` and go with their page (one leaked per
     discarded surface before, the shortcuts one holding `Prefs` inside
     `Prefs`); the shortcuts listener rewrites rows only when
     `AppSettings::shortcuts` changed. `Prefs::record` is a debounce: every
     step that changes something restarts the 500 ms wait
     (`timers::debounce`), and a failed save of another preference leaves
     that timer waiting, so it — or `flush()` at shutdown — still writes the
     recorded change.

135. **Requests, answers and the reducer** (amends 126).
     `TdError::InvalidArgument` is a request refused before it was sent
     (nothing reached TDLib); `TdError::Timeout` is an answer or a promised
     update that did not arrive in time, after which the request may still
     have taken effect. Reducer arms whose event is keyed only by the
     update's own ids (forum topic, chat action, pinned message, interaction
     info, content, edits, deletions) drop an update whose id is missing or
     zero, with a warning (`reducer::event_key`), rather than publish news
     about chat, message or topic 0. A closed client forgets its message
     cache with its store (`reducer::forget_mirrors`): the cache holds whole
     messages, secret-chat bodies included. A secret chat the server created
     is never reported as not started: when only the wait for the reducer
     fails, `SecretChatFailure.created` carries the id and the chat list says
     it was created but could not be opened. `tg_core::shutdown` is final
     even before first use, so no later `runtime()` builds a runtime nobody
     joins. A chat search that failed is never "no results":
     `RawResults::incomplete` is set when `searchChats`,
     `searchChatsOnServer` or `searchPublicChats` fails, and the sidebar says
     the search could not be completed (`Urgent`) or that part of it could
     not. The forward picker says those two partial answers in the same
     words (`search::results_announcement`, through
     `forward::partial_search_announcement`) and registers its window with
     `Announcer::add_root`, so they come from the window the user is in; a
     complete answer stays unspoken there, as before. *Divergence from Unigram:* Mark as read on a chat with unread
     messages and no `last_message` reads the newest one (`getChatHistory`,
     limit 1) and views it, and reports a failure when there is none, so
     "Marked as read" is never said over an untouched counter (O359);
     Unigram's `MarkChatAsRead` sends nothing then.

136. **History, composer and keyboards** (amends 77, 130).
     - A date separator ends a sender group: `history::normalize` attaches
       two messages only on the same local day as well as within 900 s, as
       Unigram's `MessageCollection` does (`UpdateAttach(null, prev)`), so
       the first message of a new day names its sender.
     - One id, one history row: `HistoryWindow::insert_in_order` replaces a
       row with the same id rather than adding a second (a send-succeeded
       rename onto a server id a newer page already brought in), and
       `reset_initial` trims an over-cap slice at its oldest end, clearing
       `oldest_loaded`. tg-gtk reads both edges through `oldest_loaded()` and
       `newest_loaded()`.
     - An empty first initial answer is repeated, not believed, while the
       scope names a newest message (`INITIAL_MAX_ATTEMPTS`, like the
       continuation): accepting it latched both edges on an empty window, and
       a populated chat stayed empty until reopened. A scope naming no newest
       message is empty and settles on its first answer, and the continuation
       never re-anchors at `from_message_id: 0`. The initial anchor is an
       enum (`InitialAnchor::{Newest, Unread}`), so "at the read marker with
       no known newest message" cannot be represented.
     - `Composer::begin_reply` for the message the header already names
       changes only display strings and leaves the composer clean: that is
       how a restored draft's header is filled in, and the dirty flag it set
       made every later remote draft be ignored (O189). It returns whether it
       started a reply; while editing it does not, and the caller says
       `chat-view-reply-while-editing`.
     - A reply-keyboard press sends its label verbatim. The spoken name is
       `sanitize_spoken`'d, but `ButtonAction::SendText` carries the raw
       `keyboardButton.text`, as Unigram sends it: the bot matches the reply
       against the exact label, and a mark the filter dropped made the press
       match nothing (O467).
     - The report comment survives Back and selection mode: `ReportFlow`
       carries the comment box's text (`comment_draft`), as Unigram's
       `ReportChatPopup` keeps one box for the whole popup, and every comment
       page is refilled from it, including after
       `reportChatResultMessagesRequired` (69).

137. **Rights, restrictions and polls** (amends 27, 128, 130).
     - *Divergence from TDLib's effective rule:* `send_rights` and
       `attach_rights` read a restricted member's own
       `chatMemberStatusRestricted.permissions`, as Unigram's
       `CanSendBasicMessages` and `CanSendPhotos` do. TDLib intersects them
       with the chat's (`DialogParticipantStatus::apply_restrictions`) except
       for a member who boosted past `unrestrict_boost_count`, which this
       client does not track, so intersecting would take the composer or
       Photo/File from such a member. `can_change_auto_delete` does
       intersect, because it decides whether a settings control exists.
     - A restriction that takes nothing the chat grants away is not a
       restriction: `moderation::restriction_status` collapses to Member or
       Left when the draft keeps every permission the chat grants, not only
       when it equals the chat's permissions field for field. The editor
       shows a box only for a permission the chat grants, so one withdrawn
       chat-wide since can sit in the draft unseen; when a restriction
       remains, that hidden value is written back unchanged (TDLib applies
       the chat's permissions on top, so it grants nothing now).
       `RestrictionDuration::Unchanged` keeps an expiry of 0 as 0, forever,
       never `now + 31`.
     - A poll question is at most 255 characters, TDLib's limit for users
       (300 is bots' only), and question and answers are counted in Unicode
       scalar values, as TDLib's `utf8_length` counts them. A known
       `poll_answer_count_max` stands however small; only 0, unknown, falls
       back to `MAX_OPTIONS`. Duplicate answers are compared after NFC
       (canonical equivalents are one sound), deliberately not NFKC (`x²` and
       `x2` are read differently).

138. **Launches, spoken text and the environment** (amends 81, 106, 130,
     131).
     - No scheme is not proof of a host. `launch::uri_policy` opens
       schemeless text as `https` without a question only when it is shaped
       like a host (`starts_with_host`: something before the first `/`, `\`,
       `?` or `#`, past any user information, more than a port, and no
       whitespace or control character anywhere — `str::trim` removes them
       only at the edges). Anything else without a scheme — empty, a
       `//path`, a space or line break inside — is still sent as `https`
       (never schemeless, which `gio` resolves as a path), but only after the
       whole address has been heard and agreed to. `launch::web_url` applies
       the same test after the `//` and refuses anything else. The
       grammar-ambiguous `com.vendor.app:1234` is settled toward the browser.
     - A file is judged by the name the user hears: `launch::file_risk` drops
       control and `text::is_invisible_formatting` characters trailing the
       name or inside the extension and folds case fully, so `update.desktop`
       followed by U+200B or U+202E is confirmed like `update.desktop`.
       `image/svg+xml-compressed` (`*.svg.gz`) and
       `application/x-python-bytecode` (`.pyc`, `.pyo`) are risky types too.
       `.msix`, `.appx` and `.appinstaller` are deliberately not listed as
       executable: nothing on this platform runs them.
     - `text::sanitize_emoji` shares `sanitize_spoken`'s framing — tag
       characters only inside a subdivision flag, a joiner only between
       pictographs, judged by the next character the filter keeps — because
       a custom emoji's text is its uploader's. The script format controls
       that draw nothing (U+13430–1343F, U+1BCA0–1BCA3, U+1D173–1D17A) are in
       the invisible set (O419, O420, O422).
     - The environment changes only before any thread exists, and the
       workspace enforces it: `clippy.toml` disallows `std::env::set_var` and
       `std::env::remove_var`, and the one sanctioned write (`LANGUAGE`, in
       `main.rs`'s `choose_language`) carries the only `allow`. A write after
       threads exist races every `getenv`, glibc's `localtime_r` reading `TZ`
       among them (`tg-core/src/localtime.rs`).

139. **Lifetimes of windows and engines** (amends 32, 133).
     - `focus::make_single_tab_stop`'s `next` and `previous` closures live as
       long as the widget they are attached to, so they hold weakly any
       target that would make a cycle — the widget itself, an ancestor, an
       owner, or a neighbour whose own tab stop points back; sibling buttons
       that hold nothing of the widget may be held strongly (O508). The
       profile window (its lists, Media filter and `adw::ViewSwitcher`), the
       Members tab, Settings > Shortcuts and the event log's filter window
       follow this.
     - The event log's `Controller` is owned by its window's close-request
       handler and the Members tab's by its `reveal` closure; each holds its
       window weakly and is reached weakly from every widget handler (O539,
       O570). The event log's search waits 300 ms after GTK's own search
       delay before reloading, as the other server searches do (O538).
     - Surface teardown is one path: `Shell::discard_view` runs
       `SessionUi::shutdown` — draft flush, both call coordinators stopped,
       conversation window destroyed — as application shutdown does (O459).
     - Every out-parameter NTgCalls may still write lives on the heap for the
       wait (`wait_async_output`): `ntg_create` and `ntg_init_presentation`
       capture their `char**`, and `ntg_get_state` its state pointer, in the
       completion, so a timed-out wait leaks them with the error cells rather
       than leaving a late promise writing into a dead frame. Inputs need
       nothing: every binding copies them before it returns (ntgcalls 2.2.5
       `bindings/ntgcalls.cpp`). A dropped engine's final `ntg_stop` is
       waited on for `TEARDOWN_TIMEOUT` (3 s), not `ASYNC_TIMEOUT`;
       `ntg_destroy` still lets it finish, because `~NTgCalls` joins its
       async worker first, and the worker join in `Drop` stays (32).
140. **Escape reads the shell's state only for a key pressed in the shell
     window** (amends accessibility invariant 37). GTK keeps each window's
     focus widget and visible tab while the user is in another window. In
     split view the shell window could therefore still "have focus" in the
     search, or show an open Settings page, after the user moved to the
     conversation window; read for a key pressed there, Escape cleared a
     search in a window the user was not in, did nothing at all when that
     search box was empty, or popped the invisible Settings page, instead of
     cancelling a reply or closing the chat. Each Escape controller in
     `app.rs` knows which window it hears (the account surface: the shell
     window in both hosts; the conversation window: split view only), and
     only the shell window's controller consults `focus_in_search` and
     `Settings::go_back`. With that, `resolve_escape` puts focus in the search
     ahead of the completion list (O200). `completion_open` is deliberately
     not limited to focus in the message box: the list stays up when focus
     moves to the Emoji button, and Escape there must still close the list,
     not the conversation.
141. **The QR step's way back is a restarted sign-in, never a sign-out**
     (O457; amends 33). TDLib takes no phone number at
     `authorizationStateWaitOtherDeviceConfirmation`
     (`AuthManager::set_phone_number`) and keeps that step across a restart
     (`DbState::wait_qr_code_confirmation`), so the QR page's "Use a phone
     number instead" (`AccountManager::restart_sign_in`) sends `logOut` and
     the slot is started over, as Unigram does
     (`Session.SetAuthenticationPhoneNumberAsync`). That log-out reports
     `LoggingOut` like any sign-out, so the decision is
     `tg_core::accounts::after_close`: shutdown or a deliberate close →
     nothing; no `logged_out` → nothing; a restart recorded for the slot →
     `RestartSignIn`; otherwise `SignedOut` (`closed_is_sign_out` is that last
     answer). The restart is written to `accounts.json`
     (`Registry::begin_sign_in_restart`) *before* `logOut` is sent, and
     refused when it cannot be: TDLib finishes an interrupted key destruction
     on the next launch (`"auth" = "destroy"` in the binlog), which a flag
     held in memory would read as a sign-out (slot removed, account
     switched, "signed out" said). The record ends when a client of the slot
     reaches `WaitPhoneNumber`, or `Ready` unless this process has just sent
     the restart's `logOut` (`accounts::sign_in_restart_ends`).
     `RestartSignIn` empties the slot with the steps a signed-out last account
     uses (`retire_claimed_slot`: close confirmed, directory retired, key
     forgotten) and gives it a fresh client in the same slot. The slot keeps
     its number and directory path, as `empty_last_slot` always has, so no
     number is handed out again. Nothing is removed, the active account does
     not change and nothing says "signed out"; the shell rebuilds the surface
     (`connect_session_replaced`) and the fresh client's phone page takes
     focus. The log-out has no timeout: it must reach the server so the old
     QR code can authorize nothing; meanwhile the wait page says "Starting
     sign-in again…". A refused restart (not on the QR step, busy, not
     recorded, `logOut` refused) leaves the QR page as it was, with the
     reason inline and said Urgent. A QR code confirmed on the phone in the
     same instant as the restart's `logOut` is still the restart: that
     brand-new session is logged out again. *Divergence from Unigram:*
     Unigram keeps the phone page reachable on the QR step and logs out when
     a number is submitted there, holding the intent in memory
     (`_continueOnLogOut`), so a log-out interrupted by quitting is finished
     on the next start as a real log-out. Lingram's auth pages follow TDLib's
     state alone, so the QR page has an explicit button, and the intent is
     kept on disk.
142. **No catalog message joins its parts with a dash** (amends 130). From
     Orca's "most" punctuation level up, speech-dispatcher reads U+2013 and
     U+2014 out by name ("en dash", "em dash"; Turkish "ORTA TİRE",
     "uzuntire": `/usr/share/speech-dispatcher/locale/{en,tr}/symbols.dic`,
     both level `most`), while a comma, and a full stop that ends a sentence,
     are spoken only at `all`. So no message in any language has an en dash
     or an em dash in its value or an attribute; parts are joined with a
     comma, a full stop between sentences, or other wording. The 34 messages
     that used one (17 per language) were rewritten that way, and none of the
     rewrites uses a colon, semicolon, parenthesis or quotation mark, which
     are also named at `most`. `tests/catalogs.rs`
     `no_message_joins_its_parts_with_a_dash_said_aloud` enforces it over
     text, string literals (escaped or not), every selector variant,
     attributes and terms; `the_dash_check_reads_every_part_of_a_message`
     shows the walker reaches each. Comments and Rust documentation are never
     spoken and keep their dashes; a user-facing Rust literal follows the same
     rule, and none uses a dash as a connector (O071).
143. **Tests write only into a private scratch directory.**
     `tg_core::private_files::Scratch` (O187's helper, moved out of
     `config.rs`): a random name in the temporary directory, created
     exclusively with mode 0700 and removed on drop, so a name another user
     planted makes a test fail instead of taking its writes. Every tg-core and
     tg-gtk test that writes a file uses it. tg-gtk reaches it through
     tg-core's `test-support` feature, which only its dev-dependency enables;
     no build of the client has it.

144. **An edit says what the message said, except what the user changed** (amends
     130, 136).
     - An edit starts from `composer::EditText` (`Session::edit_text`). When TDLib's
       `getMarkdownText` of the message, cut to what the box holds (text and named
       mentions, `box_form`), parses back through `parseMarkdown` to exactly the message
       (entities TDLib detects itself — URL, mention, hashtag, cashtag, bot command,
       e-mail, phone, card number, media timestamp — are no part of it), the box holds
       those Markdown markers and the edit is the box parsed again: formatting can be
       changed by its markers, as when a message is written. Orca reads the markers in
       the box, as it does for Markdown being typed.
     - Otherwise the box holds the text as it reads (with named mentions), and an edit
       is the message with each change the user made applied separately. The changes
       are the stretches of a character diff (Myers' O(ND) algorithm with the
       linear-space middle snake, as diff-match-patch does it; `tg-core/src/diff.rs`),
       so none starts or ends inside a surrogate pair; each is widened to take a named
       mention it cuts whole, and a short equal stretch Myers leaves inside a rewritten
       word (no longer than the changes on either side of it) joins them, unless it
       holds a Markdown marker or the whole of one of the message's spans. Only typed
       text is read as Markdown, each change on its own and not inside a code span;
       text between changes never is, so marker characters there stay text however many
       changes surround them. Whitespace around a change is kept as typed and never
       parsed (TDLib's `parseMarkdown` empties a text of only spaces and newlines), and a
       change the parser alters other than by taking markup out (`clean_input_string`
       makes a tab a space) is kept as typed. The message's own formatting is mapped
       through every change: it moves with untouched text, stretches over a change made
       inside it (as typing in bold stays bold), keeps only the untouched part of a span
       a change cut, and goes with text that was replaced; a custom emoji whose character
       changed is dropped. This covers marker characters that are text (`__init__`,
       `**`), which TDLib's Markdown cannot escape, and formatting the box cannot hold
       (underline, custom emoji, quotes). Markdown typed around text left unchanged in
       such a message does not format it: the markers are separate changes, and
       formatting applies only when the user's own insertions form the markup within one
       change (`**use**` typed over "run" does; `**` typed on both sides of an untouched
       "run" does not).
     - An edit that leaves the box as loaded (text and mentions compared, entity order
       ignored) is not sent; `Session::edit_formatted_text` sends the text it is given
       exactly, Markdown having been resolved by `Session::edited_text` (O342).
     - When an edit ends — Escape, an unchanged submit, or a confirmed edit — the draft
       it set aside comes back as it was, and then the chat's draft as the store now has
       it is applied with the remote rule (`apply_draft(.., remote = true)`): it
       replaces the put-back draft only if that one was saved (not dirty), its reply
       header is resolved, and it is announced `chats-row-draft` (Info) like any draft
       from another device; a cleared draft empties the box unannounced, as remote
       clears always have. A draft arriving during the edit is still not applied while
       the edit holds the box. Only the chat scope has a draft the store keeps current;
       a thread's or topic's draft is read at open, so after an edit there it simply
       comes back (O190).
     - An edit also ends when its message is deleted (`Composer::drop_deleted_target`):
       as a cancel ends it — the set-aside draft back in the box, then the remote rule
       above. That is always said, assertively and whatever has focus
       (`chat-view-edit-target-deleted`, Urgent): while editing, focus is in the box, and
       the next Enter now sends a new message. It is said after focus has settled, in
       place of `chat-view-message-deleted` when focus was on the deleted row, and the
       draft that came back follows it politely (`chats-row-draft`, Info), so the second
       waits for the first. A deleted reply target only takes the header, as before; a
       reply of a draft set aside by an edit loses a deleted target too, so "Replying to"
       a message that is gone never comes back when the edit ends.
     - An edit's answer ends only the edit it was sent from: `Composer::edit_ticket`
       is taken when `editMessageText` is sent and `Composer::finish_edit` ends that
       edit and no other (cancelled, re-begun — even on the same message — or a second
       answer after Enter twice), and only in the chat and scope it was sent from
       (`scope_generation`, as history answers are checked). An answer for an abandoned
       edit leaves the composer alone; a failure is still announced
       (`chat-view-edit-failed`, Urgent) whatever the box holds.

## What TgCalls (the Rust crate) would and would not have given this client

`~/git/tgcalls` was evaluated as a replacement calling backend and rejected on
inspection, not on preference. It is **not** an alternative to NTgCalls: its
`Cargo.toml` depends on `ntgcalls = "=3.0.0-beta14"` and `src/lib.rs` re-exports
`NTgCalls` and its whole type set, so adopting it keeps the identical native
engine and adds a layer. Its own signaling is **MTProto through `ferogram`** —
`phone::RequestCall`, `phone::ConfirmCall`, `phone::SendSignalingData`,
`messages::GetDhConfig` — the exact layer TDLib owns here, and every public type
(`Call`, `Calls`, `P2PCall`, `ConferenceCall`) takes a concrete
`ferogram::Client` with no seam to inject a transport. Using it would mean a
second Telegram client per account, with its own auth, session file and update
stream, disagreeing with TDLib about call state.

Two of its capabilities were examined for porting and are not portable to the
pinned engine:

- **Relay-versus-direct reporting.** tgcalls advertises
  `Call::connection_mode` as the signal to react to. In NTgCalls 2.2.5
  `ntg_connection_mode_enum` is `{NONE, RTC, STREAM, RTMP}` — the media-path
  class, not the transport path — and `ntg_network_info_struct.kind` is
  `{NORMAL, PRESENTATION}`. `ntg_protocol_struct`'s `udpP2P`/`udpReflector` are
  capability advertisements this client already reads, not the achieved route.
  Nothing in the 2.2.5 C API reports whether a call is relayed.
- **E2E conference calls** (`tgcalls::ConferenceCall`, Telegram's newer
  encrypted call type). The TDLib schema at
  `third_party/td/td/generate/scheme/td_api.tl` has no conference-call API at
  all, so there is nothing for this client to drive.

What *was* portable is invariants 66 and 67 — the second being screen sharing,
which tgcalls demonstrates as `Call::join_presentation` and which this client
now implements, though not through the desktop source tgcalls uses: see
invariant 67 for what the pinned engine refuses on Linux and what it accepts
instead. Invariant 27's list of deliberately absent group-call affordances no
longer includes screen sharing; the rest of it stands.

## Measured, and deliberately not acted on

**Parsing a history page through a `Value` DOM is about three times the cost
of deriving `Deserialize` — and it is still not worth rewriting `types.rs`
for.** `measure_message_parse_shapes` puts a 100-message page (134 KB, the
field set the current schema actually emits) at **450 µs** through
`serde_json::from_slice::<Value>` plus `Message::parse`, against **147 µs**
deriving straight from the bytes.

The reason is not what it was expected to be. The prediction was that TDLib's
`@type` polymorphism would map to serde's *internally tagged* enums, which
buffer a map before dispatching on the tag, and that this would cost about
what building a `Value` costs. That is wrong: the buffering is much cheaper
than materializing all forty-odd fields of a `message`, because a derived
`Deserialize` **skips** the fields it does not want and a DOM cannot.

It stays unactioned anyway, on the absolute numbers rather than the ratio.
Opening a chat is a few pages, so this is a fraction of a millisecond against
a rewrite of a 2971-line file whose hand-written parsers are the single place
this client's tolerance for TDLib's schema lives — `FormattedText.entities`
stays a raw `Value` for round-trips either way. Worth revisiting only if
history parsing ever shows up somewhere that matters.

## Known gaps (next milestones)

- Bot gaps: inline query bots (`@bot query` results), mini apps beyond
  opening their URL in a browser, `SwitchInline` buttons, the bot menu button
  (`getMenuButton`), and
  `keyboardButtonType` variants that ask for a contact, a location or a poll.
  Command completion covers commands the bot advertises and `@` completion
  covers users TDLib permits mentioning. Inline-query bots (`@bot query`
  results) and emoji completion are not implemented.
- Invoice providers that require `paymentProviderOther`'s embedded web form;
  Stripe, SmartGlocal and Telegram Stars are supported. The web form cannot be
  handed to a normal browser because its credential result is a web-view event.
- Sending video, music and contacts, and any upload progress at all: the
  attach menu covers photos, files and polls — with captions — and TDLib's
  upload is reported only by the sent message's own delivery state. No
  `GenerationService`-style conversion, no caption on an attachment, no
  camera entry, no quiz polls or user-added poll options.
- Checklists and stickers are still labels; albums remain one row per child.
  Received regular polls and quizzes can be read and voted, but quiz creation
  and user-added poll options are not implemented. Paid reactions and browsing
  arbitrary custom emoji beyond TDLib's per-message top/recent/popular results
  are not implemented.
- Reporting gaps: `reportChat` (a chat, one message, or a selection),
  `reportSupergroupSpam` (from the delete dialog) and
  `reportSupergroupAntiSpamFalsePositive` (from Recent actions) are
  implemented. Not implemented, and each for a reason:
  `reportMessageReactions`, which needs a per-sender reaction list this client
  does not build — its reaction region lists emoji and counts, not who reacted;
  `reportChatPhoto`, which needs a photo viewer to report *from*; and the
  sponsored-message, story and advertisement reports, none of whose subjects
  exist in this client at all.
- Moderation gaps: the restriction editor offers Unigram's five durations but
  not its custom-date entry, which needs a date picker this client does not
  have. A member's tag can be set from the administrator editor but there is no
  separate tag editor for ordinary members (Unigram's `MemberTagEditPopup`).
  The chat photo still cannot be set or removed, for the same reason as before:
  no image-picking surface.
- Topic gaps: a topic's icon is a colour chosen at creation. Changing the icon
  afterwards means a *custom emoji*, which `editForumTopic` takes and this
  client does not offer — there is no custom-emoji picker here, and passing 0
  would clear an icon rather than leave it, so the rename path passes "do not
  touch" instead. `setPinnedForumTopics` (reordering the pinned ones) and
  `getForumTopicLink` have no surface. `has_forum_tabs` is never requested:
  tabs are a visual arrangement of the same topics and this client renders a
  list either way — but `supergroup.has_forum_tabs` *is* read, because TDLib
  computes `view_as_topics` as `is_forum && !is_forum_tabs`, so a tabbed forum
  would otherwise open flat with its topics unreachable.
- Blocking gaps: the blocked list in Settings > Privacy lists and unblocks but
  cannot add someone (Unigram's `SettingsBlockedChatsViewModel.Block` picks
  them from a chat picker), a group's message sender cannot be blocked from
  one of their messages, and TDLib's `chatActionBarReportAddBlock` — the
  "report / add contact / block" bar Unigram shows above a stranger's first
  message — has no surface here.
- Downloads screen, download progress announcements, streaming playback of a
  partially downloaded file.
- Settings Unigram has and this deliberately does not:
  - **Passcode / passkeys** — Unigram's are Windows Hello-backed. A local app
    lock needs a vetted KDF dependency and a lock-screen surface; not started.
  - **Themes and backgrounds** — messages are bubbles on a tinted wall drawn
    from the desktop's accent (invariant 124), not on a server wallpaper, so
    `setBackground` and Telegram's chat themes are not offered. Light/dark and
    text size are under Appearance.
  - **Power saving** — Unigram's setting throttles animations and autoplay;
    neither exists here.
  - Chat folders can be created and deleted but not edited, and the chat list
    does not yet switch between them.
- Switching the chat surface between custom folders.
- Multi-account gaps: no per-account unread badge in the account menu, no
  reordering of the account list.
- Group and channel management surfaces Unigram has and this still does not:
  the linked discussion chat, the sticker set, profile colours, boosts,
  statistics and revenue. The edit surface covers name, description,
  public/private link, chat history for new members, the default member
  permissions, Sign Messages, slow mode, aggressive anti-spam, Topics, the
  invite link, restricted saving and deletion; the Members tab covers listing, adding,
  promoting, restricting, removing and reinstating, plus ownership transfer and
  the recent-actions event log.
- Invite-link management: the primary link is created on demand
  (`replacePrimaryChatInviteLink`, which fills the primary slot —
  `createChatInviteLink` would add a second, ordinary link on every visit) and
  copied. Named links, expiry, member limits, join requests and revocation are
  not implemented, and `joinByRequest` is therefore not offered on the type
  page.
- A public link that can only be bought (`checkChatUsernameResultUsernamePurchasable`)
  is reported and refused rather than purchased.
- Decided on 2026-11-09 for the 2026-11 scanner findings that had been
  deferred (the owner handed these decisions over); left as they are, with
  the reason:
  - **O226** — the keyring unlock prompt has no deadline. oo7 bounds every
    Secret Service call at 30 s; the only open-ended wait is the prompt a
    person is answering, and a deadline would refuse the database as
    "locked" while the prompt is still up, cutting a screen-reader user off
    mid-password.
  - **O433, O434** — the `Audio` these captures keep alive is the one
    process-wide instance, held for the life of the application; nothing
    leaks.
  - **O480** — a call library that failed to load stays failed until
    Lingram is restarted, and Settings > Calls says so. The library is
    installed once, by the setup script; a live retry would mean rebuilding
    every call coordinator's engine and the Settings page while a call may
    be open.
  - **O710** — topic re-reads stay sequential: the subscription is
    lossless, and in-order re-reads keep an older answer from overwriting a
    newer row.
  - **O698** — stopping a recording waits at most 2 s on the main loop, for
    an encoder that is stuck (milliseconds normally). An asynchronous finish
    would rework the record-and-send state machine for a wait that is
    already bounded.
  - **O009, O027** — no Fluent term for "Lingram": the name is never
    translated, and Turkish suffixes follow it in each message ("Lingram'ı",
    see 125), so a term adds indirection and removes no work.
  - **O745** — release builds wrap on integer overflow on purpose; the
    reason is in the release profile in `Cargo.toml`.
  - **O131** — the Windows library name belongs to the `cross-platform`
    branch; `main` does not build for Windows.
  - **O759** — the workflows float on `stable`, so new lints and compiler
    fixes reach the gates; a `rust-toolchain.toml` would make rustup install
    a second toolchain locally.
- Still open from the 2026-11 scanner findings:
  - **O460, O451** — reference cycles keep a discarded account surface,
    sign-in pages included, alive after its account is removed; no single
    edge frees it. Needs a surface-wide lifetime audit with a runtime
    retention check on a signed-in account. The harmful part, call media
    outliving a surface, is fixed by O459 (139).
  - **O071 (remainder)** — the dashes are gone (142). At "most",
    speech-dispatcher also names the colon, semicolon, parentheses and
    curly quotes, and many messages still use them: roughly 190 English and
    245 Turkish messages with a colon (mostly "Could not …: { $error }" and
    `content-speed-*` "Speed: normal"), 40 and 56 with a semicolon, 15 each
    with parentheses, 4 each with curly quotes. Rewording them is for after
    an Orca pass at "most". The Settings > Account phone row still shows a
    lone "—" until the profile is read, and when the number is empty
    (`tg-gtk/src/settings/account.rs`): a placeholder, not a catalog
    message, read as "em dash" at "most"; replacing it needs wording for
    "not read yet" and "no number".
  - The mirror of 140 in split view: a key pressed in the shell window
    reads the conversation window's remembered focus (`focus_in_history`)
    and its completion list, so Escape on the main window's chat list can
    close that list or move focus in the other window, unheard, before a
    further Escape closes the conversation. Whether the main window's Escape
    should act on the conversation window at all needs an Orca pass; the fix
    would pass the key's window into `chat_view::escape_context`.
  - **Draft race at the end of an edit** (O190) — the remote-draft rule applies the
    store's chat draft whenever the composer holds a saved draft, and the end of an
    edit now does too. A draft flushed just before an edit began whose
    `updateChatDraftMessage` has not reached the store when the edit ends (a
    round trip, ~100 ms) is briefly replaced by the store's older draft, then put
    back when the update lands: two "Draft:" announcements and a flicker, nothing
    lost. Every `ChatUpdated` for another reason in that window has always done the
    same. Telling an in-flight own write from another device's would need the
    flush to be confirmed before the draft counts as saved.
  - In a plain-text edit (144), a typed link whose label is itself
    formatted and which is directly followed by literal marker characters
    (`[**a**](https://example.com)**`) fails the "only markup removed"
    check: the label's closing `**` is matched as the trailing literal ones.
    That typed fragment is then sent as typed, Markdown visible; nothing
    else in the message changes. Codex's last review found it; left because
    the input is rare and the fallback keeps the text.
  - A sign-in restart (141) interrupted by quitting is finished on the next
    launch by TDLib's resumed log-out, and only `accounts.json` says it is a
    restart. If that file cannot be read on that launch, `Registry::load`
    falls back to defaults, the record is gone, and the resumed log-out is
    read as a sign-out: the slot is removed and "signed out" is said. It
    needs an unreadable registry, which is already rebuilt from the account
    directories, losing the cached names and the active account.
  - td-client's log test (`the_log_is_the_file_asked_for_or_none_at_all`)
    still names its directory `td-client-log-<pid>`: td-client sits below
    tg-core and cannot use `private_files::Scratch` (143).
  - Orca passes owed: a closed forum topic's refused composer (73) in a
    forum the account does not manage; the QR page's "Use a phone number
    instead" in the first-account and add-account flows (141); editing a
    formatted message and the draft heard after an edit (144); Escape with
    the completion list and the search in both hosts (140); the
    profile-picture viewer opening on its decoded preview (110); the
    forward picker's partial-search announcements (135).
