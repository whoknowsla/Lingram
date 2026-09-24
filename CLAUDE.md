# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this project is

Lingram is a Telegram client for Linux (Rust + GTK4 + libadwaita + TDLib) built
**keyboard-first and screen-reader-first**. The primary user is blind and drives
the app with Orca and the keyboard only. That is not a feature of this project,
it is the point of it: a change that looks fine but cannot be reached, named, or
understood without sight is a broken change.

Standing constraints, set by the project owner:

- **Follow the documented architecture** in `~/git/Unigram/implementation_docs/`.
  Do not redesign a documented decision unless implementation proves it wrong —
  and then record the divergence in `IMPLEMENTATION_STATUS.md` rather than
  diverging silently.
- **Reuse Unigram's *behavior*, never its Windows implementation.** Unigram
  (`~/git/Unigram/`, C#/UWP) is the reference for *what* Telegram clients do;
  the docs cite exact files and line numbers. Port the rule, not the code.
- **Keep GTK out of the domain layer.** `tg-core`, `tg-summary` and `td-client`
  compile and test without GTK.
- **Never touch GTK widgets off the main thread.**
- **Production quality, no placeholders** for core functionality.

## Commands

```sh
cargo build                     # debug; binary is target/debug/lingram
cargo run -p tg-gtk             # or just run the binary
cargo test --workspace          # full headless/unit suite
cargo test -p tg-core <name>    # single test, e.g. privacy_exceptions_are_written_before_the_catch_all
cargo clippy --workspace --all-targets -- -D warnings   # CI gate; must be clean
cargo fmt --all                 # CI gate
scripts/check-atspi.sh          # deterministic widget-tree assertions (needs Xvfb)
```

TDLib must exist before anything builds. `.cargo/config.toml` hard-codes the
rpath, so build it exactly where the workspace expects:

```sh
git clone https://github.com/tdlib/td.git third_party/td
cmake -S third_party/td -B third_party/td/build -DCMAKE_BUILD_TYPE=Release
cmake --build third_party/td/build --target tdjson -j$(nproc)
mkdir -p third_party/td/tdlib-install/lib
cp -P third_party/td/build/libtdjson.so* third_party/td/tdlib-install/lib/
```

The TDLib JSON schema at `third_party/td/td/generate/scheme/td_api.tl` is the
authority for every request shape — grep it before writing a new TDLib call
rather than guessing field names.

Useful env: `LINGRAM_TEST_DC=1` (test data centre), `GTK_A11Y=atspi` (force the
accessibility bridge on when launching for inspection), and
`LINGRAM_ATSPI_FIXTURE=1` (account-free deterministic accessibility tree;
normally entered through `scripts/check-atspi.sh`).

Credentials load from exactly one place: `tg_core::config`. It resolves
compile-time env (CI secrets) → process env → `.env` from a *fixed* list —
`LINGRAM_ENV_FILE`, `$XDG_CONFIG_HOME/lingram/.env`, the executable's
directory, and the workspace root in debug builds only — never the working
directory or its ancestors, and each candidate is refused unless the current
user owns it and nobody else can write it. **No credential is compiled into
the repository**: a fresh clone gets an empty `0600` `.env` at the XDG path and
a `ConfigError::Missing` naming it. `ApiCredentials`'s `Debug` prints
`<redacted>`; nothing may log a request payload (td-client logs `@type` only),
and the announcer logs an announcement's class and length, never its text.

## Finding your way around the code

This repository is indexed by **CodeGraph** (`.codegraph/`, a tree-sitter symbol
graph exposed through the `codegraph_*` MCP tools). Use it for *structural*
questions instead of grepping and reading whole files — the crates here are
large (`chat_view.rs` is over 170 KB and `types.rs` over 80 KB; the
per-account operation API is the `session/` module directory), so a text
search returns hundreds of lines where one graph query answers the question:

- "Where does this state machine live / what is this symbol?" —
  `codegraph_search`, or `codegraph_context` for a whole feature area.
- "Who calls this reducer helper, this `Session` method?" — `codegraph_callers`;
  the reverse is `codegraph_callees`.
- "What breaks if I change this signature?" — `codegraph_impact`. Worth running
  before touching anything in `store.rs`, `reducer.rs`, `events.rs` or
  `types.rs`, where one type is read by every layer.
- "Show me these related functions' source at once" — one `codegraph_explore`.

Keep using ripgrep for literal text: TDLib `@type` strings, the `td_api.tl`
schema (which is not indexed), user-facing strings in `tg-summary`, log lines,
and GTK action names such as `win.chat-list`. The index trails a file write by
roughly half a second, so do not re-query it in the same turn as an edit.

## Architecture

Four crates, layered so the domain is testable headlessly:

```
td-client   tdjson FFI: one OS receive thread, @extra request correlation
tg-core     sessions, store/reducer, history & composer state machines (no GTK)
tg-summary  every user-facing string: narration, previews, durations, sizes
tg-gtk      the only crate that knows GTK exists
```

**The update pipeline (ADR-2/3).** TDLib updates land on the receive thread and
are forwarded to one **reducer task per session** (`tg-core/src/reducer.rs`).
The reducer is the *sole writer* of `Store`; it applies an update, then publishes
a **semantic event** (`ChatListChanged`, `HistoryChanged`, `ChatUpdated`, a
file-id-filtered `FileUpdated`, call events, or notification identifiers) over
a filtered lossless mpsc. Events carry ids, not payloads — consumers re-read
the store. This ordering ("cache consistent before events fire") is
load-bearing; do not publish before writing.

Consequences worth knowing before you touch it:

- Subscribers subscribe **before** the initial snapshot load, so nothing is lost
  in the gap (`chat_list.rs`, `chat_view.rs` both do this).
- `Store` writes go through `StoreWriter`, which only the reducer owns. The one
  documented exception is `have_full`, set by the `loadChats` 404 observer.
- Live-update and loaded-history message payloads are cached (bounded, 2048)
  so consumers can re-read without a TDLib round trip and `updatePoll` can map
  a poll id back to visible message ids; misses fall back to `getMessage`.

**Shutdown follows the reverse ownership order.** `GApplication::shutdown`
first closes every account and waits for TDLib's
`authorizationStateClosed`, then joins the process-wide `td_receive` thread,
then drops and joins the tg-core Tokio runtime. Do not turn any of these back
into detached process-global threads: C/C++ process destructors begin after
`main` returns and are not safe to race against live TDLib schedulers. Native
call workers are joined on `Engine`/`GroupEngine` drop for the same reason;
their userdata must outlive `ntg_destroy` and no longer.

**Pure decision layers.** Logic that would otherwise hide in widget callbacks
lives in `tg-core` as pure, tested functions. When adding UI behavior, check
whether the decision belongs here instead:

- `interaction.rs` — the Escape ladder (`resolve_escape`), an ordered unwind:
  dialog → recording → search → selection → composer header → jump-back →
  composer → close. A chat with no message box skips the composer rung.
- `actions.rs` — what the message context menu offers, gated entirely on TDLib's
  `messageProperties`. Also defines the keyboard accelerators, so menu and
  shortcuts cannot drift.
- `selection.rs`, `search.rs`, `loader.rs`, `history.rs`, `composer.rs` — same
  idea for multi-select, search sectioning, pagination single-flight, the
  history window (separators, 900 s sender grouping, unread divider), and the
  entity-preserving UTF-16 text split.

- `permissions.rs` — may this user post here (`send_rights`), ported from
  Unigram's `CanSendBasicMessages`. A chat that refuses messages gets no
  message box at all; the reason sentence lives in `tg-summary`.
- `waveform.rs` — Telegram's 5-bit voice-note waveform, plus the base64 TDLib
  wants for a `bytes` field.

**Accounts.** Up to `tg_core::accounts::MAX_ACCOUNTS` (4, Unigram's cap; TDLib
itself has none) live side by side. `tg-core/src/accounts.rs` is the registry —
`accounts.json` plus the numbered database directories it reconciles against,
with the rule that an unknown directory is *adopted*, never deleted.
`tg-gtk/src/accounts.rs` owns one `Session` per account: all of them start at
launch and stay connected, only the account on screen is `online`.

`app.rs` is now a shell over one **surface per account**. Every widget below it
is built against one `Arc<Session>`. A `gtk::Stack` keeps every cached surface
parented and switches its visible child; never remove a realized surface with
the intent to reattach it, because GTK will try to assign that accessibility
tree's roles again. The inactive stack children stay out of the accessibility
tree. Two rules fall out of that and are easy to break:

- Anything per-account binds to the surface root, not the window: Escape,
  Ctrl+1/2, Ctrl+F and the `nav.*` places actions. A window-level controller
  owned by a hidden account keeps firing, and a second account's
  `win.chat-list` would overwrite the first's. Only `win.switch-account`,
  `win.add-account`, `app.open-notification`, close and activation are global.
- A background account must not speak or take focus, so the sign-in,
  connection-state and chat-list-populated handlers gate on
  `widget.is_mapped()`. Root presence is insufficient because every cached
  account surface remains rooted in the stack.

The navigation menu is a plain `gtk::Button` driving its own
`gtk::PopoverMenu`, never a `gtk::MenuButton`: that widget publishes two
nested accessible nodes — an outer expandable `button` wrapping the
`toggle button` that takes focus — so it says its name twice and reports an
expanded state on a node nobody lands on, which a screen reader reads as a
stray "collapsed" on entries that expand nothing. `menu.rs` builds every other
menu here the same way.

The navigation menu carries the account radio group and **Add Account**. Signing
out of one account removes it and switches away; signing out of the last one
empties the slot and starts a fresh client so the sign-in screen works without
restarting. The sign-in screen of an account being added gets a Cancel that
names where it returns to — it replaces the whole shell, so without it the user
is trapped.

**A closed TDLib client is not a signed-out account.** TDLib reports
`authorizationStateClosed` for a log-out, for a client this app is retiring,
and for every client at shutdown — and the registry reacts to a sign-out by
*deleting that account's database directory*. So the decision goes through
`tg_core::accounts::closed_is_sign_out`, which needs positive evidence: the
sticky `logged_out` flag the reducer sets on `authorizationStateLoggingOut`
(sticky, and set by the reducer, because the `watch` channel that publishes
auth state keeps only the latest value). Treating every `Closed` as a sign-out
is what deleted second accounts on quit. `Registry::add` creates the database
directory too, so a slot added and abandoned before its client starts is not
dropped by `reconcile`.

**Split view** puts the conversation in a window of its own
(`tg_core::interaction::ConversationHost`, preference `split_view`, Settings >
Appearance). It is a keyboard decision: a separate window is the only container
GTK offers that Tab cannot leave, so the conversation's own controls are all
focus can reach until Escape closes it and returns to the chat list. The rules
that fall out, all in `app.rs`:

- The widget moves **only when the preference changes**, never per chat.
- Escape and Ctrl+F are bound on both hosts; a controller on the account
  surface never sees a key pressed in another window.
- Tab neighbours outside the conversation are dropped in split view, so GTK
  cycles inside the window rather than grabbing focus in a window the user
  cannot see.
- `chat_view::view_window` resolves the window from the widget tree, not from
  the shell window the view was built against — focus tests, dialog parents
  and "is the user here" all depend on it.
- It is not an `ApplicationWindow`: such a window keeps the application alive
  until destroyed, and this one is only hidden.
- `Announcer::add_root` makes announcements come from the active toplevel;
  the call windows register the same way.

**A call is a window, not a mode.** The call window is never modal, so
messaging during a call is ordinary use. Escape there returns to Lingram
(bubble phase, so an open combobox or participant menu still owns Escape) and
says the call continues; Ctrl+Shift+C returns to the call. While an incoming
call rings, Answer (Ctrl+Shift+A) and Decline (Ctrl+Shift+D) work from the
main, conversation or call window — `tg_core::call::awaits_answer` is the
exact gate, because Ctrl+Shift+A is Attach the rest of the time and the call's
window-level capture handler would otherwise take it away. While either
coordinator holds a call, `tg_core::call::call_controls` removes the header's
voice and video controls — hidden, not disabled, so they cost no tab stop.

It is also deliberately **not** `transient_for` the main window. A transient
window is a dialog of its parent to the window manager: kept above it and left
out of Alt+Tab. That made the call window unreachable except through
Ctrl+Shift+C and impossible to get out from under. As an ordinary top-level of
the application it is reached and left like any other window, and Ctrl+Shift+C
is the convenience it was meant to be.

**Authentication.** `WaitPhoneNumber` always renders the phone-number page;
QR is a secondary button there, never the initial/default mode. QR links update
the same drawn code in place and remain available in a read-only copyable
field. Email address/code states and two-step-password recovery are real pages
driven only by TDLib authorization state. Recovery codes and passwords are
wrapped in `Zeroizing` values, errors stay inline and are announced urgently,
and registration passes the current `disable_notification` field required by
the TDLib schema.

**Desktop notifications.** The reducer mirrors TDLib notification groups and
items in `Store`; `tg-gtk/src/notifications.rs` is only the GIO renderer.
`updateActiveNotifications` becomes `NotificationsSynchronized`, never a run
of new-message alerts, so startup/reconnect snapshots are suppressed. Per-item
updates are de-duplicated by `(group_id, id)`, removed ids withdraw the desktop
notification, stale items are cleared through TDLib, and activation carries
account/chat/message ids. The active visible chat is suppressed; background
accounts are not. Secret and preview-disabled notifications use generic text.

**Keyboard shortcuts are a table, not key constants.** Every changeable
shortcut is a `tg_core::shortcuts::Command` with a default `Chord`; the user's
changes are `AppSettings::shortcuts` (only the differences, keyed by the
command's stable id), resolved into a `Keymap` that `Prefs::keymap` caches.
A handler turns its key press into a chord with `keymap::chord_of` — through
`gdk_key_event_get_match`, so capture and match read the same physical chord
the same way — and asks the keymap *at the moment of the key*, so a change
needs no rebuilding. Four rules:

- **Nothing names a changeable key but `tg-summary`, from the keymap.** The
  history's description, the record, attach and emoji buttons, the call
  buttons, the comments hint, the failed-send footer, the menu accelerators
  (`MessageAction::accelerator`) and the "call still running" announcement
  are all built from it, and the conversation rewrites its descriptions on
  every preference change (`chat_view::describe_shortcuts`).
- **A key that would break typing or moving is refused**
  (`shortcuts::accepts`): modifiers alone, Space, Backspace, Tab, Escape,
  Insert, the Menu key and Shift+F10 everywhere; anywhere a text field may
  have focus, anything without Control or Alt (a function key excepted),
  the caret keys, Enter, Delete and a text field's own Control keys. The
  history is a list, so plain keys are allowed there.
- **A key that is taken is taken, and said.** Unigram's rule
  (`ShortcutsService.Update`): assigning moves the chord and leaves its
  holder with none (`Overrides::assign` returns who lost it). "Taken" means
  the same *layer* within reach — everything in the main window is one
  place, because the handlers nest and a window-level capture sees a key
  first. Call commands are their own layer: they may share a chord with an
  everyday one, and win while there is a call.
- **The editor is a window, because it is a mode**
  (`settings/shortcuts.rs`): every key is its own, including Tab and Enter;
  its buttons are for the pointer and never take focus. The state machine is
  `shortcuts::Capture` — a refused key is ignored in silence, a chord is said
  once (`Class::Navigation`), Enter confirms it or, with nothing held,
  restores the default, Escape cancels. The prompt waits for the window to
  become active, or it is spoken over and lost under the window's arrival.

**Settings** split by ownership: `tg-core/src/settings.rs` is *this client's*
preferences (persisted JSON, `~/.local/share/lingram/settings.json`);
`tg-core/src/account.rs` is *server* state TDLib owns. Account values are read
back from TDLib every time a category is opened and written straight through —
never cached and assumed, because another device can change them.
`tg-gtk/src/prefs.rs` broadcasts local preference changes so they apply live.

The Settings tab is an `adw::NavigationView`: a list of eleven category rows,
each pushing its own page. `settings::Category` owns both the row and the
page; `settings::on_open` registers the reload that runs on every visit. The
shell gives the Settings tab first refusal on Escape (`Settings::go_back`),
because otherwise Escape there would reach the chat-surface ladder and close a
conversation on the other tab. Keyboard shortcuts is a category of categories:
its shortcut lists are pages pushed onto the same view, so Escape pops one
level at a time and lands back on the row the page was opened from.

The Chats tab's `adw::NavigationSplitView` starts with no content page. The
conversation `NavigationPage` is attached only when a chat is opened and is
detached again on close, so an idle chat list does not expose a placeholder
history, composer, or recorder in AT-SPI. Its navigation menu resolves Saved
Messages through `getMe` + `createPrivateChat` and waits for the reducer's
preceding `updateNewChat` before opening the returned id.

The same navigation menu switches the ordered chat-list controller between
Main and Archive. Chat-row context actions are pure decisions in
`tg-core::actions`; their mutations go through TDLib (`addChatToList`,
`toggleChatIsPinned`, `setChatNotificationSettings`, the read-counter requests,
and the type-specific delete/leave flow). Reactions are likewise dynamic:
`getMessageAvailableReactions` supplies the picker, add/remove requests toggle
the choice, and `updateMessageInteractionInfo` refreshes the cached message.

**Chat information is tabbed** (`tg-gtk/src/chat_profile.rs`), and which tabs
exist is `tg_core::profile::profile_tabs`: Information always, Members only
where the chat has members *and* the server will list them
(`supergroupFullInfo.can_get_members` — a basic group's arrive inside its full
info), Media everywhere. A tab that could only say "not available" is a tab
stop for nothing.

Unigram gives each media kind its own tab and hides the empty ones, so its tab
list changes shape; here there is one Media tab with a filter chooser, so the
list is stable and the kind is a value. There is no TDLib request for shared
media in either client — it is `searchChatMessages` with an empty query and a
`SearchMessagesFilter` (`Session::chat_media`). The chooser is a `DropDown`,
which changes value as the arrows pass through it, so each load is
generation-stamped: a slow answer for a filter the user has left must not
overwrite the one on screen.

Rows that carry an identifier — username, phone, invite link, bio — copy it on
Enter and say "press Enter to copy" in their own name
(`tg_summary::ProfileRow::copy`); rows that are facts are `activatable(false)`,
because a row that silently does nothing on Enter is worse than one plainly
inert.

**Channel comments are a scoped conversation.** A post's
`messageInteractionInfo.reply_info` supplies *Leave a comment* or its live
count, but it is not permission to open them: TDLib sends it whenever the
channel has a linked discussion group, and the post may still refuse comments
or the group may be unreachable. `messageProperties.can_get_message_thread`
settles it, so every entry point asks for the properties first and says
"Comments are not allowed on this post" rather than opening an empty
discussion the user cannot post in. Once allowed, activating it calls
`getMessageThread`, whose `chat_id` is the linked discussion group, then
reuses the ordinary chat controller with a `messageTopicThread` scope. That scope must accompany history, search, reads,
drafts and every send kind; omitting it sends or searches the whole group.
The controller subscribes to both the source channel (for count/deletion) and
linked group (for replies), and Escape reopens and focuses the exact post.
Unigram's membership exception is load-bearing: a left member may still
comment when `join_to_send_messages` is false; otherwise a real Join/Request
button replaces the composer.

**Attach** (`tg-gtk/src/attach.rs`) sends a photo, sends a file, or composes a
poll. What the menu offers is `tg_core::actions::attach_menu` over
`tg_core::permissions::attach_rights`, so the menu, the Ctrl+Shift+A shortcut
and the button's own visibility cannot disagree — a chat that allows none of
the three has no button and therefore no tab stop. Ctrl+Shift+A is bound on the
conversation root, which exists only while a chat is open, so it is inert on
the chat list without checking anything. Tab order is fixed: history (or the
optional reaction list) → Attach when allowed → Emoji → message box → record
button. Shift+Tab from the message box therefore lands on Emoji first; the
reverse hops skip Attach where it is unavailable. Ctrl+Shift+E opens the same
picker as the button; Ctrl+Left/Right wraps its eight Unigram categories and
announces the category reached. Escape leaves the picker for the **message
box**, not the button it hangs off (`tg_core::interaction::emoji_picker_return`):
the picker exists to put emoji into a message, so that is where the user is
going next whichever way they opened it. The poll dialog disables Create until
`tg_core::poll::PollDraft::validate` passes and names the earliest problem in a
`Status` label — TDLib's own rejection would arrive after the dialog closed.
File picking is `gtk::FileDialog`, the desktop's own accessible chooser; it
cannot carry extra fields, so the caption is a second dialog, the split
Unigram makes between the picker and `SendFilesPopup`. Photo and File open
the same chooser and differ only in content type (`inputMessagePhoto`
compresses and renders inline, `inputMessageDocument` keeps the bytes); the
send dialog lets that choice be changed with a "Send as file" switch, shown
only where the chat permits both modes.

Received `messagePoll` content is also typed. Enter on its message opens
`tg-gtk/src/poll.rs`: one arrow-navigable option list with construction-time
radio/check-box roles, checked states, results when available, and Vote/Close
as the next tab stops. `updatePoll` refreshes every cached message carrying the
poll id, and `setPollAnswer` receives 0-based option positions as required by
TDLib.

**Bots.** Three pure layers, one surface. `tg-core/src/links.rs` pulls the
activatable entities out of a message's text (UTF-16 offsets — a bot's "Click
here" carries its address only in the entity). `tg-core/src/commands.rs` is
the `/` completion state machine: where a slash starts a command, which
commands still match, and what the text becomes when one is accepted.
`tg-core/src/mentions.rs` does the same for `@`; `Session::mention_candidates`
uses Unigram's scope exactly: `searchChatMembers` with
`chatMembersFilterMention` in basic groups and non-channel supergroups, recent
guest bots in every non-secret chat, and no subscriber search in channels.
Users without a matching username are inserted with a real
`textEntityTypeMentionName`; GTK text tags keep its UTF-16 entity span attached
through ordinary edits, and `Composer` keeps the entities through drafts.
`types.rs` models `ReplyMarkup`, flattening the button grid because a screen
reader reads one list, not a layout.

Two rules the menu case forces, both learned the hard way. **The markup is
re-read from the history window at press time**, never taken from the copy on
screen: a menu bot answers by editing its own message, which replaces every
callback payload, and pressing a stale one is what Telegram rejects as
`DATA_INVALID` (TDLib groups that with `MESSAGE_ID_INVALID` and re-fetches the
message — that is how you tell it apart from a malformed payload). And **a menu
that changes under the user is rebuilt in place and announced**, because focus
does not move, so nothing in GTK or AT-SPI marks the change and the screen
reader keeps reading the old buttons.

The chat surface exposes a message's buttons *and* links as **one** Tab-reached
region, built exactly like the reaction region (`prepare_focused_bot_items`
returns `None` to skip the rung). Rows carry real roles — `Button` for menu
buttons, `Link` for links — so the role says which it is and keeps its keyboard
promise; the label must not repeat it. Menu buttons come first: they are what a
bot's message is *for*.

`inlineKeyboardButtonTypeBuy` is a real checkout action, not a callback with
an empty payload. `tg-core::payment` parses the form returned by
`getPaymentForm(inputInvoiceMessage)`, validates order/card fields and owns the
Stripe/SmartGlocal tokenization boundary. Card number and security code are
`Zeroizing<String>` values, never logged and never sent to TDLib;
`sendPaymentForm` receives only provider credentials. `tg-gtk::payment` keeps
each checkout step keyboard complete, exposes changing validation text as a
`Status`, connects shipping `DropDown` controls to persistent external labels,
and gives the final review a Cancel default. A `paymentProviderOther` URL is
not launched in a normal browser: its `payment_form_submit` event requires an
embedded WebKit view, and pretending an external browser can return that token
would strand the transaction.

The shared `/` and `@` completion popover is built with `autohide(false)`, so **focus stays in
the message box** and the user can keep typing. That has a consequence worth
remembering beyond this feature: **a list driven from a widget that keeps focus
is silent unless the app speaks it.** Orca does not follow the composer's
`ActiveDescendant` relation here (tried first, confirmed silent), so every
selection change is announced through `Class::Navigation` — the announcer class
that is deliberately exempt from rate limiting, de-duplication and the
verbosity tier, because each of those would drop an item the user was arrowing
onto. The completion binds only Up, Down and Tab, and only while showing —
Enter still sends. It is its own Escape rung above `CloseChat`, or the first
Escape after typing `/` or `@` would close the conversation.

**Secret chats.** `use_secret_chats` has always been on in
`setTdlibParameters`; what the feature adds is everything around it. TDLib
keeps a secret chat *beside* the chat: `chatTypeSecret` carries a
`secret_chat_id`, and the state, layer and key hash arrive only through
`updateSecretChat`. So `ChatKind::Secret` carries that id, `Store` holds a
`secret_chats` map, and the reducer resolves the id back to a chat before
publishing — every consumer keys off the chat id, `updateSecretChat` names
neither.

Three rules fall out of the state machine, and all three are the difference
between a working secret chat and one that lies to the user:

- **Only `SecretChatState::Ready` can carry a message.** `Store::send_rights`
  checks the secret state *before* chat permissions and returns
  `SecretChatPending` / `SecretChatClosed`, so the composer, Attach and
  record button are simply absent until the other device accepts — the same
  path a read-only channel takes. An unknown state is treated as not ready.
- **The state is the row preview and the header status.** A secret row never
  speaks message content, so `tg_summary::secret_chat_state_label` fills that
  slot instead; the header uses the same function with an empty name, because
  the title is read immediately before it.
- **The key is text.** `encryption_key_text` groups the fingerprint four
  bytes at a time so it can be compared by ear; Unigram's identicon is
  deliberately not ported.

The auto-delete timer is **not** a secret-chat feature, only a finer-grained
one there. `permissions::can_change_auto_delete` decides where the control
exists (anyone in a one-to-one chat that is not Saved Messages, only an admin
in a group or channel), and turning an existing timer off is the "Off" entry
of the same list. `self_destruct_options_for` inserts the chat's current value
when another device set one this list does not contain — otherwise the
drop-down would say "Off" while messages were still being deleted.

**Blocking is per sender, answered on the chat.** TDLib takes a
`MessageSender` in `setMessageSenderBlockList` and reports the result back as
`chat.block_list` and `updateChatBlockList`, so `ChatKind::peer_user_id`
resolves the person (a secret chat blocks the *user* behind it, as Unigram's
`ToggleIsBlocked` does) while every surface keys off the chat it already
holds. `tg_core::block::can_block` gates the entry points — a private or
secret chat with someone other than yourself, so a group row offers nothing —
and `blocks_messaging` insists on `blockListMain`: a stories block is a
different list and must not take the message box away.

Two rules follow. **A blocked chat has no message box**: `Store::send_rights`
answers `SendRestriction::Blocked` before it looks at chat permissions, the
same path a read-only channel takes, and the conversation puts an Unblock
where the composer was — that button is `composer_widget`'s answer while it
is visible, or Tab out of the history would land on nothing. And **both
directions ask first** (`tg_summary::block_confirmation_*`), because blocking
and unblocking each change what another person may do to this account and
neither is visible anywhere else afterwards. Settings > Privacy keeps the
list of everyone blocked, which is where an unblock without a chat happens.

**Three traps that make a request look right and do nothing.** All three cost
a review round; invariants 74-76.

- **TDLib sends `int64` as a JSON string.** `as_i64()` returns `None` and the
  value becomes 0 — a wrong sort for an ordering key, a broken cursor for an
  id. Use `types::parse_int64`.
- **An optional object whose absence means "all" must be absent.**
  `getChatEventLog.filters` is null for every event type; an all-false
  `chatEventLogFilters` asks for *none* and the log comes back empty.
- **Every whole-object write replaces the object.** `setChatPermissions`,
  `setChatMemberStatus` and `setForumTopicNotificationSettings` all do. Read
  the current object back and change the fields you mean —
  `set_forum_topic_muted` edits the JSON it just fetched rather than modelling
  sixteen fields it never reads. The same family: a promotion must be
  intersected with the *actor's* own rights (TDLib rejects a superset outright,
  and a disabled-but-ticked check box is still sent), and a restriction must
  round-trip `is_member` and its expiry or it adds people back and turns
  temporary bans permanent.

**A reloading list invalidates what is in flight before it checks whether it
is busy.** Bumping the generation after an early return on `loading` leaves the
old request current, and its answer repopulates a list the user has left. The
generation moves first, and a load asked for mid-flight is remembered and
started when the one in the air lands. The topic list, the member list and the
event log all follow this.

**The history knows it has caught up only by reaching the chat's newest
message.** The initial load anchors at the read marker and asks for half a
page either side, so "the slice holds something newer than the marker" is true
of a window that stops seventy-five messages short — and believing it latched
`newest_loaded`, after which `begin_newer` refused every page and a hundred-
unread chat stopped advancing after twenty-five. `loader::reached_present`
compares against the scope's own newest message instead (Unigram's
`IsEndReached`), re-read at each use through
`chat_view::scope_last_message_id` because it moves. Two rules ride on it: a
page that extended nothing is TDLib's documented short answer and is
*repeated* rather than believed — nothing else would ask, since pagination is
driven by the scroll adjustment and a page that added no rows moved nothing —
and the newest edge must still settle in the end, because `newest_loaded`
gates live insertion too. The oldest edge does not latch that way; it gates
requests only. Paging then reaches the 200-row cap, where `trim` drops a row
from the far end for each row added, so `ScrollAnchor` corrects the offset by
how far an already-shown row moved rather than by the adjustment's `upper`,
which describes growth alone.

