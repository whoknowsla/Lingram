# Accessibility rules

Lingram's primary user is blind and works with Orca and a keyboard only. The
rules on this page are what keeps the application usable that way. Breaking
one rarely shows on screen: the usual result is a silent regression that only
a screen-reader user notices, such as a row read twice, a control that cannot
be reached, or a key that does something other than what its role promises.

How the accessibility layer is put together — the AT-SPI bridge, `tg-summary`
narration, the announcer and focus management — is described in
[Accessibility architecture](accessibility.md). Implementation invariants are
recorded in [Design decisions and invariants](design-decisions.md); a
reference such as "invariant 62" on this page points to the entry with that
number there. The numbers on this page are a reading aid only. Code comments
cite design-decision numbers, never these, so this list may be renumbered when
rules are added or removed.

## Rows and lists

1. **One accessible node per row.** A chat row, message row, search result or
   any other readable row is one node whose `Label` is the complete narration
   from `tg-summary`. Every widget inside the row carries
   `AccessibleRole::Presentation`. Without that, Orca reads the row's
   narration and then reads each visual label again; a chat row once recited
   a whole channel post after its own summary.

2. **`Presentation` goes on decorative leaves, never on a container that holds
   anything named or focusable.** In GTK 4 the role removes the whole subtree,
   not one node: applied to a layout box it once removed the sidebar and the
   conversation pane from the tree. The one sanctioned exception is a
   container whose entire content is decoration inside a row that already
   carries its narration — the chat row, the message bubble, the selection
   wrapper, the Settings category row. There `Presentation` on the container
   is wanted, because the row's narration should be its only node.
   `scripts/check_atspi.py` asserts that the decorated fixture rows have no
   child nodes at all (invariant 124).

3. **A row is never nameless.** `tg_summary::chat_display_title` falls back
   from the chat title to the other person's name and then to
   **Deleted account** (private and secret chats) or **Unnamed chat**; TDLib
   leaves the title empty for a deleted account, which otherwise produced
   rows that spoke only a preview and a date. `profile_display_title` applies
   the same fallbacks to profiles.

