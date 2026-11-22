# Administration: rights, restrictions, member lists, ownership transfer,
# the recent actions log, delete-dialog moderator actions and forum topics.

## Administrator rights, one check box each.

admin-right-change-channel-info = Change channel info
admin-right-change-group-info = Change group info
admin-right-post-messages = Post messages
admin-right-edit-messages = Edit messages of others
admin-right-delete-messages = Delete messages of others
admin-right-manage-direct-messages = Manage direct messages
# Shown instead of admin-right-add-users where every member may already
# invite, so the administrator's own right is only inviting by link.
admin-right-add-users-via-link = Add users via link
admin-right-add-users = Add users
admin-right-pin-messages = Pin messages
admin-right-manage-tags = Manage tags
admin-right-manage-topics = Manage topics
admin-right-ban-users = Ban users
admin-right-add-administrators = Add new administrators
admin-right-manage-video-chats = Manage video chats
admin-right-post-stories = Post stories
admin-right-edit-stories = Edit stories of others
admin-right-delete-stories = Delete stories of others
admin-right-remain-anonymous = Remain anonymous

# The sentence under the rights list.
admin-rights-footer-editable = An administrator can only be given rights this account holds itself.
admin-rights-footer-locked = This administrator was appointed by someone else, so their rights cannot be changed from here.

## How long a restriction or removal lasts: the choices of a list labelled
## "Until".

admin-duration-unchanged = Leave unchanged
admin-duration-hour = 1 hour
admin-duration-day = 1 day
admin-duration-week = 1 week
admin-duration-month = 1 month
admin-duration-forever = Forever

## The member lists of a group or channel.

admin-filter-subscribers = Subscribers
admin-filter-members = Members
admin-filter-administrators = Administrators
admin-filter-restricted = Restricted
admin-filter-removed = Removed

## Removing somebody. { $name } is the person's (or a chat's) name.

admin-remove-from-channel-heading = Remove { $name } from the channel?
admin-remove-from-group-heading = Remove { $name } from the group?
# "Removed" is the name of the member list (admin-filter-removed).
admin-remove-from-channel-body = { $name } will be removed from the channel and will not be able to rejoin on their own. You can add them back from the Removed list.
admin-remove-from-group-body = { $name } will be removed from the group and will not be able to rejoin on their own. You can add them back from the Removed list.

## Said once the server has changed somebody's status. { $name } is the
## person's name.

admin-status-owner = { $name } is now the owner
admin-status-administrator = { $name } is now an administrator
admin-status-member = { $name } is now an ordinary member
admin-status-restricted = { $name } restricted
admin-status-removed = { $name } removed

## Slow mode: the least time between two messages from one member.

admin-slow-mode-seconds = { $count ->
    [one] { $count } second
   *[other] { $count } seconds
}
admin-slow-mode-minutes = { $count ->
    [one] { $count } minute
   *[other] { $count } minutes
}
admin-slow-mode-hours = { $count ->
    [one] { $count } hour
   *[other] { $count } hours
}

## Handing a chat over to another owner.

admin-transfer-needs-password = Handing a chat over needs two-step verification on this account. Turn it on in Settings, Privacy and security, then try again.
# { $wait } is one of the admin-wait-* messages: "5 minutes", "a moment".
admin-transfer-password-too-fresh = Two-step verification was changed too recently. Try again in { $wait }.
admin-transfer-session-too-fresh = This session signed in too recently. Try again in { $wait }.
# { $name } is the new owner, { $chat_title } the channel's or group's name.
admin-transfer-channel-body = { $name } will become the owner of { $chat_title }. You will stay an administrator of the channel, but you will not be able to take ownership back, and only { $name } will be able to delete it. This cannot be undone.
admin-transfer-group-body = { $name } will become the owner of { $chat_title }. You will stay an administrator of the group, but you will not be able to take ownership back, and only { $name } will be able to delete it. This cannot be undone.

