# Localization

Every sentence Lingram shows or speaks comes from a Project Fluent catalog in
the `tg-i18n` crate. English is the default and the fallback; Turkish is
complete. This page describes the catalogs, how code asks for a message, how
the language is chosen, how to add or change a message or a whole language,
what the tests enforce, and which text is never translated.

## Where the wording lives

The catalogs are in `crates/tg-i18n/locales/<code>/`, one directory per
language named by its language code (`en`, `tr`), and one `.ftl` file per
area of the interface. Every language has the same files. Each file starts
with a comment saying what it covers:

- `app.ftl`: the main window: its navigation menu, tabs and connection
  status, the chat list and its actions, forwarding, the Attach menu, and
  desktop notifications.
- `auth.ftl`: signing in to Telegram, and paying a bot's invoice.
- `calls.ftl`: one-to-one calls and video chats: the call windows, their
  buttons and status lines, device menus, failures, and the media engine's
  own sentences. Call sentences shared with the rest of the interface are in
  `summary-chats.ftl`.
- `chat-admin.ftl`: running a group or channel: creating and editing it, its
  members and their rights, and the recent actions log.
- `chat-view.ftl`: the open conversation: header, history, reactions, bot
  buttons, the message box with its reply and edit header, voice messages,
  selection, deleting and moderating, links, and the announcements all of
  these make; also the read-only message text window, the emoji picker and
  the two searches.
- `common.ftl`: words shared by every part of the interface, such as
  **Cancel**, **Close**, **Save** and **Try again**. Only what really is the
  same everywhere belongs here.
- `core.ftl`: wording decided in `tg-core`: menu labels, settings choices,
  names of things TDLib reports, and the reasons behind refusals.
- `language.ftl`: the language's own name, its decimal mark, and the
  Settings page that chooses the language.
- `media.ftl`: the picture, video and audio windows, the profile-picture
  viewer, saving and opening files outside Lingram, the voice-message player
  and recorder, and audio devices.
- `profile.ftl`: a chat's information window, forum topics, polls, secret
  chats and the report dialog.
- `settings.ftl`: the Settings tab, every category's page and the editors
  they open, except Language.
- `shortcuts.ftl`: the keyboard shortcut settings, the capture editor, key
  names, and every description that says which key does what.
- `summary-admin.ftl`: administration sentences built in `tg-summary`:
  rights, restrictions, member lists, ownership transfer, the recent actions
  log, moderator actions and forum topics.
- `summary-chats.ftl`: chat-list and message rows, dates and times, bot
  menus, accounts, opening files and links, calls and video chats, and
  creating and editing groups and channels.
- `summary-content.ftl`: what messages, chats and people are called when
  shown or spoken: names, message contents, profiles, presence, the
  conversation header, players, reports and sizes.

Message identifiers carry a prefix for their area (`settings-…`,
`chats-…`, `content-…`). Most files use one prefix; some hold several, such
as `app.ftl` with `app-`, `chat-list-`, `attach-`, `forward-`, `accounts-` and
`notifications-` messages. A message is defined once per language.

This page is the guide for developers and translators alike;
`crates/tg-i18n/README.md` only points here.

## The build script

`crates/tg-i18n/build.rs` embeds every catalog into the binary with
`include_str!`, so a language can never be missing at run time. It scans
`locales/` and stops the build, with a message saying what is wrong, if:

- a language directory is not named by a bare two- or three-letter
  lower-case code (a regional name such as `pt-BR` could never be selected,
  because locale matching uses the language alone);
- a language directory has no `.ftl` file;
- a catalog's extension is `.FTL` or some other case of `ftl` rather than
  lower-case `.ftl`;
- `locales/en` is missing.

