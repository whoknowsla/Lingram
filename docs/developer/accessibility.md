# Accessibility architecture

Lingram's primary user is blind and uses Orca and a keyboard only. A change
that looks right but cannot be reached with the keyboard, has no accessible
name, or cannot be understood without sight is a broken change, however good it
looks. This page explains how the interface is made accessible: how GTK's
accessibility layer is used, where names and roles come from, how the
application speaks, how focus is managed, and how to check a change before it
is merged.

The full list of rules that keep the interface accessible is in
[Accessibility rules](accessibility-rules.md). The widget structure the rules
apply to is described in [User interface](user-interface.md).

## GTK accessibility and the AT-SPI bridge

GTK 4 has its own accessibility layer: every widget implements
`GtkAccessible`, and on Linux GTK exposes the resulting tree to assistive
technology over AT-SPI on the accessibility D-Bus. Orca reads that tree. There
is no separate accessibility toolkit to program against, and nothing in Lingram
talks to AT-SPI directly; the interface is made accessible entirely through
the four things GTK lets a widget declare:

- **Role** (`gtk::AccessibleRole`): what the node is, such as `Button`,
  `Checkbox`, `Status`, `Heading`, or `Presentation` for decoration. A role is
  set when the widget is built and cannot be changed afterwards.
- **Properties** (`gtk::accessible::Property`): `Label` (the accessible name),
  `Description`, `HasPopup` and others, set with `update_property`.
- **Relations** (`gtk::accessible::Relation`): chiefly `LabelledBy`, which
  names a widget after another widget's text.
- **States** (`gtk::accessible::State`): `Checked`, `Expanded` and others,
  set with `update_state`.

The `GTK_A11Y` environment variable selects GTK's accessibility backend;
`GTK_A11Y=atspi` forces the AT-SPI bridge where it might otherwise not be
used.

The project needs GTK 4.14 or newer and libadwaita 1.5 or newer
(`features = ["v4_14"]` and `["v1_5"]` in `crates/tg-gtk/Cargo.toml`).
GTK 4.14 is the floor because it added `gtk_accessible_announce`, the call
every spoken announcement goes through. GTK 3 and ATK have no announcement API
at all, which is one reason the project cannot use them.

## Where names, roles and states are set

Accessible properties are set where a widget is built, in `crates/tg-gtk`, from
text that comes from the catalogs and from `tg-summary`.

- **Rows** are built by the helpers in `crates/tg-gtk/src/widgets.rs`.
  `append_narration_row`, `append_labelled_row` and `append_compact_row` make a
  `gtk::ListBoxRow` whose `Label` property is the complete spoken sentence and
  whose visible label carries `AccessibleRole::Presentation`, so a screen
  reader meets one node and reads it once. Where everything inside a row is
  decoration, the row's content box is `Presentation` too, which removes the
  whole subtree (`chat_list::row_content`). `append_compact_row` also fixes the
  row's role (`Button`, `Link`) at construction. Chat rows, message rows and
  search results follow the same shape in `crates/tg-gtk/src/chat_list.rs`,
  `crates/tg-gtk/src/chat_view.rs` and `crates/tg-gtk/src/search.rs`.
- **Buttons** that show an icon have their name set explicitly as a `Label`
  property before the icon replaces their words (`style::set_button_icon`), and
  key hints go in `Description`.
- **Drop-downs** are named through `LabelledBy` a persistent label, because a
  `gtk::DropDown` overwrites its own `Label` with the selected item;
  `settings::choice_row` in `crates/tg-gtk/src/settings/mod.rs` is the shared
  shape.
- **Live text** that must stay readable uses `widgets::status_label`, a label
  with `AccessibleRole::Status`. An announcement is heard once; a `Status` node
  stays on the page and can be read again.
- **Check boxes in multi-select** are message rows rebuilt with
  `AccessibleRole::Checkbox` and a `Checked` state when selection mode starts
  or ends, because the role cannot change on an existing row.

Plain control labels are catalog messages, looked up with the `t!` macro from
`tg-i18n` (see [the localisation page](localization.md)).

## Narration comes from tg-summary

`tg-summary` is the single source of every sentence that describes content:
row narration, chat-list previews, desktop notification bodies, announcements,
and every description that names a changeable key. It is pure Rust over
`tg-core` types, with no GTK, and composes its sentences from the `tg-i18n`
catalogs. `tg-gtk` only places the result on a widget. Keeping one function per
purpose means the spoken and the visible versions of the same thing cannot
drift apart, which is the lesson Unigram records in its `Automation.cs`.

Two forms describe a message's content:

- `content_summary` is the short form, for chat-list previews and other single
  lines: the content type and the caption.
- `content_details` is the narration form. It adds what Unigram speaks but
  does not show: duration, the "not played" state of a voice or video note,
  and the file size, but only while the file is not yet downloaded.

A message row's narration (`tg_summary::message_row_label`) is always built in
the same order, and its tests hold it there:

