# Running a group or a channel: creating one, editing it, its members and
# their rights, and the recent actions log (tg-gtk).

## Creating a group or a channel.

chat-create-status-group-name = Enter a group name.
chat-create-status-channel-name = Enter a channel name.
# { $max } is the longest a chat's name may be, in characters (128).
chat-create-status-name-too-long = A name can be at most { $max } characters.
chat-create-status-group-ready = Ready to create the group.
chat-create-status-channel-ready = Ready to create the channel.
chat-create-description = Description
chat-create-description-help = Optional. Shown to anyone who opens the chat's information.
chat-create-auto-delete = Auto-delete messages
chat-create-auto-delete-help = Messages are deleted for everyone this long after they are sent.
chat-create-choose-members = Choose members…
# The button that opens the member picker; it says how many are chosen.
chat-create-members-chosen = { $count ->
    [0] Members: none chosen
   *[other] Members: { $count } chosen
}
chat-create-members-help = Opens the list of people you have talked with and your contacts. A group can also be created with nobody in it.
chat-create-with-topics = With topics
chat-create-with-topics-help = Organises the group's messages into topics, like a forum. The members you chose are added once the group exists.
chat-create-creating = Creating…
# A person whose name is unknown; { $id } is their numeric Telegram id,
# passed as text so that its digits arrive exactly as Telegram gave them.
chat-create-user-fallback = User { $id }
chat-create-description-failed = The description could not be set: { $error }
chat-create-failed = The chat could not be created: { $error }
chat-create-contacts-failed = Your contacts could not be loaded: { $error }. People you have talked with are still listed.
chat-create-choose-members-title = Choose members
chat-create-people = People
chat-create-people-help = Space adds or removes a person.
chat-create-nobody = There is nobody to add yet. The group can be created empty, and people can be added once you have talked with them.

## Editing a group or a channel.

chat-edit-window-title = Edit chat
chat-edit-loading = Loading chat settings…
chat-edit-load-failed = Chat settings could not be loaded: { $error }
chat-edit-loaded = Chat settings loaded
chat-edit-description = Description
chat-edit-description-help = Shown to anyone who opens the chat's information.
# Shown under the chat's name to someone who may not edit the description.
chat-edit-no-description = No description
chat-edit-history = Chat history for new members
chat-edit-history-help = Whether people who join later can read what was said before.
chat-edit-topics = Topics
chat-edit-topics-help = Messages are organised into topics instead of one conversation. Opening the group then shows its topic list.
chat-edit-slow-mode = Slow mode
chat-edit-slow-mode-help = How long a member must wait between messages. Administrators are not affected.
chat-edit-anti-spam = Aggressive anti-spam
chat-edit-anti-spam-help = Lets Telegram delete more suspected spam automatically. It sometimes deletes ordinary messages, which Recent actions then lets you report.
chat-edit-sign-messages = Sign messages
chat-edit-sign-messages-help = Adds the name of the administrator who posted to each message.
chat-edit-show-author = Show the author's profile
chat-edit-show-author-help = Links each signature to the administrator's profile.
chat-edit-copy-invite = Copy invite link
chat-edit-copy-invite-help = Copies the link that lets someone join this chat. One is created if there is none.
chat-edit-channel-type = Channel type
chat-edit-group-type = Group type
chat-edit-public = Public
chat-edit-private = Private
chat-edit-public-link = Public link
chat-edit-public-link-help = Letters, numbers and underscores; at least 5 characters. The chat is reached at t.me followed by this link.
chat-edit-protect = Restrict saving content
chat-edit-protect-help = Stops members from forwarding, saving or copying what is posted here.
chat-edit-permissions = Permissions
chat-edit-permissions-help = Opens what everyone in this chat may do.
chat-edit-member-permissions = Member permissions
chat-edit-member-permissions-help = What everyone in this chat may do. Space allows or forbids one.
chat-edit-back-help = Returns to the chat settings. Escape does the same.
chat-edit-checking-link = Checking the link…
chat-edit-link-check-failed = The link could not be checked: { $error }
chat-edit-link-not-checked = The link has not been checked yet.
chat-edit-name-empty = Enter a name for this chat.
# { $max } is the longest a chat's name may be, in characters (128).
chat-edit-name-too-long = A name can be at most { $max } characters.
chat-edit-saving = Saving…
# Said when the window is asked to close while a save or deletion is still
# waiting for Telegram. A second close does close it.
chat-edit-saving-close-again = Saving… Close again to leave now; the result will still be announced
# A change failed after { $count } others were saved, which may be none;
# { $error } is the server's reason it failed.
chat-edit-partial = { $count ->
    [0] Nothing was saved: { $error }
    [one] { $count } change was saved, but the rest could not be: { $error }
   *[other] { $count } changes were saved, but the rest could not be: { $error }
}
# The same, when the chat's settings could not be read again afterwards. It
# includes chat-edit-partial, which is given the same $count and $error.
# Pressing Save again reads them first, then retries.
chat-edit-partial-stale = { chat-edit-partial }. The chat's current settings could not be re-read either; Save reads them again before retrying
# Save was pressed after that, and the settings still could not be read, so
# nothing was sent. { $error } is the server's reason.
chat-edit-reread-failed = The chat's current settings could not be read, so nothing was saved: { $error }
chat-edit-invite-failed = The invite link could not be created: { $error }
chat-edit-no-invite = This chat has no invite link
chat-edit-invite-copied = Invite link copied
chat-edit-channel-deleted = Channel deleted
chat-edit-group-deleted = Group deleted
chat-edit-delete-failed = The chat could not be deleted: { $error }
chat-edit-upgrade = Convert to supergroup…
chat-edit-upgrade-help = Turns this basic group into a supergroup, which can have a public link, topics and many more members. It cannot be turned back.
chat-edit-upgrade-heading = Convert to a supergroup?
# { $title } is the group's name.
chat-edit-upgrade-body = { $title } becomes a supergroup. Its members and messages stay. A supergroup can have a public link, history for new members, slow mode, topics and many more members, and it cannot be turned back into a basic group.
chat-edit-upgrade-confirm = Convert
chat-edit-upgrade-done = This group is already a supergroup
chat-edit-upgrade-unsaved = Save or cancel your changes before converting the group.
chat-edit-upgrading = Converting…
chat-edit-upgraded = { $title } is now a supergroup
chat-edit-upgrade-failed = The group could not be converted: { $error }

