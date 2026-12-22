# Messages

This page covers reading and writing messages in an open conversation: how a
message is read aloud, moving through the history, sending and formatting,
acting on messages, selecting several at once, reactions, searching,
comments, bot buttons, links, polls and payments.

The keys named here are the defaults; the complete list, and how to change
them, is in [Keyboard shortcuts](keyboard-shortcuts.md). How to reach the
history and the message box is in
[The parts of a conversation](navigation.md#the-parts-of-a-conversation).

## How a message is read

Each message in the history is one item, read as one sentence. Its parts
come in this order, and a part that does not apply is left out:

1. the sender's name;
2. what it replies to: "Replying to" with the original's sender and the
   beginning of its text, or the part of it that was quoted;
3. "Forwarded", or "Forwarded from" and the person, group or channel it was
   first sent from, then "by" and the name the post was signed with when the
   channel signs its posts;
4. the content: the text, or the kind of attachment with its details, such
   as a voice message's length and "Not played", or a file's size while it is
   not yet downloaded. A location, live location or venue is read with the
   venue's name and address, its latitude and longitude in degrees, and how
   exact the sender's device says they are; a live location that has
   stopped says "no longer updating". The chat list's preview names only
   the kind and a venue's name;
5. for a channel post with a discussion, **Leave a comment** or the number of
   comments;
6. "Pinned", if the message is pinned;
7. "Edited", if it has been edited;
8. the state and time: "Sending…", "Not sent, retry available" (or
   "Not sent" with the reason), or "sent" or "received" with the time. A
   message Telegram will not take again as it is is read as just "Not sent",
   with the reason if there is one;
9. for your own messages, "Seen" once it has been read, and "Not seen" until
   then. Channel posts have no such part.

The sender's name is said only where it tells you something: for other
people's messages in a group, and only on the first of several messages one
person sends within fifteen minutes. Your own messages and the messages in a
chat with one person do not repeat it.

Reactions are not part of this sentence; see [Reactions](#reactions).

## Date separators and the unread divider

The history has two kinds of item that are not messages:

- a date separator before the first message of each day, reading **Today**,
  **Yesterday** or the date, such as "12 March 2026";
- an **Unread messages** divider before the first message you have not read.

You pass them with `Up` and `Down` like any other item.

## Moving through the history

- `Up` and `Down` move between messages.
- `Enter` on a message does what the message is for: it opens a photo, video,
  file or other attachment (see [Media and attachments](media.md)), opens a
  poll, opens a channel post's comments, or, on a reply, jumps to the message
  it replies to. After that jump, `Escape` brings you back to the reply.
- The `Menu` key or `Shift+F10` opens the message's menu; see
  [The message menu](#the-message-menu).
- `Ctrl+End` jumps to the newest message.
- `Tab` leaves the history, towards the message box; `Shift+Tab` goes to the
  **Search messages** button.

When you open a chat, focus starts on the first message you have not read,
or on the newest message when you have read everything. If you press a key
before the messages arrive, for example to Tab into the message box and start
typing, focus stays where you moved it. If Telegram refuses to send the
messages, Lingram says so rather than showing an empty chat; opening the chat
again tries again.

### Older and newer messages

Lingram loads the history a part at a time. As you move towards the oldest
loaded message, older ones are fetched and added above it; moving towards
the newest loads newer ones below. Your place stays where it was while this
happens.

New messages in the open chat are spoken as they arrive, with the sender's
name. When you are reading further back and the newest messages are not
loaded, Lingram instead says how many new messages are below; `Ctrl+End`
takes you to them. When you send a message while reading further back, the
history moves to the newest messages, and focus stays in the message box so
you can go on typing. A message you send from another device counts as a new
message like anyone else's and does not move the history.

While you read, the messages that come into view are marked as read. This can
be turned off in Settings, Accessibility and behaviour (see
[Settings](settings.md)).

## Writing and sending a message

The message box is named **Message**. Its description lists its keys.

- `Enter` sends the message.
- `Shift+Enter` starts a new line.
- `Up` in an empty message box starts editing your last message.
- `Page Up` and `Page Down` jump to the first and last message visible in the
  history.
- `Shift+Tab` moves to the **Emoji picker** button, then **Attach**. A chat
  that allows no attachments has no Attach button: `Shift+Tab` from Emoji
  goes to the messages, and the message box's key help says so.
- `Tab` moves to the **Record voice message** button.
- `Escape` closes the conversation, or first cancels a reply or edit you have
  started (see
  [Leaving a conversation with Escape](navigation.md#leaving-a-conversation-with-escape)).

A message longer than Telegram allows in one message is sent as several
messages, split so that formatting is not broken and no character is cut
apart: an accented letter, a vowel sign, a flag or an emoji made of several
stays whole in one part. If only some of the parts
could be sent, Lingram says how many were sent and why the rest were not, and
puts the rest back in the message box. If by then you have moved to another
conversation, the rest is saved as the draft of the conversation you wrote it
in; if the message box or that draft already holds something you wrote since,
the rest is put on the clipboard instead, so nothing is overwritten. Lingram
says which it did.

Attachments, voice messages and the **Attach** and **Record voice message**
buttons are described in [Media and attachments](media.md).

### Choosing which key sends

If you often write messages of several lines, turn off
**Enter sends the message** in Settings, Accessibility and behaviour. Then
`Enter` starts a new line and `Ctrl+Enter` sends. The message box's
description changes to match.

### Formatting with Markdown

The message box takes Markdown, which Telegram turns into formatting when the
message is sent:

- `**bold**` for bold;
- `__italic__` for italic;
- `~~strikethrough~~` for strikethrough;
- `||spoiler||` for a spoiler;
- `` `code` `` for code within a line;
- three backticks before and after a block of code, for a code block. A
  language name may follow the opening backticks, on the same line, with the
  code starting on the next line;
- `[text](https://example.com)` for text that links to the address.

Markup that does not form a complete pair is sent as you typed it. Captions on
photos and files take the same Markdown.

### Inserting emoji

Press `Ctrl+Shift+E`, or press `Enter` on the **Emoji picker** button, to open
the emoji picker. It has an **Emoji category** drop-down and an **Emoji**
list.

- `Up` and `Down` move through the emoji in the current category.
- `Enter` inserts the focused emoji at the cursor in the message box. The
  picker stays open, so you can insert several.
- `Ctrl+Left` and `Ctrl+Right` switch to the previous or next category, and
  Lingram says the category's name. The categories are Smileys and people,
  Animals and nature, Food and drink, Activity, Travel and places, Objects,
  Symbols, and Flags; switching wraps round from the last to the first.
- `Escape` closes the picker and returns focus to the message box.

### Drafts

What you type is kept as a draft for that chat, and Telegram keeps it too, so
it is there on your other devices. When you come back to the chat, the draft
is back in the message box and Lingram says "Draft:" followed by its
beginning. A chat with a draft says so in the chat list.

## Replying to a message

1. Focus the message in the history.
2. Press `r`, or choose **Reply** in its menu.
3. Focus moves to the message box, which is now named after what you reply
   to, such as "Replying to" and the sender with the beginning of the
   message.
4. Write your reply and send it.

`Escape` cancels the reply. A message you cannot reply to says
**This message cannot be replied to**.

## Editing a message

1. Focus one of your own messages and press `e`, or choose **Edit** in its
   menu. To edit your most recent message, press `Up` in the empty message
   box instead.
2. The message box is named **Edit message** and holds the message's text.
   Where the message's formatting can be written as Markdown, it appears as
   Markdown markers you can change.
3. Change the text and send it with `Enter` (or `Ctrl+Enter`, if that is your
   sending key).

When Telegram has saved the edit, Lingram says **Edit saved** and the message
box returns to the draft you had before. Pressing `Enter` again while the
edit is still on its way says **The edit is still being saved** and sends
nothing.

`Escape` cancels the edit and restores the draft you had before. If the
message can no longer be edited, Lingram says so. If you send the text
unchanged, nothing is sent.

## The message menu

The `Menu` key or `Shift+F10` on a message opens its menu, named
**Message actions**. It holds only what Telegram allows for that message at
that moment, grouped in this order:

- **Reply**, **Edit**, **React**, **Open comments**,
  **Go to the original message** (on a reply);
- opening the attachment, for example **Open photo** or **Play voice message**,
  **Open poll**, **Read article in Lingram** for a message with a web link,
  and **Save as…**;
- **Forward…**, **Save to Saved Messages**, **Send again here**, **Pin** or
  **Unpin**, **Try sending again**, **Delete**, and **Select**;
- **Copy text**, **Copy link**, **Messages from this sender** (in groups and
  channels) and **Message details**;
- **Report…**.

**Save to Saved Messages** forwards the message to your Saved Messages in one
step. **Send again here** sends your own copy of the message to the same
chat, in the same topic or thread, without quoting its author. **Messages
from this sender** opens the search window with every message the sender has
in this chat; typing narrows it.

**Message details** opens a list you read with `Up` and `Down`: the message's
ID (the number in its link), the chat's ID, the date and time it was sent and
edited to the second, who sent it and their ID, where it was forwarded from
and who signed it there, and how many replies it has. `Enter` copies a row's value, and `Escape`
closes the window.

Entries that have a key show it beside the entry, and the menu follows the
keys you have set.

## Forwarding messages

1. Focus a message, or select several (see
   [Selecting several messages](#selecting-several-messages)).
2. Press `f`, or choose **Forward…** in the menu.
3. A window opens, titled "Forward" with the number of messages. Focus is in
   the **Forward to** box, which lists your recent chats; type a name or an
   `@username` to search.
4. Press `Down` to move into the **Chats** list, then `Enter` on the chat to
   forward to. The list is one `Tab` stop: `Tab` from it goes on to the
   options and the **Forward to** button, and `Shift+Tab` back to the search.

To forward to several chats, press `Space` on each one instead: every chat
row is a check box, and Lingram says how many chats are chosen. The chats
stay chosen when you search again. `Enter`, or the **Forward to** button that
names how many chats, then forwards to all of them, one after another.

To forward without showing who wrote the messages, tick
**Forward without quoting the author** before choosing. **Remove captions**,
offered only then, leaves the captions of photos and files out of the copies.
Lingram says how many messages were forwarded and where, and says so if some
chats or messages could not be forwarded, with the first reason. `Escape`
closes the window without forwarding.

## Deleting messages

1. Focus a message, or select several.
2. Press `Delete`, or choose **Delete** in the menu.
3. A dialog asks **Delete message?** (or how many messages), and says
   **This cannot be undone.**
4. Choose one of the buttons Telegram allows for these messages:
   **Delete for me** removes them only from your own chat history, and
   **Delete for everyone** removes them for everybody in the chat.
   **Cancel**, the default, deletes nothing.

In a group where you are a moderator, the dialog can also offer check boxes
for the sender of the messages; see
[Moderator options when deleting messages](chats.md#moderator-options-when-deleting-messages).

When a message is deleted while you are on it, Lingram says
**Message deleted** and moves focus to a neighbouring message. When you
delete messages other than the one you are on, such as a selection, Lingram
says how many were deleted once Telegram has done it.

## Copying text and links

- `Ctrl+C` on a message, or **Copy text** in its menu, copies its text or
  caption. With messages selected, it copies all of them.
- **Copy link** copies a link to the message. It is offered where Telegram
  has one, for example for a post in a public channel.

A message from a chat that restricts saving content cannot be copied, and
Lingram says **This message is protected and cannot be copied or saved**.

## Pinning a message

Choose **Pin** in a message's menu to pin it to the top of the chat, or
**Unpin** to remove it. The entries are offered only where you may pin
messages. A pinned message says "Pinned" when it is read.

In a group, pinning first asks **Pin this message?** with a
**Notify all members** check box, ticked by default; untick it to pin
silently. In a chat with one person, the check box is **Pin only for me**,
which pins the message for you alone. Channels and Saved Messages pin
without a question.

`Ctrl+Shift+P` (the **Pinned messages** shortcut) opens the search window
with the chat's pinned messages; `Enter` on one goes to it.

## Saving files

`Ctrl+S` on a message with an attachment, or **Save as…** in its menu, saves
the file where you choose. See [Media and attachments](media.md).

## Reading the full text of a message

`Ctrl+Enter` on a message opens its text in a window named
**Message text**, where you can read it at your own pace with the arrow keys,
select part of it with `Shift` and the arrow keys, select all of it with
`Ctrl+A` and copy with `Ctrl+C`. `Escape` closes the window. The text of a
protected message can be read there but not selected or copied.

## Retrying a message that was not sent

A message that failed to send is read with "Not sent" and the reason. Press
`F5` on it, or choose **Try sending again** in its menu, to send it again.
Lingram says **Resending message**.

Telegram says when a send cannot be tried again as it is. Such a message is
read without "retry available", and its menu has no **Try sending again**.

## Selecting several messages

Selection mode lets you forward, copy, delete or report several messages at
once.

1. Focus a message and press `Ctrl+Space`, or choose **Select** in its menu.
   The message is selected, and every message in the history becomes a check
   box.
2. Move with `Up` and `Down` and press `Space` on each message to select or
   deselect it. Lingram says how many messages are selected.
3. Act on the selection:
   - press `f` to forward, `Delete` to delete or `Ctrl+C` to copy, or
   - press the `Menu` key or `Shift+F10` to open the menu for the selection.
     Each entry counts what it acts on, as in "Forward 3 messages…",
     "Copy 3 messages", "Delete 3 messages" and "Report 3 messages…", and
     the last entry is **Clear selection**.
4. `Escape` or `Ctrl+Space` clears the selection and leaves selection mode.

Outside selection mode `Space` never selects. On a voice message it plays and
pauses it (see [Media and attachments](media.md)); on any other message
Lingram says which key starts selection mode. Once selection mode is on,
`Space` selects voice messages too. `Ctrl+Space` is the changeable
**Start or end selection mode** shortcut.

## Reactions

### Reading reactions

When the focused message has reactions, `Tab` from it moves to the
**Reactions to focused message** list. `Up` and `Down` read each reaction:
its emoji, how many people reacted with it, and whether you did.
`Shift+Tab` returns to the message.

### Adding or removing a reaction

1. Focus the message and choose **React** in its menu. **React** is offered
   only where reactions are allowed.
2. A window named **React** opens, with the **Available reactions** list.
   These are the reactions Telegram allows on that message.
3. Move with `Up` and `Down`. Each reaction says whether you have already
   chosen it.
4. Press `Enter` to add the reaction, or to remove it if you had chosen it.
   `Escape` closes the window without a change.

## Searching in a conversation

1. Press `Ctrl+F` in the open conversation, or press `Enter` on the
   **Search messages** button in its header.
2. A window opens with a search box named "Search messages in" and the chat's
   name. Type a word or phrase.
3. Press `Down` to move into the **Message search results** list, and `Up` and
   `Down` to read the results.
4. Press `Enter` on a result. The window closes and focus moves to that
   message in the history.

Lingram says how many results it found. The last row, **Load more results**,
fetches older results. `Escape` closes the search.

Opened for one sender's messages or for the pinned messages, the window is
titled with what it lists, focus starts on the results, and typing in the
box narrows them.

## Channel comments

A channel post that has a discussion says **Leave a comment**, or the number
of comments, when it is read. To open its comments, press `c` on it, choose
**Open comments** in its menu, or press `Enter` on it when it has no
attachment.

The comments open in place of the channel, as a history of their own. The
message box is named **Comment**, and replies, searching, drafts and
attachments all stay within the comments. `Escape` from the comments returns
you to the channel post.

- If you must join the channel's discussion group before you can comment, a
  **Join discussion** or **Request to join discussion** button takes the place
  of the message box.
- If you may read the comments but not write any, a read-only **Comment**
  field takes the place of the message box and says why.
- If the post does not accept comments, or has none yet and you may not write
  one, Lingram says **Comments are not allowed on this post** and you stay on
  the post.

## Mentions and bot commands

When you type `@` at the start of a word in the message box, a list of the
people you can mention in this chat appears above the box. When you type `/`,
the commands that the chat's bots offer appear instead. Focus stays in the
message box the whole time.

- Lingram says how many matches there are, and they narrow as you type.
- `Up` and `Down` choose a match, and Lingram reads it.
- `Tab` puts the chosen match into the message.
- `Enter` sends the message as usual.
- `Escape` closes the list.

Confirmations such as a completed mention or a closed list are spoken only
at the most talkative announcement level; see
[Accessibility guide](accessibility.md).

## Bot buttons and links in messages

When the focused message has bot buttons or links, `Tab` from it moves to the
**Buttons and links in focused message** list. Buttons come first, then links.
A location, live location or venue has one more link, **Open in map**, which
opens the place on OpenStreetMap in your web browser. Lingram looks up
nothing about the place by itself: the map is opened only when you ask.

- `Up` and `Down` move between them, and `Enter` activates one.
- `Shift+Tab` returns to the message.

Each item's name says what it does, unless all it does is send something to
the bot: a button "opens" a web address with its host named, "copies
text", "opens a chat", "opens secure checkout", "opens a mini app", or is
"not supported yet". A
link's name is its text, followed by the host when the text does not show the
address. A mention reads "open chat", an email address "write mail", a phone
number "call" and a bot command "send command".

A button that sends something to the bot says **Sent to the bot**, and the
bot's answer, if it gives one, is spoken. When a bot changes its buttons
while you are on them, Lingram rebuilds the list in place and says the menu
was updated.

## Opening links

Telegram links stay in Lingram:

- an `@username`, or a `t.me`, `telegram.me` or `tg:` link to a person,
  group or channel, opens that chat. A public group or channel you have not
  joined first asks "Join" and its name, with a **Join** button;
- a `tg://user?id=` link, which names a person by their number, opens your
  chat with them. Its name says "open chat" after the link's text. If
  Telegram does not let this account reach that person, Lingram says the
  chat could not be opened;
- a link to a message opens the chat at that message;
- an invitation link to a private group or channel shows the chat's name,
  kind, description, number of members and whether an administrator must
  approve you, with a **Join** or **Request to join** button. If you are
  already a member, the chat opens directly.

- an invoice link opens the checkout described in
  [Paying a bot's invoice](#paying-a-bots-invoice);
- a link to a bot's mini app opens the app; see [Mini apps](#mini-apps);
- a link that starts a bot opens the bot's chat and starts it, and Lingram
  says **Bot started**;
- a link to Telegram Premium opens the **Telegram Premium** window; see
  [Telegram Premium](navigation.md#telegram-premium);
- an Instant View link opens the article; see
  [Reading an article in Lingram](#reading-an-article-in-lingram).

A kind of Telegram link that Lingram does not handle yet says
**This kind of Telegram link is not supported yet**.

## Reading an article in Lingram

A message with a web link has **Read article in Lingram** in its menu. It
opens the linked page's Instant View, Telegram's plain version of an
article, in a Lingram window: headings, paragraphs, lists, tables and quotes,
which your screen reader's browse mode moves through like any web page.
Pictures and videos are named with their captions rather than shown, and
embedded content from other sites is offered as a link. A link in the
article opens through the same rules as a link in a message; a link to a
Telegram chat closes the article first, so the chat can be reached. When
the page has no Instant View, Lingram says so and opens it in your browser.
When the article cannot be loaded, Lingram says why, then opens the page in
your browser.

The window is the web window described in [Web pages in Lingram](#web-pages-in-lingram).

## Mini apps

A bot's button that "opens a mini app", or a link to one, opens the bot's
app in a Lingram window.

1. The first time in a session that you open a bot's app, Lingram asks
   whether to open it, and says that the app is a web page run by the bot
   that can see your IP address and basic information about your device.
2. The app loads, and focus moves into it.
3. Buttons the app shows under its page, such as its main button, are real
   buttons in the **App buttons** group after the page: `Tab` reaches them.
   Lingram says when the app shows a button, and its name. A button you
   pressed keeps the focus while the app works on it; its description says
   so, and pressing it again does nothing until the app is ready.
4. If the app has a back button, **Back**, `Alt+Left` and `Escape` press
   it. Otherwise `Escape` closes the app.

Opening the app, letting it send you messages and sending it your phone
number are all asked first, and **Cancel** or **Don't allow** is the
default. Lingram says your number was sent only once it reached the bot's
chat, or that it is still on its way; a bot you blocked is not sent it, and
you are told to unblock it first. An app opens a web link in your browser,
or follows a Telegram link to a chat, a group or a sticker set, only right
after you clicked in it or pressed one of its buttons, and not again and
again; otherwise Lingram says it did not open the link. An app shows one
popup at a time; from its second popup on, the popup offers
**Stop this app's popups**, and after that its popups are dismissed unseen
until you open the app again. An app that asks to be
confirmed before closing asks **Close anyway** first. Paying from an app
opens the ordinary checkout. Lingram does not let apps read your clipboard,
learn your location, use sensors or keep data on this computer; when an app
asks for something Lingram does not offer, Lingram says so.

## Web pages in Lingram

Payment forms, bank checks, mini apps and articles open in the same kind of
window. Its header holds **Back**, the page's title over the host the page
comes from, **Reload page** and **Close**, and a status line under it says
what the page is doing: **Loading a secure page from** and the host, then the
page's title and host once it has loaded. The host is always the real
server: a page cannot change it.

| Key | Action |
| --- | --- |
| `Escape` | Go back in a mini app that has a back button; otherwise close the window. A drop-down list on the page closes first. A provider's card form asks before it closes, with **Stay** the default. |
| `Ctrl+W` | Close the window. |
| `F5` | Reload the page. |
| `Alt+Left` | Go back. |
| `Tab` | Move through the page's links and fields, then the window's own buttons. |

Only secure (`https`) pages load. A page cannot open a second window, start
a download, choose a file, use the camera or microphone, show notifications
or go full screen, and nothing it stores outlives its window. A page whose
certificate is not trusted is not loaded, and Lingram says so; a page that
fails to load says why, and is never announced as loaded. When a page asks
you one question after another, each question from the second on offers
**Stop this page's questions**, which answers the rest for you until the
page loads again.

A payment page or a bank check goes back to Telegram, and closes, only when
the page itself returns to Telegram or you clicked a Telegram link on it;
something embedded in the page, such as an advertisement, cannot end it.

Other links open outside Lingram:

- web (`http` and `https`), email (`mailto`) and telephone (`tel`) links open
  in your desktop's default application, and Lingram says "Opened" with the
  host;
- any other kind of link first asks "Open" with the whole address, and says
  that it is not a web address and which kind of application would handle it.
  **Cancel** is the default; choose **Open** only if you trust it. Cancelling
  says **Not opened**.

## Polls

A poll is read with its question. Press `Enter` on it, or choose
**Open poll** in its menu, to open the **Poll** window.

1. The **Poll answers** list holds the answers. In a poll that allows one
   answer they are radio buttons; in one that allows several they are check
   boxes. A poll whose creator shuffled its answers lists them in the order
   Telegram chose for you, as other apps do.
2. Move with `Up` and `Down`, and press `Enter` or `Space` to choose an
   answer.
3. Press `Tab` to reach **Vote**, and press it.

Where Telegram shows results, each answer includes its percentage and the
number of votes, and the poll says whether it is anonymous, how many people
voted and whether you already voted. A quiz marks the correct answer once it
is known. A closed poll can only be read; its list says to use `Up` and `Down`
to read the results and `Tab` to reach **Close**.

If you have voted and untick every answer, the button becomes
**Retract vote**. When you cannot vote, the window says why, for example
**This poll is closed** or that only members of at least a day can vote.

Creating a poll is done from the **Attach** menu; see
[Media and attachments](media.md).

## Paying a bot's invoice

A bot's **Pay** button is listed as "opens secure checkout". Pressing it
opens a checkout made of a few dialogs, each completed with the keyboard.

1. Lingram says **Loading secure checkout**.
2. The first dialog names the product and lists each part of the price and
   the total, with the currency. A test invoice says
   **This is a test invoice; no real charge will be made.**
3. If the seller has payment terms, a dialog asks you to accept them. The
   **Read payment terms in browser** button opens them, and the
   **I accept the payment terms** check box accepts them.
4. If the seller needs order information, a dialog asks for the fields it
   needs, such as name, phone number, email address and shipping address.
   **Save order information** lets Telegram fill them in next time.
5. If there is a choice of shipping, the **Shipping method** drop-down lists
   each method with its price.
6. If the seller accepts a tip, the **Add a tip?** dialog says the most it
   accepts and offers **No tip** (the default), the seller's suggested
   amounts and **Other amount…**, which asks for an amount and checks it.
7. When there is more than one way to pay, **How do you want to pay?** lists
   them: each card saved with Telegram, **New card**, and any other way the
   seller offers.
8. For a new card through a provider Lingram works with directly, the
   **Card information** dialog asks for the card number, the expiry date as
   month slash year, the security code, and the other details the payment
   provider needs. **Save card with Telegram** is optional. For any other
   provider, its own card form opens in a Lingram window titled
   **Card details**; see [Web pages in Lingram](#web-pages-in-lingram). When
   you finish it, the window closes by itself, and if Telegram can keep the
   card, Lingram asks **Save this card?**, with **Don't save** the default.
9. Paying with a saved card asks for your two-step verification password,
   which then allows saved cards for half an hour.
10. The **Review payment** dialog says what you will pay, to whom, for what,
    with which card, any tip, and who processes the payment. **Cancel** is
    the default, so `Enter` alone never pays; press the **Pay** button that
    names the amount to pay.

In every dialog, a missing or wrong field is named in a status line that is
spoken, and you cannot continue until it is fixed. If your bank asks to
confirm the payment, its page opens in a Lingram window titled
**Payment check**. When it is done, or when you close it, Lingram says that
the seller's bot confirms a payment that went through in the chat. Otherwise
Lingram says **Payment successful**, or **Payment failed** with the reason.

Payments in Telegram Stars are a single dialog that states the cost in
Stars, with a **Pay** button that names the number of Stars.

Card details typed into Lingram go directly to Stripe or SmartGlocal over
an encrypted connection; a provider's own form receives them itself.
Lingram never stores them, and Telegram receives only the provider's token.
Without WebKitGTK 6.0, providers' own forms cannot be opened, and Lingram
says so; see [Installing Lingram](installation.md).
