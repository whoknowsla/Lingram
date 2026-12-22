# Chats, groups and channels

This page covers the chat list and what you can do with a chat, finding chats
and people, secret chats, blocking, the chat information window, creating and
editing groups and channels, forum topics, moderating a group and reporting.

How to move around the chat list and the window is described in
[Finding your way around](navigation.md). The keys named here are the
defaults; the complete list is in [Keyboard shortcuts](keyboard-shortcuts.md).

## The chat list

The chat list holds your chats, newest activity first, with chats you pinned
at the top. `Up` and `Down` move between chats and `Enter` opens one.

### What a chat row says

Each row is read as one sentence, in this order, leaving out what does not
apply:

1. "Secret chat", for a secret chat;
2. the chat's name, preceded by "Bot", "Group" or "Channel" for those kinds of
   chat;
3. "Online", for a person who is online now;
4. the number of new messages, or "Marked unread";
5. the number of unread mentions of you;
6. "New reactions";
7. "Notifications muted", whether the chat was muted by itself or follows a
   chat type muted in **Settings > Notifications**;
8. for a secret chat, where its setup has got to, in place of any message
   text; otherwise your draft ("Draft:" and its beginning), or the last
   message with "From you:" or "From" and the sender in a group;
9. the time of the last message.

### Chat actions

Press the `Menu` key or `Shift+F10` on a chat to open its menu, named
"Actions for" and the chat's name. It holds only the actions that apply:

- **Archive**, or **Unarchive** in the archive: move the chat to the archive
  or back. Saved Messages and Telegram's service notifications cannot be
  archived, so they have no **Archive**.
- **Pin to top** or **Unpin from top**.
- **Mute notifications** or **Unmute notifications**, except in Saved
  Messages, whose notifications Telegram does not let you change.
- **Mark as read** or **Mark as unread**.
- **Call**, a submenu with **Voice call** and **Video call** for a person,
  or the group's or channel's video chat. See [Calls and video chats](calls.md).
