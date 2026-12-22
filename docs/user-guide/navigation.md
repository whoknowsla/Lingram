# Finding your way around

This page describes how Lingram's window is organised and how to move around
it with the keyboard: the tabs, the navigation menu, the chat list, the parts
of an open conversation, context menus, dialogs, how `Escape` steps back,
split view and using several accounts.

The keys named here are the defaults. Many of them can be changed in
Settings, Keyboard shortcuts; the complete list is in
[Keyboard shortcuts](keyboard-shortcuts.md).

## The window and its tabs

Lingram's window has three tabs, in a tab list at the top:

- **Chats**, which holds the chat list and the conversation you open from it;
- **Contacts**, which holds your contacts (see [Contacts](contacts.md));
- **Settings**, which holds the settings categories (see [Settings](settings.md)).

`Ctrl+Tab` moves to the next tab and `Ctrl+Shift+Tab` to the previous one,
from anywhere in the main window or in a conversation window. The keys go
round: `Ctrl+Tab` on the last tab returns to the first. Lingram says the tab's
name and moves focus into it: to the chat list, the contact list, or the
list of settings categories.
You can also reach the tab list itself with `Shift+Tab` from the navigation
menu button.

When you start Lingram, the **Chats** tab is showing and focus is on the
first chat in the chat list.

The **Chats** tab has two parts:

- the side panel, which holds, in this order, the navigation menu button, the
  connection status line, the chat search box and the chat list;
- the conversation, which is present only while a chat is open. Before you
  open a chat there is no empty history or message box to stumble over.

## Moving between regions with Tab

`Tab` moves forward through the regions of the window and `Shift+Tab` moves
back. A list, such as the chat list or the message history, is one stop:
`Tab` enters it at the item you were last on, the arrow keys move inside it,
and the next `Tab` leaves it.

With no conversation open, the stops are:

1. the **Navigation menu** button;
2. the **Search chats** box;
3. the chat list.

`Tab` from the chat list returns to the search box. `Shift+Tab` from the
navigation menu button reaches the tab list.