4. **A list is one tab stop.** `gtk::ListBox` puts every row in the focus
   chain, so `focus::make_single_tab_stop` intercepts `Tab` and `Shift+Tab`
   (and `Ctrl+Tab` when no shortcut has taken it first; by default Next
   tab has, at the surface's root) and moves focus between declared regions,
   while the arrow keys move within a list. A list that reaches no row
   (empty, or every row filtered out) is not a place to put focus:
   `focus::focus_list_row` says so, and the caller focuses the search or the
   status line instead. `focus::ignore_horizontal_arrows` swallows
   `Left` and `Right` inside vertical lists: otherwise they reach
   `adw::NavigationSplitView`, which treats them as pane navigation and
   appears to open the focused chat.

5. **A list renders a bounded window.** TDLib sends the whole cached chat list
   as individual position updates; the chat list draws `PAGE` (40) rows and
   grows by a page when scrolled to the end (`crates/tg-gtk/src/chat_list.rs`),
   and the message history is capped at `tg_core::history::MAX_WINDOW` (200)
   rows. An unbounded list once put every cached chat into the accessibility
   tree at once.

6. **A role is fixed when the row is built.** GTK cannot change an accessible
   role afterwards, so a row that needs a different role is rebuilt. In
   selection mode `chat_view::build_row` creates message rows with
   `AccessibleRole::Checkbox` and sets the `Checked` state, so Orca announces
   "checked" or "not checked" itself and `Space` really toggles it; the
   visible check button is `Presentation`, not focusable and not targetable.
   Entering or leaving selection mode calls `rebuild_rows`, which keeps the
   focused message.

7. **A row whose purpose is to be read is built by hand.** An `adw::ActionRow`
   exposes its title and subtitle as label children, so the text is met twice.
   The Settings category list therefore builds each row as one node named with
   the full sentence and `Presentation` labels inside
   (`settings::Category::entry_row`). Rows that exist to hold a control keep
   using libadwaita, because there the control is what is announced.

8. **A row that answers `Enter` is activatable, and a row of plain fact is
   not.** `GtkListBoxRow` is activatable by default and `row-activated` fires
   only on activatable rows. `widgets::append_labelled_row` takes the choice
   explicitly, and `append_compact_row` always makes a `Button` or `Link` row
   activatable, because those roles promise `Enter` (invariant 94).

## Roles and names

9. **A role is a promise about the keyboard.** GTK commits a widget to the
   keyboard interaction its role implies. `adw::ComboRow` is never used: it
   puts combobox semantics on a list row whose popover opens only when the
   row is activated, so `Enter` goes to the list and `Alt+Down` reaches
   nothing. A setting with fixed answers is a `gtk::DropDown`, built by
   `settings::choice_row`. `AdwActionRow::set_activatable_widget` makes the
   widget non-focusable so the row is the single stop: correct for a button
   (`settings::button_row`), fatal for a combo box, so choice rows do not use
   it.

10. **A drop-down is named by a persistent external label.** `GtkDropDown`
    renames itself after its selected item on every change, so a `Label`
    property never survives. Give it the `labelled-by` relation to a real,
    persistent `gtk::Label`; dialog fields are labelled the same way.

11. **Non-standard keys are described in `Description`.** GTK documents
    `HELP_TEXT` for keyboard interactions a role does not imply, but gtk4-rs
    0.11 does not bind it and Orca reads `Description`. The composer, the
    history and the record button carry their key maps there.

12. **A `Status` region keeps its live text as its name.** A fixed name on the
    connection label (`app.rs`) made Orca read "Connection status" instead
    of the state that changed. On GTK 4.14, the oldest supported version, the
    `Status` role is name-prohibited, so the live text reaches AT-SPI only
    through the Text interface; `status_text` in `scripts/check_atspi.py`
    reads both.

13. **All spoken and shown wording comes from `tg-summary` and the catalogs.**
    Narration, chat-list previews and notification bodies come from the same
    `tg-summary` functions, so the spoken and visible versions cannot drift
    apart. A description that names a changeable key is built from the
    current keymap (`chat_view::describe_shortcuts`,
    `tg_summary::history_key_description`) and rewritten when a shortcut
    changes, so it stays true after the user rebinds a key (invariant 96).
    Remote names and titles are passed through `tg_core::text::sanitize_spoken`
    where they become a label (invariants 82 and 105).

14. **A label does not repeat the role.** The role is announced by the screen
    reader. Bot buttons are `AccessibleRole::Button` and links
    `AccessibleRole::Link`, so neither label says "button" or "link". The
    account list in the navigation menu is a radio group backed by the
    stateful `switch-account` action, so `tg_summary::account_menu_label`
    returns the account's name alone and never says "current"; only when
    there is no name does it fall back to the account's number with its
    phone, or to "Account 2, not signed in".

15. **A link is named by what it will do.** Bots write "Click here to join our
    channel", so `tg_summary::message_link_label` appends the link's host
    unless the label already *is* an address on that same host
    (`tg_core::links::label_reveals_target`). A substring test would let
    `https://bank.example/evil.example/login` voice the wrong site
    (invariant 107).

16. **The conversation title's name includes its live status.** The title
    button's accessible name joins the title with
    `tg_summary::conversation_header_status`: presence for a person, member
    and online counts for a group or channel, a current chat action instead
    of either, or a secret chat's key-exchange state. The visible subtitle
    and the name come from the same function. Updates do not announce;
    focusing the title reads the current state.

## Focus

17. **Focus a row, never the list.** `grab_focus()` on a `gtk::ListBox`
    focuses the box and leaves the cursor row unset; the first `Up` or
    `Down` then finds no cursor, `keynav-failed` fires and focus leaves the
    list. Always call `focus::focus_list`, which focuses the focused,
    selected or first row that is shown: a row a search has filtered out
    cannot take focus and is never chosen.

18. **Initial focus is claimed after the chat list fills.** GTK gives
    start-up focus to the first focusable widget, now the navigation menu,
    while the chat list is still arriving over the network. The shell's
    `connect_populated` handler moves focus to a chat row only when focus is
    still on the list, the navigation menu or an empty search box, and then
    announces **Chat list** so a screen reader that was still building its
    view of the window sees where focus landed.

19. **Never aim a tab stop at a hidden widget.** A neighbour that cannot take
    focus would stop the key on nothing. `ChatView::composer_widget` returns
    the message box, or the **Join discussion**, **Unblock user** or
    **Unblock bot** button that replaces it, and `None` when there is none;
    `restriction_widget` returns the read-only field that stands there
    otherwise (rule 58). `attach_button_widget` and `emoji_button_widget`
    follow the same rule.
    GTK's `grab_focus` succeeds on a hidden widget, so
    `focus::make_single_tab_stop` also refuses a neighbour that is not on
    screen and leaves the key to GTK's own chain. That only keeps a missed
    case from trapping focus: the key then goes wherever GTK's chain leads,
    not to the region meant to come next.

20. **The composer's focus order is fixed.** Forward from the history: the
    optional reactions list, the optional bot buttons and links, **Attach**
    when the chat allows any attachment, **Emoji picker**, the message box,
    then the record button. `Shift+Tab` from the message box goes to
    **Emoji picker**, then **Attach** when it exists, then the last visible
    message; the optional detail lists are skipped on the way back.

21. **The conversation header has a stable reverse path.** `Shift+Tab` from
    the history reaches the message search button, then the video and voice
    call buttons (or the video-chat button in a group), the title button and
    the profile picture. The wiring is in `crates/tg-gtk/src/app.rs`, and
    each hop skips a hidden button rather than stopping on it.

22. **A detail region returns to its message by id.** `Shift+Tab` from the
    reactions list or the bot list returns to the exact message row,
    looked up from `reaction_message_id` or `bot_message_id`
    (`history_focus_widget`, `bot_owner_widget`). The list's own focus child
    is cleared as soon as focus leaves it, and a bot's edit rebuilds the row,
    so "where the cursor was" would land on a different message. Every other
    return to the history goes through `chat_view::focus_history`, never
    `focus::focus_list`, whose fallback there is the oldest loaded row
    (invariant 176).

23. **An inactive account is not in the tree, and never speaks or takes
    focus.** Each account is a whole surface kept parented in a `gtk::Stack`;
    only the visible child is mapped. The sign-in, connection-state and
    chat-list-populated handlers check `is_mapped()`, because every cached
    surface stays rooted (invariant 118). Surfaces are never removed and
    reparented: GTK would assign their accessible roles a second time.

24. **No open chat means no conversation subtree.** The split view has no
    content page at start-up or after a chat closes; opening a chat attaches
    the conversation page and closing it detaches the page before focus
    returns to a chat row. A placeholder conversation would still expose its
    history, composer and recorder to Orca.

25. **A control a dialog will return to stays focusable.** Making the pressed
    button insensitive before a confirmation drops its focus, and the dialog
    then has nowhere to return it. Re-entrancy is guarded with a dialog flag
    instead (invariant 65). The same holds for a button that starts a write:
    Save stays sensitive while the request is out, and a flag refuses a
    second press, so a refusal leaves the keyboard where it was
    (invariant 171).

## Keys

26. **The history's key controller runs in the capture phase.** `gtk::ListBox`
    binds `Space` and `Enter` at class level; a bubble-phase controller would
    run after them, and `Space` would open a message instead of ticking its
    check box. The same applies to any list that needs its own handling of
    keys the list already binds, including the context-menu key.

27. **`Space` in the history has a fixed order of meanings.** With selection
    mode on it toggles selection, on every message, because the rows are
    check boxes by then. With it off, on a voice message it plays or pauses
    inline and `Shift+Left` and `Shift+Right` step the playback rate, and on
    any other message it says how to start selecting
    (`tg_summary::selection_mode_hint`). It never starts selection mode by
    itself: that is the **Start or end selection mode** shortcut
    (`Ctrl+Space`, `Command::SelectMessages`) or the context menu's
    **Select**, so one key never means "play" on one row and "select" on
    the next.

28. **Escape is decided in one pure function.** The shell installs one
    capture-phase Escape controller on the account surface and one on the
    conversation host, and both ask `tg_core::interaction::resolve_escape`.
    Per-widget handlers would make the result depend on where focus drifted.
    The Contacts and Settings tabs are asked first: Settings pops an open
    category page (`Settings::go_back`), and on its category list, like
    Contacts with no search, it shows the Chats tab; neither reaches the
    conversation behind it. The shell's own state is consulted only for a key
    pressed in the shell window (invariant 140). The ladder runs innermost
    first: an open dialog keeps the key, then a recording is cancelled, then
    with focus in the search a query is cleared (an empty search lets the key
    go no further into the conversation), then the completion list closes, then
    selection, the reply or edit header, jump-back or a move to the message
    box from the history, and finally the chat closes. A chat without a
    message box closes from the history, so `Escape` never appears to do
    nothing. [User interface](user-interface.md) describes the ladder in
    full.

29. **Per-account keys are bound on the surface, not the window.** `Escape`,
    the tab keys, the search keys and the `nav.*` actions hang off the
    account surface, because a window-level controller of a hidden account
    keeps firing and a second account's actions would overwrite the first's.
    Only genuinely global bindings live on the window or the application:
    `win.switch-account`, `win.add-account`, `app.open-notification`, the
    call keys that ask every account's coordinators, close and activation.

30. **The attach key is bound on the conversation root.** Attach
    (`Ctrl+Shift+A` by default) is handled on the conversation widget, which
    is attached only while a chat is open, so the key is inert on the chat
    list without any "is a chat open" check. While a private call is ringing
    the same default answers it, because the call keys capture at the window
    above (invariant 95).

31. **The `/` and `@` completion binds only `Up`, `Down` and `Tab`, and only
    while it is showing.** `Enter`, typing and every other key keep their
    meaning, so the list can be ignored. It is its own `Escape` rung above
    closing the chat, or the first `Escape` after typing `/` would close the
    conversation; it is reported to the ladder even after focus moves to
    **Emoji picker**.

32. **The sign-in screen of an added account has a visible way out.** It
    replaces the whole shell, so a **Cancel and return to** button naming the
    account to return to is the only way back; `Escape` does the same, bound
    on the sign-in subtree rather than the window. The first account has no
    Cancel, because there is nowhere to return to.

## Announcements

33. **Every announcement goes through `crates/tg-gtk/src/announcer.rs`.** It
    wraps `gtk_accessible_announce()` and applies each class's pacing, rate
    limit and minimum verbosity tier. Choose the class deliberately:
    `Urgent` always speaks; `Info` is state the user cannot otherwise
    perceive; `Chatter` confirms something the user just did and is silent
    below the verbose tier.

34. **`Class::Navigation` is exempt from every gate, and only for movement the
    screen reader cannot see.** Rate-limiting would swallow items during fast
    arrowing, de-duplication would silence a return to the row just left, and
    the quiet tier would leave the list unreadable. It is high priority so
    the next arrow press interrupts the previous item. Use it only for "where
    the keyboard just moved" when focus did not move.

35. **A list driven from a widget that keeps focus is silent unless the
    application speaks it.** The completion popover is built with
    `autohide(false)` so focus stays in the message box. Orca does not follow
    `ActiveDescendant` for this list, so each selection is announced at
    `Class::Navigation`, with the match count in the first announcement; the
    relation is still published for other assistive technologies.

36. **A window that speaks registers with the announcer.** A screen reader
    follows the focused window, so announcements from the shell window are
    lost while the user is in another one. A toplevel that speaks must call
    `Announcer::add_root`, as split view's conversation window, the call
    windows, the shortcut editor and every modal window that reports an
    outcome while it stays open do, and the announcer emits from
    whichever registered window the user is in (invariant 61).

37. **A notification snapshot is synchronisation, not new messages.** TDLib
    replays `updateActiveNotifications` at start-up and after reconnecting.
    The reducer emits one `NotificationsSynchronized` event, the shell marks
    those keys as already seen and withdraws removed ones, and only later
    per-notification updates raise desktop alerts.

## Menus and dialogs

38. **Menus are `gtk::PopoverMenu`s built by `menu::present`.** A popover menu
    already looks like a menu to AT-SPI: it takes focus, exposes `menu` and
    `menu item` roles, arrow-navigates and closes on `Escape`. `present`
    parents it to a list row or to a plain `gtk::Button` such as **Attach**,
    and its entries come from the pure decision layer in `tg-core` (for
    example `tg_core::actions`), so the menu and the keyboard offer the same
    actions. Exactly two controls are
    `gtk::MenuButton`s: the navigation menu (`app::navigation_button`) and the
    call-device choosers (`calls::device_choice`). No node other than a
    combo box may carry the expandable state, because Orca appends
    "collapsed" to it; a `GtkMenuButton` is expandable only while its
    popover exists, which is why the AT-SPI fixture opens and closes the
    navigation menu once before checking (invariant 48).

39. **Context menus open from the `Menu` key, `Shift+F10` or a secondary
    click.** `menu::wire_list_context_menu` captures the key, because
    `gtk::ListBox` binds it at class level, and moves focus and selection to
    the clicked row before the menu opens, so the menu, the selection and the
    last row the screen reader named are the same. `menu::is_context_menu_key`
    accepts no other modifiers.

40. **Submenus slide; they are never nested popovers.** `menu::lines` renders
    `MenuEntry::Submenu`, and the submenu slides in over its parent, GTK's
    default. Nested popovers (`PopoverMenuFlags::NESTED`) close the whole menu
    when a submenu closes. `Left` (`Right` in a right-to-left layout) and
    `Escape` on any submenu item go back one level to the entry it was opened
    from (`menu::wire_submenu_return`, invariant 121).

41. **A menu of one item keeps focus on the item.** Every `GtkPopoverMenu`
    wraps its items in a focusable scroller; with a single item, `Down` would
    move to that scroller, which Orca reads as "scroll pane".
    `menu::keep_focus_in_menu` and `keep_focus_in_button_menu` take the
    scroller out of the focus chain without hiding it (invariant 80).

42. **While a popup is up, `Escape` belongs to the popup.** A popover is
    parented inside its window's tree, so a capture-phase `Escape` on the
    window sees the key first. `focus::wire_escape` and the chat editor's
    `wire_back_escape` check `focus::focus_is_inside_popover` and leave the
    key to the popup (invariant 62). So does every hand-written capture-phase
    handler, on a window or on a list a menu is parented to: the chat
    information window, the topic list (which also does not open a second
    menu from inside the first) and the report window.

43. **Every in-window dialog holds that window's `Escape`.** `adw::AlertDialog`
    is presented inside its parent window, so the window's capture-phase
    ladder would unwind behind an open question. Confirmations opened from
    the chat list report through `ChatList::connect_modal`, which the shell
    hands to `ChatView::set_dialog_open`, and the ladder's first rung keeps
    the key while one is open (invariant 64).

44. **A Settings category is a page, not an expander.** The Settings tab is an
    `adw::NavigationView`: a short list of category rows, each pushing its own
    page, so the page length never changes under the reading cursor. A pushed
    page announces its own title; going back focuses the row it was opened
    from and announces **Settings**.

45. **The file chooser is the desktop's own.** `gtk::FileDialog` is
    portal-backed and already keyboard-complete and known to Orca; a
    hand-built browser would be a worse copy. It cannot carry extra fields,
    so the caption is a second dialog that follows the picker.

46. **A form refuses bad input before it closes, and says why.** An error
    from TDLib after a dialog has closed cannot be connected back to what was
    typed. The poll dialog keeps **Create** disabled and a `Status` label
    names the first problem (`tg_core::poll::PollDraft::validate`,
    `tg_summary::poll_problem_message`), including two answers that read the
    same. The caption dialog counts UTF-16 code units against
    `message_caption_length_max`, disables **Send** and says
    **The caption is too long**; an empty caption is allowed. The chat editor
    refuses a public link that has not come back available and a title over
    `TITLE_MAX_LENGTH`.

47. **A control is offered only where it does something.** The
    **Send as file** switch appears only where the chat permits both photos
    and files and the file could be compressed. The delete dialog's
    **Also delete for** check box (followed by the chat's name) is a real
    check box in `adw::AlertDialog`'s extra child, offered only where
    `tg_core::permissions::delete_offers_revoke` says TDLib will honour it,
    after the chat has been re-fetched. In the chat editor a section the
    user may not change is absent, not disabled (`tg_core::chat_admin::edit_sections`).

48. **The group and channel editor works from decisions, and never traps the
    user.** `tg_core::chat_admin` decides who may edit what (`edit_sections`,
    from the rights to change information, invite users and restrict
    members), whether a public link is valid (`username_problem`) and which
    writes a save needs in which order (`plan`). The profile's Edit entry is
    offered only when at least one section would be visible, so nobody meets
    an empty page. "Public" means `usernames.active_usernames` is not empty,
    never `editable_username`. A basic group is upgraded with
    `upgradeBasicGroupChatToSupergroupChat` before a write that needs a
    supergroup, every later request uses the new chat id, and the profile and
    conversation follow it. A partial save re-reads the chat before Save is
    offered again, and if that read fails Save stays offered and reads again
    before planning (`Editor::stale`), so the draft is kept. While a save is
    out, the first close is refused and announces
    **Saving… Close again to leave now; the result will still be announced**;
    a second close leaves, and the outcome is still reported. `Escape` belongs
    to an open popover first, then pops a subpage, then closes the window
    (`chat_edit::wire_back_escape`). A title longer than `TITLE_MAX_LENGTH`
    (128 characters after trimming) is refused rather than silently cut by
    TDLib, and `Session::create_chat` refuses a channel requested with
    members, because `createNewSupergroupChat` takes none.

## Visual design

49. **The look is paint over an unchanged tree.** Avatars, bubbles, icon
    buttons, tiles and badges change nothing a screen reader finds or where
    `Tab` goes. `crates/tg-gtk/src/style.rs` builds every avatar, icon, tile
    and mark with the `Presentation` role (invariant 124).

50. **Pictures never replace names.** A button that shows an icon has its
    accessible name set explicitly first; `style::set_button_icon` keeps the
    words as a decorative label when the icon theme lacks the icon, so no
    button is ever blank.

51. **Tooltips are paint only.** `gtk_widget_set_tooltip_text` feeds the
    accessible description of a control that has none, which is extra
    speech. `style::Tooltip` answers `query-tooltip` itself and ignores
    keyboard-mode queries.

52. **Colours follow the desktop, and focus rings are never removed.** The
    stylesheet uses libadwaita's named colours, so light, dark, high contrast
    and the accent follow the system; the mode-dependent palette reloads on
    the style manager's `dark` and `high-contrast` signals. Sender names and
    badges are tested for 4.5:1 contrast in `style.rs`. A focused message
    keeps the row's focus ring.

53. **Nothing is shown that is not said.** Every visual-only fact on a row —
    time, muted icon, online dot, badges, the "You:" or "Draft:" prefix, a
    bubble's ticks and "edited" — is already in the row's narration.

## Conversation features

54. **Reactions are outside the message narration.** `message_row_label`
    leaves reactions out of the row's name so arrowing through a busy history
    stays concise. `Tab` from a message with reactions reveals one bounded
    list; its rows say the emoji, the count and whether the user chose it
    (`tg_summary::reaction_label`), `Up` and `Down` move inside it, and
    `Shift+Tab` returns to the same message (invariant 18).

55. **A bot's buttons and a message's links are one focus region.** `Tab` from
    the message reveals it, `prepare_focused_bot_items` returning `None` means
    the stop is skipped, and the buttons come before the links because the
    buttons are what a bot's message is for. Each row is built with the role
    matching what activating it does.

56. **A bot menu is read at press time.** A menu-driven bot answers a press by
    editing its message, which replaces every callback payload; pressing with
    the payload on screen is what Telegram rejects as `DATA_INVALID`.
    `activate_bot_item` takes the action from the message as it stands now.

57. **A menu that changes under the user is rebuilt in place and announced.**
    Nothing in GTK marks a bot swapping its buttons while focus stays put.
    `refresh_visible_bot_items` replaces the rows, keeps the cursor position
    (clamped) and announces the new size and the row under the cursor; an
    unchanged menu is left alone, and a withdrawn menu returns focus to the
    message list.

58. **A chat that refuses messages holds the reason where its message box
    would be, and does not speak it on entry.** An edit field that silently
    discards text is worse than none, and a sentence spoken every time a
    channel is opened talks over the message being read. `apply_send_rights`
    hides the composer, **Attach**, **Emoji picker** and the record button
    together and shows a read-only `gtk::Entry` in their place: named
    **Message** (or **Comment**) like the box it stands for, holding the
    reason from `tg_summary::send_restriction_reason`, and a tab stop, so
    whoever tabs there to write finds out why they cannot. It is an entry
    rather than a text view because its text is always one line, which a
    screen reader reads whole, and its name does not say "read only" because
    Orca does. The reason is announced (`Info`) only when it arrives in a
    chat that is already open, which nothing else would tell
    (`tg_core::permissions::restriction_is_news`). The `Escape` ladder is
    told there is no composer. The decision is
    `tg_core::permissions::send_rights`; `Store::send_rights` answers
    `SecretChatPending` or `SecretChatClosed` for a secret chat that is not
    ready and `Blocked` for a blocked person, before any chat permission is
    read. Where the **Join discussion** or unblock button takes the message
    box's place, it is the composer's tab stop instead of the field, and the
    reason is a `Status` label beside it: one stop, not two.

59. **A secret chat's key exchange is spoken where the user already is.**
    There is no separate banner: `tg_summary::secret_chat_state_label` is the
    chat row's preview (a secret row never speaks message content) and the
    header status. The header form omits the person's name, because the title
    is read just before it.

60. **The encryption key is text, not a picture.** No identicon is drawn;
    only the hexadecimal fingerprint is shown, grouped four bytes at a time
    for checking by ear (`tg_summary::encryption_key_text`), in a selectable
    `TextView` with a copy button. A pending chat says it has no key yet.

61. **A timer set elsewhere is shown, not rounded away.**
    `tg_core::secret::self_destruct_options_for` inserts the chat's current
    auto-delete time into the offered list when it is not already there, so
    the drop-down never reads "Off" while messages are being deleted.

62. **Comments are a scope.** A channel post's comment count is part of its
    one-row narration, with the visual comments label `Presentation`.
    Comments that can be neither read nor written are never opened: a refusal
    says **Comments are not allowed on this post** and leaves the user on the
    post (invariant 60). `Escape` from the comments returns to the exact
    source post.

63. **Poll option roles are fixed when the dialog is built.** A
    multiple-choice poll uses check-box rows and a single-choice poll radio
    rows, with `Checked` set from the start; a closed or unvotable poll uses
    plain rows (`crates/tg-gtk/src/poll.rs`). The options are one tab stop,
    and `Tab` moves on to **Vote** or the close button.

## Calls and media

64. **A media backend is never the keyboard surface.** libmpv's `GtkGLArea`
    and the GStreamer picture are non-focusable `Presentation` leaves; the
    player's own Play/Pause and position controls carry stable names and key
    descriptions, and focus starts on Play/Pause. Switching backend never
    replaces the controls or moves focus into rendered video.

65. **A call window chooses devices with a menu, not a combo box.** A
    `gtk::DropDown` changes its value as the arrows pass through it, which
    mid-call would switch the microphone at every step. `calls::device_choice`
    is a `gtk::MenuButton` over a stateful radio `GMenu`: nothing changes
    until an item is activated, each item has the radio role and checked
    state, and the button's own label states the current device
    (**Microphone:** followed by its name). Settings keeps drop-downs, where
    changing the value is the answer.

66. **The call's verification emoji are surfaced and spoken.**
    `callStateReady.emojis` is Telegram's whole man-in-the-middle check. The
    four emoji, joined with spaces so a screen reader does not read one
    unpronounceable token (`tg_summary::call_encryption_emoji_text`), become a
    button's label in the call window, are announced once at `Class::Info`
    and open a selectable, copyable field.

67. **The other side's mute state is reported.** A private call has no
    participant list, so a peer who mutes sounds like a broken line. The
    engine's remote-source change becomes `NativeEvent::RemoteMedia`, an
    `Info` announcement and a `Status` line in the call window; repeats are
    dropped. A group call names people from TDLib's participant updates
    instead.

68. **Participant mute acts on the participant under the cursor.** In the
    video-chat participant list, Mute participant (`Ctrl+M` by default)
    derives its action from the same facts as the participant menu
    (`tg_core::group_call::mute_shortcut`); on your own row it falls through
    to your microphone, and a refusal is spoken. Mute microphone
    (`Ctrl+Shift+M` by default) is always your own microphone. Other
    participants muting each other is announced at `Class::Chatter`.

69. **The audio device is an application choice.** One microphone and one
    speaker, chosen in Settings, reach calls, voice messages, cues and media
    players. A remembered device that is unplugged keeps its place in the
    list, named with **not connected** after it, rather than being replaced by
    the system default. A running call follows device changes but waits for
    an absent chosen device instead of switching to another (invariants 29
    and 115).

70. **A profile picture opens without blocking.** The viewer shows the best
    picture already at hand (the full file, the small one, then the
    minithumbnail) as one named image, downloads the full file at priority 16
    (32 on retry) and replaces the preview in place; progress, cancel and
    retry are named controls, and cancelling keeps the preview.

71. **A voice recorder's bus is watched or polled, never both.** The recorder
    watches the GStreamer bus for `level` messages and drops that watch
    before waiting for end-of-stream, because a live watch swallows the
    message the wait is for. The guard `Bus::add_watch_local` returns is
    kept, since dropping it removes the watch. The recorded length is the sum
    of the `level` messages' own durations, so the duration a listener hears
    is the audio actually encoded; the wait is bounded by `FINISH_TIMEOUT`
    (two seconds).

## Verifying a change

72. **Unit tests do not prove the widget tree.** The pure decision layers are
    tested headlessly; the tree is checked over AT-SPI.
    `scripts/check-atspi.sh` builds the account-free fixture
    (`LINGRAM_ATSPI_FIXTURE=1`) under Xvfb and checks roles, names, states,
    list descriptions, duplicate row text, unnamed focusables and a bounded
    node count, in English and again in Turkish so no real builder leaves a
    name untranslated. [Accessibility architecture](accessibility.md) and
    [Testing](testing.md) describe how to run it and how to inspect a live
    tree.

73. **Never inject synthetic key presses.** Tools such as `xdotool` steal
    focus from the person using the desktop. Inspecting the tree over AT-SPI
    is read-only; real keyboard behaviour and Orca speech are confirmed by a
    manual pass, and a report says which parts were observed and which were
    reasoned.

## Shared building blocks

74. **Reuse the helpers that encode these rules.** Each shape is one function,
    and a second copy is a second chance to get the rule wrong:
    - `crates/tg-gtk/src/widgets.rs`: `append_narration_row`,
      `append_labelled_row` and `append_compact_row` (one node, `Presentation`
      label inside), the re-readable `status_label`, `dialog_content` and
      `button_row` for a hand-built window, `close_on_click`, and
      `page_shell` for a page with a real Back button;
    - `crates/tg-gtk/src/focus.rs`: `make_single_tab_stop`, `focus_list`,
      `ignore_horizontal_arrows` and `wire_escape`;
    - `crates/tg-gtk/src/menu.rs`: `present`, `lines`,
      `wire_list_context_menu` and `keep_focus_in_menu`;
    - `crates/tg-gtk/src/timers.rs`: `debounce`;
    - `crates/tg-gtk/src/announcer.rs`: the announcement policy;
    - `crates/tg-gtk/src/style.rs`: decorative icons, avatars, tiles,
      `set_button_icon` and `Tooltip`;
    - `crates/tg-core/src/completion.rs`: the half the `/` and `@`
      completions share.