**A forum is a scope, not a second kind of conversation.** TDLib models a
forum's topics as a `MessageTopic` on almost every request the conversation
already makes — history, drafts, search, reads and every send kind — which is
the seam channel comments built. So `MessageTopic::Forum` sits beside
`MessageTopic::Thread` and nothing forks: **a request that drops the scope acts
on the whole forum**. `tg-core/src/topics.rs` is the pure layer,
`tg-core/src/session/topics.rs` the boundary, `tg-gtk/src/topics.rs` the list.

Three routing details are silent when wrong: `getForumTopicHistory` (not
`getMessageThreadHistory` — the ids are different kinds of thing, so
`MessageTopic::thread_id` is an `Option`), `messageSourceForumTopicHistory` in
`viewMessages`, and `chat.view_as_topics` kept apart from
`supergroup.is_forum`, because a forum can be read as one flat history and that
is the reader's choice.

Four rules, all invariant 73. **The topic list is a rung**, a page in the split
view's content slot, so Escape unwinds conversation → topic list → chat list;
it is bound on the list, not the window, so this surface's own dialogs still
own it. **The topic scope is kept beside the discussion scope**, never folded
into it — a topic's composer says "Message", it has no source post, and its
membership is the chat's own. **`Store` does not mirror topics**: the reducer
is its only writer, so both forum updates become one id-only `TopicUpdated` and
the list re-reads that row and patches it in place; a topic it has never seen
means one was created, and it reloads rather than guessing TDLib's order. And
**the General topic is not an ordinary topic** — never deleted, never renamed,
the only one that can be hidden, and hiding it is a request taking no topic id
— while a topic's *creator* may edit and close their own topic without
`can_manage_topics`, which the schema states on both requests.