1. the sender's name, when it is informative;
2. the reply it answers, with a short preview;
3. where it was forwarded from;
4. the content, in its narration form;
5. the comment count, for a channel post that has comments;
6. pinned;
7. edited;
8. the sending state, or when it was sent or received;
9. for an outgoing message outside a channel, whether it has been seen.

Delivery comes last on purpose. Unigram announces the read state first, which
puts bookkeeping ahead of the message on every unread message.

Remote text is cleaned before it is spoken. `tg_core::text::sanitize_spoken`
removes bidirectional overrides and invisible characters, which could otherwise
reorder or hide what the screen reader says. Names and titles are cleaned on
the way into the store; message text is cleaned only where `tg-summary` turns
it into speech, because its entities are UTF-16 offsets into the exact text.

## Announcements

Everything Lingram says without the user moving focus goes through
`crates/tg-gtk/src/announcer.rs`, never through `gtk_accessible_announce`
directly. `Announcer::announce(class, text)` applies a policy per class: a
pacing rule inside a time window, a priority, and the lowest verbosity tier at
which the class is spoken.

The table lists the classes.

| Class | Used for | Pacing | Spoken from tier |
|---|---|---|---|
| `Urgent` | failures, deletions, anything the user must hear now | immediate, high priority | Quiet |
| `Navigation` | where the keyboard moved, when the screen reader cannot tell | immediate, high priority, no gates | Quiet |
| `Info` | state the user cannot otherwise perceive | a word-for-word repeat within 300 ms is dropped | Important |
| `Chatter` | confirmation of an action whose result is visible | as `Info` | Verbose |
| `Connection` | connection changes | 10 second window; the latest change is held | Important |
| `NewBelow` | "new messages below" while reading history | at most once every 5 seconds | Important |
| `Incoming` | a message arriving in the open chat | 2 second window; every message is held and said together | Important |

Choose the class deliberately:

- `Urgent` always speaks. Use it for errors and for outcomes that change what
  the user can do.
- `Info` is for state that is otherwise imperceptible, such as a restored
  draft or the result of a jump.
- `Chatter` confirms something the user just did and can already perceive,
  such as "Copied". It is silent at the default tier.
- `Navigation` is exempt from every gate: rate limiting would swallow items
  during fast arrowing, de-duplication would silence a return to the row just
  left, and hiding it at the quiet tier would leave a list unreadable. Use it
  only where the screen reader cannot follow focus by itself, such as the `/`
  and `@` completion list, which is driven from a message box that keeps
  focus, or the shortcut editor.

The verbosity tiers are `tg_core::settings::Verbosity`: `Quiet`, `Important`
(the default) and `Verbose`. The user chooses one in Settings > Accessibility
and behaviour with the **Spoken announcements** drop-down; `Announcer::follow`
keeps every announcer in step with the preference.

A held announcement is said when its window ends. `Announcer::withdraw` drops
what a class is holding when it has become untrue or someone else's business:
switching accounts withdraws the held `Connection` and `Incoming`
announcements, because a background account never speaks. `Announcer::flush`
says it at once, for a change after which it could no longer be placed, such
as leaving the conversation the held messages came from.

`gtk_accessible_announce` emits from one accessible node, and a screen reader
follows the window that has focus. The announcer is created on the main
window, and another toplevel registers with `Announcer::add_root` so that it
can be spoken from. Registered today are split view's conversation window, the
call and video-chat windows, the call's encryption key window, the media
player, the shortcut editor, and the forward, create-chat and edit-chat
windows. Each announcement is emitted from the registered window the user is
in, or from the main window when they are in none of them. A new window that
announces anything must register, or its announcements are emitted from a
window the user is not in (invariant 61).

The announcer logs an announcement's class and length, never its text:
announcements carry names, previews and message content.

## Focus management

The keyboard policy lives in `crates/tg-gtk/src/focus.rs`.

- `make_single_tab_stop(widget, next, previous)` makes a widget, usually a
  `gtk::ListBox`, one stop in the `Tab` order. A list box puts every row in the
  focus chain, so without it `Tab` walks a chat list one row at a time. The
  controller runs in the capture phase and moves focus to the neighbour the two
  closures name when the key is pressed, so a neighbour that only exists
  sometimes (the message box once a chat is open) can be resolved then.
  `Ctrl+Tab` and `Ctrl+Shift+Tab` hop the same way when no shortcut takes
  them first; by default Next tab and Previous tab do, at the surface's root,
  before any list sees the key. When the target cannot take
  focus, the key is left to GTK rather than swallowed.
- `focus_list(list)` focuses a row: the focused child, the selected row or the
  first row, whichever is shown (a row a filter has hidden is skipped). `grab_focus` on a `gtk::ListBox` focuses the box and leaves its
  cursor unset, so the first arrow key finds no cursor and focus leaves the
  list. `list_focus_widget` returns the row that represents a list in the
  `Tab` cycle.
