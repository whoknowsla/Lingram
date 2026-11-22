# The open conversation: its header, message history, reactions, bot
# buttons, the message box with its reply and edit header, voice messages,
# selection, deleting and moderating, the links a message opens, and the
# announcements all of these make. Also the read-only message text window,
# the emoji picker and the two searches (chats, and messages in one chat).
#
# $error is always the reason Telegram gave, word for word.

## Header

# The chat's picture at the start of the header is a button. Its accessible
# name, while no chat has been named to it.
chat-view-profile-picture = Profile picture
# The picture button's accessible description as the header is first built,
# before it knows whether the chat has a picture.
chat-view-profile-picture-description = Opens the current profile picture, if one is available
# The picture button's accessible name once a chat is open; $title is the
# chat's name.
chat-view-profile-picture-named = Profile picture, { $title }
# The picture button's accessible description: the open chat has a picture,
# has none, or no chat is open at all.
chat-view-profile-picture-opens = Opens the current profile picture
chat-view-profile-picture-none = No profile picture is available
chat-view-profile-picture-closed = No conversation is open
# The picture button's accessible description in a channel post's comments.
chat-view-profile-picture-discussion-description = Opens the discussion group's profile
# Said when the picture button is pressed and the chat has no picture.
chat-view-no-profile-picture = No profile picture
# Shown in the header while no chat is open, and the name of the chat's
# title button then.
chat-view-no-conversation = No conversation open
# The chat's name in the header is a button.
chat-view-title-description = Opens chat information
# $title is the chat's name, $status what the header says under it
# ("online", "3 members").
chat-view-title-label = { $title }, { $status }
chat-view-search-button = Search messages
chat-view-search-button-description = Searches only within the current conversation
# Tooltips of the header's call buttons.
chat-view-voice-call-tooltip = Voice call
chat-view-video-call-tooltip = Video call
# Accessible names of the same buttons.
chat-view-voice-call-button = Start voice call
chat-view-video-call-button = Start video call
chat-view-video-chat-button = Video chat

## Opening and closing a conversation

chat-view-closed = Conversation closed
chat-view-unnamed-chat = Unnamed chat
# A forum topic's conversation: $topic is the topic's name, $forum the
# group's.
chat-view-topic-title = { $topic }, { $forum }

## A channel post's comments

# Under the comments' title in the header; $group is the discussion group's
# name.
chat-view-discussion-in = Discussion in { $group }
# $post describes the channel post the comments are about.
chat-view-discussion-description = Comments on channel post: { $post }. Escape returns to that post
chat-view-discussion-source = Channel post: { $post }
chat-view-comments-unavailable = Comments are not available for this message
chat-view-comments-not-allowed = Comments are not allowed on this post
chat-view-comments-failed = Comments could not be opened: { $error }
# $comments is "Leave a comment" or the number of comments ("3 comments").
chat-view-comments-opening = Opening { $comments }
# $title is the comments' title ("Comments", "3 comments").
chat-view-comments-closed = Closed { $title }
chat-view-no-comments = No comments here yet
chat-view-no-comments-start = No comments here yet. Write a message to start the discussion
# The forum topic open on screen was deleted, here or elsewhere.
chat-view-topic-deleted = This topic was deleted
chat-view-topic-reopened = This topic was reopened
chat-view-discussion-source-deleted = The channel post for these comments was deleted
chat-view-join-discussion = Join discussion
chat-view-request-discussion = Request to join discussion
chat-view-join-discussion-description = Joins the linked discussion group so comments can be posted
# Shown where the message box would be.
chat-view-join-discussion-to-comment = Join the discussion group to post a comment
chat-view-discussion-joined = Joined the discussion group
# The join button, once a request to join has been sent.
chat-view-discussion-request-button = Join request sent
chat-view-discussion-request-sent = Request to join the discussion sent
chat-view-discussion-needs-bot = A bot must approve joining this discussion
chat-view-discussion-declined = The discussion join request was declined
chat-view-discussion-join-failed = The discussion could not be joined
chat-view-discussion-join-failed-error = The discussion could not be joined: { $error }

## Message history