**Moderating a group is three layers, like everything else.**
`tg-core/src/moderation.rs` is the pure one: `member_menu` over three
predicates ported from Unigram's `MemberPromote_Loaded` /
`MemberRestrict_Loaded` / `MemberRemove_Loaded`, `applicable_rights` (a basic
group answers *none* — the schema says its administrators hold all applicable
rights), `promotion_status`, `restriction_status`, `can_transfer_ownership` and
`delete_extras`. `tg-core/src/session/moderation.rs` is the TDLib boundary;
`tg-gtk/src/members.rs` is the profile's Members tab, `member_edit.rs` the two
editors, `event_log.rs` the recent actions.

The load-bearing rule is invariant 70: **`setChatMemberStatus` replaces the
whole status**, exactly as `setChatPermissions` replaces the whole permissions
object, so `ChatMemberStatus` models every one of TDLib's seventeen
administrator rights and both expiry dates. A right read but not written back
is revoked, and the only symptom is a moderator who quietly cannot work any
more. Three consequences: an inapplicable right is written `false` rather than
carried over, an administrator left holding nothing is written as a demotion,
and a restriction that takes nothing away collapses back to an ordinary member.
Ownership goes only to someone who already holds every right, and
`canTransferOwnership` is asked *before* the password — two of its three
refusals are "come back later".