- **Start secret chat**, for a person; see [Secret chats](#secret-chats).
- **Block user** or **Unblock user**, or **Block bot** or **Unblock bot**; see
  [Blocking and unblocking](#blocking-and-unblocking).
- **Report…**; see [Reporting chats and messages](#reporting-chats-and-messages).
- **Select**, which starts choosing several chats with this one ticked; see
  [Choosing several chats](#choosing-several-chats).
- **Delete chat**; see [Deleting or leaving a chat](#deleting-or-leaving-a-chat).

Lingram confirms each change, for example **Chat archived**, **Chat pinned**,
**Chat muted** or **Chat marked as read**, and says so when Telegram refuses
it.

`Alt+V` on a focused chat calls the person, or starts, joins or returns to a
group's video chat; `Alt+Shift+V` makes a video call. See
[Calls and video chats](calls.md).

### Choosing several chats

To act on several chats at once:

1. On a chat, press `Ctrl+Space` (the **Start or end selection mode**
   shortcut) or choose **Select** in its menu. Each chat in the list becomes a
   check box, and the chat you were on is ticked.
2. Move with `Up` and `Down` and press `Space` or `Enter` on each chat you
   want. Lingram says how many chats are selected after each one. `Enter`
   ticks a chat instead of opening it while you are choosing.
3. Press the `Menu` key or `Shift+F10` for the actions on the selected chats.
   Each entry says how many of them it changes, for example **Mute 3 chats**.
   When some of the chats are muted and some are not, both **Mute** and
   **Unmute** are offered, each for the chats it would change. The menu can
   hold:
   - **Archive** in the main list, or **Unarchive** in the archive;
   - **Pin to top** and **Unpin from top**;
   - **Mute** and **Unmute** (Saved Messages is never muted);
   - **Mark as read** and **Mark as unread**;
   - **Clear history**, for chats with one person, secret chats and basic
     groups: their messages are removed for you only and the chats stay in
     your list;
   - **Delete**: private chats are deleted for you only, and groups and
     channels among them are left;
   - **Clear selection**.
4. **Clear history** and **Delete** ask first, and **Cancel** is the default.
   When the action is done, the check boxes go away and Lingram says what was
   done, for example **Archived 3 chats**. If Telegram refused some of the
   chats, it says how many and why.

`Escape` or `Ctrl+Space` stops choosing and clears the selection. Switching
between the chat list and the archive clears it too.

### Deleting or leaving a chat

1. Choose **Delete chat** in the chat's menu.
2. A dialog asks "Delete" and the chat's name. For a group or channel it
   says **This also leaves the group or channel. This cannot be undone.** For
   other chats it says the history will be removed from your chat list.
3. In a chat with one person, where Telegram allows it, the dialog has a
   check box, "Also delete for" and the person's name, which removes the
   conversation from their device too.
4. Press **Delete chat** to go ahead. **Cancel** is the default.

Deleting a group or channel you own, for everyone, is done from its edit
window; see [Editing a group or channel](#editing-a-group-or-channel).

## Archived chats and Saved Messages

- To see archived chats, open the navigation menu and choose
  **Archived Chats**. The list is then named **Archived chats**. Choose
  **Chats** in the same menu to go back to the main list.
- **Saved Messages** in the navigation menu opens your chat with yourself, a
  place to keep messages, notes and files. You can forward messages to it like
  to any other chat.

## Finding chats and people

1. Press `Ctrl+K` to move to the **Search chats** box. With no conversation
   open, `Ctrl+F` does the same.
2. Type part of a name, an `@username`, or a Telegram link such as
   `t.me/username`. A link is searched for by the username in it.
3. Lingram searches as you type and says how many results it found, or
   "No results for" and what you typed.
4. Press `Down` to move into the **Search results** list, and `Enter` to open
   a result.

The results come in up to two sections, each with a heading:

- **Chats**: your own chats that match, including ones Telegram finds on its
  server;
- **Global search**: public people, groups, channels and bots found by their
  username.

A chat appears only once, in the first section that has it. `Escape` in the
search box clears the search and returns to the chat list.

### Telegram links and usernames

Activating an `@username` or a Telegram link in a message opens the chat it
names inside Lingram; see [Opening links](messages.md#opening-links).

## Private chats

A chat with one person shows, in its header, the person's name with their
status: online, last seen at a time, or an approximate "last seen recently"
when they share no more than that. When the person is typing, recording or
sending something, that replaces the status. The header also has
**Start voice call** and **Start video call** (see
[Calls and video chats](calls.md)).

## Secret chats

A secret chat is end-to-end encrypted and lives only on the two devices that
take part. It is a separate conversation from your ordinary chat with the same
person.

### Starting a secret chat

1. In the chat list, focus your chat with the person.
2. Open its menu with the `Menu` key or `Shift+F10` and choose
   **Start secret chat**. The entry is offered only for a chat with a person,
   not with yourself, a bot or a deleted account.
3. A dialog asks "Start a secret chat with" and the person's name, and
   explains what a secret chat is. Press **Start**.
4. Lingram says the secret chat was created and is waiting for their device,
   and opens it.

### Before and after the other device accepts

Until the other person's device comes online and accepts, the secret chat
has no message box. A read-only **Message** field in its place says
**Waiting for the other person's device to accept this secret chat**, and the
chat list row says it is waiting. Once their device accepts, the message box
appears. If the secret chat is cancelled, the field says
**This secret chat was cancelled**.

A secret chat's row in the chat list never shows message text, only where
the chat's setup has got to, and its notifications say only
"You have a new secret message".

### Comparing the encryption key

To make sure nobody is in the middle, compare the chat's encryption key with
the other person, for example by reading it to each other on a call.

1. Open the secret chat's information window (press `Enter` on the chat's
   name in the conversation header).
2. Press **Encryption key…**.
3. The **Encryption key** window shows the key as hexadecimal digits in
   groups of four bytes, two groups to a line, so that it can be read aloud
   and compared by ear. If the two devices show the same key, the chat is
   end-to-end encrypted.
4. **Copy key** copies it. `Escape` closes the window.

Before the other device has accepted, there is no key yet, and the window says
so.

### Self-destruct and auto-delete timers

A secret chat can make messages disappear from both devices a set time after
they are sent.

1. In the secret chat's information window, press **Self-destruct timer…**.
   It is there only once the other device has accepted the chat, and not
   after the chat was cancelled.
2. Choose a time in the **Timer** drop-down: **Off**, each second from 1 to 15
   seconds, 30 seconds, 1 minute, 1 hour, 1 day or 1 week.
3. Press **Set timer**. Messages sent from then on use the timer; messages
   already sent are not affected.

Other chats have **Auto-delete messages…** instead, which deletes messages for
everyone after **Off**, 1 day or 1 week. It is offered in chats with a person
(not in Saved Messages, Telegram's service notifications or the chat of a
deleted account), and in groups and channels to those allowed to
change the chat's information. If another app set a time that is not on the
list, that time is shown as well, so the drop-down never claims **Off** while
a timer is running.

## Blocking and unblocking

You can block a person or a bot, from a chat with them or from a secret chat
with them. Groups and channels cannot be blocked.

1. Choose **Block user** (or **Block bot**) in the chat's menu in the chat
   list, or press the same button in the chat's information window.
2. A dialog asks "Block" and the name, and says what blocking does: a person
   cannot message or call you and does not see when you are online; a bot
   stops sending you messages. **Cancel** is the default; press **Block user**
   or **Block bot** to go ahead.
3. Lingram says the person was blocked.

In a chat with someone you blocked, the message box is replaced by the
sentence **You blocked this person. Unblock them to send messages** (or the
same for a bot) and an **Unblock user** or **Unblock bot** button. Unblocking,
from that button, the chat's menu or the information window, asks first in
the same way.

Everyone you have blocked is listed under **Blocked people** in Settings,
Privacy and security, where you can unblock them without opening a chat; see
[Settings](settings.md).

## The chat information window

Press `Enter` or `Space` on the chat's name in the conversation header to
open the chat information window. It is titled with the chat's name followed
by "information". Its details are read from Telegram each time it opens, and
a status line says **Chat information loaded** when they have arrived.
`Escape` or the **Close** button closes it.

At the top is a tab list with up to three tabs. A tab that does not apply to
the chat is not there.

- **Information**, always;
- **Members** (**Subscribers** in a channel), always in a basic group, and in
  other groups and in channels when Telegram lets you see the member list;
- **Media**, always.

### Information tab

The **Chat information** list has one row for each detail, read as the
detail's name and its value: the kind of chat, the username, the phone
number, the person's status, the number of members or subscribers, the
description or bio, the invite link, and, for a secret chat, its encryption
state and self-destruct timer, or an ordinary chat's auto-delete timer. The
last row is the chat's **ID**, the number bots and other Telegram apps know
it by.

Two rows appear only when they apply, straight after the kind of chat:

- **Restriction**, when Telegram restricts what a person or a channel shows
  you, with the reason Telegram gives, and "Content marked as sensitive"
  when Telegram marks it so;
- **Group messages**, for a bot: "Reads every message in its groups", or
  "Reads only commands and messages addressed to it". A bot that reads every
  message sees everything written in any group it is added to.

- `Up` and `Down` read the rows.
- Rows that say "press Enter to copy", such as the username, phone number,
  bio, invite link and ID, copy their value when you press `Enter`. Lingram
  says what was copied.
- After a person's bio, each link, `@username`, email address or phone
  number in it is a link row of its own, read as "In the bio" followed by the
  link's name, the same name it has in a message. `Enter` follows it the way
  it would from a message (see [Opening links](messages.md#opening-links)):
  a chat it reaches opens in the conversation and this window closes. A
  public group or channel you have not joined first asks "Join" and its
  name. A link to a message opens the chat it is in, and Lingram says so. The bio row
  itself still copies the whole bio.

Below the list are the buttons that apply to the chat and to what you are
allowed to do in it:

- **Open discussion group**, for a channel with a group where its posts are
  discussed, or **Open linked channel**, for that group. Either opens the
  other chat in the conversation and closes this window;
- **Self-destruct timer…** (secret chats) or **Auto-delete messages…**;
- **Encryption key…** (secret chats);
- **Edit…**, for a group or channel you may edit; see
  [Editing a group or channel](#editing-a-group-or-channel);
- for a person: **Add to contacts**, or **Edit contact…** and **Delete
  contact** when they are one already, and **Share contact…**; see
  [Contacts](contacts.md);
- **Block user**, **Unblock user**, **Block bot** or **Unblock bot**;
- **Recent actions…**, for administrators; see [Recent actions](#recent-actions);
- **Join requests**, followed by how many people are waiting, for an owner
  or an administrator who may add members, while someone is waiting; see
  [Join requests](#join-requests);
- **Report…**; see [Reporting chats and messages](#reporting-chats-and-messages).

### Members tab

The **Show** drop-down chooses which people are listed: **Members** (or
**Subscribers**), **Administrators**, and, if you may restrict members,
**Restricted** and **Removed**. A status line says how many are listed.

- `Up` and `Down` move between people. Each row says the person's name and
  their role, such as creator, administrator, bot or restricted, and any
  title they have. A bot that can read every message in the group is said
  as "bot that reads every message".
- `Enter` copies the person's username. A row of someone without a username
  does nothing on `Enter`.
- The `Menu` key or `Shift+F10` opens what you can do about them; see
  [Moderating members](#moderating-members). `Escape` closes that menu, or an
  open **Show** drop-down, and leaves the window open.
- A final **Load more** row fetches the next part of a long list. When the
  list could not be loaded, a **Try again** row asks again.

**Add members…** (**Add subscribers…** in a channel) opens a list of people to
add, where `Space` ticks each person and **Done** adds them. Lingram says how
many were added, and names anyone who could not be added and why, for example
because of their privacy settings.

### Media tab

The **Show** drop-down chooses a kind of shared media: **Photos and videos**,
**Photos**, **Videos**, **GIFs**, **Music**, **Voice and video messages**,
**Files** or **Links**. The **Shared media** list holds the items of that
kind, newest first, and a status line says how many there are.

- `Up` and `Down` read the items.
- `Enter` opens the item in the conversation, at the message it came in.
- A final **Load more** row fetches older items.

## Chats you cannot write in

Where you cannot send messages, the conversation has no message box. In its
place is a read-only field, also named **Message**, that says why. Press `Tab`
from the messages, as you would to write one, and Orca reads it. Lingram does
not say it when you open the chat; it speaks up only if the message box goes
away while the chat is open. The field holds one of these:

- **Only admins can post in this channel**
- **Sending messages is turned off in this group**
- **You are not allowed to send messages here**
- **Join this chat to send messages**
- **Waiting for the other person's device to accept this secret chat**
- **This secret chat was cancelled**
- **This topic is closed**
- **This account was deleted, so messages cannot be sent to it**

In a chat with someone you blocked, an **Unblock user** or **Unblock bot**
button takes that place instead; see
[Blocking and unblocking](#blocking-and-unblocking).

A basic group you created and then left reads **Join this chat to send
messages**, as for anyone who left it.

You can still read the history, and the **Attach** and
**Record voice message** buttons are absent too. Without a message box,
`Escape` in the history closes the conversation.

## Creating a group or channel

1. Open the navigation menu and choose **New Group** or **New Channel**.
2. A window opens with a status line that says what is still needed, such as
   **Enter a group name.** Type the name in the **Group name** or
   **Channel name** field.
3. Optionally, type a **Description**, and choose a time in the
   **Auto-delete messages** drop-down.
4. For a group, press **Choose members…** to pick people. The list holds the
   people you have talked with and your contacts, including bots. `Space`
   adds or removes a person, and **Done** closes the list. A group can also be
   created with nobody in it.
5. For a group, tick **With topics** to organise its messages into
   [forum topics](#forum-topics) from the start.
6. Press **Create**. It is available once the name is valid, and the status
   line says **Ready to create the group.** (or channel).

Lingram says the group or channel was created and opens it. Subscribers for a
new channel can be added afterwards from its **Subscribers** tab.

A group with topics is created first and its members are added straight
afterwards, one by one. Lingram says "created, with topics"; if anyone could
not be added, it also says how many members were added and names the others
with the reason, such as their privacy settings.

## Editing a group or channel

1. Open the chat information window and press **Edit…**. The button is
   there only if you may change something.
2. The **Edit chat** window opens. It shows only the sections you are allowed
   to change; the rest are absent rather than disabled.
3. Make your changes and press **Save**. Lingram says how many changes were
   saved. If only some could be saved, it says how many and why the rest were
   not.

The sections are:

- the name and the **Description**;
- the chat's type, Public or Private, with its public link (owner only);
- **Chat history for new members**: **Visible** or **Hidden**;
- **Topics**, which organises a group into forum topics (owner only, and not
  for a group linked to a channel as its discussion);
- **Permissions**, **Slow mode** and **Aggressive anti-spam**, for groups;
- **Sign messages** and **Show the author's profile**, for channels;
- **Copy invite link**;
- **Convert to supergroup…** (owner of a basic group only);
- **Delete Group** or **Delete Channel** (owner only), which removes every
  member and deletes all messages after asking you to confirm.

In a basic group, which is Telegram's simplest kind of group, making it
public or changing who can see its history first converts it into a
supergroup, as Telegram requires. Lingram does this as part of saving and
keeps the conversation open on the converted group.

**Convert to supergroup…** makes the same conversion on its own, so that the
group can then have topics, slow mode or a public link:

1. Save or cancel any other changes first; Lingram refuses to convert while
   there are changes not yet saved, and says so.
2. Press **Convert to supergroup…**. A dialog asks "Convert to a
   supergroup?" and says that members and messages stay and that it cannot
   be turned back. **Cancel** is the default; press **Convert**.
3. Lingram says the group "is now a supergroup", closes the edit window and
   the information window, and keeps the conversation open on the converted
   group. If Telegram refuses, Lingram says why and nothing changes.

### Type, public link and invite link

The type row, such as "Group type: Private", opens a page with the
**Public** and **Private** choices. A public chat can be found in search and
anyone can join it; a private one can be joined only by invitation or link.

For a public chat, type its link in the **Public link** field: letters,
numbers and underscores, at least 5 characters. The chat is then reached at
`t.me/` followed by the link. Lingram checks the link with Telegram as you
type and says the result, such as that it is available, already taken or
invalid. **Save** accepts only a link that Telegram has said is available.

The same page has **Restrict saving content**, which stops members
forwarding, saving or copying what is posted. **Back** or `Escape` returns to
the chat settings.

**Copy invite link** copies the link that lets someone join a private chat,
creating one if there is none, and says **Invite link copied**.

### Permissions and slow mode

The permissions row, "Permissions:" followed by how many are allowed, opens
the **Member permissions** page: one switch for each thing everyone in the
group may do, such as **Send Messages**, **Send Photos**, **Send Polls**,
**Change Their Own Tag** (the title shown beside a member's messages),
**Add Users** or **Pin Messages**, and, in a group with topics,
**Create Topics**. `Space` allows or forbids one. **Back** or `Escape`
returns.

**Slow mode** sets how long a member must wait between messages: **Off**, 10
seconds, 30 seconds, 1 minute, 5 minutes, 15 minutes or 1 hour.
Administrators are not affected.

**Aggressive anti-spam** lets Telegram delete more suspected spam
automatically. It sometimes deletes ordinary messages, which
[Recent actions](#recent-actions) lets you report.

## Forum topics

A group organised into topics opens its **Topics** list instead of a single
conversation. The list has a **Search topics** box and, if you may create
topics, a **New topic…** button.

- `Up` and `Down` move between topics. Each says its name and whether it is
  closed, pinned or muted, and its unread messages and mentions.
- `Enter` opens the topic as a conversation of its own. Its messages, drafts,
  search and replies all stay within the topic. `Escape` from the topic
  returns to the topic list.
- The `Menu` key or `Shift+F10` opens the topic's menu, and `Escape` there
  closes only the menu.
- `Escape` in the topic list returns to the chat list.

The topic menu holds the entries that apply: **Open topic**,
**Mark as read**, **Mute notifications** or **Unmute notifications**,
**Edit topic…**, **Pin to top** or **Unpin from top**, **Close topic** or
**Reopen topic**, **Hide from the list** or **Show in the list** (for the
General topic), and **Delete topic**. The General topic cannot be renamed or
deleted, only hidden. You may edit, close and reopen topics you created
yourself even without the right to manage topics.

An open topic follows changes made while you are in it, here or on another
device. When it is closed, the message box goes and Lingram says
**This topic is closed** (unless you may still write in it); when it is
reopened, the message box comes back and Lingram says
**This topic was reopened**; when it is deleted, the conversation closes and
Lingram says **This topic was deleted**.

**New topic…** and **Edit topic…** open a window with a **Name** field and a
**Colour** drop-down.

## Moderating members

In the **Members** tab of a group's or channel's information window, the
`Menu` key or `Shift+F10` on a person opens "Actions for" and their name. It
holds what you are allowed to do about them:

- **Open chat**;
- **Promote to administrator…** or **Edit administrator rights…**;
- **Restrict…** or **Change restrictions…**;
- **Remove from group** or **Remove from channel**;
- **Add back**, for someone on the **Removed** list.

When nothing can be done, Lingram says so. Each change is confirmed when
Telegram has made it, for example that the person is now an administrator or
was removed.

The list is what Telegram said when it was loaded. Before restricting someone
or adding them back, Lingram reads where they stand now; if that has changed,
for example another administrator removed them meanwhile, nothing is changed,
and Lingram says "The list was out of date, so nothing was changed" followed
by where they stand.

### Administrator rights

**Promote to administrator…** and **Edit administrator rights…** open a
window with one check box for each right, such as **Delete messages of others**,
**Ban users**, **Pin messages**, **Manage video chats** or
**Add new administrators**. Lingram reads the person's current rights from
Telegram before the window opens.

- A right you do not hold yourself cannot be given, and says
  **This account does not hold this right, so it cannot grant it**.
- An administrator appointed by someone else cannot be changed, and the
  window says so. Its boxes show the rights they hold, including any you do
  not hold yourself.
- **Custom title** is shown beside their messages instead of "admin".
- **Promote** or **Save** applies the rights, and **Dismiss** removes the
  person's administrator rights.

In a basic group an administrator holds every right, so there is nothing to
choose; the window says so.

### Restricting and removing

**Restrict…** opens the **Restrictions** window. A ticked box is something
the person may still do; unticking it takes it away from them only, not from
the whole chat. The **Until** drop-down sets how long the restriction lasts:
**Leave unchanged**, **1 hour**, **1 day**, **1 week**, **1 month** or
**Forever**. Press **Save** to apply it.

**Remove from group** asks first, and says that the person will not be able
to rejoin on their own. Removed people appear on the **Removed** list, where
**Add back** lets them join again.

### Transferring ownership

The owner of a supergroup or channel can hand it over to an administrator who
already holds every right.

1. Open that administrator's rights and press **Transfer ownership…**.
2. Lingram checks with Telegram first. Telegram requires two-step
   verification on your account, and refuses for a while after the password or
   the sign-in is new; Lingram says how long to wait.
3. A dialog asks "Make" and the name "the owner?", and explains that you stay
   an administrator but cannot take ownership back. Press
   **Transfer ownership**.
4. Enter your two-step verification password in the
   **Confirm with your password** dialog.

### Recent actions

Administrators can see what administrators have done in a group or channel
in the last 48 hours.

1. Open the chat information window and press **Recent actions…**.
2. The **Recent actions** window has a **Search the log** box, a
   **Filters…** button and the list of actions, newest first, each read as one
   sentence.
3. Focus moves to the newest action once the log has loaded, or to **Close**
   when there is nothing to show. `Up` and `Down` read the actions. A final
   **Load older actions** row fetches earlier ones.
4. The `Menu` key or `Shift+F10` on an action offers what can be done about
   it. Lingram first reads the person who did it from Telegram, then opens
   "Actions for" and their name, with the same choices as in the
   [Members tab](#moderating-members): **Open chat**, **Promote to
   administrator…**, **Restrict…**, **Remove from group** and the others you
   are allowed. For a message that the anti-spam filter deleted,
   **This was not spam** comes first and reports the mistake to Telegram.
   When nothing can be done, Lingram says so. After an editor closes, focus
   returns to the same action.

**Filters…** opens **Filter recent actions**, with a **Kinds of action** list
and an **Administrators** list. `Tab` moves from one list to the other, and
goes on to the buttons while the administrators have not loaded. `Space`
includes or excludes one; with nothing ticked, everything is shown. **Show everything** clears the filter and
**Apply** uses it.

### Join requests

An invite link, or a public group or channel, can make people ask an
administrator before they join. While someone is waiting, the chat
information window of an owner, or of an administrator who may add members,
has a **Join requests** button saying how many are waiting.

1. Press **Join requests**. The **Join requests** window lists the people
   asking, and a status line says how many there are.
2. `Up` and `Down` read the requests. Each says the person's name, their
   username, when they asked and the bio their request carries.
3. `Enter`, the `Menu` key or `Shift+F10` on a request offers **Approve**,
   **Decline** and, if you may ban people, **Decline and ban**, which also
   stops them asking again.
4. Lingram says what happened, for example that the person was let in, and
   the request leaves the list. If the request was declined but the ban
   failed, Lingram says so: that person can ask again.
5. **Approve all…** and **Decline all…** answer everyone at once after
   asking, with **Cancel** as the default.

A final **Load more requests** row fetches more of a long list. When the
window closes, the button's count is read again from Telegram.

### Moderator options when deleting messages

When you delete other people's messages in a group (not a channel), the
delete dialog can offer extra check boxes:

- "Also delete everything else" the sender "posted here", for moderators who
  may delete messages and restrict members. For one sender, Telegram's count
  is added once it is known, as "about" so many messages;
- "Remove" the sender "from the group", for moderators who may restrict
  members;
- **Report as spam to Telegram**, wherever Telegram allows the messages to be
  reported, whether or not you are a moderator.

Each of these is a separate request. Lingram says which of them went through,
and, urgently, which did not.

## Reporting chats and messages

You can ask Telegram's moderators to look at a chat or at messages.

- For a chat: **Report…** in its menu in the chat list, or in its information
  window.
- For one message: **Report…** in the message's menu.
- For several messages: select them (see
  [Selecting several messages](messages.md#selecting-several-messages)) and
  choose the report entry in the selection's menu, which counts the messages,
  as in "Report 3 messages…".

The questions come from Telegram, so they can differ from report to report.

1. Lingram says **Contacting Telegram…** and then opens the report window,
   which names what you are reporting.
2. The **Reasons** list holds Telegram's choices. Use `Up` and `Down`, and
   `Enter` to choose one. Telegram may follow with more specific choices.
3. If Telegram asks for a comment, type it in the comment field and press
   **Send report**.
4. **Back**, or `Alt+Left`, returns to the previous question without sending
   anything; `Tab` from the list reaches it first. **Cancel** or `Escape`
   abandons the report.

Lingram says **Report sent. Telegram moderators will review it.** when
Telegram accepts it.

If Telegram needs to know which messages you mean, the report window closes
and the conversation enters selection mode, with the instruction
**Choose the messages to report with the space bar, then report the selection from the message menu.**
Select the messages with `Space`, open the selection's menu and choose its
report entry; the report continues where it left off.
