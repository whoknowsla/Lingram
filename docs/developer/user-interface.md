# User interface

This page describes how the GTK interface in `crates/tg-gtk` is put together:
the window and its account surfaces, where key bindings live, the chat layout
and split view, the settings tab, how `Tab` and `Escape` move through the
interface, menus, dialogs, call windows, popovers, the threading rule, and the
visual design. `tg-gtk` is the only crate that knows about GTK; the decisions
it acts on are pure functions in `tg-core` (see [Architecture](architecture.md)).

How the interface is made accessible is described in
[Accessibility architecture](accessibility.md), and the rules it must keep are
in [Accessibility rules](accessibility-rules.md).

## The application window

`main.rs` builds an `adw::Application` (`dev.lingram.Lingram`) and, on its
first activation, `app::build_window` builds one `adw::ApplicationWindow`. A
later activation, such as starting Lingram again while it runs, raises that
window instead of building a second one, which would give the screen reader two
identical live trees for one account. The window
belongs to a `Shell` (`crates/tg-gtk/src/app.rs`) that holds the
[announcer](accessibility.md#announcements), the preferences (`Prefs`), the
application-wide audio devices, the account manager, and the account surfaces.

## One surface per account

Every widget below the shell is built against one `Arc<Session>`, so an account
is a whole user interface, not a parameter. `build_session_ui` builds an
account's surface (a `SessionUi`): its sign-in pages, its chat list, its
conversation, its settings tab, its call coordinators and split view's
conversation window. A surface is built the first time its account is shown and
then kept, so returning to an account returns to the conversation the user
left.

The surfaces are the named children of one `gtk::Stack` (`Shell::content`),
with no transition. Switching accounts (`Shell::show`) only changes the
stack's visible child. Surfaces are never unparented and reattached: GTK would
have to root an already realised accessibility tree a second time and assign
its roles again. Only the visible child is mapped, so an account that is not on
screen has no chat list, history or composer in the AT-SPI tree; the AT-SPI
fixture keeps a named control on a hidden surface and fails if it appears.

A surface in the background never speaks and never moves focus. Its handlers
check `is_mapped()` before announcing a sign-in step, a connection change or a
filled chat list, and switching accounts withdraws whatever the announcer was
holding for the account just left. A surface is discarded (`Shell::discard_view`)
when its session is replaced or its account removed, with the same teardown as
shutdown: the draft written, the open chat released, calls stopped, the
conversation window destroyed, and the conversation view taken off the
preferences and the shell window (`ChatView::shutdown`, invariant 183).

Inside a surface, an inner `gtk::Stack` switches between the sign-in pages
(`auth::build`) and the main interface, which is an `adw::ViewStack` of three
tabs, Chats, Contacts and Settings, with an `adw::ViewSwitcher` above it.

## Key bindings: per surface and global

Key controllers and actions that belong to an account are attached to that
account's surface, never to the window. A window-level controller or action
from a hidden account would go on firing for the account on screen. So these
are per surface:

- the `nav` action group (`nav.chat-list`, `nav.archived-chats`,
  `nav.saved-messages`, `nav.new-group`, `nav.new-channel`), inserted on the
  surface's root and used by the navigation menu;
- `Escape`;
- the tab keys (by default `Ctrl+Tab` and `Ctrl+Shift+Tab`, which walk
  `tg_core::interaction::ShellTab::ALL` and wrap), the search keys (`Ctrl+F`,
  `Ctrl+K`) and the start-call keys (`Alt+V`, `Alt+Shift+V`).

Each of these is bound twice, on the surface and again on the conversation
widget (for `Escape`, on the conversation window), because in split view the
conversation is in a window of its own, and a controller on the shell surface
never sees a key pressed there.

Only what is genuinely global is on the window or the application:

- `win.switch-account` (a stateful radio action carrying the account id) and
  `win.add-account`, used by the navigation menu;
- `app.open-notification`, the target of every desktop notification, which
  carries the account, chat and message ids and is refused unless this process
  published that notification;
- the call keys (`app::install_call_keys`), on the main window and on each
  conversation window, which ask every account's call coordinators because a
  call rings on the account it was made to;
- window close and application activation.

The changeable keys are matched through the keymap; see
[Keyboard shortcuts](keyboard-shortcuts.md).

## The chat layout

The Chats tab is an `adw::NavigationSplitView`. Its sidebar page holds the
header (the navigation menu and the application name as decoration), the
connection status, the search entry and a stack of the chat list and search
results.

The split view has no content page at first. The conversation page (an
`adw::NavigationPage` holding `ChatView::root`) is attached only when a chat is
opened and detached when it is closed, so while the user is on the chat list
there is no placeholder history, composer or recorder in the visual layout or
the AT-SPI tree. What opening and closing do is decided by
`tg_core::interaction::open_conversation` and `close_conversation`.

A forum supergroup has no single history, so opening one attaches the topic
list (`crates/tg-gtk/src/topics.rs`) in the same content slot instead. A
conversation opened from a topic returns to the topic list when it closes, and
`Escape` at the topic list returns to the chat list.

One `ChatView` (`crates/tg-gtk/src/chat_view.rs`) is reused for every chat,
with its state reset when another chat opens.

## Split view

The **Split view: conversations in their own window** preference (Settings >
Appearance) moves the conversation into a window of its own. Which host is in
use is `tg_core::interaction::ConversationHost`: `Inline` (the content pane
beside the chat list, the default) or `SeparateWindow`. This is a keyboard
decision, not a visual one: a separate window is the only container GTK offers
that `Tab` cannot leave, so the conversation's own controls are all that focus
can reach until `Escape` closes it and returns to the chat list.

- The conversation widget is moved between hosts only when the preference
  changes (`tg_core::interaction::relocate_conversation`), never per chat,
  because reparenting a realised subtree makes GTK assign its accessible roles
  again. A chat that was open is shown again in its new host without being
  opened again, so a comment thread or a forum topic keeps its scope: inline,
  the page is attached beside the chat list; in split view, the window is
  presented when the user is next on that account's Chats tab (invariant 180).
- The conversation window is an `adw::Window`, transient for the main window,
  hidden rather than destroyed on close (`hide_on_close`). It is deliberately
  not an `ApplicationWindow`: one added to the application keeps it running
  until destroyed, and this one is only ever hidden. It is not modal, because a
  modal conversation would also block the call window. Closing it with the
  window manager closes the conversation, as `Escape` does.
- It is registered with `Announcer::add_root`, so what the conversation says is
  spoken in the window the user is in, and it gets its own call keys.
- In split view nothing outside the conversation is declared its `Tab`
  neighbour, so GTK cycles within the window. Code that needs the conversation's
  window for focus, dialog parents or presence uses `chat_view::view_window`,
  which reads the widget tree, rather than the shell window.
- `Escape` reads the shell's state (the Settings tab, the search) only for a key
  pressed in the shell window. GTK keeps a window's focus widget and visible
  tab while the user is in another window, so that remembered state is not
  where the key was pressed.

## Settings

The Settings tab (`crates/tg-gtk/src/settings/mod.rs`) is an
`adw::NavigationView`. Its first page is a list of twelve categories, built in
this order in `settings::build`: account, notifications, privacy, data,
audio, calls, devices, appearance, language, accessibility, keyboard shortcuts
and about. `Enter` on a row pushes that category's page; going back returns
focus to the row it was opened from.

- Each category row is built by hand as one node whose name is the whole
  sentence, because libadwaita's rows expose their title and subtitle as extra
  label children.
- A category registers its loader with `settings::on_open`, and the loader runs
  every time the page opens. Server settings are read from TDLib on every
  visit and never trusted from a cache, because another device can change them
  at any moment.
- `Settings::go_back` pops the open category page and answers whether there
  was one. The shell calls it first when `Escape` is pressed on the Settings
  tab, so the first `Escape` goes back to the list and never closes a
  conversation waiting on the Chats tab.
- A setting with a fixed set of answers is `settings::choice_row`, a
  `gtk::DropDown` with a persistent label, never `adw::ComboRow`.
- Keyboard shortcuts puts its own pages on the same navigation view: a page
  per shortcut category, one level deeper. Privacy and security does the
  same: a page per privacy setting and one for blocked people
  (invariant 148).

## Contacts

The Contacts tab (`crates/tg-gtk/src/contacts.rs`) is a search entry, the
**Sort by** drop-down, the **Add contact…** button and the contact list, in
that `Tab` order. The list is one stop; `Tab` from it returns to the tab
list and `Shift+Tab` to **Add contact…**. Each row is one node named by
`tg_summary::contact_row_label`, with the avatar and labels inside it
decoration. `Enter` opens the conversation on the Chats tab, the history's
**Delete** key deletes, and the menu is `tg_core::contacts::contact_menu`.
The two forms are `crates/tg-gtk/src/contact_form.rs`; sharing a contact
reuses the forward picker (`forward::present_contact`). How the list keeps
up with the server is invariant 145, and what the forms write is invariant
146.

`Escape` on the tab clears a search; with none it shows the Chats tab, so it
never reaches past the tab to close a conversation. While one of the tab's
questions is up (`Contacts::dialog_open`) the key is left to the question.

## Tab regions

Every list is one `Tab` stop: arrows move within it, `Tab` and `Shift+Tab`
move between regions. `focus::make_single_tab_stop` implements this by naming
each region's next and previous neighbour, resolved when the key is pressed
(`crates/tg-gtk/src/focus.rs`); the neighbours are wired in `app.rs` and
`chat_view.rs`.

In the main window the regions run in this order:

1. the tab switcher (Chats, Contacts, Settings);
2. the navigation menu;
3. the search entry;
4. the chat list, or the search results while a search is showing;
5. when a conversation is open: the profile picture button, the chat name
   button, the call buttons that apply (voice and video call in a private chat,
   or the video chat button in a group), and the message search button;
6. the action bar's buttons, while the chat has one (invariant 147);
7. the message history;
8. the reactions list or the bot buttons and links of the message the user
   came from, when it has any;
9. the **Attach** button, when the chat allows attachments;
10. the **Emoji picker** button;
11. the message box, or what stands in its place: the **Join discussion**,
    **Unblock user** or **Unblock bot** button, or otherwise the read-only
    field that says why the chat cannot be written in;
12. the **Record voice message** button.

A neighbour that does not exist in the current chat is skipped, and a `Tab`
target must never be a hidden widget: `ChatView::composer_widget` returns
`None` when a chat has no message box and no button in its place, and
`ChatView::restriction_widget` returns the read-only field only where it is
shown. Inline, a region with nothing after it in the conversation (that field
in a read-only channel, say) sends `Tab` to the chat list, and `Shift+Tab` from the profile
picture button returns there; in split view nothing outside the conversation is
a neighbour, so GTK cycles inside the conversation window. In the Settings tab the category list is
one stop between the tab switcher and the page.

## The Escape ladder

`Escape` is bound once per surface, in the capture phase, on the surface root
and on the conversation window. A popover that has focus, a dialog presented in
the window, and a hand-built window each own `Escape` first. On the Contacts
tab the shell asks `Contacts::escape` and otherwise shows the Chats tab. On the
Settings tab the shell asks `Settings::go_back` and otherwise shows the Chats
tab too; neither tab ever reaches the conversation ladder below, which would
act on a conversation hidden on the Chats tab. Everything else is decided by
`tg_core::interaction::resolve_escape`, innermost first, and the first rung
that applies is the whole answer:

1. a modal dialog is open: the key is left to it;
2. a voice message is being recorded: the recording is cancelled;
3. focus is in the search entry or its results: the search is cleared when
   there is a query, otherwise the key is left alone;
4. the `/` or `@` completion list is showing: it closes;
5. no conversation is open: the key is left alone;
6. multi-select is on: it ends;
7. the composer has a reply or edit header: the header is dismissed;
8. focus is in the history: return to the message the user jumped from, or,
   with nothing to return to, move to the message box, or close the chat when
   it has no message box;
9. anywhere else in the conversation: the chat closes and focus returns to the
   chat list (or to the topic list it was opened from).

`ChatView::escape_context` supplies the conversation's state and
`ChatView::perform_escape` acts on the answer; the shell adds the search state
and performs `ClearSearch` itself.

## Menus

Context menus are `gtk::PopoverMenu`s built by `menu::present`
(`crates/tg-gtk/src/menu.rs`) from the decision layer's entries in
`tg_core::actions`, so what a menu offers and what the keys offer cannot drift
apart. A `PopoverMenu` already looks like a menu to AT-SPI: it takes focus,
exposes menu and menu item roles, moves with the arrows and closes on
`Escape`.

- `menu::wire_list_context_menu` gives a list its two ways of asking for a
  menu: the `Menu` key or `Shift+F10`, caught in the capture phase because
  `gtk::ListBox` binds the menu key itself, and a secondary click, which first
  moves focus and selection to the row under the pointer.
- `menu::lines` turns `tg_core::actions::MenuEntry` values, submenus included,
  into menu lines.
- A submenu slides in over its parent, GTK's default. The nested mode
  (`PopoverMenuFlags::NESTED`) is never used: closing one of its submenus closes
  the whole menu. `Left` (`Right` in a right-to-left layout) or `Escape` inside
  a submenu goes back one level.
- `menu::keep_focus_in_menu` takes the popover's own scroller out of the focus
  chain, so `Down` in a one-item menu cannot leave the item for an unnamed
  scroll pane.
- The Attach menu is the same kind of popover, presented from the **Attach**
  button.

Two controls are `gtk::MenuButton`s instead: the navigation menu
(`app::navigation_button`, with `menu::keep_focus_in_button_menu`) and the call
windows' device selectors. A device selector is a menu rather than a
drop-down because a drop-down's value changes as the arrows move through it,
which would switch a live microphone or speaker on every step; a menu commits
nothing until an item is activated (invariant 48 records the navigation menu's
history).

## Dialogs

- Confirmations are `adw::AlertDialog`s with **Cancel** as the default and
  close response (`settings::confirm_in`). They are presented inside their
  parent window, so a capture-phase `Escape` on that window would see the key
  first. The conversation keeps a dialog-open flag that its `Escape` handling
  respects (`ChatView::set_dialog_open`); the chat list reports its own
  confirmations to it through `ChatList::connect_modal`, and the chat
  information window keeps a flag of its own (invariant 64).
- Hand-built windows use the helpers in `crates/tg-gtk/src/widgets.rs`:
  `dialog_content` for the padded content column, `button_row` for the row of
  buttons at the trailing edge, and `close_on_click` to wire a Cancel or Close
  button to its window (holding the window weakly). `focus::wire_escape` makes
  `Escape` close the window unless a popover inside it has focus.
- A control that a dialog returns focus to stays focusable while the dialog is
  open; re-entry is guarded by the dialog flag, not by making the control
  insensitive.

## Call windows

A private call (`crates/tg-gtk/src/calls.rs`) and a video chat
(`crates/tg-gtk/src/group_calls.rs`) each have an `adw::ApplicationWindow` of
their own. It is deliberately not transient for the main window: a transient
window is a dialog to the window manager, kept above its parent and usually
left out of the `Alt+Tab` list. A call is a window, not a mode, and messaging
during it is ordinary use. Call windows register with `Announcer::add_root`.
`Escape` in a call window, once nothing inside it has claimed the key (its
controller runs in the bubble phase, after a device menu or participant menu),
presents the main window and says the call is still running
(`calls::escape_to_main_window`). The Return to call shortcut, `Ctrl+Shift+C`
by default, goes back to the call.

## Popovers in the composer

- **Attach menu**: what it offers comes from `tg_core::actions::attach_menu`
  over `tg_core::permissions::attach_rights`, so the menu, `Ctrl+Shift+A` and
  the button's visibility agree (`crates/tg-gtk/src/attach.rs`).
- **Emoji picker** (`crates/tg-gtk/src/emoji.rs`): a popover holding a category
  drop-down and one bounded list per category. `Up` and `Down` read the emoji,
  `Enter` inserts, `Ctrl+Left` and `Ctrl+Right` change category, and `Escape`
  returns focus to the message box whenever the chat has one
  (`tg_core::interaction::emoji_picker_return`).
- **Completion list** for `/` commands and `@` mentions: a `gtk::Popover` built
  with `autohide(false)`, so it never takes the keyboard and the user goes on
  typing in the message box. While it is showing, the message box binds only
  `Up`, `Down` and `Tab` to it; `Enter` still sends and every other key types.
  Because focus stays in the message box, the selection is spoken through the
  announcer as `Class::Navigation`. Closing it is its own `Escape` rung.

## Threading

GTK widgets are touched only on the GTK main thread. Work arrives there in
three ways:

- **Session futures.** `tg-core`'s session API returns futures that do not
  depend on an executor; `tg-gtk` awaits them on the main loop with
  `glib::spawn_future_local`. Timers and detached work run on `tg-core`'s own
  Tokio runtime (`tg_core::session::runtime`), never on the GTK loop. Anything
  that needs Tokio, such as the secret store, is dispatched to that runtime and
  awaited from the main loop.
- **Store events.** A surface subscribes with `Session::subscribe(EventFilter)`
  before it reads its first snapshot, and reads the subscription with
  `recv().await` inside a `glib::spawn_future_local` task. Events carry ids
  only; the handler reads the store again (see
  [State and sessions](state-and-sessions.md)).
- **Native media.** The call engine runs commands on a dedicated worker thread.
  Its callback threads copy their payload and send it over a channel without
  touching GTK, and the call's coordinator polls that channel from a main-loop
  timer.

## Visual design

The look is paint over an unchanged tree (invariant 124): styling never changes
what a screen reader finds or what the keyboard does. Every name, role,
description, state, `Tab` stop and key is the same with or without it, and
everything shown is already in the spoken narration.

- The stylesheet is `crates/tg-gtk/src/style.css`, embedded and installed by
  `style::install` (`crates/tg-gtk/src/style.rs`).
- Colours come from libadwaita's named colours, so the light or dark style,
  the accent colour and high contrast follow the desktop. The few colours that
  differ between light and dark (bubble fills, sender-name colours, the
  background wall) are a small palette that `style::install` reloads whenever
  `adw::StyleManager` reports a change of dark mode or high contrast; in high
  contrast an extra block of rules adds solid outlines and removes dimming.
  The **Theme** setting (Settings > Appearance) forces light or dark or follows
  the system. Lingram has no accent colour setting of its own.
- Each person, group or channel gets one of Telegram's seven colours, chosen as
  TDLib does from the peer's own identifier modulo 7
  (`tg_core::appearance`). Tests in `style.rs` check that every sender-name
  colour and the muted badge count reach 4.5:1 contrast.
- **Message text size** is a CSS provider that sets the font size of the rows
  in the history, the chat lists and the inline lists (`app::apply_appearance`).
- Every decorative widget from `style.rs` (avatars, icons, icon tiles, the
  sign-in mark drawn by `style::brand_mark`) has the `Presentation` role, takes
  no focus, and is placed only inside something that already carries the name.
- A button that shows an icon instead of words has its name set explicitly
  first, and shows its words if the icon theme lacks the icon
  (`style::set_button_icon`, `style::icon_button`).
- Tooltips are `style::Tooltip`, which answers `query-tooltip` itself and only
  for the pointer. GTK's own tooltip text would become the accessible
  description of a control that has none.
- Focus rings are never removed.