Both editors **re-read the member's status from the server before building the
window**, never from the row on screen: `can_be_edited` and the rights decide
what the page may offer, the same rule the delete dialog follows for
`can_be_deleted_for_all_users`.

The Members tab is one list with a chooser rather than Unigram's four pages,
the same decision the Media tab made and generation-stamped for the same
reason. Restricted and Removed are absent without `can_restrict_members`,
because TDLib refuses those filters outright.

**Recent actions** (invariant 71) is read by arrowing down it, so one row is
one sentence from `tg_summary::chat_event_sentence`. `ChatEventAction` is a
deliberate narrowing of TDLib's fifty-three variants — each keeps what its
sentence says, the message-carrying ones keep their `Message`, and an
unmodelled action still produces a line rather than a gap. It pages by event
id, not offset, and signals the end by returning nothing. A promotion or
restriction is named by its *direction*, never as two lists of rights. The one
actionable line is a message the anti-spam filter deleted, which is the sole
entry point for `reportSupergroupAntiSpamFalsePositive`.

**The delete dialog carries the moderator's three extras** (invariant 72) —
sweep, remove, report as spam — because they are what somebody clearing spam
wants in the same breath. All three need a supergroup and somebody else's
messages; reporting is not a moderator's privilege, and is gated per message on
`can_report_supergroup_spam`. Each is its own request, so the announcement is
built from what succeeded, and a partial result is `Urgent`.