chat-view-history = Message history
# $title is the chat's name.
chat-view-history-named = Message history, { $title }
chat-view-reactions-region = Reactions to focused message
chat-view-reactions-region-description = Up and Down move between reactions. Shift Tab returns to the message.
chat-view-history-load-failed = The messages could not be loaded: { $error }. Open the chat again to retry.
chat-view-linked-message-failed = The linked message could not be loaded
chat-view-linked-message-gone = The linked message is no longer available
chat-view-send-failed = Message not sent
chat-view-send-failed-error = Message not sent: { $error }
# A long message goes out in parts; $sent of $parts went before the refusal.
# $parts is always more than $sent, and $sent at least 1.
chat-view-send-failed-partly = { $sent ->
    [one] Only { $sent } of { $parts } parts of the message was sent: { $error }
   *[other] Only { $sent } of { $parts } parts of the message were sent: { $error }
}
# A refused send, then where what was not sent is kept: $refusal is
# chat-view-send-failed-error or chat-view-send-failed-partly, $kept one of
# the three chat-view-send-unsent sentences below.
chat-view-send-failed-kept = { $refusal }. { $kept }.
chat-view-send-unsent-box = What was not sent is back in the message box
# The user has left the conversation the text was written in.
chat-view-send-unsent-draft = What was not sent is saved as that conversation's draft
# The box and the draft both hold something newer.
chat-view-send-unsent-clipboard = What was not sent is on the clipboard
# Said while the user reads older messages and new ones arrive.
chat-view-new-below = { $count ->
    [one] { $count } new message below
   *[other] { $count } new messages below
}
# A new message in the open chat; $sender is who sent it, $summary
# describes it.
chat-view-incoming = { $sender }: { $summary }
chat-view-message-deleted = Message deleted
chat-view-unread-divider = Unread messages
# The line above a reply's text in its bubble. These three are only drawn,
# never spoken: the row's narration says what the message replies to, and
# the bubble is hidden from screen readers. Keep the arrow.
chat-view-bubble-reply = ↳ reply
# $name is the sender of the message replied to.
chat-view-bubble-reply-to = ↳ { $name }
# $preview is the beginning of the message replied to.
chat-view-bubble-reply-to-preview = ↳ { $name }: { $preview }
# Under a message being sent.
chat-view-bubble-sending = sending…
chat-view-original-unavailable = Original message unavailable
chat-view-original-deleted = Original message was deleted

## Message box

chat-view-composer = Message
# The message box's name inside a channel post's comments.
chat-view-composer-comment = Comment
# The key help of the message box, for each choice of the send key, and in
# a channel post's comments. $attach is "yes" when the Attach button is
# there and "no" in a chat that allows no attachments, where Shift Tab
# goes from Emoji to the messages.
chat-view-composer-keys-enter = Enter sends, Shift Enter inserts a line break, { $attach ->
    [yes] Shift Tab reaches Emoji then Attach
   *[no] Shift Tab reaches Emoji
}, and Page Up reaches the messages. Type slash for bot commands or at sign for mentionable people; Up and Down choose and Tab completes. Escape closes the conversation
chat-view-composer-keys-ctrl-enter = Control Enter sends, Enter inserts a line break, { $attach ->
    [yes] Shift Tab reaches Emoji then Attach
   *[no] Shift Tab reaches Emoji
}, and Page Up reaches the messages. Type slash for bot commands or at sign for mentionable people; Up and Down choose and Tab completes. Escape closes the conversation
chat-view-composer-keys-comment-enter = Enter sends a comment, Shift Enter inserts a line break, { $attach ->
    [yes] Shift Tab reaches Emoji then Attach
   *[no] Shift Tab reaches Emoji
}, and Page Up reaches the comments. Type slash for bot commands or at sign for mentionable people; Up and Down choose and Tab completes. Escape returns to the channel post
chat-view-composer-keys-comment-ctrl-enter = Control Enter sends a comment, Enter inserts a line break, { $attach ->
    [yes] Shift Tab reaches Emoji then Attach
   *[no] Shift Tab reaches Emoji
}, and Page Up reaches the comments. Type slash for bot commands or at sign for mentionable people; Up and Down choose and Tab completes. Escape returns to the channel post
chat-view-record-button = Record voice message
# The record button while recording: pressing it sends.
chat-view-record-button-stop = Stop and send voice message
chat-view-attach-button = Attach
# Tooltip of the emoji button.
chat-view-emoji-tooltip = Emoji
chat-view-emoji-button = Emoji picker
# The list of bot commands or people that pops up while typing / or @.
chat-view-suggestions = Composer suggestions
chat-view-suggestions-commands = Bot commands
chat-view-suggestions-people = Mentionable people
chat-view-suggestions-closed = Suggestions closed
chat-view-mentions-failed = Mention suggestions could not be loaded
# $item is the bot command ("/start") or the person just completed.
chat-view-completed = { $item } completed
chat-view-unblock-user-description = Lets this person message and call you again
chat-view-unblock-bot-description = Lets this bot send messages here again
chat-view-unblock-failed = Could not unblock: { $error }
chat-view-block-failed = Could not block: { $error }
chat-view-could-not-send = Could not send: { $error }

