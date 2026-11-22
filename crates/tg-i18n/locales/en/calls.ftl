# One-to-one calls and video chats: the call windows, their buttons and
# status lines, device menus, failures, and the native media engine's own
# sentences. The call sentences shared with the rest of Lingram (who is
# speaking, the remote side's microphone and camera, screen sharing) are in
# summary-chats.ftl.

## A one-to-one call: its status line and what is announced.

calls-starting-video = Starting video call
calls-starting-voice = Starting voice call
calls-no-call-identifier = Telegram did not return a call identifier
# $error is Telegram's own description of the failure.
calls-start-failed = The call could not be started: { $error }
calls-accepting = Accepting call
calls-declined = Call declined
# The other person's phone is ringing.
calls-ringing = Ringing
calls-waiting = Waiting for the other person
calls-requesting = Requesting call
calls-incoming-video = Incoming video call
calls-incoming-voice = Incoming voice call
calls-exchanging-keys = Exchanging encryption keys
calls-connecting = Connecting
calls-ending = Ending call
calls-canceling = Cancelling call
# A call the user hung up before it was answered could not be taken back,
# so the other person's phone may still ring. $error is Telegram's own
# description of the failure.
calls-abandon-failed = The call could not be cancelled and may still be ringing: { $error }
calls-failed = The call failed
# $error is Telegram's own description of the failure.
calls-failed-detail = The call failed: { $error }
calls-state-unsupported = This call state is not supported
# $error is the media engine's description of the failure.
calls-media-start-failed = Call media could not start: { $error }
# $error is the media engine's description of the failure.
calls-media-failed = Call media failed: { $error }
calls-connected = Call connected
calls-connection-failed = The call connection failed
calls-ended = Call ended
calls-missed = Missed call
# $error is Telegram's own description of the failure.
calls-accept-failed = The call could not be accepted: { $error }
# The name used for a person whose name is not known.
calls-telegram-user = Telegram user

## The call window.

# The window title. $name is the other person's name.
calls-window-title = Call with { $name }
calls-type-video = Video call
calls-type-voice = Voice call
calls-preparing = Preparing call
calls-remote-video = Remote video
calls-remote-video-description = Video from the other call participant
calls-camera-preview = Camera preview
calls-camera-preview-description = Your outgoing camera video
# The visible word on the answer button.
calls-accept = Accept
# The answer button's full name, read by the screen reader.
calls-accept-call = Accept call
# The visible word on the decline button.
calls-decline = Decline
# The decline button's full name, read by the screen reader.
calls-decline-call = Decline call
calls-end = End call
# The visible word on the microphone button while the microphone is on.
calls-mute = Mute
# The visible word on the microphone button while the microphone is off.
calls-unmute = Unmute
# The microphone button's full name, read by the screen reader, while the
# microphone is on.
calls-mute-microphone = Mute microphone
# The same while the microphone is off.
calls-unmute-microphone = Unmute microphone
# Announced when the microphone has actually been muted.
calls-microphone-muted = Microphone muted
# Announced when the microphone has actually been unmuted.
calls-microphone-unmuted = Microphone unmuted
# The camera button while the camera is on; its visible word and its name.
calls-camera-turn-off = Turn camera off
# The camera button while the camera is off; its visible word and its name.
calls-camera-turn-on = Turn camera on
# Announced when the camera has actually been turned on.
calls-camera-on = Camera turned on
# Announced when the camera has actually been turned off.
calls-camera-off = Camera turned off

## The call's encryption key: four emoji both people compare.

calls-encryption-key = Encryption key
# $emoji is the four emoji themselves.
calls-encryption-key-value = Encryption key: { $emoji }
calls-encryption-heading = Encryption key of this call
calls-copy-key = Copy key
calls-encryption-copied = Encryption key copied

## The device menus in a call window. Each button reads the device in use.

# $name is the device's own name, or calls-device-system-default.
calls-device-microphone = Microphone: { $name }
# $name is the device's own name, or calls-device-system-default.
calls-device-speaker = Speaker: { $name }
# $name is the device's own name, or calls-device-system-default.
calls-device-camera = Camera: { $name }
calls-device-microphone-description = Chooses which microphone this call uses
calls-device-speaker-description = Chooses which speaker this call uses
calls-device-camera-description = Chooses which camera this call uses
# The first item of every device menu: whatever the system is using.
calls-device-system-default = System default
# The name given to a device that reports no name of its own.
calls-device-unnamed = Unnamed device
calls-device-changed = Call device changed

## Video chats (group calls).