**Reporting is a walk the server owns.** `reportChat` is not one request:
the first carries no option, and TDLib answers with what it still needs — a
choice from a list *it* supplies, a comment, or a selection of messages — and
the same request repeats until `reportChatResultOk`. So `tg-core/src/report.rs`
models the walk (`ReportFlow`), never a fixed list of reasons, the way the
message menu never hardcodes `messageProperties`. Entry points are TDLib's own
flags: `chat.can_be_reported` for the chat row, the profile button and the
conversation, plus `messageProperties.can_report_chat` for a message; a
selection needs every message to qualify, which `combined_properties` already
produces by intersecting the flag.

Three rules, all invariant 69. **The first question is asked before any window
exists** — Unigram keeps its popup collapsed until the answer needs the user,
and a window opened and closed under a screen reader is a whole context switch
announced for nothing. **Back is history, not a request**, or the moderators
receive two reports. And **`reportChatResultMessagesRequired` leaves the
dialog and comes back**: the half-finished walk is parked in `chat_view`'s
`pending_report`, selection mode opens, and reporting the selection resumes
that walk rather than starting over.

Deleting a chat asks the same question Unigram asks: **"Also delete for
{name}"**, a real check box in the dialog, offered only where TDLib honours a
revoke (`permissions::delete_offers_revoke`: a private chat, another person,
`can_be_deleted_for_all_users`). The chat is re-fetched before the dialog is
built, because that flag decides whether the question is asked at all.

Entry point is the private chat row's context menu, gated by
`tg_core::secret::can_start_secret_chat` (not oneself, not a bot, not a
deleted account) and confirmed first, as Unigram confirms it. The timer list
is Unigram's `ChatTtlPopup` verbatim — every second up to fifteen, then 30 s,
a minute, an hour, a day, a week — and `chat_list::connect_open` stores its
handler rather than binding `row-activated`, because a chat that was just
created has no row to activate.

**New members come from conversations, not the address book.** An account with
no contacts still has people it talks to, so `Session::member_candidates`
merges the users behind the loaded private chats with `getContacts` and
`tg_core::people::member_candidates` orders them: conversations first, then
contacts without one, never yourself or a deleted account, each person once.
Bots stay (Telegram allows adding them); groups and channels never appear,
because a chat cannot be a member of a chat.

**Creating and editing a group or channel** is three layers, like everything
else here. `tg-core/src/chat_admin.rs` is the pure one: `edit_sections`
decides what the surface may show (Unigram's `CanChangeInfo` /
`CanInviteUsers` / `CanRestrictMembers`, plus the creator-only rows),
`username_problem` is Unigram's `IsValidUsername` verbatim, and `plan` turns a
draft into the ordered list of TDLib writes. `tg-core/src/session/chat_admin.rs`
is the TDLib boundary; `tg-gtk/src/chat_create.rs` and
`tg-gtk/src/chat_edit.rs` are the windows. New Group and New Channel are in the
navigation menu (`nav.new-group`, `nav.new-channel`, per surface like the other
places actions); editing is reached from the chat profile's Edit button, gated
on `ChatProfile::can_edit` so it never opens a page of nothing.

Four rules fall out and are easy to break:

- **A section the user may not change is absent, not disabled.** Same reason as
  everywhere else: an unreachable control still costs a tab stop.
- **A basic group has to become a supergroup before it can hold a public link
  or a history-visibility choice**, and `upgradeBasicGroupChatToSupergroupChat`
  returns a *different* chat — `apply_chat_edit` hands back the id the next
  change must use.
- **`setChatPermissions` replaces the whole object**, which is why
  `ChatPermissions` models every TDLib field rather than the five that
  "may I post here" needs. A field this client did not read back would be
  reset to false the first time anything else changed.
- **A public link is refused before the window closes.** `checkChatUsername` is
  debounced and generation-stamped (a slow answer for a prefix must not
  overwrite the answer for what is on screen), and Save will not run while the
  last answer is not "available" for the link in the box.
- **"Public" is `usernames.active_usernames`, not `editable_username`.**
  Unigram's `HasActiveUsername` reads the first; the two disagree on a
  disabled name and on a collectible one, and `edit_sections` gates the
  history row and the invite link on it. Clearing the editable link while
  another active one remains does not make the chat private, and the type page
  says so instead of implying otherwise.

Two failure modes the surface has to survive, both about the upgrade:
`on_chat_replaced` moves the profile and the conversation to the id TDLib
returned, because the old chat is deactivated the moment it succeeds; and a
partial save re-reads `chat_edit_state` before offering Save again, or the
retry plans a second upgrade against the already-upgraded chat and never
reaches the write the user came back to fix.

**Calls, three things worth knowing.** The device choosers are
`gtk::MenuButton`s over a stateful radio `GMenu` (`calls::device_choice`), not
combo boxes: a `GtkDropDown` changes its value as the arrows move through it,
so reaching the fourth device really switches the microphone three times —
during a call. Settings keeps its drop-downs, where changing the value *is* the
answer. `callStateReady.emojis` is surfaced as a button whose label is the four
emoji, announced once and copyable, because Telegram's man-in-the-middle check
is worthless unheard. And a private call reports the *other* side's mute and
camera state: NTgCalls turns the peer's tgcalls media-state message into
`ntg_on_remote_source_change`, which becomes `NativeEvent::RemoteMedia`. A
group call deliberately uses TDLib's participant updates instead — the engine
knows only synchronization sources, TDLib knows names — and Ctrl+M there mutes
or unmutes the participant under the cursor (`group_call::mute_shortcut`, so
the key and the participant menu cannot disagree), while Ctrl+Shift+M stays
your own microphone in both call windows.

**A mid-call control is reported, never fatal, and the engine says what the
microphone is doing.** Both rules come from tgcalls (`~/git/tgcalls`), which
swallows the engine's error for mid-call operations and reads its own
`media_state()` rather than trusting the request. So `apply_media_control` in
`call_native.rs` runs the request, reads `ntg_get_state` back, and publishes
`NativeEvent::MediaApplied` carrying the *engine's* answer; anything that fails
mid-call publishes `NativeEvent::ControlFailed` and the call keeps going. Only
setup and the connection-state callback end a call — before this, a headset
unplugged mid-call dropped the conversation, because `Command::Devices`
propagated with `?`.