# How long until ownership transfer can be tried again, put into the two
# messages above. { $count } is rounded up and is always at least 1.
admin-wait-moment = a moment
admin-wait-seconds = { $count ->
    [one] { $count } second
   *[other] { $count } seconds
}
admin-wait-minutes = { $count ->
    [one] { $count } minute
   *[other] { $count } minutes
}
admin-wait-hours = { $count ->
    [one] { $count } hour
   *[other] { $count } hours
}
admin-wait-days = { $count ->
    [one] { $count } day
   *[other] { $count } days
}

## Recent actions: one sentence per row of the log.
##
## { $actor } is whoever did it: a person's or a chat's name, or
## admin-event-unknown-actor. { $subject } is the second person the action
## names: a name, or admin-event-unknown-subject. { $subject_known } is "yes"
## when { $subject } is a name and "no" when it is only the word for
## "someone", so a language that puts case endings on names can choose a
## different sentence for the unnamed case. English needs no such choice and
## never reads { $subject_known }, but the code still gives it to every
## sentence that names { $subject }: keep it there for the languages that
## do. { $preview } is a short summary of the message the action was about.

admin-event-unknown-actor = Someone
admin-event-unknown-subject = someone

admin-event-message-edited = { $actor } edited a message
admin-event-message-edited-preview = { $actor } edited a message: { $preview }
admin-event-message-deleted = { $actor } deleted a message
admin-event-message-deleted-preview = { $actor } deleted a message: { $preview }
admin-event-message-pinned = { $actor } pinned a message
admin-event-message-pinned-preview = { $actor } pinned a message: { $preview }
admin-event-message-unpinned = { $actor } unpinned a message
admin-event-message-unpinned-preview = { $actor } unpinned a message: { $preview }
admin-event-poll-stopped = { $actor } stopped a poll
admin-event-poll-stopped-preview = { $actor } stopped a poll: { $preview }

admin-event-member-joined = { $actor } joined
# { $link } is the invite link's own name, or the link itself.
admin-event-member-joined-by-link = { $actor } joined using the invite link { $link }
# { $subject } approved { $actor }'s request to join.
admin-event-member-joined-by-request = { $actor } joined after { $subject } approved the request
admin-event-member-invited = { $actor } added { $subject }
admin-event-member-left = { $actor } left
admin-event-member-removed = { $actor } removed { $subject }
admin-event-member-added-back = { $actor } added { $subject } back
# An unban that leaves the person outside the chat, free to join again.
admin-event-member-unbanned = { $actor } lifted { $subject }'s ban
admin-event-member-restricted = { $actor } restricted { $subject }
admin-event-member-unrestricted = { $actor } lifted the restrictions on { $subject }
admin-event-member-promoted = { $actor } promoted { $subject } to administrator
admin-event-admin-rights-changed = { $actor } changed { $subject }'s administrator rights
admin-event-admin-dismissed = { $actor } dismissed { $subject } as administrator
admin-event-member-rights-changed = { $actor } changed { $subject }'s rights
admin-event-member-tag-removed = { $actor } removed { $subject }'s tag
# { $tag } is the member's new tag, as written.
admin-event-member-tag-changed = { $actor } changed { $subject }'s tag to { $tag }
# A member renewed their own paid subscription, which is what Telegram
# reports: { $actor } is that member.
admin-event-member-subscription-extended-own = { $actor } extended their subscription
# The same when whoever did it is not the member whose subscription it is.
admin-event-member-subscription-extended = { $actor } extended { $subject }'s subscription

