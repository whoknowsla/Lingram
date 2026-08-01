# Lingram

A keyboard-first, screen-reader-first Telegram client for Linux
(Rust + GTK4 + libadwaita + TDLib). Architecture and behavior are derived
from an in-depth analysis of [Unigram](https://github.com/UnigramDev/Unigram)
— its TDLib usage patterns, not its Windows implementation.

## Building

Requirements: Rust ≥ 1.92, GTK ≥ 4.14, libadwaita ≥ 1.5, and TDLib's
`libtdjson`.

```sh
# One-time: build TDLib into the location the workspace expects
git clone https://github.com/tdlib/td.git third_party/td/src
cmake -S third_party/td/src -B third_party/td/build -DCMAKE_BUILD_TYPE=Release
cmake --build third_party/td/build --target tdjson -j$(nproc)
mkdir -p third_party/td/tdlib-install/lib
cp -P third_party/td/build/libtdjson.so* third_party/td/tdlib-install/lib/

cargo run --release -p tg-gtk
```

Alternatively point `TDJSON_LIB_DIR` at a directory containing
`libtdjson.so`.

On first run a `.env` file with development API credentials is created
automatically, so the project works immediately after cloning. For your own
deployments, replace the values (see `.env.example`) with credentials from
<https://my.telegram.org/apps>. Release builds bake credentials from the
build environment instead (GitHub Actions secrets).

## Keyboard map (chat surface)

| Key | Context | Action |
|---|---|---|
| Ctrl+F / Ctrl+K | anywhere | focus the search box (chats and @usernames) |
| Down | search box | step into the results |
| Tab / Shift+Tab | anywhere | move between search, chat list, history and composer — a list is one stop, not one per row |
| Enter | composer | send |
| Shift/Ctrl+Enter | composer | newline |
| Up | empty composer | edit your last message |
| Escape | anywhere in a chat | unwinds one step at a time: cancel reply/edit, then jump back, then leave the history for the composer, then close the conversation |
| PageUp / PageDown | composer | focus first/last visible message |
| Menu key / Shift+F10 | focused message | open the actions menu (Windows convention) |
| r / e | focused message | reply / edit |
| f | focused message or selection | forward to another chat |
| Delete | focused message or selection | delete (confirmation dialog) |
| Space | focused message | select / deselect — every row becomes a check box |
| F5 | focused failed message | retry send |
| Ctrl+C | focused message or selection | copy text |
| Ctrl+S | focused media message | save the file |
| Enter | focused media message | open the photo, video or voice message |
| Enter | focused reply message | jump to the quoted original |
| Ctrl+End | history | jump to newest message |

Escape unwinds the selection first, then the reply/edit header, then the
jump-back stack, then the conversation.

### Media

Photos open in a viewer, videos and GIFs in a player, music and voice
messages in an audio player with a seek slider (Left/Right seek, Space plays
and pauses, Escape closes). Documents open in the system's default
application. Anything can be written to disk with "Save as…". Files are
downloaded through TDLib on demand and verified to still exist before use.

## Workspace

```
crates/td-client   tdjson FFI, receive thread, @extra correlation
crates/tg-core     sessions, store/reducer, history & composer logic (headless)
crates/tg-summary  narration & preview text (single source, Orca-first)
crates/tg-gtk      GTK4/libadwaita UI
```

`IMPLEMENTATION_STATUS.md` tracks feature status and documented divergences
from the design documents.
