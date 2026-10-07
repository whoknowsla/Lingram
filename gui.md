# Lingram's look

This lists everything the visual design added to the interface, screen by
screen: what a sighted person sees, and where it comes from in the code. It
was added on the `feat/visual-design` branch (commits `438ff0b`, `af5f3a6`,
`9b44da9`, `c2a03bc`). The rules that keep it from touching accessibility are
`IMPLEMENTATION_STATUS.md` invariant 124.

## The one rule: it is paint

Nothing visual changes what a screen reader finds or what the keyboard does.

- Every name, role, description, state, Tab stop and key is the same string and
  the same behaviour as before.
- Every new picture is decoration and is hidden from assistive technology:
  avatars, icons, icon tiles, the sign-in mark, the online dot and badges.
- Where a row's whole visible content is decoration, its container is hidden
  too. Each chat, message and settings-category row is therefore one node
  whose name is its narration, with nothing under it. Before, a chat row had
  two unnamed panels under it, and the new pictures would have made it six.
- A button that now shows an icon instead of words had its name set
  explicitly first. If the icon theme lacks the icon, the button shows its
  words instead.
- Tooltips on icon buttons appear only on mouse hover and never become a
  description. GTK's own tooltip would have become the spoken description of
  any control without one.
- Focus rings were never removed, only added to.
- Everything shown is already in the spoken narration. The design adds no fact
  that only a sighted person gets.

The accessibility check (`scripts/check-atspi.sh`, run in CI) builds rows with
the real code and fails if any decoration appears under a row.

## Colours, light and dark, high contrast

- **Follows the desktop.** Colours come from libadwaita's named colours, so the
  light or dark style, the accent colour and high contrast all follow the
  system and the Appearance setting.
- **Mode palette.** The few colours that must differ between light and dark
  are in a small palette that reloads when the mode changes (`style.rs`):
  bubble fills, sender-name colours and the background wall.
- **High contrast.** Every bubble, field, card and dividing line gets a solid
  outline, shadows go away, and nothing is dimmed: times, previews, subtitles
  and icons are shown at full strength.