# { $title } is the chat's new name.
admin-event-title-changed = { $actor } changed the title to { $title }
# The bare -changed is for a change whose old and new text are both
# unknown, and has no { $value }; -set and -changed-to are given it, the new
# description as written.
admin-event-description-changed = { $actor } changed the description
admin-event-description-set = { $actor } set the description to { $value }
admin-event-description-removed = { $actor } removed the description
admin-event-description-changed-to = { $actor } changed the description to { $value }
# The chat's public link (its username), in the same three cases: only -set
# and -changed-to are given { $value }, the new one.
admin-event-link-changed = { $actor } changed the link
admin-event-link-set = { $actor } set the link to { $value }
admin-event-link-removed = { $actor } removed the link
admin-event-link-changed-to = { $actor } changed the link to { $value }
admin-event-public-links-removed = { $actor } removed the public links
# { $links } is a comma-separated list of usernames.
admin-event-public-links-changed = { $actor } changed the public links to { $links }
admin-event-photo-removed = { $actor } removed the photo
admin-event-photo-changed = { $actor } changed the photo
admin-event-permissions-changed = { $actor } changed the default permissions
admin-event-auto-delete-off = { $actor } turned auto-delete off
# { $duration } is a spelled-out time: "1 day", "2 weeks".
admin-event-auto-delete-set = { $actor } set auto-delete to { $duration }
admin-event-slow-mode-off = { $actor } turned slow mode off
# { $duration } is one of the admin-slow-mode-* messages.
admin-event-slow-mode-set = { $actor } set slow mode to { $duration }
admin-event-linked-chat-removed = { $actor } removed the linked chat
admin-event-linked-chat-changed = { $actor } changed the linked chat
admin-event-sticker-set-removed = { $actor } removed the sticker set
admin-event-sticker-set-changed = { $actor } changed the sticker set
admin-event-emoji-set-removed = { $actor } removed the custom emoji set
admin-event-emoji-set-changed = { $actor } changed the custom emoji set
admin-event-reactions-changed = { $actor } changed the available reactions
admin-event-background-changed = { $actor } changed the background
admin-event-emoji-status-changed = { $actor } changed the emoji status
admin-event-location-changed = { $actor } changed the location
admin-event-accent-colour-changed = { $actor } changed the accent colour
admin-event-profile-colour-changed = { $actor } changed the profile colour
# Restricted saving: members cannot forward, copy or save the chat's content.
admin-event-protected-content-on = { $actor } turned restricted saving on
admin-event-protected-content-off = { $actor } turned restricted saving off
admin-event-invites-on = { $actor } allowed members to add others
admin-event-invites-off = { $actor } stopped members adding others
admin-event-history-visible = { $actor } made the history visible to new members
admin-event-history-hidden = { $actor } hid the history from new members
admin-event-anti-spam-on = { $actor } turned aggressive anti-spam on
admin-event-anti-spam-off = { $actor } turned aggressive anti-spam off
# A channel's posts signed with the name of the administrator who wrote them.
admin-event-signatures-on = { $actor } turned signed messages on
admin-event-signatures-off = { $actor } turned signed messages off
admin-event-show-sender-on = { $actor } started showing the author of each message
admin-event-show-sender-off = { $actor } stopped showing the author of each message
admin-event-translation-on = { $actor } turned automatic translation on
admin-event-translation-off = { $actor } turned automatic translation off
# { $link } is the invite link's own name, or the link itself.
admin-event-invite-link-edited = { $actor } edited the invite link { $link }
admin-event-invite-link-revoked = { $actor } revoked the invite link { $link }
admin-event-invite-link-deleted = { $actor } deleted the invite link { $link }
admin-event-video-chat-started = { $actor } started a video chat
admin-event-video-chat-ended = { $actor } ended the video chat
admin-event-video-chat-mute-new-on = { $actor } muted new video chat participants by default
admin-event-video-chat-mute-new-off = { $actor } unmuted new video chat participants by default
admin-event-participant-muted = { $actor } muted { $subject } in the video chat
admin-event-participant-unmuted = { $actor } unmuted { $subject } in the video chat
# { $percent } is a whole number.
admin-event-participant-volume = { $actor } set { $subject }'s video chat volume to { $percent } per cent
admin-event-topics-on = { $actor } turned topics on
admin-event-topics-off = { $actor } turned topics off
# { $name } is a forum topic's name.
admin-event-topic-created = { $actor } created the topic { $name }
admin-event-topic-edited = { $actor } edited the topic { $name }
admin-event-topic-closed = { $actor } closed the topic { $name }
admin-event-topic-reopened = { $actor } reopened the topic { $name }
admin-event-topic-hidden = { $actor } hid the topic { $name }
admin-event-topic-shown = { $actor } showed the topic { $name }
admin-event-topic-deleted = { $actor } deleted the topic { $name }
admin-event-topic-pinned = { $actor } pinned the topic { $name }
admin-event-topic-unpinned = { $actor } unpinned the topic { $name }
# An action newer than this version of Lingram knows how to describe.
admin-event-unsupported = { $actor } changed something in this chat

