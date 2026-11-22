# A chat's information window, forum topics, polls, secret chats and the
# report dialog (tg-gtk).

## The chat information window.

# The window's title; { $title } is the chat's name.
profile-window-title = { $title } information
profile-loading = Loading chat information…
profile-loaded = Chat information loaded
profile-load-failed = Chat information could not be loaded
profile-load-failed-detail = Chat information could not be loaded: { $error }
profile-information-list = Chat information
profile-information-help = Use Up and Down to read each detail. Enter copies a username, phone number, ID or invite link, and follows a link from the bio.
# One detail as shown on screen: { $name } is what it is ("Username"),
# { $value } the detail itself.
profile-row = { $name }: { $value }
profile-self-destruct-button = Self-destruct timer…
profile-self-destruct-help = Chooses how long after sending a message disappears from both devices
profile-auto-delete-button = Auto-delete messages…
profile-auto-delete-help = Chooses how long after sending a message is deleted for everyone, or turns an existing timer off
profile-encryption-key-button = Encryption key…
profile-encryption-key-help = Shows the key fingerprint to compare with the other person's device
profile-edit-button = Edit…
profile-edit-help = Opens the name, description, type, permissions and history settings of this chat
profile-recent-actions-button = Recent actions…
profile-recent-actions-help = What administrators have done here in the last 48 hours
profile-report-help = Asks Telegram's moderators to look at this chat
profile-open-discussion = Open discussion group
profile-open-discussion-help = Opens the group where this channel's posts are discussed
profile-open-linked-channel = Open linked channel
profile-open-linked-channel-help = Opens the channel whose posts this group discusses
profile-linked-chat-failed = The linked chat could not be opened: { $error }
# Said after a link to a message, followed from a bio, opened the chat the
# message is in.
profile-link-message-chat = Opened the chat the linked message is in
# The button to the people waiting to be let in; { $count } is how many.
profile-join-requests = Join requests, { $count } waiting…
profile-join-requests-help = Lists the people asking to join, to approve or decline them
profile-block-person-help = Stops this person messaging and calling you
profile-block-bot-help = Stops this bot sending messages
profile-unblock-person-help = Lets this person message and call you again
profile-unblock-bot-help = Lets this bot send messages again
profile-block-failed = Could not change the block: { $error }
# Labels the chooser of which kind of media to list ("Show: Photos").
profile-media-show = Show
profile-media-filter-help = Chooses which kind of shared media is listed
profile-media-list = Shared media
profile-media-help = Use Up and Down to read each item, then Enter to open it in the conversation. A final Load more row fetches older items.
profile-load-more = Load more
# { $summary } says how many items are listed.
profile-media-truncated = { $summary }. This is as far as the list goes
profile-media-load-failed = Shared media could not be loaded
profile-media-load-failed-detail = Shared media could not be loaded: { $error }

## A forum's topic list.

topics-title = Topics
topics-search = Search topics
topics-new-button = New topic…
topics-list-help = Up and Down move between topics, Enter opens the focused topic, the Menu key or Shift F10 opens topic actions, Escape returns to the chat list, Tab leaves the list
topics-turned-off = This group no longer uses topics
topics-load-failed = Topics could not be loaded
topics-load-failed-detail = Topics could not be loaded: { $error }
topics-load-more = Load more topics
# The name of the menu of things to do about one topic.
topics-menu-title = Actions for { $name }
# { $name } is the topic's name.
topics-change-failed = { $name } was not changed: { $error }
topics-delete-heading = Delete { $name }?
topics-delete = Delete topic
topics-delete-failed = { $name } was not deleted: { $error }
topics-new-title = New topic
topics-edit-title = Edit topic
topics-name = Name
topics-colour = Colour
topics-saving = Saving…
topics-created = Topic { $name } created
topics-renamed = Topic renamed to { $name }
topics-save-failed = The topic was not saved: { $error }

## The poll window.

poll-title = Poll
poll-answers = Poll answers
poll-answers-help-vote = Use Up and Down to move, Enter or Space to choose, then Tab to Vote
poll-answers-help-results = Use Up and Down to read the results, then Tab to Close
poll-vote = Vote
# Stands in for an answer whose text is missing.
poll-answer-fallback = Answer
# { $answer } is the answer's text.
poll-selected = Selected { $answer }
poll-unselected = Unselected { $answer }
poll-vote-submitted = Vote submitted
poll-vote-failed = Vote failed: { $error }
# The vote button once every choice of a multiple-answer poll is cleared.
poll-retract-vote = Retract vote
poll-vote-retracted = Vote retracted
poll-retract-failed = The vote could not be retracted: { $error }
poll-kind-quiz = Quiz
poll-kind-anonymous = Anonymous poll
poll-kind-public = Public poll
poll-votes = { $count ->
    [one] { $count } vote
   *[other] { $count } votes
}
poll-final-results = Final results
poll-already-voted = You already voted
# Parts of an answer's row, after its text: "Yes, 60 percent, 3 votes".
poll-option-percent = { $percent } percent
poll-your-choice = your choice
poll-correct-answer = correct answer

## Secret chats: the encryption key and the self-destruct timer.

secret-key-title = Encryption key
secret-key-pending = This secret chat has no encryption key yet. It appears once the other person's device has accepted.
secret-copy-key = Copy key
secret-key-copied = Encryption key copied
secret-self-destruct-title = Self-destruct timer
secret-auto-delete-title = Auto-delete messages
secret-self-destruct-explain = Messages sent from now on disappear from both devices after the time you choose. Messages already sent are not affected.
secret-auto-delete-explain = Messages sent from now on are deleted for everyone after the time you choose. Messages already sent are not affected.
secret-timer = Timer
secret-set-timer = Set timer
secret-setting-timer = Setting the timer…
# { $duration } is the chosen time ("1 day").
secret-timer-set = Timer set to { $duration }
secret-timer-failed = The timer could not be set: { $error }

## The report dialog. Its questions and choices come from Telegram.

report-contacting = Contacting Telegram…
report-failed = The report could not be sent: { $error }
# Spoken, so the key is named as it is said ("Alt Left"), not as shown.
report-back-help = Returns to the previous question, Alt Left
report-send = Send report
report-no-options = Telegram offered no reasons to choose from. Try again later.
report-reasons = Reasons
report-reasons-help = Use Up and Down to move, Enter to choose a reason
# Said when a page of reasons appears; { $name } is the page's question
# from Telegram, or "Reasons".
report-reasons-page = { $count ->
    [one] { $name }, { $count } reason
   *[other] { $name }, { $count } reasons
}
# $over is how many characters the comment has beyond the $max allowed.
report-comment-too-long = { $over ->
    [one] The comment is { $over } character over the { $max } allowed.
   *[other] The comment is { $over } characters over the { $max } allowed.
}
# Said when the page changes: { $heading } is the dialog's heading (the
# reason chosen so far), { $page } what the page asks for.
report-page = { $heading }: { $page }
profile-add-contact-help = Saves this person in your contacts
profile-edit-contact-help = Changes the name this contact is saved under, and your note about them
profile-share-contact-help = Sends this person's contact to a chat
profile-delete-contact-help = Removes this person from your contacts. The chat stays.