Hidden entries (an editor's lock or backup file) and directories inside a
language are ignored. English is always placed first, because it is the
fallback. Adding a language is adding a directory; nothing in the build
script or the code names the languages.

## Looking up a message

Code asks for a sentence with the `t!` macro (`crates/tg-i18n/src/lib.rs`):

```rust
use tg_i18n::t;

t!("common-cancel")
t!("media-saved-as", path = destination.display().to_string())
t!("search-messages-shown-of-total", shown = 1, total = 1)
```

The identifier must be a string literal: the catalog tests find every `t!`
call in the workspace's sources and check it against every language, and an
identifier built at run time would escape them. Each argument is passed as a
`FluentValue`, so numbers stay numbers and plural selectors can use them.

`t!` calls `tg_i18n::message`, which falls back step by step:

1. The message in the active language, if it exists and formats without
   errors.
2. Otherwise the English message, logged at debug level as a fallback. If
   the English message formats with errors (a variable the call did not
   pass), the imperfect English text is still used and the error is logged
   by message and variable name, never by value.
3. If no catalog has the message, the identifier itself, logged as a
   warning.

Other functions:

- `tg_i18n::current()` returns the code of the language in force (`"en"`,
  `"tr"`); `tg-core` tells Telegram this language.
- `tg_i18n::languages()` lists every shipped language, each named in itself
  by its own `language-name` message ("English", "Türkçe"). Settings >
  Language lists these.
- `tg_i18n::with_language(code, f)` runs `f` with another language in force
  on the current thread only, for tests and for anything that must show a
  sentence in another language. A code that does not ship stops a debug
  build, so a misspelt test language cannot silently check English.
- `tg_i18n::decimal` and `tg_i18n::fixed` format numbers (see
  [numbers, dates and plurals](#numbers-dates-and-plurals)).

Fluent's Unicode isolation marks around variables are turned off
(`set_use_isolating(false)`), because Lingram strips such invisible marks from
names it speaks (`tg_core::text::sanitize_spoken`) and must not add them back.

## How the language is chosen

One language is in force for the whole life of the process. It is chosen
once in `crates/tg-gtk/src/main.rs` (`choose_language`), before GTK starts and
before any thread exists, with `tg_i18n::resolve`:

1. The language the user chose in Settings > Language, stored as `language`
   in `settings.json`, if it still ships.
2. Otherwise the system's locale names in order of preference, as
   `glib::language_names_with_category("LC_MESSAGES")` lists them from
   `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG`. A name matches on its
   language alone: `tr_TR.UTF-8`, `tr_CY` and `tr` all choose Turkish; `C` and
   `POSIX` match nothing. The first shipped language wins, so
   `LANGUAGE=de:tr` gives Turkish.
3. Otherwise English.

When the user has made an explicit choice, `main.rs` also writes it to
`LANGUAGE`, so the few words GTK and libadwaita translate through gettext
(the Back button, a text field's context menu) agree with the rest of the
window. This is the workspace's one sanctioned environment write
(`clippy.toml` forbids it everywhere else).

Changing the language in Settings takes effect at the next start, because the
interface is built once and a half-translated window is worse for a
screen-reader user than a restart. The page offers **Restart now**, which
quits and starts Lingram again (`crates/tg-gtk/src/restart.rs`); it refuses
while a call window is open, since quitting would hang up on the other
person.

The same language is given to Telegram: the reducer sends `language_pack_id`
with `tg_i18n::current()` and `localization_target` before the client's
parameters, so bots and Telegram's own service messages can answer in it
(`crates/tg-core/src/reducer.rs`, `send_language_options`). TDLib's language
packs are never used for Lingram's own text; none of Lingram's sentences are
in them.

`LINGRAM_LANGUAGE` is read only by the accessibility fixture
(`LINGRAM_ATSPI_FIXTURE`), to run the same tree in each language; it does not
affect the application.

## Adding or changing a message

1. Put the message in the English file for its area, under that area's
   prefix. Add a comment above it when a translator needs to know what a
   variable holds or where the sentence is heard.
2. Add the translation to the same file in every other language. A message
   missing from any language fails the tests.
3. Call it with `t!("identifier", variable = value)`, passing every variable
   the message, or any message it refers to, reads.
4. Remove a message as soon as no code calls it; an unused English message
   fails the tests.

Rules for the wording:

- **Whole sentences, never fragments.** Word order differs between
  languages, so `format!("{} {}", t!("a"), t!("b"))` freezes the English
  order. Give the catalog the whole sentence with variables. Joining
  complete, self-contained items with a separator, such as the parts of a
  row's narration, is fine; `summary-chats.ftl` explains the comma-joined row
  order.
- **No attributes.** Lingram formats a message's value only, so an attribute
  would never be shown; the tests refuse them.
- **No en or em dashes in any message.** Orca reads them as words at its
  "most" punctuation level; join with a comma or a full stop instead.
- **Never transform translated text**: no `to_lowercase`, `to_uppercase`,
  capitalising or byte-slicing. Turkish `I` and `İ` do not case like English,
  and a slice can cut a character in two. Write the other form as its own
  message.
- **Accessible names are wording too.** Labels, descriptions and
  announcements are translated like visible text, and a label never repeats
  its role ("button", "check box"); the screen reader says that in the
  user's language.

## Numbers, dates and plurals

- **Plurals belong to the catalog.** Use a Fluent selector, each variant on a
  line of its own, and pass the number as a number:

  ```
  search-messages-shown-of-total = { $total ->
      [one] { $shown } of { $total } result
     *[other] { $shown } of { $total } results
  }
  ```

  Turkish has no plural after a number, so the same message there is one
  line: `{ $total } sonuçtan { $shown } tanesi`.
- **Decimals** are formatted with `tg_i18n::decimal(value, max_fraction)`
  (trailing zeros dropped) or `tg_i18n::fixed(value, digits)` and passed to
  the message as text. They use the active catalog's
  `number-decimal-separator` (`.` in English, `,` in Turkish), falling back to
  English's; a separator that is not a single non-digit, non-space mark is
  refused. A value that rounds to zero never gets a minus sign, which a
  screen reader would read as "minus zero". File sizes are built this way in
  `tg_summary::format_size`.
- **Dates** are assembled by catalog messages from parts (`chats-date` is
  `{ $day } { $month } { $year }`), with month names as messages of their own
  (`chats-month-january` and so on).
- **Clock times** are written by `crates/tg-summary/src/clock.rs` and passed
  in as `$time`, on the 12-hour or the 24-hour clock as the user prefers
  (invariant 189). The 24-hour clock is `14:05` in every language. The
  12-hour clock is the message `chats-clock-twelve-hour`, because languages
  place the half of the day differently: `2:05 PM`, `ÖS 2:05`. A sentence
  holding `$time` must read well with both.

## Adding a language

1. Copy `crates/tg-i18n/locales/en` to `crates/tg-i18n/locales/<code>`, where
   `<code>` is the bare ISO 639 code (`de`, `es`, `pt`).
2. Translate every message. `language-name` is the language's name in
   itself ("Deutsch"); `number-decimal-separator` is its decimal mark.
3. Run `cargo test -p tg-i18n`.
4. Add the code to the language loop in `scripts/check-atspi.sh`
   (`for language in en tr`), so the accessibility check also proves that no
   control in the real interface is left named in English.

Nothing else changes: Settings > Language lists every directory, the system
locale picks the language automatically, and anything missing falls back to
English at run time.

## What the tests enforce

`crates/tg-i18n/tests/catalogs.rs` parses every catalog with `fluent-syntax`
and checks:

- every message parses, has a value, has no attributes, and is defined only
  once per language;
- every language has exactly the English messages, no more and no fewer;
- every message, and every variant of every selector in it, formats without
  errors and to something non-empty in every language, with numbers and text
  as sample arguments;
- no message contains an en dash or an em dash;
- every `t!` call in a `src` directory of a workspace crate names an English
  message and gives every variable that message reads in every language
  (tests, benches and examples are not scanned);
- every English message is used by some `t!` call, except `language-name`
  and `number-decimal-separator`, which `tg-i18n` reads itself.

`crates/tg-i18n/tests/wording.rs` checks sentences whose words depend on a
number: that one result, one selected message or one sent part is singular,
in English and in Turkish.

The unit tests in `crates/tg-i18n/src/lib.rs` cover language resolution,
English fallback, decimal separators, the absence of isolation marks, and
that every catalog is named by a bare language code.

## What is never translated

- **Data.** Names, chat titles, message text, usernames, TDLib's and the
  system's own error text, protocol values, identifiers and log lines stay
  exactly as they arrive. They go into sentences as variables. A message
  that takes such a reason says where it comes from in its comment
  (`summary-chats.ftl` explains the convention).
- **What the user types to fix something.** Library names, script paths and
  environment variable names in a message are variables, not words, so a
  translation cannot change them (`call-native-library-missing` takes
  `$library`, `$script` and `$variable`;
  `crates/tg-gtk/src/call_native.rs`).
- **Log messages.** They are English and never pass through `t!`.

## What must come from tg-summary

`tg-summary` is the single source of text that describes content, so what is
shown and what is spoken never diverge (`crates/tg-summary/src/lib.rs`, module
comment). Build these there, never in a widget:

- chat-list and message row narrations, previews and search-result labels;
- content summaries and details, durations and sizes;
- the conversation header's status;
- dates and times relative to now;
- every sentence that names a key the user can change. Those are built from
  the keymap in force (`crates/tg-summary/src/shortcuts.rs`), and a changeable
  key is never written into a catalog: it arrives as `$chord`
  (`shortcuts.ftl`, header comment).

Interface-only labels, such as button names and page titles, can be asked
for with `t!` directly in `tg-gtk`.

## Style guide for Turkish

These rules apply to every Turkish message; the examples are taken from the
Turkish catalogs.

- Polite address (*siz*): "Telefon numaranızı girin", "Lingram'ı yeniden
  başlatın".
- Sentence case for labels, as in English: "Klavye kısayolları". Proper names
  keep their capitals: "Kayıtlı Mesajlar".
- **No suffix on a variable.** Turkish case endings follow the word's vowels,
  which the catalog cannot know for a name. Write the sentence so the name
  stands alone: "{ $name } engellensin mi?", "{ $title } ile gizli sohbet
  başlatılsın mı?". Suffixes on fixed words are fine, with an apostrophe after
  proper names: "Lingram'ı", "Telegram'a".
- No plural after a number: "3 mesaj", "5 dakika".
- Numbers: decimal comma ("1,5 MB"), percent sign first ("%{ $percent }").
- Dates: day, month name, year ("15 Ekim 2026"). Times: "14:05", or on the
  12-hour clock "ÖS 2:05", the half of the day first.
- Key names: Ctrl, Alt, Shift, Enter, Tab, Esc, Page Up, Home, End and Delete
  stay as printed on the key; Space is "Boşluk"; the arrows are "Yukarı ok",
  "Aşağı ok", "Sol ok" and "Sağ ok". Where a key is spoken rather than shown,
  Control is "Kontrol", because a speech synthesiser spells "Ctrl" out
  (`shortcuts-modifier-control-spoken`).
- Keep the ellipsis character "…" and typographic quotes “ ”.

### Turkish terms

The table lists the agreed Turkish term for each recurring English term.

| English | Türkçe |
|---|---|
| chat / chats | sohbet / sohbetler |
| message | mesaj |
| Saved Messages | Kayıtlı Mesajlar |
| archive, archived chats | arşiv, arşivlenmiş sohbetler |
| contact | kişi |
| group, supergroup | grup, süper grup |
| channel | kanal |
| member / subscriber | üye / abone |
| administrator | yönetici |
| owner / creator / ownership | sahip / kurucu / sahiplik |
| bot | bot |
| secret chat | gizli sohbet |
| reply (verb / noun) | yanıtla / yanıt |
| forward / forwarded | ilet / iletildi |
| pin / unpin | sabitle / sabitlemeyi kaldır |
| mute / unmute (notifications) | sessize al / sesini aç |
| edit / edited | düzenle / düzenlendi |
| delete for everyone / for me | herkes için sil / benim için sil |
| draft | taslak |
| unread | okunmamış |
| seen / not seen (delivery) | görüldü / görülmedi |
| online / offline | çevrimiçi / çevrimdışı |
| last seen … | son görülme … |
| typing… | yazıyor… |
| photo, video, file | fotoğraf, video, dosya |
| voice message | sesli mesaj |
| video message (round) | görüntülü mesaj |
| sticker / sticker set | çıkartma / çıkartma paketi |
| GIF | GIF |
| music, audio file | müzik, ses dosyası |
| location / live location | konum / canlı konum |
| poll / quiz / poll option | anket / test / seçenek |
| story | hikâye |
| reaction | tepki |
| comments / discussion group | yorumlar / tartışma grubu |
| topic / forum / General | konu / forum / Genel |
| invite link | davet bağlantısı |
| link | bağlantı |
| username / bio / phone number | kullanıcı adı / biyografi / telefon numarası |
| block / unblock | engelle / engeli kaldır |
| report | şikâyet et |
| restrict / ban / remove member | kısıtla / yasakla / gruptan çıkar |
| permissions | izinler |
| administrator's custom title / member tag | özel unvan / etiket |
| slow mode | yavaş mod |
| recent actions | son işlemler |
| join / leave / request to join | katıl / ayrıl / katılma isteği gönder |
| settings | ayarlar |
| account / add account | hesap / hesap ekle |
| sign in / sign out | giriş yap / çıkış yap |
| verification code | doğrulama kodu |
| two-step verification / password | iki adımlı doğrulama / şifre |
| password store (keyring) | parola deposu |
| privacy and security | gizlilik ve güvenlik |
| notifications and sounds | bildirimler ve sesler |
| data and storage / cache | veri ve depolama / önbellek |
| devices / active sessions | cihazlar / etkin oturumlar |
| proxy | proxy |
| appearance / theme | görünüm / tema |
| keyboard shortcuts | klavye kısayolları |
| folder | klasör |
| auto-delete timer | otomatik silme zamanlayıcısı |
| encryption key | şifreleme anahtarı |
| call (noun / verb) | arama / ara |
| voice call / video call | sesli arama / görüntülü arama |
| answer / decline / hang up | cevapla / reddet / aramayı bitir |
| video chat (group call) | görüntülü sohbet |
| live stream | canlı yayın |
| raise hand | el kaldır |
| screen sharing | ekran paylaşımı |
| microphone / speaker / camera | mikrofon / hoparlör / kamera |
| attach | ekle |
| record (voice) | kaydet |
| search | ara |
| select / selection | seç / seçim |
| copy / copied | kopyala / kopyalandı |
| download / save | indir / kaydet |
| payment / card number / shipping | ödeme / kart numarası / teslimat |
| Today / Yesterday | Bugün / Dün |