## Moderator check boxes in the delete dialog. With one sender { $name } is
## that sender's name; with several, { $count } (always 2 or more) counts
## them. They are only ever offered in a group: a channel's delete dialog
## has none of them (tg_core::moderation::delete_extras), so "the group" is
## always right.

admin-delete-extra-sweep-one = Also delete everything else { $name } posted here
admin-delete-extra-sweep-many = Also delete everything else { $count } senders posted here
admin-delete-extra-ban-one = Remove { $name } from the group
admin-delete-extra-ban-many = Remove { $count } senders from the group
admin-delete-extra-report = Report as spam to Telegram

# Said after the delete, naming the moderator actions that succeeded besides
# deleting the selected messages. "Their" and "them" are the sender, or
# senders; what is reported as spam is the selected messages.
admin-delete-extras-swept = Also deleted their other messages
admin-delete-extras-banned = Also removed them from the group
admin-delete-extras-reported = Also reported the selected messages as spam
admin-delete-extras-swept-banned = Also deleted their other messages and removed them from the group
admin-delete-extras-swept-reported = Also deleted their other messages and reported the selected ones as spam
admin-delete-extras-banned-reported = Also removed them from the group and reported the selected messages as spam
admin-delete-extras-all = Also deleted their other messages, removed them from the group and reported the selected ones as spam

## Forum topics.

# The name of a forum's first, built-in topic.
admin-topic-general = General
admin-topic-untitled = Untitled topic
# Parts of a topic row's narration, read after the topic's name and joined
# with commas: "Support, closed, muted, 3 unread".
admin-topic-closed = closed
admin-topic-pinned = pinned
admin-topic-muted = muted
admin-topic-mentions = { $count ->
    [one] { $count } mention
   *[other] { $count } mentions
}
admin-topic-unread-reactions = { $count ->
    [one] { $count } unread reaction
   *[other] { $count } unread reactions
}
admin-topic-unread-poll-votes = { $count ->
    [one] { $count } unread poll vote
   *[other] { $count } unread poll votes
}
# Unread messages.
admin-topic-unread = { $count } unread

# What the topic list says about itself once a page has loaded.
admin-topic-list-no-match = No topics match
admin-topic-list-empty = No topics yet
# { $shown } topics are listed out of { $total } (always more).
admin-topic-list-some = { $shown } of { $total } topics
admin-topic-list-all = { $count ->
    [one] { $count } topic
   *[other] { $count } topics
}
# { $summary } is one of the two messages above; the list could not load
# any further.
admin-topic-list-truncated = { $summary }. This is as far as the list goes

# Said once the server has done what was asked; { $name } is the topic's
# name. Two of them are easy to confuse: -opened is going into a topic to
# read it, -reopened is reopening a topic that was closed.
admin-topic-opened = { $name } opened
admin-topic-saved = { $name } saved
admin-topic-now-pinned = { $name } pinned
admin-topic-now-unpinned = { $name } unpinned
admin-topic-now-closed = { $name } closed
admin-topic-reopened = { $name } reopened
admin-topic-now-hidden = { $name } hidden
admin-topic-now-shown = { $name } shown
admin-topic-now-muted = { $name } muted
admin-topic-now-unmuted = { $name } unmuted
admin-topic-marked-read = { $name } marked as read
admin-topic-deleted = { $name } deleted

admin-topic-delete-body = { $name } and every message in it will be deleted for everyone. This cannot be undone.
admin-topic-name-empty = A topic needs a name.
# { $max } is the longest a name may be, in characters (128).
admin-topic-name-too-long = A topic name can be at most { $max } characters.

# Topic colours, named by how they look; a choice in a list labelled
# "Colour".
admin-topic-colour-blue = Blue
admin-topic-colour-yellow = Yellow
admin-topic-colour-purple = Purple
admin-topic-colour-green = Green
admin-topic-colour-pink = Pink
admin-topic-colour-red = Red
admin-topic-colour-other = Colour