**Success and failure are decided by that read-back, not by the return code.** A
request that reports success can leave the microphone live, and one that reports
failure may have taken effect anyway, so deciding from the return code would
announce a failure and then the very state it failed to reach. The return code
decides only where the engine cannot be asked: no `ntg_get_state`, or a request
naming nothing it describes — a device swap, since it reports mute and camera,
not which microphone is open.

The consequence for the surface is the important half: **the mute button, the
camera button, their announcements and the server write all wait for
`MediaApplied`.** These are the controls whose state cannot be checked by ear,
so flipping a label on the request is how a user ends up transmitting while
being told they are not — worst in the forced administrator mute, which
announces "Muted by an administrator" urgently. Where nothing can establish the
outcome and the request failed, nothing is published and the surface keeps what
it had. `MediaApplied` carries only the fields the request named, so a mute
cannot flip a camera label nobody touched.

`ntg_get_state` and `ntg_get_version` load through `optional_symbol`, so an
older library still starts a call and only loses the feature; Settings > Calls
reports the version it found. **TgCalls the Rust crate is not an alternative
backend** — it depends on `ntgcalls` and signals over MTProto through
`ferogram`, which is the layer TDLib owns here. What it does and does not offer
this client is invariant 66 in `IMPLEMENTATION_STATUS.md`.

**Conversation header status** comes from TDLib-owned state in the store:
`UserPresence`, group member counts, `updateChatOnlineMemberCount`, and the
per-sender `updateChatAction` map. `tg-summary::conversation_header_status` is
the single source for both the visible subtitle and the title button's full
accessible name. Actions replace ordinary presence/counts as in Unigram; they
do not produce live announcements, matching the project's typing policy.
Ctrl+F opens the same in-chat search surface as the header button whenever a
conversation is open; Ctrl+K remains global chat/public-username search.

**Audio devices are the application's, not the call's** (`tg-gtk/src/audio.rs`).
Settings > Audio holds one microphone and one speaker, and every path that
plays or records resolves them: calls through NTgCalls, voice-message playback
and recording and the cues by building the GStreamer element themselves,
libmpv music/video through its `pulse/` or `alsa/` device name, and only the
`GtkMediaFile` video fallback through the sound server. What is stored is the
platform id (a PulseAudio node name, or an ALSA PCM without a sound server)
rather than any one library's descriptor — it is the common source from which
each backend's descriptor is derived, and `DevicePreference` migrates the
older call-only files by reading that id back out of NTgCalls' JSON. Three
consequences worth knowing:

- The device list comes from a live `gst::DeviceMonitor` with
  `set_show_all_devices(true)`, because PipeWire's provider *hides* the
  PulseAudio and ALSA ones and identifies devices by a boot-local object
  serial, which cannot be persisted. `preferred_backend` then keeps the
  PulseAudio view, or ALSA where there is no server, and drops monitor
  sources.
- A device that is remembered but unplugged stays in the drop-down as "not
  connected" and playback silently falls back to the system default; dropping
  it would redraw the user's choice as "System default" with nothing to
  recognise when the headset comes back.
- `gtk::MediaFile` (the GStreamer video fallback) exposes no device property
  and libpulse reads no `PULSE_SINK`, so its stream is moved afterwards with
  `pactl move-sink-input`, restricted to this process's own sink-inputs.
  Anything else on the machine — including the screen reader — is never
  touched.

**libmpv reads `LC_NUMERIC` every time it creates a player, and GTK moves it.**
`mpv_create` returns null on any non-C numeric locale, and `gtk::init` adopts
the environment's — so `mpv::force_c_numeric_locale` runs immediately before
each `mpv_create`, not once at load. Doing it once is what invariant 41 records
as the subtler bug: a GTK initialised after libmpv was first bound put the
category back, the guard had already fired, and every later player failed
silently onto the GStreamer path for the rest of the session. The common case
is a read — `setlocale(category, NULL)` only queries.

Two rules for the `#[ignore]`d diagnostics, both invariant 68. They take
`process_globals::lock` before touching the default main context, libmpv or
NTgCalls, because the test binary is one process and each of those is one per
process. And nothing may *depend* on the default main context, because
`gtk::init` acquires it and deliberately leaks the acquisition: after any test
initialises GTK, no other thread can take that context again. Player timers go
through `mpv::attach_tick` (thread-default) rather than
`glib::timeout_add_local` (always the process default) for the same reason — a
source left on the default context outlives its player and is later run by a
thread it does not belong to.

**A preference stepped by a held-down key is recorded, not broadcast.**
`Prefs::update` runs every listener, and those are written for a settings
page — reloading the CSS provider, re-setting the colour scheme, rewriting an
accessible description — so routing player volume through it would restyle the
window on every five per cent. `Prefs::record` persists without notifying, and
nothing reads the volume live: `PlayerCore` takes `media_volume` when a player
opens and writes it back when Up or Down changes it, so the level chosen for
one file is the level the next one opens at.

**Media playback** (`tg-gtk/src/{media,mpv}.rs`) is hybrid. Normal music and
video first dynamically load libmpv client API 2.x and render video through a
non-focusable `GtkGLArea`; the application does not link to libmpv and keeps
starting when it is absent. `LINGRAM_MPV_LIB` is the explicit-library escape
hatch. A load or runtime decode/render failure switches the same player to
GStreamer, while a structured `gstreamer-pbutils` discovery result identifies
missing plugins without string-matching backend logs. The final escape hatch
is the system player. Play/pause, position, elapsed time, seeking and the
external-player action are Lingram widgets shared across backends; the render
leaf is Presentation, never a focus target. Both windows take their key map
from one table, `tg_core::playback::playback_command` — Left/Right seek five
seconds, Shift a minute, Control five minutes, Up/Down step the volume,
Control+Shift steps the speed where a speed control exists (audio only) — and
`tg_summary::player_keys` turns the same table into the sentence the position
slider reads out, so the two cannot drift. Volume is the player's own gain,
kept in the window and re-pushed at every backend start so it survives the
libmpv fallback; it never touches the machine's output level, which the
screen reader shares. The controllers capture at the window, so they exempt
the speed drop-down's own popup — a `GtkDropDown` parents its popup to
itself, and arrowing that list has to choose a speed, not a volume.

**Voice messages** (`tg-gtk/src/voice.rs`) run on GStreamer directly, not
`gtk::MediaFile`, because that has no playback rate. `Player` is one stream at
a time (`playbin` + a forced, speech-tuned `scaletempo`, rate applied as a
flushing seek); `playbin3` is deliberately avoided because GStreamer 1.28.4
can abort inside `decodebin3` when voice and short-cue pipelines overlap. The
cues use the same stable backend instead of `GtkMediaFile`. `Recorder` writes
Ogg Opus and collects `level` peaks for the waveform. Two
GStreamer traps are load-bearing: `Bus::add_watch_local` returns a guard whose
`Drop` removes the watch, and a bus that is being watched cannot also be
polled — the recorder drops its watch before waiting for end-of-stream.

**Private calls** keep TDLib signaling in `tg-core` and Linux media integration
in `tg-gtk/src/call_native.rs`. The reducer stores each `updateCall` before a
`CallUpdated` event and appends `updateNewCallSignalingData` to a bounded,
sequenced queue before publishing its id-only invalidation. `calls.rs`
coordinates exactly one active call and owns a separate accessible call
window. NTgCalls is dynamically loaded and runs entirely on its worker thread;
native callbacks copy signaling/video buffers before crossing into Rust and
never touch GTK. A private call shares no screen — that is a group-call
control (`ntg_init_presentation` binds a chat, not a peer).