## Replying and editing

chat-view-reply-not-allowed = You cannot send messages here, so you cannot reply
# Reply was chosen while the message box is editing a message.
chat-view-reply-while-editing = You are editing a message. Finish or cancel the edit to reply
chat-view-reply-refused = This message cannot be replied to
# The reply has no sender to name.
chat-view-replying-to-message = Replying to message
# $name is the sender of the message being replied to.
chat-view-replying-to = Replying to { $name }
# $preview is the beginning of that message.
chat-view-replying-to-preview = Replying to { $name }: { $preview }
# The message box's name while a reply is written; $header is the line above
# the box ("Replying to Ali: hello").
chat-view-composer-replying = { $header }, edit text
# The line above the message box while a message is edited.
chat-view-editing = Editing message
# The message box's name while a message is edited.
chat-view-composer-editing = Edit message
# Escape took the reply or edit away.
chat-view-header-cancelled = Cancelled
chat-view-edit-refused = This message cannot be edited
chat-view-edit-too-late = This message can no longer be edited
chat-view-edit-failed = Edit failed: { $error }
chat-view-edit-saved = Edit saved
# Enter pressed again while the previous press's edit is still on its way.
chat-view-edit-saving = The edit is still being saved
# The message being edited was deleted (here or elsewhere): the edit is over,
# and the next Enter sends a new message.
chat-view-edit-target-deleted = The message you were editing was deleted, so the edit was cancelled
chat-view-resending = Resending message
chat-view-resend-failed = Resend failed: { $error }

## Voice messages

chat-view-voice-playing = Playing
chat-view-voice-paused = Paused
chat-view-voice-stopped = Stopped
chat-view-voice-already-downloading = Voice message download is already in progress
chat-view-voice-downloading = Downloading voice message
chat-view-voice-download-failed = Could not download the voice message
chat-view-voice-unavailable = The voice message is unavailable
# $speed says the playback speed ("Normal speed", "1.5 times speed").
chat-view-voice-playing-message = Playing voice message. { $speed }
# $length is how long the message is ("1:05").
chat-view-voice-playing-length = Playing voice message, { $length }. { $speed }
chat-view-voice-none-playing = No voice message is playing
# The speed could not go further; $speed is the speed it stays at.
chat-view-voice-fastest = { $speed }, the fastest
chat-view-voice-slowest = { $speed }, the slowest
chat-view-voice-not-allowed = Voice messages are not allowed in this chat
# $length is how long the recording is ("0:12").
chat-view-voice-sending = Sending voice message, { $length }
chat-view-voice-send-failed = Voice message not sent: { $error }
chat-view-recording-cancelled = Recording cancelled

## Selection and the message menu

# The focused message was ticked or unticked; $count is how many messages
# are selected now.
chat-view-selected = { $count ->
    [one] Selected, { $count } message selected
   *[other] Selected, { $count } messages selected
}
chat-view-deselected = { $count ->
    [one] Deselected, { $count } message selected
   *[other] Deselected, { $count } messages selected
}
chat-view-selection-cleared = Selection cleared
chat-view-copied-messages = { $count ->
    [one] Copied { $count } message
   *[other] Copied { $count } messages
}
chat-view-forward-refused = { $count ->
    [one] This message cannot be forwarded
   *[other] These messages cannot be forwarded
}
# The title of the menu for the selected messages.
chat-view-selection-menu = { $count ->
    [one] Actions for { $count } selected message
   *[other] Actions for { $count } selected messages
}
# The title of the focused message's menu.
chat-view-message-menu = Message actions
chat-view-link-copied = Link copied
chat-view-no-public-link = This message has no public link
chat-view-message-pinned = Message pinned
chat-view-message-unpinned = Message unpinned
chat-view-pin-failed = Could not change the pin: { $error }
chat-view-pin-heading = Pin this message?
chat-view-pin-notify = Notify all members
chat-view-pin-only-for-me = Pin only for me

## Deleting

