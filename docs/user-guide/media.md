# Media and attachments

This page covers sending photos, files and polls, the emoji picker, opening
and playing media, voice messages, and saving and opening files. Reading and
writing ordinary messages is described in [Messages](messages.md). Every key
mentioned here is listed in [Keyboard shortcuts](keyboard-shortcuts.md).

## Attaching a photo, file or poll

### Opening the Attach menu

In an open conversation you can open the Attach menu in two ways:

- press `Ctrl+Shift+A` from anywhere in the conversation, or
- move to the **Attach** button with `Tab` (it comes after the message
  history, before the **Emoji picker** button and the message box) and press
  `Enter`.

The menu is called **Attach**. Move through it with `Up` and `Down` and press
`Enter` to choose. `Escape` closes it and puts focus back where you were.

While a call is ringing, `Ctrl+Shift+A` answers the call instead of opening
the menu.

### What the menu offers

The menu shows only what this chat lets you send, in this order:

- **Photo…** when you may send photos here.
- **File…** when you may send files here.
- **Create a poll…** when you may send polls here, and the chat is a group,
  a chat with a bot, or your Saved Messages. Polls are never offered in
  channels, in one-to-one chats with a person, or in secret chats.
- **Contact…** when you may send messages here. It opens **Send a contact**,
  a list of your contacts with a search box above it: press `Enter` on a
  contact to send them to this chat. The list is one `Tab` stop, so `Tab` or
  `Shift+Tab` from anywhere in it goes back to the search (see
  [Sending a contact to a chat](contacts.md#sending-a-contact-to-a-chat)).
- **Location…** when you may send messages here. It opens **Send a location**
  with **Latitude** and **Longitude** fields: type the place's coordinates in
  decimal degrees, with a point or a comma before the decimals, for example
  41.0082 and 28.9784. The first problem with what you typed is said in a
  status line, and **Send location** is available once both are right.
  Lingram says **Location sent**. Lingram has no position of its own: it does
  not find where you are.

Group owners and administrators have every right. For other members the
group's or their own restrictions decide.

If you cannot write in a chat at all, nothing can be attached either. When
nothing at all can be attached, the **Attach** button is not shown and
`Ctrl+Shift+A` does nothing.

### Sending a photo or a file

1. Choose **Photo…** or **File…** in the Attach menu.
2. The desktop's own file chooser opens, titled "Choose a photo to send" or
   "Choose a file to send". For a photo it shows only images (the
   **Images** filter). Choose the file and press the **Choose** button.
3. A dialog titled **Send photo** or **Send file** opens, with the file's
   name. Fill in the caption if you want one (see below).
4. Press **Send**, which is the default button, or **Cancel**.

Lingram says "Sending photo" or "Sending file" with the file's name. This
means the upload has started; whether the message was delivered is read on
the message itself. If Telegram refuses it, Lingram says "The photo could not
be sent" or "The file could not be sent", with the reason.

If you start a reply first, the photo or file is sent as a reply.

### The caption and Send as file

The send dialog has:

- **Caption (optional)**: a text field for the text that goes with the file.
  The caption may be empty. If it is longer than Telegram allows, the line
  "The caption is too long" appears and **Send** cannot be pressed until you
  shorten it. Telegram's limit is usually 1024 characters.
- **Send as file**, a switch with the description "Keeps the original quality
  instead of compressing it". It is shown only for a picture, and only in
  chats where you may send both photos and files. Off, the picture is sent as
  a compressed photo shown in the chat; on, it is sent as a file with its
  original bytes. It starts on when you chose **File…** and off when you
  chose **Photo…**.

### Creating a poll

1. Choose **Create a poll…** in the Attach menu.
2. The dialog **Create a poll** opens. Type the poll's question in
   **Question**.
3. Under **Answers**, type the first answer in **Answer 1**, then `Tab` to
   the next. A new empty answer field is always waiting after the last one;
   empty fields are ignored.
4. Set the two switches if you need to: **Anonymous** ("Nobody sees who voted
   for what", on by default) and **Multiple answers** ("Each person may choose
   more than one", off by default).
5. Press **Create**.

**Create** stays unavailable until the poll is valid, and a status line says
the first problem in the way:

- "Enter a question before creating the poll"
- "The question is too long" (more than 255 characters)
- "Enter at least two answers"
- "That is more answers than Telegram allows" (usually 10)
- "One of the answers is too long" (more than 100 characters)
- "Two answers are the same; make them different"

Two answers count as the same when they would sound the same: case, extra
spaces and invisible characters are ignored.

Lingram says "Sending poll". Quizzes and polls that let voters add answers
cannot be created; see [Limitations](limitations.md). Voting in a poll is
described in [Messages](messages.md).

## The emoji picker

The emoji picker inserts emoji into the message box.

1. Press `Ctrl+Shift+E` in the conversation, or press `Enter` on the
   **Emoji picker** button, which comes just before the message box.
2. Focus moves into the list of emoji. Press `Up` and `Down` to hear them.
3. Press `Enter` to insert the emoji at the cursor in the message box.
   Lingram confirms it at the Verbose announcement level. The picker stays
   open, so you can insert several.
4. Press `Escape` to close the picker. Focus goes back to the message box,
   wherever you opened the picker from.

The emoji are in eight categories: Smileys and people, Animals and nature,
Food and drink, Activity, Travel and places, Objects, Symbols and Flags.
Press `Ctrl+Left` or `Ctrl+Right` in the list to go to the previous or next
category; Lingram says the category's name and how many emoji it has, and
the list is refilled. Switching wraps round from the last category to the
first. You can also press `Tab` to reach the **Emoji
category** drop-down and choose a category there.

The picker is available only in chats where you can write.

## Opening photos, videos and music

Press `Enter` on a message with media, or choose its entry in the message
menu (for example **Open photo**, **Play video** or **Play music**).

If the file is not on this computer yet, Lingram says "Downloading photo" (or
video, music, and so on), then "Photo ready" when it has arrived, and opens
it. A file is opened only once it has been downloaded completely.

### Following a download

While a file downloads, whether you are opening it, saving it or playing a
voice message:

- the message says how far the download has come, as part of what is read
  for it: "Downloading, 45 percent, 2.3 MB of 5.1 MB". Moving onto the
  message tells you where it stands;
- the message holds a **Download progress** bar. Orca reports the bar's
  percentage as it moves, as often as Orca's own progress bar settings say
  (by default every ten seconds, and always at the end), rather than reading
  the whole message again each time;
- asking for the file again — `Enter`, **Save as…** or `Space` on a voice
  message — says the download is already in progress, how far it has come,
  and what will happen when it is done: "It opens when the download is
  done", "The save dialog opens when the download is done" or "It plays when
  the download is done". A download does only the one thing it was started
  for, so a video being downloaded to be saved is not also played when it
  arrives.

When the download ends, the bar goes and the message is read as before.

Opening a voice message or a round video message marks it as played.

### Photos

A photo opens in a window titled with the photo's description, which
includes its caption. The picture is one focusable image with the same name.
`Escape` closes the window.

A picture that is too large or too unusual to show safely is not opened in
Lingram. Lingram says "This picture is too large or unusual to show here.
Opening it in your image viewer instead." and passes it to the desktop's
image viewer.

### Profile pictures

In a conversation's header, the first button, named "Profile picture"
followed by the chat's name, opens the chat's or person's current profile
picture. Its description says "No profile picture is available" when there
is none, and pressing it then says "No profile picture".

The viewer opens at once with a small preview, says "Profile picture preview
opened; downloading the full picture", and replaces the preview with the full
picture when it has downloaded. Its button **Cancel profile picture
download** stops the full-size download; the preview stays. `Escape` closes
the viewer.

### Video and music player

Videos, GIFs and round video messages open in the video player window. Music
and voice messages opened with `Enter` open in the audio player window. Both
windows have:

- a play button, named **Play video**, **Pause video**, **Play audio** or
  **Pause audio** depending on what pressing it does, **Loading video** or
  **Loading audio** while the file is still being opened, and **Finished
  video** or **Finished audio** once it has played to the end;
- a position slider, **Video position** or **Audio position**, with the time
  played and the total below it;
- in the audio player only, a **Playback speed** drop-down;
- a button **Open in your media player**, which closes the player and opens
  the file in the desktop's own player.

Focus starts on the play button. These keys work anywhere in the window:

- `Space` plays or pauses.
- `Left` and `Right` go back or forward 5 seconds; with `Shift`, 1 minute;
  with `Ctrl`, 5 minutes.
- `Up` and `Down` change the volume by 5 percent. Lingram says the new
  volume, for example "Volume: 80 percent".
- In the audio player, `Ctrl+Shift+Left` and `Ctrl+Shift+Right` change the
  speed, from 0.25 to 2 times.
- `Escape` closes the player.

This volume is the player's own; it never changes the volume of your system
or of your screen reader. The volume you leave is the one the next player
opens with. The audio player starts at the speed set as **Voice message
speed** in Settings.

When the playback reaches the end, Lingram says "Finished". Pressing the
play button or `Space` then plays it again from the start.

### When a file cannot be played

Lingram plays music and video with libmpv when it is installed, and with
GStreamer otherwise. If libmpv is not installed, Lingram says once "libmpv is
unavailable; using GStreamer for media playback". If libmpv cannot play a
particular file, Lingram says "libmpv could not play this video; trying
GStreamer" and continues in the same window.

If GStreamer lacks the decoder a file needs, Lingram says "This file needs",
then what is missing, then "which GStreamer does not have. Install the
GStreamer libav codec package: gst-libav on Arch, or gstreamer1.0-libav on
Debian and Ubuntu. Opening it in your media player instead." It then opens
the file in the desktop's own player. See
[Troubleshooting](troubleshooting.md#media-does-not-play) for what to
install.

If playback fails for another reason, Lingram says "This app cannot play
that file. Opening it in your media player instead."

## Voice messages

### Playing a voice message

1. Move to the voice message in the message history.
2. Press `Space`. Lingram says "Playing voice message", its length and its
   speed, for example "Speed: normal".
3. Press `Space` again to pause or resume.

While it plays, press `Shift+Right` to make it faster and `Shift+Left` to
make it slower. Each press changes the speed by 0.25, from 0.25 to 2 times,
and Lingram says the new speed. At either end it says the speed is already
the fastest or the slowest. If nothing is playing, it says "No voice message
is playing".

Every voice message starts at the speed set in Settings > Accessibility and
behaviour > **Voice message speed**. `Shift+Left` and `Shift+Right` change the
speed of the message playing without changing that setting.

In selection mode, `Space` selects the message instead of playing it, and
`Ctrl+Space` ends selection mode. To
play it then, leave selection mode with `Escape` or press `Enter` to open it
in the audio player.

### Recording and sending a voice message

1. In the conversation, press `Ctrl+R`, or press `Enter` on the **Record
   voice message** button, the last control after the message box.
2. Lingram says "Recording" and how to send or cancel it. Speak.
3. To send, press `Ctrl+R` again, or the same button, now named **Stop and
   send voice message**. Lingram says "Sending voice message" with its
   length.
4. To cancel instead, press `Escape`. Lingram says "Recording cancelled" and
   nothing is sent.

Starting a recording stops any voice message that is playing. If you started
a reply before recording, the voice message is sent as the reply. In a chat
where voice messages are not allowed, Lingram says "Voice messages are not
allowed in this chat". That includes a chat with someone whose privacy
settings refuse voice messages from you: Lingram learns this when you open
the chat, and the **Record voice message** button is then absent.

The recording uses the microphone chosen in Settings > Audio. If recording
cannot start, Lingram says why, for example "The microphone could not be
started". If the microphone stops working during a recording, for example
because it was unplugged, Lingram says urgently at that moment "Recording
stopped: the microphone stopped working. Nothing was sent", throws the
recording away, and the button goes back to **Record voice message**.

## Saving files

To save a message's photo, video, file or audio to a folder you choose:

1. Move to the message in the message history.
2. Press `Ctrl+S`, or open the message menu with the `Menu` key and choose
   **Save as…**.
3. If the file has not been downloaded yet, Lingram says "Downloading" and
   the kind of file, and that the save dialog opens when the download is
   done. The message shows the download's progress while you wait.
4. The desktop's save dialog opens, titled **Save as**, with a file name
   already filled in. When it opens after a download, Lingram first says the
   file is ready and to choose where to save it. Choose a folder, change the
   name if you want, and save.

When it is saved, Lingram says "Saved as" followed by the whole path, so you
know where it went. In the Flatpak, on a desktop that cannot tell Lingram
the real folder, it says "Saved as" with the file's name and "in the folder
you chose" instead (see
[How the Flatpak differs](installation.md#how-the-flatpak-differs)). If the save dialog itself cannot open, for example
because the desktop's file chooser failed, Lingram says urgently "Could not
save the file" and the reason. Closing the dialog without saving says
nothing.

The suggested name is the file's own name as the sender gave it, for a file
or a video; for music, its title. Folder separators and other characters
that do not belong in a file name are replaced or removed, so the file is
always saved in the folder you chose. If the message gives no name, Lingram uses the name of the
downloaded copy, or a plain name such as photo.jpg.

## Opening downloaded files

A message with a file (a document) has no player in Lingram. Pressing
`Enter` on it, or choosing **Open document**, downloads the file and opens it
with the desktop's default application for its type. Lingram says "Opened in
your default application", or "No application on this system can open that
file".

### Files that ask before opening

Some files are not opened without asking, because opening them could harm
you:

- **Programs and scripts**: files the system runs rather than reads, such as
  .sh, .py, .exe, .desktop, .deb or .AppImage files. The question is "Open"
  followed by the file name, with the explanation "This kind of file is run
  by the system rather than read. Only open it if you know who sent it and
  what it does."
- **Web pages and similar files**, such as .html, .svg or .xml. The question
  is "Open" followed by the file name and "in your browser?", with the
  explanation "A web page opened from this device can read files on it and
  can tell the sender that you opened it."

Lingram checks the file name first. If the name does not settle it, Lingram
asks the desktop what type of file it is, which is the same question the
desktop asks before choosing an application. A file whose type cannot be
determined is treated as a web page.

The dialog's default button is **Cancel**, and `Escape` cancels too. Choose
**Open** only if you trust the file. If you cancel, Lingram says "Not
opened". To keep such a file without opening it, save it instead.

## Protected messages

Some chats do not allow their content to be saved or copied, and the same
applies to self-destructing content. For these messages:

- **Save as…** and **Copy text** are not in the message menu;
- `Ctrl+S` and `Ctrl+C` say "This message is protected and cannot be copied
  or saved" (for a selection, "These messages are protected…");
- **Open selectable text** (`Ctrl+Enter`) still opens the text for reading,
  but it cannot be selected or copied there.

Telegram decides which messages are protected; Lingram asks for each
message before saving or copying it.