- **Telegram's seven colours.** Each person, group or channel has one of red,
  orange, violet, green, cyan, blue or pink. It is chosen the way Telegram
  chooses it (the identifier modulo 7, per TDLib's `AccentColorId`), so a
  person's colour here matches their colour on every phone. A secret chat
  uses its person's colour. The rule lives in `tg_core::appearance`.
- **Avatars** use those colours as soft top-to-bottom gradients with white
  initials.
- **Sender names** use darker shades on light bubbles and lighter shades on
  dark ones. A test checks every one reaches 4.5:1 contrast against its
  bubble.

## Main window

- **Tab bar.** The Chats / Settings switcher sits in a full-width bar along the
  top, in the header-bar colour with a thin line under it.
- **Sidebar header.**
  - The navigation menu is a flat menu icon (three lines) instead of the
    words "Navigation menu". It is still named "Navigation menu", and hovering
    it shows "Menu".
  - The word **Lingram** sits beside it in bold. It is decoration; the window
    title already says it.
- **Connection status** is small, dimmed text under the header.
- **Search** is a rounded, pill-shaped field with breathing room around it.

## Chat list

Each row has:

- **Avatar.** A round, 46-pixel avatar with the chat's initials on its
  Telegram colour. Saved Messages shows a bookmark instead. A green dot sits
  on the avatar's corner when the person is online.
- **First line.**
  - The chat's name in bold.
  - A small padlock before the name for a secret chat.
  - A small crossed-speaker icon after the name when the chat is muted.
  - The time of the last message on the right, in a short form: the clock
    today, "Yesterday", the weekday within the week, then "5 Oct", adding
    the year only for earlier years.
- **Second line.**
  - The preview, dimmed, cut off with "…" when too long.
  - Before it, in the accent colour: "You:" for your own last message, or the
    sender's name in a group. A draft shows "Draft:" in red instead.
- **Badges** on the right of the second line, as rounded pills:
  - The unread count in the accent colour, or grey when the chat is muted.
  - An "@" pill for unread mentions.
  - A red "♥" pill for new reactions.
  - A small dot for a chat marked as unread.

**Row states.**
- The selected chat is filled with the accent colour, with white text. Its
  badges invert to white pills, and its focus ring is drawn in white so it
  stays visible on the fill.
- Rows have rounded corners and a faint highlight on mouse hover.

**Search results** in the sidebar use exactly the same row: avatar, name,
time, preview and badges.

## Conversation

### Header

- A bar in the header-bar colour with a thin line under it.
- The profile-picture button shows the chat's 40-pixel avatar, or the bookmark
  for Saved Messages. It is still named "Profile picture, …".
- The chat's name is left-aligned beside the avatar, with its status
  (online, last seen, members, typing) in smaller, dimmed text underneath.
- **Voice call**, **video call** and **search** are round, flat icon buttons:
  a phone handset, a video camera and a magnifying glass. They keep their names
  "Start voice call", "Start video call" and "Search messages", and show
  tooltips on hover.
- The group video-chat button keeps its words, because its words are its
  state.
- A discussion's "Comments on …" line has a light accent background with an
  accent bar on the left.

### Message history

**The wall.** Messages sit on a quiet background tinted with the accent
colour, fading diagonally from slightly stronger at the top to almost plain
at the bottom.

**Bubbles.** Each message is a rounded bubble with a faint shadow.

- **Position and colour.** Messages from others are on the left, in white in
  light mode and a soft grey in dark mode. Your own are on the right, tinted
  with the accent colour: pale blue in light mode, deep blue with white text in
  dark mode.
- **Corners.** The corner nearest the sender's side is tighter, like a speech
  bubble's tail. When several messages from one sender follow each other, the
  corner joining them is tighter too, so the run reads as a group.
- **Width.** A bubble is only as wide as its text, up to about 64 characters,
  and keeps a gap on the far side so it never stretches edge to edge.
- **Sender name.** In groups, the first message of a run shows the sender's
  name in bold in their colour.
- **Reply quote.** A reply shows "↳ Name: quoted text" in a small block with
  an accent bar on its left and a light accent background.
- **Media icon.** Media shows a small icon before its description: picture
  for photos, film for videos and animations, music note for audio,
  microphone for voice messages, document for files, smiley for stickers, list
  for polls.
- **Footer.** Right-aligned at the bottom, in small dimmed text:
  - The clock time, "10:15". The date separator above already says the day.
  - "edited 10:15" for an edited message.
  - On your own messages, one tick ✓ once delivered and two ticks ✓✓ in the
    accent colour once read. "sending…" while it is still sending.
  - A failed message shows the "not sent — press F5 to retry" line in red,
    with whatever key you have assigned.
- **Comments.** A channel post with comments ends in "Leave a comment" or
  "N comments" in bold accent colour, under a thin dividing line. It is still
  clickable with the mouse.

**Pills over the wall.**
- **Date separators** are centred pills: "Today", "Yesterday", or the date.
- **Service events**, such as someone joining or a pinned message, are centred
  pills with no bubble footer.
- **The unread line** is a full-width band, lightly tinted with the accent
  colour, with "Unread messages" in bold accent text.

**Focus, hover and selection.**
- The focused message gets an accent ring around its bubble, in addition to
  the row's own focus ring.
- Rows get a very faint highlight on mouse hover.
- In selection mode, checked messages and the hovered one get a light accent
  wash behind them, beside the check box.

**Reactions and bot buttons**, revealed under the history, sit in a rounded
card with a thin outline.

### Composer

- **Bar.** The bottom bar is in the header-bar colour with a thin line above
  it.
- **Attach and Emoji** are round, flat icon buttons, a paperclip and a smiley.
  They keep their names "Attach" and "Emoji picker", with hover tooltips.
- **Message field.** The text box is a rounded, pill-like field with a thin
  outline. It gets an accent outline while it has focus.
- **Record button.** A round, accent-coloured microphone button. While
  recording it changes to a send icon, matching what pressing it then does,
  and its name changes as before.
- **Reply/edit bar.** The "Replying to …" or "Editing message" line above the
  field has an accent bar on its left and a light accent background.
- **Restricted chats.** When a chat refuses messages, its explanation sits in
  a rounded, lightly tinted note where the field would be.
- **Join and Unblock.** "Join discussion" and "Unblock user" are centred,
  pill-shaped buttons. Join is accent-coloured.

## Sign-in

- The background is the same tinted wall as the history.
- Above every step sit the **Lingram mark** and the name **Lingram** in large
  bold type. The mark is a blue-to-violet disc holding a white speech bubble
  with three coloured dots. It is drawn by the app (`style::brand_mark`), so
  there is no image file to load.
- Each step is a **card**: white in light mode, grey in dark mode, rounded,
  with a soft shadow. This covers the phone number, code, password, QR,
  email, registration, the "Connecting to Telegram…" page and the
  database-problem page. The card is as wide as its content, at least 340
  pixels, and centred.
- The main button ("Next" and so on) is a full-width, accent-coloured pill
  in bold.
- Secondary choices look like links: accent-coloured text with no button
  frame. These are "Sign in with QR code", "Resend code", "Change phone
  number", "Forgot password?" and the "Back…" choices. They are still buttons
  with the same names and keys.
- The Cancel button for adding an account is a pill under the card.

## Settings

- **Category rows.** Every category in the list has a small rounded coloured
  tile with a white icon on its left, and a ">" arrow on its right. The
  category's name is in bold above a smaller, dimmed description.

  | Category | Tile colour | Icon |
  |---|---|---|
  | Account | blue | person |
  | Notifications and sounds | red | notification bell |
  | Privacy and security | green | padlock |
  | Data and storage | cyan | hard disk |
  | Devices and connections | orange | computer |
  | Appearance | violet | paint palette |
  | Accessibility and behaviour | blue | accessibility figure |
  | Audio | pink | speakers |
  | Calls | green | phone handset |
  | Keyboard shortcuts | orange | keyboard |
  | About | cyan | information |

- **Width.** The category list and every category page are held to a readable
  width of up to 720 pixels, centred on a wide window, instead of stretching
  across it.

## Chat information window

The chat's 64-pixel avatar sits to the left of its name and status at the top
of the window. Saved Messages shows the bookmark.

## Dialogs

Lists inside dialogs and windows are rounded cards with a thin outline and
rounded rows: search in chat, forward, poll answers, members, the profile's
lists, recent actions and its filters, reports, the emoji and reaction
pickers, member pickers and the settings pick lists.

## Calls

- **Private calls.**
  - A 96-pixel avatar of the person sits above their name on a voice call; a
    video call shows the video instead.
  - The tinted wall sits behind the window's content.
  - The call buttons are bold pills. **Accept** is green, and **Decline** and
    **End call** stay red.
  - When the same window is reused, or the person's name arrives late, the
    avatar updates with the name.
- **Group video chats** get the same wall behind their content, the same
  pill buttons and a card list of participants.

## Media player

The play/pause button is a centred, accent-coloured pill with a play or pause
icon beside its word. Its name ("Pause video", "Play audio" and so on) is
unchanged.

## Two fixes that change what you see

- **Message text size works.** The Appearance "Message text size" setting
  never changed anything: its rule targeted a name GTK 4 does not use. It now
  enlarges or shrinks the message history, the chat list, search results and
  the reaction and bot list. Everything in the design is sized relative to the
  text, so bubbles, badges and times scale with it.
- **Dates are right east of UTC+12.** Date separators were one day late in
  New Zealand, Tonga and Kiribati. They are now right everywhere.

## Icons used

All icons come from the desktop's icon theme (Adwaita). A button falls back to
its words if the theme lacks its icon, and a decorative icon is simply left
out.

| Where | Icon name |
|---|---|
| Navigation menu | `open-menu-symbolic` |
| Search messages | `system-search-symbolic` (or `edit-find-symbolic`) |
| Voice call | `call-start-symbolic` |
| Video call | `camera-video-symbolic` |
| Attach | `mail-attachment-symbolic` |
| Emoji | `face-smile-symbolic` |
| Record / send voice | `audio-input-microphone-symbolic` / `document-send-symbolic` |
| Secret chat, muted chat | `changes-prevent-symbolic`, `audio-volume-muted-symbolic` |
| Saved Messages avatar | `user-bookmarks-symbolic` |
| Media in bubbles | `image-x-generic-symbolic`, `video-x-generic-symbolic`, `audio-x-generic-symbolic`, `audio-input-microphone-symbolic`, `x-office-document-symbolic`, `face-smile-symbolic`, `view-list-bullet-symbolic` |
| Settings arrow | `go-next-symbolic` |
| Media player | `media-playback-start-symbolic`, `media-playback-pause-symbolic` |

## Not added, on purpose

- **Profile photos.** Avatars show initials. Photos would mean downloading and
  decoding a picture for every visible chat, beyond what the download policy
  allows today.
- **Telegram's wallpapers and chat themes.** The history's background comes
  from the desktop's accent colour instead.
- **Animations.**

## Where it lives

| File | What |
|---|---|
| `crates/tg-gtk/src/style.css` | The stylesheet |
| `crates/tg-gtk/src/style.rs` | Loading it, the light/dark/high-contrast palette, avatars, decorative icons, icon buttons, paint-only tooltips, settings tiles, the sign-in mark |
| `crates/tg-core/src/appearance.rs` | Telegram's peer colours |
| `crates/tg-summary/src/lib.rs` | `chat_row_time`, `bubble_time`, `delivery_mark`, `chat_row_preview_parts` |
| `crates/tg-gtk/src/chat_list.rs` | `row_content`, the chat row |
| `crates/tg-gtk/src/chat_view.rs` | Header, bubbles (`render_message_row`), pills, composer |
| `crates/tg-gtk/src/auth.rs` | Sign-in card and mark |
| `crates/tg-gtk/src/settings/mod.rs` | Category tiles, readable width |
| `crates/tg-gtk/src/app.rs` | Tab bar, sidebar header, text-size rule |
| `scripts/check_atspi.py` | The check that decoration never reaches the screen reader |