chat-view-delete-refused = { $count ->
    [one] This message cannot be deleted
   *[other] These messages cannot be deleted
}
chat-view-delete-question = { $count ->
    [one] Delete message?
   *[other] Delete { $count } messages?
}
chat-view-delete-cannot-undo = This cannot be undone.
chat-view-delete-for-me = Delete for me
chat-view-delete-for-everyone = Delete for everyone
chat-view-delete-failed = Delete failed: { $error }
# Said after a deletion the server confirmed, when the message the reader
# is on was not among the deleted (that one says chat-view-message-deleted).
chat-view-deleted-count = { $count ->
    [one] { $count } message deleted
   *[other] { $count } messages deleted
}
# Stands in for a sender whose name is unknown, in the moderator's check
# boxes ("Also delete everything this sender posted here").
chat-view-this-sender = this sender
# Descriptions of the moderator's check boxes in the delete dialog.
chat-view-delete-extra-sweep-description = Removes every message they have posted in this chat, not only the ones selected
chat-view-delete-extra-ban-description = They will not be able to rejoin on their own
chat-view-delete-extra-report-description = Sends the selected messages to Telegram's moderators
# What did not happen of the moderator's extras: clauses, joined with "; "
# after a lead-in, so each starts lower-case.
chat-view-delete-extra-sweep-failed = their other messages were not deleted: { $error }
chat-view-delete-extra-ban-failed = they were not removed: { $error }
chat-view-delete-extra-report-failed = the spam report was not sent: { $error }
# Nothing the moderator added went through; $failures are the clauses above.
chat-view-delete-extras-none = None of the extras went through: { $failures }
# $done says what did happen ("Also removed them from the group"), $failures
# what did not (the lower-case clauses above, joined with "; ").
chat-view-delete-extras-partial = { $done }. But { $failures }

## Reactions

chat-view-reactions-unavailable = Reactions are not available for this message
chat-view-react-title = React
chat-view-react-list = Available reactions
chat-view-react-list-description = Use Up and Down, then press Enter to add or remove a reaction. Escape closes.
# $reaction names the reaction (an emoji, or its name).
chat-view-react-chosen = { $reaction }, selected; press Enter to remove
chat-view-react-available = { $reaction }; press Enter to react
chat-view-reaction-removed = { $reaction } reaction removed
chat-view-reaction-added = Reacted with { $reaction }
chat-view-reaction-failed = Could not change the reaction: { $error }

## Bot buttons

chat-view-button-gone = That button is no longer there
chat-view-button-message-gone = That message is no longer open
chat-view-bot-no-answer = The bot did not answer: { $error }
chat-view-button-unsupported = This button is not supported yet
# The bot took its buttons away; focus returns to the messages.
chat-view-bot-menu-closed = Menu closed, message list

## Links in messages

chat-view-link-unsupported = This kind of Telegram link is not supported yet
chat-view-link-failed = This Telegram link could not be opened: { $error }
chat-view-username-failed = The Telegram username could not be opened: { $error }
chat-view-link-draft-unsupported = This link's draft text is not supported yet; the chat was opened without it
chat-view-cannot-join = You cannot join this chat
chat-view-person-failed = This person could not be opened: { $error }
chat-view-invite-failed = This chat invitation could not be opened: { $error }
chat-view-join-failed = The chat could not be joined: { $error }
chat-view-message-link-failed = The Telegram message link could not be opened: { $error }
# $title is the name of the group or channel.
chat-view-join-question = Join { $title }?
chat-view-join = Join
chat-view-request-to-join = Request to join
chat-view-join-request-sent-channel = Request to join the channel sent
chat-view-join-request-sent-group = Request to join the group sent
chat-view-join-needs-bot = This chat requires bot approval, which Lingram does not support yet
chat-view-join-declined-channel = The channel declined the join request
chat-view-join-declined-group = The group declined the join request
chat-view-join-unsupported-channel = The channel could not be joined
chat-view-join-unsupported-group = The group could not be joined
# The user declined to open a link.
chat-view-link-not-opened = Not opened
chat-view-recent-actions-unavailable = Recent actions are available only to administrators of groups and channels
chat-view-recent-actions-failed = Recent actions could not be opened: { $error }
# "Delete all from Ada" with how many messages that is, approximately.
chat-view-delete-extra-sweep-count = { $count ->
    [one] { $label }, about { $count } message
   *[other] { $label }, about { $count } messages
}
link-open-bot-start-not-sent = The bot's chat opens without the link's start command; press Start in the chat to send it
link-open-mini-app-from-chat = Mini apps open from a conversation; open this link from a chat
chat-view-saved-to-saved = Saved to Saved Messages
chat-view-sent-again = Sent again
chat-view-send-again-refused = This message cannot be sent again here
chat-view-details-title = Message details
chat-view-details-keys = Up and Down move between details, Enter copies the value, Escape closes
# $label names the detail, $value is its value.
chat-view-details-line = { $label }: { $value }
chat-view-link-not-a-bot = The link names an account that is not a bot
# A link asks to start a bot with a parameter; $bot is its username.
chat-view-bot-start-heading = Start { $bot }?
chat-view-bot-start-body = The link sends the bot a start command with its own parameter, as if you had pressed Start.
chat-view-bot-start-confirm = Start
chat-view-bot-started = Bot started
# $host is the web site the link went to.
chat-view-link-opened = Opened { $host }
chat-view-link-open-failed = Could not open the link: { $error }