## The recent actions log.

event-log-title = Recent actions
# The window's heading; { $chat } is the group's or channel's title.
event-log-heading = Recent actions in { $chat }
event-log-intro = What administrators have done here in the last 48 hours. Only administrators can see this, and it cannot be edited.
event-log-search-placeholder = Search the log
event-log-filters-button = Filters…
event-log-list-help = Up and Down read each action, newest first. The Menu key or Shift F10 offers what can be done about one. A final Load older actions row fetches earlier ones.
event-log-load-failed = Recent actions could not be loaded
event-log-load-failed-detail = Recent actions could not be loaded: { $error }
event-log-load-older = Load older actions
event-log-no-match = No actions match this filter
event-log-empty = No actions in the last 48 hours
event-log-count = { $count ->
    [one] { $count } action
   *[other] { $count } actions
}
event-log-count-filtered = { $count ->
    [one] { $count } action, filtered
   *[other] { $count } actions, filtered
}
# { $summary } is one of the two counts above.
event-log-truncated = { $summary }. This is as far as the list goes
event-log-no-actions = This action can be read but not acted on
# The one thing that can be done about a message the anti-spam filter deleted.
event-log-not-spam = This was not spam
event-log-entry-actions = Actions for this entry
# The person behind a line of the log could not be read, so their menu
# cannot be offered.
event-log-member-failed = The member could not be read: { $error }
event-log-reported = Reported. Telegram will look at why this message was deleted.
event-log-report-failed = The report was not sent: { $error }
event-log-filter-title = Filter recent actions
event-log-filter-intro = With nothing ticked, every kind of action is shown.
event-log-filter-kinds = Kinds of action
event-log-filter-kinds-help = Space includes or excludes one kind
event-log-filter-admins = Administrators
event-log-filter-admins-help = Space includes or excludes one. With nobody ticked, everyone is shown.
event-log-filter-clear = Show everything
event-log-filter-apply = Apply
# An administrator whose name is unknown; { $id } is their numeric Telegram
# id, passed as text so that its digits arrive exactly as Telegram gave them.
event-log-user-fallback = User { $id }
# The chat's owner in the list of administrators to filter by.
event-log-filter-owner = { $name }, owner

## The kinds of action the log can be filtered by.

event-log-kind-edits = Edited messages
event-log-kind-deletions = Deleted messages
event-log-kind-pins = Pinned messages
event-log-kind-joins = New members
event-log-kind-leaves = Members who left
event-log-kind-invites = Added members
event-log-kind-promotions = Administrator changes
event-log-kind-restrictions = Restrictions and removals
event-log-kind-tags = Tag changes
event-log-kind-info = Name, description and photo
event-log-kind-settings = Settings
event-log-kind-invite-links = Invite links
event-log-kind-video-chats = Video chats
event-log-kind-topics = Topics
event-log-kind-subscriptions = Subscriptions

## A member's administrator rights and restrictions.