- `focus_list_row(list)` does the same but never focuses the bare list: with
  no row shown it returns `false`, and the caller puts focus on the search
  field or the status line beside the list.
- `ignore_horizontal_arrows` swallows `Left` and `Right` inside a vertical
  list; otherwise `adw::NavigationSplitView` treats them as moving between
  sidebar and content, which looked as if the focused chat had been opened.
- `wire_escape(window)` makes `Escape` close a hand-built window, in the
  capture phase, except while focus is inside a popover (a drop-down's list, a
  menu): the first `Escape` there belongs to the popup.
- `user_is_in(window)` is true only for a window that is both visible and
  active; `is_within` and `focus_is_inside_popover` answer where focus is.

Two focus moves happen without the user: after start-up, focus moves to the
first chat row once the chat list has filled (and only if focus is still on
the empty list, the navigation menu or an empty search box), because GTK
gives initial focus to the first focusable widget while the list is still
loading; and closing a conversation returns focus to the chat list. A surface
that is not on screen never moves focus or speaks: its handlers check
`is_mapped()` first.

How `Tab` moves between regions, and the order `Escape` unwinds, are described
in [User interface](user-interface.md#tab-regions).

## Verifying a change

Unit tests cover the decision layers in `tg-core` and the sentences in
`tg-summary`. They do not prove what the widget tree exposes. A change to the
interface is checked in three ways.

### The AT-SPI fixture

`scripts/check-atspi.sh` builds `lingram` and runs it with
`LINGRAM_ATSPI_FIXTURE=1`, which builds a window from the real builders (the
navigation menu, chat and message rows, settings pages, the media player and
payment form controls) around fixed sample data, with no TDLib client and no
network. It runs under Xvfb and a private D-Bus session, once in English and
once in Turkish, and `scripts/check_atspi.py` walks the tree. It never injects
input. It fails when:

- a required node is missing (for example "Navigation menu", "Chat list",
  "Message history", "Attach", "Shortcut categories");
- a focusable node has no name;
- a node other than a combo box is expandable, which Orca would read as
  "collapsed";
- a row's narration appears on more than one node, which means a decorative
  label escaped `Presentation`;
- the inactive account surface appears in the tree;
- the tree grows past its bound of 220 nodes;
- in Turkish, a name the real builders give is still in English.

The pull-request Accessibility workflow runs the same command. How to run it
locally is in [the testing page](testing.md).

### Inspecting a live tree

The fixture checks structure. To see what a real session exposes, start
Lingram and read its tree from Python over AT-SPI. This is read-only and does
not disturb the running session:

```py
import gi; gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
desktop = Atspi.get_desktop(0)  # find the "lingram" application, then walk it
```

Check:

- each node's role and name, and the `FOCUSABLE`, `EXPANDABLE` and `CHECKED`
  states;
- that a row has no child repeating its text;
- that focus after start-up sits on a chat row;
- that the controls you changed have a name, and a description where their
  keys are not the standard ones.

A `page tab` node exposes a `click` action, so tabs can be switched from the
script without sending keys.

### The manual Orca pass

Only a person using Orca and the keyboard can confirm what is spoken and
whether a key does what it should: whether a menu opens, whether an
announcement is heard, whether focus lands where it should. A change to
keyboard behaviour or speech needs that pass on a live, open chat.

Never inject synthetic key presses (`xdotool` and similar tools) to test the
interface. They take focus away from the person using the computer. Report
plainly which parts of a change were observed in the tree, which were reasoned
about, and which still need a manual pass.

## Review checklist for interface changes

For a pull request that changes the interface, check that:

- every new control is reachable with `Tab` or the arrows, has an accessible
  name, and its role matches the keys it answers;
- a row or list item is one node whose name is its whole narration, with
  `Presentation` on its decorative parts and never on a container that holds
  anything a screen reader must reach (in GTK 4 the role removes the whole
  subtree);
- new spoken or narrated text is built in `tg-summary` from catalog messages,
  and labels exist in every locale;
- a new list is one `Tab` stop, is focused with `focus::focus_list`, and no
  `Tab` neighbour can be a hidden widget;
- a drop-down is a `gtk::DropDown` named through `LabelledBy`, not an
  `adw::ComboRow`;
- nonstandard keys are explained in the control's `Description`, built from
  the keymap when the key is changeable;
- `Escape` still unwinds one step at a time and a dialog or popover owns it
  while it is open;
- announcements use the announcer with a deliberately chosen class, and any
  new window that announces is registered with `Announcer::add_root`;
- a failure is announced or shown in a `Status` node, never left silent;
- visual changes leave the accessible tree unchanged;
- `scripts/check-atspi.sh` passes, and the description says what still needs a
  manual Orca pass;
- any new rule learnt is added to [Accessibility rules](accessibility-rules.md)
  or [Design decisions and invariants](design-decisions.md).