**Group calls (video chats)** are a call bound to a *chat*, and that shapes
everything. TDLib keeps the binding in `chat.video_chat` and the call itself in
`groupCall` objects that name no chat, so `Store` holds a `group_calls` map and
the reducer resolves the id back to a chat before publishing — the same rule
secret chats follow. `tg-core/src/group_call.rs` is the pure layer:
`entry` decides what the chat's one header control offers (nothing / Start /
Join / Scheduled / Return), `self_mute_state` decides what the mute button
means, and `participant_actions` decides what a participant's menu may
contain. The control's label *is* its accessible name, because the same button
means four different things.

Three rules are load-bearing, all ported from Unigram's `VoipGroupCall.cs`:

- **`need_rejoin` means you are out of the call**, whatever `is_joined` still
  says, so the entry offers Join rather than Return; and losing `is_joined`
  after a successful join means the call was left elsewhere or ended.
- **An administrator's mute must be forced onto the microphone.** It only
  changes server state, so a client that does not act on
  `is_muted_for_all_users && !can_unmute_self` keeps transmitting after being
  silenced. The same condition turns the mute button into "ask to speak",
  because TDLib would refuse the unmute.
- **The join is a payload exchange, not signaling.** The engine produces an
  offer (`ntg_create`), TDLib trades it for the server's answer
  (`joinVideoChat`), and the answer goes back in (`ntg_connect`). The
  `audio_source_id` TDLib demands lives only inside that offer's JSON as
  `ssrc`.

What is deliberately missing — incoming video, RTMP/live stories, recording,
"mute for me" and per-participant volume — and why, is invariant 27 in
`IMPLEMENTATION_STATUS.md`. The short version: the visual ones have no audience
here, and the local mixing ones cannot be honoured by the loaded media engine,
so offering them would be a control that lies.

**Sharing this user's own screen is the exception, because it points outward.**
It shows a sighted participant what the user cannot describe, so Ctrl+Shift+S
and the *Share screen* button are in the video-chat window. The lifecycle is
Unigram's `RejoinScreenSharing`: the engine emits a presentation offer with its
own `ssrc`, `startGroupCallScreenSharing` trades it for the server's answer, and
the answer goes back through `ntg_connect` with its presentation flag set — a
screen share is a *second* connection onto the first, which is why the control
does not exist until the call's RTC connection is up (`ntg_init_presentation`
answers "Presentation connection requires RTC connection" before that).

Two things it does *not* do the obvious way. The capture is a `NTG_SHELL`
`ffmpeg -f x11grab` command, not the engine's own `NTG_DESKTOP` source, because
the pinned Linux build refuses that outright (`-204: Unsupported platform for
desktop capture`, a compile-time gate) and enumerates no screens; the shell
source is the engine's primary video path, the one tgcalls builds all of its own
video on. And the *stop* is `Class::Urgent` like the start, is offered whatever
the server has decided since, and clears its state on the way out rather than on
the engine's answer — a stop that could fail closed would leave a screen shared
with no way to take it back. Its two halves run independently rather than
chained, so the capture source comes out of the description even when
`ntg_stop_presentation` refuses, and a stop that really did fail gets its own
sentence: the screen may still be going out, and leaving the call is the certain
way out.

Three things that follow. `screen_sharing_support()` refuses a Wayland session
or a missing ffmpeg up front, so the button is absent rather than
present-and-failing. Ctrl+Shift+S re-runs `screen_share_entry` instead of
assuming the button's absence gates it. And the server's answer is bound to the
call that asked, by id *and* `share_generation` — the await is long enough to
leave and rejoin, and rejoining the same chat keeps the id while changing the
engine and its synchronization source; an answer that no longer belongs is
dropped and the share the server created is ended. Invariant 67.

**A call follows the application's device for as long as it lasts.** A call is
the only thing here that holds a device open for minutes, so it cannot resolve
once and assume: `Coordinator::follow_audio_devices` re-resolves and re-pushes
whenever `audio.rs` reports a change — the Settings choice, or the hardware
behind it appearing or going away — and `NativeLibrary::refresh_devices` re-reads
NTgCalls' own enumeration first, because that list is a snapshot taken at load
and a headset plugged in later is not in it. Both are Telegram Desktop's design:
`Call::setupMediaDevices` pushes every change of the resolved id into the live
tgcalls instance (`calls_call.cpp`), and `media_audio.cpp` re-enumerates rather
than trusting a stale list. What is *not* ported is their per-call device
override (`DeviceIdValueWithFallback(callPlaybackDeviceId, playbackDeviceId)`):
here there is one application device, and the call window's own drop-downs
change only the call in hand.

One NTgCalls rule is worth more than its size. **A media description's slots
name a stream, not a piece of hardware, and which stream depends on the mode.**
Capturing, the `microphone` slot is this machine's microphone; playing back, it
is the *other party's* audio, and the descriptor in it only says which local
device renders them. NTgCalls decides whether to receive audio at all from that
slot alone (`stream_manager.cpp`, `optimizeSources`:
`pc->enableAudioIncoming(writers.contains(Microphone) || …)`), so putting the
speaker in the slot named `speaker` — as its name invites — negotiates a call
with no incoming audio: the other person hears you, you hear nothing, and
nothing anywhere reports an error. `audio_device_for` is the one place that
decision is made, and it is unit-tested.

## Security architecture

A security audit (`secrep.md`, 2026-09-09) produced these rules; each is
numbered in `IMPLEMENTATION_STATUS.md` (invariants 81-90) with its reasons. The
threat model has one twist worth keeping in mind: where a sighted user would
*see* that something is wrong — a save location, a spoofed name, a launched
file — this user hears only what the application says. So a missing
announcement is a missing control, not a cosmetic gap.

- **No remote string reaches a path or a URI handler unvalidated.** A save
  name goes through `tg_core::text::sanitize_file_name` (TDLib's API-facing
  file names are *not* cleaned) and the save announcement speaks the whole
  destination path. A downloaded file goes through `launch::file_risk` before
  `media::open_externally` hands it to the desktop, and a risky one asks with
  Cancel as the default. A link goes through `launch::uri_policy`: `http`,
  `https`, `mailto`, `tel` open; anything else asks, naming the whole URI.
- **Remote text is cleaned where it becomes a label.** `text::sanitize_spoken`
  strips bidi and invisible characters from names and titles as they enter the
  store, and from the message body only in `tg-summary` — entity offsets are
  UTF-16 into the body's exact code units. A notification body is escaped only
  where the server parses markup (`notifications::probe_body_format`).
- **The TDLib database key is in the platform secret store**
  (`tg-core/src/keystore.rs`, `oo7`), filed by database directory, resolved in
  `reducer::bootstrap_client` before `setTdlibParameters`. No secret store:
  unchanged, but said — never silently stored in the clear. Anything sent
  before `setTdlibParameters` is sent, never awaited: TDLib parks it until the
  parameters arrive, and awaiting it hung every account at start-up
  (invariant 91). The other half — `setDatabaseEncryptionKey`, which migrates
  a database that opened with the empty key — waits for
  `authorizationStateReady`: TDLib exempts it from none of its three
  pre-authorization lists and answers 401 to a client that has not signed in,
  so an account added through this client never got an encrypted binlog
  (invariant 93). And nothing in `keystore.rs` is a plain `async fn`: `oo7`
  reaches the secret store through a tokio-only `zbus`, whose internal spawns
  *panic* off a runtime, so every entry point hands its work to the tg-core
  runtime and returns a future any executor can await — the GTK main loop is
  not one, and a panic inside `glib::spawn_future_local` kills that future
  silently (invariant 92).
- **An account directory is retired only after `authorizationStateClosed` was
  observed** (`Session::close` answers whether it was), by renaming it out of
  the numeric namespace before deleting it. Account ids are persisted and never
  reused. Removal is a shell event that discards the surface.
- **A secret is serialized into a buffer that is wiped.** Any request carrying
  a password or recovery code uses `TdHandle::send_secret`, not `send_raw`.
  Types holding card fields derive no `Debug`.
- **Files this client creates are private from creation**: go through
  `tg_core::private_files`, never `std::fs::create_dir_all` / `File::create`.
- **A native callback never unwinds into C**: every `extern "C" fn` body runs
  in `ffi::guard`.
- **Payments** check the *parsed* tokenizer host and path, follow no redirect,
  and use the system trust store.