# { $name } is the member's name throughout this section.
member-edit-rights-read-failed = { $name }'s rights could not be read: { $error }
member-edit-admin-title = Administrator rights
member-edit-promote-title = Promote to administrator
member-edit-basic-group-note = An administrator of a basic group holds every right there is, so there is nothing to choose here.
# Why a right's check box cannot be changed.
member-edit-right-moot = Every member of this chat already has this
member-edit-right-not-held = This account does not hold this right, so it cannot grant it
member-edit-right-locked = This administrator was appointed by someone else
member-edit-custom-title = Custom title
member-edit-custom-title-help = Shown instead of "admin" beside their messages, up to { $max } characters
member-edit-transfer-button = Transfer ownership…
member-edit-dismiss = Dismiss
member-edit-promote = Promote
member-edit-saving = Saving…
member-edit-rights-failed = { $name }'s rights were not changed: { $error }
member-edit-title-failed = { $name }'s rights were changed, but the custom title was not: { $error }
member-edit-transfer-check-failed = Ownership could not be transferred: { $error }
member-edit-transfer-not-yet = Cannot transfer ownership yet
member-edit-transfer-heading = Make { $name } the owner?
member-edit-transfer = Transfer ownership
member-edit-password-title = Confirm with your password
# { $chat } is the group's or channel's title.
member-edit-password-explain = Enter your two-step verification password to make { $name } the owner of { $chat }.
member-edit-password = Password
member-edit-transferring = Transferring…
member-edit-now-owner = { $name } is now the owner
member-edit-transfer-failed = Ownership was not transferred: { $error }
member-edit-restrictions-read-failed = { $name }'s restrictions could not be read: { $error }
member-edit-restrictions-title = Restrictions
member-edit-restrictions-intro = A ticked box is something this member may still do. Unticking one takes it away from them only, not from the chat.
# Labels the list of how long a restriction lasts.
member-edit-until = Until
member-edit-restrict-failed = { $name } was not restricted: { $error }
member-edit-remove-failed = { $name } was not removed: { $error }
member-edit-reinstated = { $name } may join again
member-edit-reinstate-failed = { $name } was not added back: { $error }
# The member's standing changed after the list was read, so nothing was written. $status is where they stand now, a whole sentence.
member-edit-changed-meanwhile = The list was out of date, so nothing was changed. { $status }

## The Members tab of a chat's information.

# Labels the list chooser ("Show: Administrators").
members-show = Show
members-list-members = Members
members-list-subscribers = Subscribers
members-list-help = Up and Down move between people, Enter copies a username, the Menu key or Shift F10 opens what can be done about them, a final Load more row fetches the next page
members-add-members = Add members…
members-add-subscribers = Add subscribers…
members-add-members-not-allowed = You can no longer add members to this group
members-add-subscribers-not-allowed = You can no longer add subscribers to this channel
members-username-copied = Username copied
members-load-failed = This list could not be loaded
members-load-failed-detail = This list could not be loaded: { $error }
members-load-more = Load more
# The status line of the Administrators, Restricted and Removed lists.
members-summary-administrators = { $count ->
    [0] No one is an administrator
    [one] { $count } administrator
   *[other] { $count } administrators
}
members-summary-restricted = { $count ->
    [0] No one is restricted
   *[other] { $count } restricted
}
members-summary-removed = { $count ->
    [0] No one is removed
   *[other] { $count } removed
}
# { $summary } is a count of the people listed.
members-list-truncated = { $summary }. This is as far as the list goes
# Added to a member's row after their name and status; { $tag } is the
# custom title an administrator gave them.
members-row-titled = titled { $tag }
# The end of a row whose member has a username.
members-row-copy-hint = press Enter to copy username
members-nothing-to-do = Nothing can be done about { $name } from here
# The name of the menu of things to do about one member.
members-menu-title = Actions for { $name }
members-open-chat-failed = The chat with { $name } could not be opened: { $error }
# A person whose name is unknown; { $id } is their numeric Telegram id,
# passed as text so that its digits arrive exactly as Telegram gave them.
members-user-fallback = User { $id }

## Join requests

join-requests-title = Join requests
# { $chat } is the group's or channel's name.
join-requests-heading = People asking to join { $chat }
join-requests-list = Join requests
join-requests-list-help = Up and Down read the requests. Enter or the Menu key offers Approve, Decline and, if you may ban people, Decline and ban.
join-requests-load-failed = The join requests could not be loaded: { $error }
join-requests-load-more = Load more requests
join-requests-approve-all = Approve all…
join-requests-decline-all = Decline all…
join-requests-busy = Still answering the last request
# The menu of one request; { $name } is the person who sent it.
join-requests-menu-title = Request from { $name }
join-requests-approve = Approve
join-requests-decline = Decline
join-requests-decline-ban = Decline and ban
join-requests-approved = { $name } was let in
join-requests-declined = { $name }'s request was declined
join-requests-declined-banned = { $name }'s request was declined, and they were banned
join-requests-declined-not-banned = { $name }'s request was declined, but they could not be banned and can ask again: { $error }
join-requests-answer-failed = { $name }'s request could not be answered: { $error }
join-requests-approve-all-heading = { $count ->
    [one] Approve the request?
   *[other] Approve all { $count } requests?
}
join-requests-approve-all-body = Everyone waiting to join is let in.
join-requests-approve-all-confirm = Approve all
join-requests-decline-all-heading = { $count ->
    [one] Decline the request?
   *[other] Decline all { $count } requests?
}
join-requests-decline-all-body = Everyone waiting to join is turned away. They can ask again.
join-requests-decline-all-confirm = Decline all
join-requests-all-approved = Every request was approved
join-requests-all-declined = Every request was declined
join-requests-all-failed = The requests could not be answered: { $error }
