# The Contacts tab, the forms that add and edit a contact, and what the
# contact actions say.

## The tab.

contacts-search-label = Search contacts
contacts-search-placeholder = Search contacts
contacts-search-description = Type a name or a username. Down moves into the list.
contacts-sort-label = Sort by
contacts-add = Add contact…
contacts-add-description = Saves a new contact by phone number
contacts-list-label = Contacts
# $chord is the delete key, said aloud.
contacts-list-description-key = Up and Down move between contacts, Enter opens the conversation, { $chord } deletes the contact. The Menu key or Shift F10 opens all actions for the focused contact.
contacts-list-description = Up and Down move between contacts, Enter opens the conversation. The Menu key or Shift F10 opens all actions for the focused contact.
contacts-menu-label = Contact actions
# A contact saved without any name.
contacts-unnamed = Unnamed contact
contacts-bot = Bot
contacts-reading = Reading contacts…
contacts-read-failed = Contacts could not be read: { $error }

## The line above the list.

contacts-status-empty = No contacts yet
contacts-status-count = { $count ->
    [one] { $count } contact, { $online } online
   *[other] { $count } contacts, { $online } online
}
contacts-status-no-match = No contact matches the search
contacts-status-matches = { $count ->
    [one] { $count } contact matches the search
   *[other] { $count } contacts match the search
}
contacts-search-failed = The search failed: { $error }

## The new contact and edit contact forms.

contacts-new-title = New contact
contacts-edit-title = Edit contact
contacts-first-name = First name
contacts-last-name = Last name
contacts-last-name-description = Optional
contacts-phone = Phone number
contacts-phone-description = With the country code, for example +44 20 7946 0958
contacts-note = Note
contacts-note-description = A private note only you can see. Optional
# $name is the person's first name.
contacts-share-phone = Share my phone number with { $name }
contacts-share-phone-description = { $name } cannot see your number under your privacy settings. Ticking this lets them see it.
contacts-save = Save
contacts-create = Add
contacts-ready = Ready to save
contacts-saving = Saving…
contacts-problem-first-name = Type a first name
contacts-problem-first-name-long = The first name can be at most { $max } characters
contacts-problem-last-name-long = The last name can be at most { $max } characters
contacts-problem-phone = Type the phone number
contacts-problem-phone-not-number = The phone number can only hold digits, spaces, dashes, dots and brackets
contacts-problem-phone-short = The phone number needs at least { $min } digits, with the country code
contacts-problem-phone-long = The phone number can have at most { $max } digits

## What the actions say.

# $name is the contact's name.
contacts-added = { $name } added to contacts
contacts-not-on-telegram = { $name } is not on Telegram yet. The number is kept, and they appear in your contacts if they join.
contacts-saved = Contact { $name } saved
contacts-save-failed = The contact could not be saved: { $error }
contacts-details-failed = The contact could not be read: { $error }
contacts-delete-question = Delete { $name } from your contacts?
contacts-delete-body = The chat with them stays. Only their entry in your contacts goes.
contacts-delete-confirm = Delete contact
contacts-deleted = { $name } deleted from contacts
contacts-delete-failed = The contact could not be deleted: { $error }
contacts-open-failed = The chat could not be opened: { $error }
# Sharing a contact's card. $name is the contact being shared.
contacts-share-title = Share { $name } with…
# The share picker's search field, where focus starts: what choosing a chat
# does.
contacts-share-search-label = Send { $name } to
# $name is the contact that was shared; $title is the chat it was sent to.
contacts-shared = { $name } sent to { $title }
contacts-shared-unnamed = { $name } sent
contacts-share-failed = The contact could not be sent: { $error }
contacts-share-refused = Contacts cannot be sent in this chat
contacts-phone-shared = Your phone number is shared with { $name }
contacts-phone-share-failed = The phone number could not be shared: { $error }
contacts-bar-dismissed = Bar dismissed
contacts-bar-dismiss-failed = The bar could not be dismissed: { $error }
# A conversation's bar about a join request; $title is the group or
# channel, which this chat's person administers.
contacts-bar-join-request-channel = You asked to join the channel { $title }, which this person administers
contacts-bar-join-request-group = You asked to join the group { $title }, which this person administers
