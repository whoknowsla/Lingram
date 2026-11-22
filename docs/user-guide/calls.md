# Calls and video chats

Lingram makes one-to-one voice and video calls, and takes part in video
chats, which are Telegram's group calls. Each call has a window of its own;
you can leave it with `Escape` and keep reading and writing messages while
the call runs. Every key on this page can be looked up in
[Keyboard shortcuts](keyboard-shortcuts.md#call-shortcuts).

Calls need Lingram's call library. If it is not installed, see
[When calls are unavailable](#when-calls-are-unavailable).

## Private calls

### Starting a call

You can call a person in three ways:

- **From the conversation.** In a one-to-one chat with a person, the
  conversation header has the buttons **Start voice call** and **Start video
  call**, after the chat name. Move to one with `Tab` and press `Enter`.
- **From the chat list.** Move to the chat row, press the `Menu` key or
  `Shift+F10`, open the **Call** submenu and choose **Voice call** or
  **Video call**.
- **With a key.** Press `Alt+V` for a voice call or `Alt+Shift+V` for a
  video call. The key acts on the chat row that has focus in the chat list,
  or else on the open conversation.

The call window opens, titled "Call with" and the person's name. Its status
line shows "Starting voice call", then "Requesting call", "Waiting for the
other person" and "Ringing", while a ringing tone plays. When the call
connects, Lingram says "Call connected".

### When a call cannot be started

The call buttons are shown only in a one-to-one chat with a person, and only
while no other call is running. The keys and the Call submenu follow the same
rules. When the key cannot start a call, Lingram says why, for example:

- "No chat to call. Focus a chat in the list or open a conversation first"
- "Saved Messages cannot be called"
- "Bots cannot be called"
- "A deleted account cannot be called"
- "Calls go through the ordinary chat with this person, not the secret chat"
- "This person's details have not loaded yet. Try again in a moment"

In a group or channel, `Alt+V` goes to the chat's video chat instead (see
[Video chats](#video-chats)), and `Alt+Shift+V` says that video chats have no
camera in Lingram.

### Answering or declining an incoming call

When someone calls you:

- the call window opens with focus on **Accept call**, and Lingram says
  "Incoming voice call" or "Incoming video call";
- a ringtone plays;
- a desktop notification titled "Telegram call", with the text "Incoming
  call", appears.

Press `Enter` on **Accept call**, or `Tab` to **Decline call** and press
`Enter`. You can also answer and decline from any Lingram window, without
going to the call window first:

- `Ctrl+Shift+A` answers. Lingram says "Accepting call".
- `Ctrl+Shift+D` declines. Lingram says "Call declined".

These two keys act only while a call is ringing. At any other time
`Ctrl+Shift+A` opens the Attach menu in a conversation, as usual.

Lingram asks the desktop to bring the call window forward. On Wayland the
desktop decides whether a window may take focus by itself; if focus does not
move, switch to the call window with `Alt+Tab` or use `Ctrl+Shift+A`.

### The call window

Once the call is answered, the window has, in `Tab` order:

- **Mute microphone** (its visible word is **Mute**), which becomes **Unmute
  microphone** while your microphone is off. Lingram says "Microphone muted"
  or "Microphone unmuted" once the change has really happened.
- In a video call, **Turn camera off** or **Turn camera on**. Lingram says
  "Camera turned off" or "Camera turned on".
- **End call**.
- The encryption key button, named "Encryption key:" followed by four emoji
  (see the next section).
- The device menus: "Microphone:", "Speaker:" and, in a video call,
  "Camera:", each followed by the device in use.

Above them are the person's name as a heading, the call type and a status
line. In a video call the window also shows the other person's video and
your camera preview; these are images named **Remote video** and **Camera
preview**.

Lingram tells you what the other person does with their microphone and
camera, for example "Sam muted their microphone" or "Sam turned their camera
on".

If changing the microphone fails, Lingram says "The microphone could not be
changed. The call is still connected"; nothing is changed, and Lingram never
claims you are muted while your microphone is still on.

Screen sharing is not available in private calls. A voice call cannot be
turned into a video call.

### Comparing the verification emoji

Every private call is end-to-end encrypted. When the call is set up, both
sides see the same four emoji, made from the call's encryption key. If the
emoji you hear match the ones the other person has, nobody is listening in
between. Read yours aloud to each other and compare them.

1. Move to the button named "Encryption key:" followed by the emoji. Its
   description says "This call is end-to-end encrypted. If these emoji are
   the same on" the other person's "screen, the call is secure."
2. Press `Enter` to open the **Encryption key** window. It shows the emoji
   in a read-only text field, so you can read them one at a time with the
   arrow keys.
3. **Copy key** copies them; **Close** or `Escape` closes the window.

If the emoji differ, end the call.

### Leaving and returning to the call window

Press `Escape` in the call window to go back to the main window. The call is
not ended: Lingram says "Lingram. The call is still running in its own
window; Alt Tab or Control Shift C returns to it".

To go back to the call window, press `Ctrl+Shift+C` in the main window, or
switch to it with `Alt+Tab` like any other window.

While you are away from the call window, `Ctrl+Shift+M` still mutes and
unmutes your microphone.

Closing the main window during a call (`Alt+F4`, for example) does not end
the call or quit Lingram: the main window is only hidden, and notifications
keep coming. `Escape` in the call window, or starting Lingram again, brings
the main window back as you left it. When the last call window closes with
the main window still hidden, Lingram quits, as closing the main window
would have done.

When a device menu or a menu inside the call window is open, `Escape` closes
that menu first.

### Ending a call

Press **End call** in the call window. Closing the call window with the
window manager also ends the call. Lingram says "Call ended", or "Call
declined" or "Missed call" as the case may be, and the window closes by
itself shortly after.

### One call at a time

Lingram holds one call at a time, private or video chat. While a call runs:

- the call buttons disappear from conversation headers and the Call submenu
  offers nothing new;
- trying to start another call says "A call is already in progress" and
  brings the running call's window forward.

Going back into the video chat you are already in is not a second call.

## Video chats

A video chat is a group call that belongs to a group or a channel. In
Lingram you take part with your voice; see
[Limitations](limitations.md#calls-and-video-chats) for what is not
available.

### Starting, joining or returning

In a group or channel conversation, the header has one video chat button
after the chat name. Its name says what pressing it does:

- **Start video chat** (in a channel, **Start live stream**): shown only if
  you may manage video chats there.
- **Join video chat**, with the number of participants when known.
- **Return to video chat**: you are already in it; this brings its window
  forward.

If there is no video chat and you may not start one, there is no button.
`Alt+V` on the chat, or **Video chat** in the chat row's **Call** submenu,
does the same as the button.

Joining opens the video chat window and says "Joined the video chat". You
always join with your microphone muted.

### Scheduled video chats

A video chat can be scheduled for later. The button then says when it is
scheduled, for example "Video chat scheduled for today at 18:00", followed
by what pressing it does:

- "start it now", if you may manage it: pressing it starts the video chat;
- "get notified" or "you will be notified": pressing it turns the reminder on
  or off. Lingram says "You will be notified when the video chat starts" or
  "You will not be notified when the video chat starts".

Lingram cannot schedule a new video chat itself.

### The video chat window

The window is titled "Video chat in" and the chat's name. It has:

- a status line with the chat's name, the number of participants and who is
  speaking;
- the **Participants** list;
- your microphone button (see below);
- **Share screen**, when screen sharing is possible (see
  [Sharing your screen](#sharing-your-screen-in-a-video-chat));
- **Copy invite link**;
- **Leave**;
- **End for everyone**, only if you may manage the video chat;
- the device menus "Microphone:" and "Speaker:".

`Escape` returns to the main window and you stay in the video chat;
`Ctrl+Shift+C` brings the window back. Closing the window with the window
manager leaves the video chat.

### The participant list

The participant list is one `Tab` stop. Press `Up` and `Down` to move
through it. Each row is read as one sentence: the name, "you" on your own
row, and the state, such as "speaking", "muted", "muted by admin",
"listening" or "hand raised".

Press the `Menu` key or `Shift+F10` to open the actions for the selected
participant ("Actions for" and the name). The menu lists only what you can
really do; it can be empty.

### Your microphone and raising your hand

Your microphone button is named for what pressing it does: **Unmute** while
you are muted, **Mute** while you are live. `Ctrl+Shift+M` does the same from
any Lingram window. Lingram says "Microphone on" or "Microphone off" once the
change has happened. Telegram is told too, so the other participants see
the same state; a change you make in the first moments after joining, before
Telegram has listed you, is sent as soon as it does.

An administrator can mute you. Lingram then says urgently "Muted by an
administrator", mutes your microphone if it was live, and the button becomes
**Muted by admin, ask to speak**. Pressing it, or `Ctrl+Shift+M`, raises
your hand to ask to speak; the button then says **Muted by admin, hand
raised**, and pressing it again lowers your hand. The same choices, **Raise
hand to speak** and lowering your hand, are in the menu on your own row.

If your microphone could not be muted after an administrator muted you,
Lingram says "An administrator muted you, but your microphone could not be
muted. Leave the call to stop transmitting".

### Muting others and allowing them to speak

If you may manage the video chat, a participant's menu can offer:

- "Mute" and the name, "for everyone": they cannot unmute themselves;
- "Allow" and the name, "to speak": they may unmute again;
- "Lower" and the name's "hand".

Lingram says what happened, for example "Muted Sam for everyone".

`Ctrl+M` in the participant list does the most urgent of these on the
participant under the cursor: it mutes them for everyone, or, if they are
already muted that way, allows them to speak. On your own row, `Ctrl+M`
mutes or unmutes your microphone. The key works only while focus is in the
list. If you may do nothing to that participant, Lingram says "You cannot
change" and the name's "microphone".

### Inviting people

**Copy invite link** copies the video chat's link to the clipboard and says
"Invite link copied". If there is none, Lingram says "This video chat has no
invite link".

### Leaving or ending the video chat

**Leave** leaves the video chat; it goes on for everyone else. Lingram says
"You left the video chat".

**End for everyone** ends the video chat for all participants at once,
without asking first. Lingram says "The video chat ended".

If the connection is lost, Lingram says "The connection to the video chat was
lost. Joining again" and rejoins by itself.

If the call's connection cannot be kept up at all, Lingram says "The video
chat connection failed", closes the window and leaves the video chat on
Telegram as well, so the others no longer see you in it.

## Sharing your screen in a video chat

You can share your own screen in a video chat, so that sighted participants
can see what is on it. Nothing other people share is shown in Lingram.

### Requirements

Screen sharing is offered only when all of these are true:

- your desktop runs an X11 session, not Wayland;
- the program ffmpeg is installed and on your PATH;
- the installed call library supports screen sharing;
- you have joined and the call has connected;
- the video chat allows video, and an administrator has not muted you.

Otherwise the **Share screen** button is not shown, and `Ctrl+Shift+S` says
"Screen sharing is not available here".

### Starting and stopping

1. Press **Share screen**, or `Ctrl+Shift+S` anywhere in the video chat
   window. Lingram says "Starting screen sharing", then "Sharing your screen
   with the call" once it runs.
2. The button becomes **Stop sharing screen**.
3. To stop, press it or `Ctrl+Shift+S` again. Once the call library confirms
   that your screen is no longer captured, Lingram says urgently "Screen
   sharing stopped. Your screen is no longer shared".

The way to stop is always offered while you share, whatever happens to the
call in the meantime. Stopping takes effect at once on Lingram's side and
tells Telegram that the share has ended, even if one of those steps fails.

### If stopping fails

If Lingram cannot confirm that sharing stopped, it says "Screen sharing may
not have stopped. Your screen could still be shared; leave the call to be
certain". Press **Leave**: leaving the video chat ends every stream you
send.

If sharing could not start, including when its own connection to the video
chat could not be made, Lingram says "The screen could not be shared. The
call is still connected". The button stays **Share screen**, and you can try
again.

### If sharing stops by itself

Sharing can stop without you asking: when the screen capture ends, for
example because ffmpeg quits, or when the share's own connection to the
video chat is lost. Lingram then says urgently "Screen sharing stopped
because the screen capture ended. Your screen is no longer shared" or
"Screen sharing stopped because its connection was lost. Your screen is no
longer shared". The button becomes **Share screen** again, and you can start
a new share.

## Audio and camera devices

### Settings for every call

- **Settings > Audio** chooses the **Microphone** and **Speaker** for all of
  Lingram: calls, voice messages, media playback and sound cues. A call or
  video chat that is already running switches when you change them, unless
  you chose a device in that call's own window.
- **Settings > Calls** chooses the **Camera** that new video calls use.

Each list starts with **System default**, which follows whatever device the
system is using. See [Settings](settings.md#audio) for details.

### Changing a device during a call

The device menus in a call window change the device for that call only;
your choice in Settings stays as it was. A device chosen there stays for the
rest of the call, even if you change Settings meanwhile.

1. `Tab` to the menu button, for example "Microphone: System default".
2. Press `Enter` or `Space` to open the menu. The device in use is checked.
3. Move with `Up` and `Down` and press `Enter` on the device you want. Nothing
   changes until you press `Enter`, so moving through the menu never switches
   devices on the way.

Lingram says "Call device changed", and the button's name shows the new
device.

The buttons follow the call when it moves without them, for example after a
change in Settings, and the menus offer a device you plug in during the
call.

### A device that is unplugged

If the device you chose in Settings is unplugged, it stays in the list as its
name followed by "not connected", and Lingram uses the system default
meanwhile. A call window's button names it the same way, for example
"Microphone: USB headset, not connected", with nothing checked in its menu. When you plug it back in, Lingram uses it again. Your choice is
never silently replaced by **System default**.

## If the call engine stops responding

When a call or video chat ends, Lingram waits up to five seconds for the call
library to stop. If it does not, Lingram leaves it running in the background,
so that Lingram itself keeps responding, and says urgently "The call engine
stopped responding and is still running. Your microphone, or a screen you
were sharing, may still be in use until you quit Lingram". In that case
Lingram does not say that screen sharing stopped, because it cannot be sure.
Quit Lingram to be certain that the microphone and the screen are released.

## When calls are unavailable

Calls need the NTgCalls call library, which is installed separately (see
[Installation](installation.md)). Without it:

- Settings > Calls shows **Call media unavailable**, with the instruction to
  run the setup script and restart Lingram;
- starting a call says that calling needs the library, and how to install
  it.

After installing the library, restart Lingram. With the library installed,
Settings > Calls shows **Call media engine** and its version. More help is
in [Troubleshooting](troubleshooting.md#calls-do-not-work).