## The read-only message text window

message-text-title = Message text
message-text-protected-description = Read only and protected: it cannot be selected or copied. Use the arrow keys to read, and Escape to close.
message-text-description = Read only. Use the arrow keys to read, Shift with the arrow keys to select, Control A to select all, Control C to copy, and Escape to close.

## The emoji picker

emoji-category-label = Emoji category
emoji-category-description = Choose an emoji category. Control Left and Control Right switch categories from the emoji list
emoji-list = Emoji
emoji-list-description = Up and Down move between emoji. Enter inserts. Control Left and Control Right switch categories. Escape closes the picker
emoji-picker = Emoji picker
emoji-row-description = Press Enter to insert this emoji
# $emoji is the emoji itself.
emoji-inserted = { $emoji } inserted

## Searching chats

search-placeholder = Search chats or @username
search-label = Search chats
search-description = Type a name or @username. Down moves to the results, Escape clears the search.
search-results = Search results
# $query is what the user typed.
search-no-results = No results for { $query }
search-result-count = { $count ->
    [one] { $count } result
   *[other] { $count } results
}
# A search of which some part failed (no connection, or the server refused
# it) and that found nothing in the rest. $query is what the user typed.
search-failed = The search for { $query } could not be completed
# Results found while some part of the search failed, so more may exist.
search-result-count-partial = { $count ->
    [one] { $count } result; part of the search could not be completed
   *[other] { $count } results; part of the search could not be completed
}

## Searching messages in one conversation

# $chat is the conversation's name.
search-messages-title = Search in { $chat }
# A narrowed search's window title; $what is "Messages from Ada" or "Pinned messages".
search-messages-narrowed-title = { $what } in { $chat }
search-messages-none-narrowed = No messages found
# What a search for one sender's messages is called; $name is the sender.
search-messages-from = Messages from { $name }
search-messages-pinned = Pinned messages
search-messages-placeholder = Search messages
search-messages-label = Search messages in { $chat }
search-messages-description = Type a word or phrase. Down moves to the results. Escape closes search.
search-messages-prompt = Type a word or phrase to search this conversation
search-messages-results = Message search results
search-messages-results-description = Use Up and Down, then Enter to jump to a message. A final Load more row fetches older results.
search-messages-searching = Searching…
search-messages-loading-more = Loading more results…
# $shown results are listed of the $total Telegram found.
search-messages-shown-of-total = { $total ->
    [one] { $shown } of { $total } result
   *[other] { $shown } of { $total } results
}
search-messages-failed = Message search failed
search-messages-failed-error = Message search failed: { $error }
# The last row of the results.
search-messages-more = Load more results
search-messages-more-label = Load more message search results
chat-view-contact-not-on-telegram = { $name } is not on Telegram. The card's number is { $phone }
chat-view-phone-copied = Copied { $phone }
# The group of buttons above a conversation with someone new.
chat-view-action-bar = Suggested actions for this chat
# Said when the bar appears; $actions are its buttons' names.
chat-view-action-bar-shown = This chat suggests: { $actions }
# The same for a bar that says what it is about first; $note is that
# sentence (a join request), $actions its buttons' names.
chat-view-action-bar-shown-note = { $note }. Suggested actions: { $actions }
# The bar's Unarchive moved the chat back, but its notifications, which the
# automatic archiving turned off, could not be set back to the default.
chat-view-unarchived-still-muted = Chat unarchived, but it is still muted: its notifications could not be set back to the default. { $error }
attach-contact-title = Send a contact
attach-contact-list = Your contacts
attach-contact-list-description = Enter sends the contact to this chat
attach-contact-none-shareable = None of your contacts can be sent: only a contact whose phone number you can see has a card to send