group-call-create-failed = The video chat could not be created
# $error is Telegram's own description of the failure.
group-call-create-failed-detail = The video chat could not be created: { $error }
group-call-starting = Starting the video chat
# $error is Telegram's or the media engine's description of the failure.
group-call-start-failed = The video chat could not be started: { $error }
group-call-notify-on = You will be notified when the video chat starts
group-call-notify-off = You will not be notified when the video chat starts
# $error is Telegram's own description of the failure.
group-call-change-failed = That could not be changed: { $error }
group-call-leave-first = Leave the current video chat before joining another
group-call-no-connection-details = The video chat returned no connection details
# $error is Telegram's own description of the failure.
group-call-join-refused = The video chat refused the join: { $error }
group-call-joined = Joined the video chat
# The server dropped this client from the call; it is joining again by itself.
group-call-rejoining = The connection to the video chat was lost. Joining again
group-call-connection-failed = The video chat connection failed
# $error is the media engine's description of the failure.
group-call-media-failed = Video chat media failed: { $error }
# An administrator muted the user but the microphone is still live; Lingram is muting it again.
group-call-forced-mute-retrying = An administrator muted you, but your microphone is still on. Muting it now
group-call-forced-mute-failed = An administrator muted you, but your microphone could not be muted. Leave the call to stop transmitting
# $error is Telegram's own description of the failure.
group-call-mute-refused = The server refused the mute change: { $error }
group-call-hand-raised = Hand raised
group-call-hand-lowered = Hand lowered
# $error is Telegram's own description of the failure.
group-call-hand-failed = The hand could not be changed: { $error }
group-call-no-participant = No participant is selected
# $error is Telegram's own description of the failure.
group-call-end-failed = The video chat could not be ended: { $error }
group-call-invite-copied = Invite link copied
group-call-no-invite-link = This video chat has no invite link
# $error is Telegram's own description of the failure.
group-call-invite-unavailable = The invite link is unavailable: { $error }
group-call-screen-unavailable = Screen sharing is not available here
group-call-screen-starting = Starting screen sharing
group-call-screen-already-starting = Screen sharing is already starting
# $error is Telegram's own description of the failure.
group-call-screen-stop-refused = The server refused to end screen sharing: { $error }
# $error is Telegram's own description of the failure.
group-call-screen-refused = The server refused to share the screen: { $error }
# The title used for a chat whose title is not known.
group-call-untitled = Video chat
# The name used for a channel or group taking part whose title is not known.
group-call-unnamed-chat = Chat
# The heading of a participant's menu. $name is the participant's name.
group-call-participant-actions = Actions for { $name }
# The window title. $title is the group's or channel's title.
group-call-window-title = Video chat in { $title }
group-call-joining = Joining the video chat
# The name of the participant list.
group-call-participants = Participants
group-call-copy-invite = Copy invite link
# Leave the video chat; it goes on for everyone else.
group-call-leave = Leave
group-call-end-for-everyone = End for everyone

## The native media engine (NTgCalls). These reach the user inside
## calls-media-start-failed, calls-media-failed and their video chat
## counterparts.

call-native-not-ready = The call is not ready for media yet
# $error is the system's description of the failure.
call-native-thread-failed = Could not start the call media thread: { $error }
# $error is the system's description of the failure.
call-native-group-thread-failed = Could not start the group call media thread: { $error }
call-native-init-failed = The native call engine could not be initialized
call-native-join-without-source = The native call engine produced a join payload without an audio source
call-native-no-join-payload = The native call engine produced no join payload
call-native-nul-byte = A media device or server name contains a NUL byte
# $code is the engine's error number.
call-native-engine-error = Native call engine error { $code }
# $code is the engine's error number; $message is the engine's own text.
call-native-engine-error-detail = Native call engine error { $code }: { $message }
# Spoken urgently when a call or video chat is closed and its media engine
# does not stop within a few seconds, so it is left running in the background.
call-native-not-answering = The call engine has not answered for ten seconds. Your microphone, or a screen you were sharing, may not be in the state you asked for.
call-native-unresponsive = The call engine stopped responding and is still running. Your microphone, or a screen you were sharing, may still be in use until you quit Lingram
# The engine library could not be loaded, so calls are unavailable. $library
# is the library's file name, $script the path of the script that installs it
# and $variable the environment variable that points to a library elsewhere:
# the user types all three exactly, so none is ever translated. $errors is the
# dynamic loader's own report for each place it looked.
call-native-library-missing = Calling needs { $library }. Run { $script }, or set { $variable }. { $errors }
# Used inside call-native-library-missing when the loader gave no reason.
call-native-no-loader-detail = unknown dynamic-loader error
# Used inside call-native-library-missing when the library found is a version
# of NTgCalls this Lingram cannot call into. $version is the library's own
# version number.
call-native-library-version = this NTgCalls is version { $version }, and Lingram needs version 3
# The same, for a library too old to report its version the current way.
call-native-library-version-2 = this NTgCalls is version 2 or older, and Lingram needs version 3
