# Contacts

The **Contacts** tab lists the people saved in your Telegram contacts. From
it you can write to them, call them, add new contacts, change the name a
contact is saved under, send a contact to a chat and delete contacts. Your
contacts are kept by Telegram, so a contact added or changed on another
device appears here too, as it happens.

## Opening the Contacts tab

1. Press `Ctrl+Tab` until Lingram says "Contacts". From the **Chats** tab one
   `Ctrl+Tab` is enough.
2. Focus lands on the first contact in the list, or on the search box when
   you have no contacts.

You can also reach the tab list with `Shift+Tab` and choose **Contacts**
there.

## What the tab holds

`Tab` moves through the tab in this order:

1. the **Search contacts** box;
2. the **Sort by** drop-down, which orders the list by **Name** or by
   **Last seen**;
3. the **Add contact…** button;
4. the contact list, which is one stop: `Up` and `Down` move inside it.

`Tab` from the list returns to the tab list. Above the list, a line says how
many contacts there are and how many are online, or, while you search, how
many match.

Each contact is read as one sentence: the name the contact is saved under,
then whether they are online or when they were last seen, as far as their
privacy settings let you know. A contact whose account was deleted is read as
"Deleted account".

Sorted by **Last seen**, the people who are online come first, then whoever
was online most recently, then the people whose privacy settings say only
roughly when. A contact who comes online moves up the list; if focus is on
them, it moves with them. Lingram remembers the order you choose.

## Searching

Type in **Search contacts**. The list shows only the contacts whose name or
username matches, and `Down` moves from the search box into the list.
`Escape` clears the search. With no search, `Escape` returns to the
**Chats** tab.

## Keys in the contact list

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between contacts. |
| `Enter` | Open the conversation with the contact, on the **Chats** tab. |
| `Delete` | Delete the contact, after a question. This is the changeable **Delete** shortcut. |
| `Menu`, `Shift+F10` | Open the contact's menu. |

The menu holds **Send message**, **Voice call**, **Video call**, **Start
secret chat**, **View profile**, **Edit contact…**, **Share contact…** and
**Delete contact**. A bot saved as a contact cannot be called and has no
secret chats, and cannot be shared, so its menu has none of those.
**Share contact…** is offered only for a contact whose phone number you can
see: a contact sent to a chat carries the number and the name, and without
the number it would name nobody. A deleted
account's menu holds only **Delete contact**.

## Adding a contact

1. Move to **Add contact…** and press `Enter`. The **New contact** window
   opens with focus in **First name**.
2. Type the first name and, if you like, the last name.
3. Move to **Phone number**. It already holds the calling code of the
   country you are connecting from, such as "+44"; type the rest of the
   number, or replace it with a number from another country.
4. Press `Enter`, or move to **Add** and press it.

**Add** stays unavailable until the form can be saved, and the line under
the window's title says what is missing, for example "Type a first name" or
"The phone number needs at least 5 digits, with the country code".

When the number belongs to someone on Telegram, the window closes, Lingram
says "Ada Byron added to contacts" and focus moves to the new contact. When
nobody on Telegram has the number, Lingram says so and the window stays open,
so you can correct a mistyped number. Telegram keeps the number, and the
person appears in your contacts if they join later.

## Editing a contact

Choose **Edit contact…** in the contact's menu. The **Edit contact** window
holds:

- **First name** and **Last name**, the name the contact is saved under. Only
  you see it;
- **Note**, a private note about the contact that only you can see;
- **Share my phone number with Ada**, a check box that appears only when your
  privacy settings keep your number from them. Ticking it lets them see it.

**Save** writes the changes and Lingram says "Contact Ada Byron saved". A
note you did not touch is left as Telegram has it.

## Sending a contact to a chat

From the **Contacts** tab:

1. Choose **Share contact…** in the contact's menu.
2. A window like **Forward** opens, with focus in its search box, named
   for what it does: "Send Ada to". Type to search for a chat, or move into
   the list of recent chats with `Down`.
3. Press `Enter` on the chat. Lingram sends the contact and says where it
   went.

In a chat where you cannot send messages, Lingram says "Contacts cannot be
sent in this chat" instead.

From an open conversation, choose **Contact…** in the Attach menu
(`Ctrl+Shift+A`). **Send a contact** opens with focus in its search box,
above a line counting your contacts and the list of them by name. Type to
narrow the list (Lingram says so when nobody matches), press `Down` to move
into it, and `Enter` on the contact to send them to this chat.

## From a person's profile

The chat information window of a private chat (`Enter` on the chat's name in
the conversation header) has the contact buttons that apply:

- **Add to contacts**, for someone who is not a contact yet. It opens the
  **New contact** form with their name filled in.
- **Edit contact…** and **Delete contact**, for a contact.
- **Share contact…**, which sends their contact to a chat.

The buttons follow the change: after you add someone, **Add to contacts**
becomes **Edit contact…**, and focus moves to it.

## In a conversation

Telegram suggests actions above a conversation with someone new. They are a
group of buttons called **Suggested actions for this chat**, between the
conversation header and the message history, and Lingram says what they are
when they appear, for example "This chat suggests: Add Ada to contacts, Block
user, Report spam, Dismiss". The buttons can be:

- **Add Ada to contacts**: opens the **New contact** form for them;
- **Share my phone number**: lets someone who added you as a contact see your
  number;
- **Block user**: blocks them, after a question;
- **Report spam**: reports the chat;
- **Unarchive**: moves the chat out of the archive and turns its
  notifications back on, since Telegram muted it when it archived it. If
  the notifications cannot be turned back on, Lingram says the chat is
  still muted;
- **Dismiss**: removes the suggestions without doing anything.

When you asked to join a group or channel that this person administers, the
bar says so first, for example "You asked to join the group Book club, which
this person administers. Suggested actions: Dismiss", and offers only
**Dismiss**.

The suggestions go when Telegram says so, after you act on one or dismiss
them.

## A contact in a message

A message carrying a contact is read as "Contact", the name it was sent with
and, in full detail, the phone number. On it:

- `Enter` opens the conversation with the person, when they are on Telegram;
  otherwise Lingram reads the name and number on the card;
- the message's menu adds **Send message**, **Add to contacts** for someone
  who is not a contact yet, and **Copy phone number**, which is refused for a
  protected message.

## Deleting a contact

Press `Delete` on the contact, or choose **Delete contact** in its menu.
Lingram asks first; **Cancel** is the default. Deleting a contact removes only
their entry in your contacts: the conversation with them stays.