With a conversation open, `Tab` from the chat list continues into the
conversation; see [The parts of a conversation](#the-parts-of-a-conversation).
`Shift+Tab` from the conversation's first control returns to the chat list.

## The navigation menu

The **Navigation menu** button is the first stop in the side panel. Press
`Enter` or `Space` on it to open the menu, `Up` and `Down` to move through its
entries, `Enter` to choose one and `Escape` to close it.

The menu holds, in this order:

- **Chats**: show the main chat list.
- **Archived Chats**: show the list of archived chats.
- **Saved Messages**: open your Saved Messages chat, the chat with yourself.
  Lingram says **Opening Saved Messages**.
- **Mark All as Read**: mark every chat in the list on screen as read, after
  a question whose default is **Cancel**.
- **New Group** and **New Channel**: open the window for creating a group or
  a channel (see [Creating a group or channel](chats.md#creating-a-group-or-channel)).
- **Telegram Premium**: open the Telegram Premium window (see
  [Telegram Premium](#telegram-premium)).
- **Accounts**: a section with one entry for each signed-in account. The
  entries are radio items, so your screen reader says which account is the
  current one.
- **Add Account**: sign in to another account. It is present only while
  fewer than ten accounts are signed in.

### Telegram Premium

The **Telegram Premium** window says whether your account has Premium, then
lists what Premium includes and the limits it raises, one sentence per row:
for example "Voice-to-text conversion. Read the transcript of any incoming
voice message." and "Pinned chats: 5, with Premium 10". Move through the
lists with `Up` and `Down`.

Without Premium, a button for each way to subscribe follows, naming its
length, price and any saving, such as "Subscribe for 12 months, 47.99 USD, 20
percent off". Pressing one closes the window and follows Telegram's payment
link, which leads to the ordinary checkout or to the bot that sells it. Most
often it opens the chat with Telegram's Premium bot and starts it for you, and
Lingram says the bot was started; the bot then sends an invoice to pay in that
chat. See [Paying a bot's invoice](messages.md#paying-a-bots-invoice). `Escape`
or **Close** closes the window.

## Searching for chats

`Ctrl+K` moves focus to the **Search chats** box from anywhere in the main
window or a conversation window; from the Contacts or Settings tab it returns
to the **Chats** tab first, and says so. When no conversation is open,
`Ctrl+F` does the same. Type a name, an `@username` or a Telegram link, then press `Down` to
move into the results. `Escape` in the search box clears the search and
returns focus to the chat list. The results are described in
[Finding chats and people](chats.md#finding-chats-and-people).

## The chat list

The chat list is one list of rows, one row per chat. Each row is read as one
sentence: the chat's kind and name, then whether it has new messages, mentions
or reactions, whether it is muted, and the last message or your draft with its
time. [What a chat row says](chats.md#what-a-chat-row-says) has the details.

- `Up` and `Down` move between chats.
- `Enter` opens the focused chat.
- The `Menu` key or `Shift+F10` opens the chat's actions, such as archiving,
  muting or deleting it (see [Chat actions](chats.md#chat-actions)).
- `Tab` leaves the list.

The list is named **Chat list**, or **Archived chats** while the archive is
showing, and Lingram says the name when you switch lists.

## Opening a conversation

Press `Enter` on a chat in the chat list. The conversation opens beside the
list and focus moves into its message history: to the first message you have
not read, or, when you have read them all, to the newest message. In a chat
with no messages yet, focus goes to the message box.

A group organised into forum topics opens its list of topics instead; see
[Forum topics](chats.md#forum-topics).

## The parts of a conversation

These are the conversation's stops, in the order `Tab` reaches them. A stop
that does not apply to the chat is absent rather than disabled, so `Tab` never
lands on something that does nothing.

1. **Profile picture**: opens the chat's current profile picture (see
   [Media and attachments](media.md)).
2. The chat's name. The button's name is the chat's title followed by its
   status: whether the person is online or when they were last seen, a
   group's or channel's member and online counts, or who is typing. `Enter`
   or `Space` opens the chat information window (see
   [The chat information window](chats.md#the-chat-information-window)).
3. Call controls: **Start voice call** and **Start video call** in a chat with
   one person, or the video chat control in a group or channel (see
   [Calls and video chats](calls.md)). They are absent while you are in a call.
4. **Search messages**: searches this conversation (see
   [Searching in a conversation](messages.md#searching-in-a-conversation)).
5. **Suggested actions for this chat**: present only when Telegram suggests
   something about a chat with someone new, such as adding them to your
   contacts (see [In a conversation](contacts.md#in-a-conversation)).
6. **Message history**: the list of messages (see [Messages](messages.md)).
7. **Reactions to focused message**: present only when the message you were on
   has reactions.
8. **Buttons and links in focused message**: present only when the message
   you were on has bot buttons or links.
9. **Attach**: present only where you may send attachments (see
   [Media and attachments](media.md)).
10. **Emoji picker**.
11. **Message**, the message box. In its place there may be a
    **Join discussion** or **Unblock user** button, or, in a chat you cannot
    write in, a read-only **Message** field saying why (see
    [Chats you cannot write in](chats.md#chats-you-cannot-write-in)).
12. **Record voice message**: present only where voice messages are allowed,
    and not in a chat with someone whose privacy settings refuse voice
    messages from you.

The two regions for the focused message are reached only going forward. From
either of them, `Shift+Tab` returns to the message they belong to.

Going backwards, `Shift+Tab` from the message box moves to **Emoji picker**,
then to **Attach** where it is present, then to the last message visible in
the history. `Shift+Tab` from the history moves to the last suggested action,
or to **Search messages** when there are none.

From the message box, `Page Up` jumps to the first message visible in the
history and `Page Down` to the last one visible. When one message is taller
than the history pane, these keys go to that message.

Coming back to the history from the header, a suggested action, a dialog or a
menu that closed returns you to the message you were last on. Before you have
been on one, it goes where opening the chat goes: the first message you have
not read, or the newest message.

## Leaving a conversation with Escape

`Escape` steps back one level at a time. Each press does the first of these
that applies:

1. In a dialog, `Escape` belongs to the dialog, which closes or cancels.
2. While you are recording a voice message, it cancels the recording.
3. In the chat search box, it clears the search when there is one and returns
   to the chat list. In an empty search box it does nothing.
4. While the list of mention or bot-command suggestions is showing above the
   message box, it closes the list.
5. In selection mode, it clears the selection.
6. While you are replying to or editing a message, it cancels the reply or the
   edit.
7. In the message history, it goes back to the reply you came from, if you
   jumped from a reply to the message it quotes. Otherwise it moves to the
   message box, or closes the conversation in a chat that has no message box.
8. Anywhere else in the conversation, such as the message box or the header,
   it closes the conversation.

When a conversation closes, focus returns to its row in the chat list, or to
the search results when you opened it from them and the search is still
there. Two places unwind differently:

- A forum topic closes back to the group's topic list, and `Escape` there
  returns to the chat list (or to the search results, as above).
- A channel post's comments close back to the post they belong to (see
  [Channel comments](messages.md#channel-comments)).

On the **Settings** tab, `Escape` in a category's page returns to the list of
categories, and on that list returns to the **Chats** tab. It never reaches a
conversation open on the **Chats** tab.

## Split view: a conversation in its own window

Normally a conversation opens beside the chat list, in the same window. With
split view on, each conversation opens in a window of its own instead. That
window holds only the conversation, so `Tab` cycles through the
conversation's controls without ever leaving it, and `Escape` (step 8 above)
closes the window and returns you to the chat list in the main window.

Turn it on or off with **Split view: conversations in their own window** in
Settings, Appearance. Lingram confirms the change with
**Split view on: conversations open in their own window** or
**Split view off: conversations open beside the chat list**.

A conversation that was open when you change the setting stays as it was,
comments and forum topics included, and focus stays on the switch. Turned
off, the conversation is beside the chat list again when you return to the
**Chats** tab. Turned on, its window opens when you next go to the **Chats**
tab, with focus in its message box.

The conversation window's title is the chat's name. `Ctrl+K`, `Ctrl+Tab` and
`Ctrl+Shift+Tab` work there as well: they bring the main window forward and
move focus into it.

## Context menus

Many items have a menu of actions: chats in the chat list, messages in the
history, people in a group's member list, forum topics and entries in a
group's recent actions. To open it, focus the item and press the `Menu` key or
`Shift+F10`. A right-click opens the same menu.

In a menu:

- `Up` and `Down` move between entries, and `Enter` chooses one.
- An entry that opens a submenu, such as **Call** in a chat's menu, opens with
  `Right` or `Enter`. Focus lands on the submenu's title; press `Down` to reach
  its entries.
- `Left` or `Escape` inside a submenu goes back to the menu it was opened
  from.
- `Escape` in the top level closes the menu.

A menu contains only the actions that are possible for that item at that
moment. For example, a message's menu offers **Edit** only for a message you
may still edit.

## Dialogs and windows

Lingram uses two kinds of secondary window.

- Questions, such as "Delete chat?" or "Block user?", are small dialogs with
  a few buttons. `Tab` moves between the buttons, `Enter` presses the focused
  one and `Escape` cancels. For anything that destroys or changes something
  for someone else, **Cancel** is the default button, so pressing `Enter` as
  soon as the dialog appears changes nothing.
- Tools, such as forwarding, searching a conversation, the chat information
  window, a poll or a report, open as windows of their own. `Escape` closes
  them.

## Several accounts

Up to ten Telegram accounts can be signed in at once. All of them stay
connected and receive notifications, whichever one is on screen. An account
that is not on screen does not move focus, and its connection changes and
sign-in progress are not announced. Activating a notification switches to the
account it belongs to and opens the chat.

### Adding an account

1. Open the navigation menu and choose **Add Account**.
2. The window shows a sign-in screen for the new account. Sign in as described
   in [First launch and signing in](getting-started.md).

While you are adding an account, the sign-in screen has a cancel button
named after the account you will return to, "Cancel and return to" followed
by that account's name. `Escape` does the same. Cancelling removes the
unfinished account and returns you to the other one.

The cancel button is there only while you are signing in to an account that
has never been signed in: at the phone number, code, password, e-mail and
name steps. It is never offered while an account is connecting, on the page
that says its database could not be opened, or for an account that has been
signed in before, so `Escape` there never removes an account.

When ten accounts are signed in, **Add Account** is no longer in the menu.
Log out of one from its Settings tab before adding another.

### Switching accounts

1. Open the navigation menu.
2. In the **Accounts** section, choose the account. Each entry is the
   account's name; an account whose name is not known yet is listed as
   "Account" with its number and phone number, and one that is not signed in
   as "Account" with its number followed by "not signed in".
3. Lingram says the account's name followed by "chat list", and focus moves to
   that account's chat list.

Each account keeps its own place: the conversation you had open and what you
had typed in it stay as you left them.

### Signing out of an account

Log out of an account with **Log out** in its Settings, Account category (see
[Settings](settings.md)). Lingram then says that the account was signed out
and that its messages on this device have been deleted. If other accounts are
signed in, Lingram switches to one of them; if it was the only account, the
sign-in screen appears again.

The same announcement is made if the account is signed out from another
device, for example from the list of active sessions in Telegram on your
phone.