- **A second audit (run 1, invariants 99-110) found controls bypassed at a
  sibling.** The rules it left: a release binary's RUNPATH is exactly
  `$ORIGIN` (dev paths come from `build-support/dev-rpath.rs`); only the
  composer's text is Markdown-parsed; libmpv and GStreamer never follow a
  reference out of a received file; notification previews are decided by
  chat kind; `can_be_saved` is checked at the copy/save sink; a file's risk
  is its name *or* its resolved content type; pictures are measured
  (`tg_core::image`) before any in-process decode; `settings::action_row`
  never parses markup; an awaited answer is bound to the attempt that asked.
- **CI**: actions are pinned to commit SHAs (Dependabot keeps them current); the
  release job that holds `contents: write` compiles nothing, the one with the
  credentials has no write token, and release builds never restore TDLib from
  the Actions cache. `cargo audit --deny warnings` gates releases and runs
  weekly.

## Accessibility architecture

This is the part that requires reading several files to understand, and the part
where a plausible-looking change silently breaks the app for its only user.

**One accessible node per row.** A chat row, message row or search result is a
single AT node whose `Label` is the whole narration string from `tg-summary`.
Every widget *inside* the row carries `AccessibleRole::Presentation`. Forgetting
this makes Orca read the row summary and then re-read each visual label — that
is how a chat row once recited an entire channel post after its own summary.

**Never put `Presentation` on a container.** In GTK4 the role removes the entire
subtree, not just the node. It applied to a layout box once and the whole sidebar
vanished from the accessibility tree.

**`tg-summary` is the single source of user-facing text.** Narration, chat-list
previews and desktop notification bodies all come from the same functions, so the
spoken and visible versions cannot diverge — Unigram's own design lesson.
`content_summary` is the short preview form; `content_details` is the narration
form that adds duration, "Not played", and file size *only while the file is
still remote*. Message narration order is fixed and tested: sender → reply →
forward → content → pinned → edited → state/time → delivery.

**Announcements go through `tg-gtk/src/announcer.rs`, never directly.** It wraps
`gtk_accessible_announce()` (GTK ≥ 4.14 — this is why the project cannot move to
GTK3; ATK has no announcement API at all) and enforces the policy matrix from
`accessibility-observations.md §6`: each `Class` has a coalescing window, a rate
limit, and a minimum verbosity tier. `Urgent` always speaks; `Info` is state the
user cannot otherwise perceive; `Chatter` is a confirmation of something they
just did and is silent at the default tier. Choose the class deliberately.

**A role is a promise about the keyboard.** GTK states this outright, and two
bugs in this repo came from breaking it:

- `adw::ComboRow` hangs combobox semantics on a list row whose popover opens only
  on row activation — Enter goes to the ListBox and Alt+Down reaches nothing. Use
  `gtk::DropDown` (`settings::choice_row`).
- `AdwActionRow::set_activatable_widget` makes that widget **non-focusable** so
  the row is the single tab stop. Correct for a button, fatal for a combobox.

**Focus rules that are not obvious:**

- `grab_focus()` on a `gtk::ListBox` focuses the *box*, leaving its cursor row
  unset; the first Up/Down then finds no cursor, `keynav-failed` fires and focus
  leaves the list. Always use `focus::focus_list`, which focuses a row.
- Initial focus must be claimed **after** the chat list fills, because GTK gives
  start-up focus to the first focusable widget (the search box) while the list is
  still loading over the network.
- A list is one tab stop: Tab moves between regions (tab switcher → search →
  list → history → composer → record button), arrows move within a list, and
  Left/Right are swallowed inside lists because they otherwise reach
  `adw::NavigationSplitView` and look like the row was activated.
- Never aim a tab stop at a hidden widget. `ChatView::composer_widget` returns
  `None` in a read-only chat for exactly this reason: `make_single_tab_stop`
  would otherwise stop the key on a widget that cannot take focus.
- The history list's key controller runs in the **capture** phase, because
  `gtk::ListBox` binds Space and Return at class level and would otherwise open
  a message instead of ticking its check box.

**Roles cannot change at runtime.** Entering or leaving multi-select rebuilds
the message rows so they can be constructed with `AccessibleRole::Checkbox` plus
a `Checked` state — Orca then announces the state itself, and Space really does
toggle it, keeping the role's promise.

**Space has two meanings in the history, in this order.** On a focused voice
message with selection mode *off*, it plays or pauses inline (Shift+Left/Right
step the rate). Everywhere else — and on a voice message once selection mode
is on, because the rows are check boxes by then — it toggles selection.
Starting multi-select from a voice message is the context menu's *Select*.

**Reactions are a separate focus region, not part of message narration.** This
is a deliberate accessibility divergence from Unigram: arrowing through the
history stays concise. Tab from a message that has reactions reveals one
bounded list stop; Up/Down reads each emoji and count, Shift+Tab returns to the
same message, and another Tab continues to the composer. Decorative reaction
labels are `Presentation`; the list rows carry the complete names.

**A libadwaita row exposes its title and subtitle as label children**, so a
row whose whole point is to be read (the settings category list) is built by
hand: one node named with the full sentence, `Presentation` labels inside.
Rows that exist to hold a control keep using libadwaita — there the control is
what gets announced.

**Naming:** `GtkDropDown` renames itself after its selected item, so a `Label`
property never survives; use the `labelled-by` relation to a real label widget.
Dialog fields do the same. Non-standard key maps go in `Description` (GTK asks
for `HELP_TEXT`, but gtk4-rs 0.11 does not bind it and Orca reads `Description`).

**Where the shapes these rules describe actually live.** Each of them is one
function, and a second copy is a second chance to get the rule wrong:
`tg-gtk/src/widgets.rs` builds the rows (`append_narration_row`,
`append_labelled_row`, `append_compact_row` — one accessible node, the label
inside it `Presentation`), the re-readable `status_label`, a hand-built
window's `dialog_content` and `button_row`, and `close_on_click`;
`focus.rs` owns the keyboard policy, including `wire_escape`;
`menu.rs` owns `wire_list_context_menu` (the capture-phase menu key, and the
click that moves focus and selection first); `timers.rs` owns `debounce`;
`announcer.rs` owns the policy matrix. In tg-core, `completion.rs` is the half
the `/` and `@` completions share, and `types.rs` holds the TDLib field
decoders — `parse_int64` above all, the one CLAUDE.md has always pointed at.

`IMPLEMENTATION_STATUS.md` holds the numbered list of these invariants plus every
documented divergence from the design docs. **Read it before changing UI code and
update it when you learn a new one** — that file is how this knowledge survives
between sessions.

## Verifying accessibility work

Tests cover the pure decision layers, not the widget tree. For the tree, launch
the app and inspect it over AT-SPI from Python — this is read-only and does not
disturb the user:

```py
import gi; gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
desktop = Atspi.get_desktop(0)   # find the "lingram" application, then walk it
```

Check: roles, `Label`, and the FOCUSABLE / EXPANDABLE / CHECKED states; that a
row has no duplicate text children; that focus after start-up sits on a chat row.
A `page tab` exposes a `click` action, so tabs can be switched without synthetic
key events.

For repeatable structural checks, run `scripts/check-atspi.sh`. It builds an
account-free fixture under Xvfb and checks required roles, names, checked
states, list descriptions, duplicate row text, unnamed focusables and the
bounded node count. The pull-request Accessibility workflow runs the same
command. This complements rather than replaces a live open-chat Orca pass.

**Do not inject synthetic key presses** (`xdotool` and friends). It steals the
owner's focus mid-session; they have declined it. This means genuine keyboard
behavior — whether a menu opens, whether Orca speaks — can only be confirmed by
the owner. Say plainly which parts you verified and which need their pass; do not
present reasoning about a widget as if it were an observation.

## Working style that this project expects

- Prefer fixing the *cause*. Several reported "GTK is broken" symptoms were bugs
  in this repo's own focus wiring.
- When TDLib, GTK or libadwaita behavior is uncertain, check the schema, the docs
  or the live tree before writing code around a guess.
- Announce failure. A settings write that silently fails leaves a widget lying
  about server state; every write reports its outcome.
