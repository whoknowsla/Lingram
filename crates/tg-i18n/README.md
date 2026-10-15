# tg-i18n — Lingram's wording, per language

Every sentence Lingram shows or speaks comes from a [Project Fluent](https://projectfluent.org/)
catalog here. English (`en`) is the default and the fallback; Turkish (`tr`)
is complete.

```
locales/
  en/   common.ftl  language.ftl  …one file per area of the interface
  tr/   the same files, translated
```

The catalogs are compiled into the binary (`build.rs` embeds every
`locales/<code>/*.ftl`), so nothing has to be installed beside it.

## Adding a language

1. Copy `locales/en` to `locales/<code>` (`<code>` is the ISO 639-1 code:
   `de`, `es`, `pt`).
2. Translate every message. `language-name` is the language's name in
   itself ("Deutsch"); `number-decimal-separator` is its decimal mark.
3. `cargo test -p tg-i18n` checks that every English message is translated
   and formats cleanly, and that no translation reads a variable the code
   does not pass.

Nothing else changes: Settings > Language lists every directory here, the
system locale picks the language automatically, and anything missing falls
back to English at run time.

## Using it from code

```rust
use tg_i18n::t;

t!("common-cancel")
t!("content-files", count = files.len())
t!("chats-forwarded-from", name = sender.as_str())
```

- **Identifiers are literals.** The tests find every `t!("…")` in the
  workspace and check it against every language; an identifier built at
  run time would escape them.
- **Each file owns a prefix** (`settings-…` in `settings.ftl`). A message
  is defined once in a language.
- **Whole sentences, never fragments.** Word order differs between
  languages; `format!("{} {}", t!("a"), t!("b"))` freezes the English one.
  Give the catalog the whole sentence with variables. Joining complete,
  self-contained items (a list, the parts of a message row's narration) with
  a separator is fine.
- **Plurals belong to the catalog**, with each variant on its own line
  (Fluent does not accept them on one line):

  ```
  content-files = { $count ->
      [one] one file
     *[other] { $count } files
  }
  ```
  Pass numbers as numbers (`count = n`), never pre-formatted text, so the
  selector can choose.
- **Decimals** are formatted with `tg_i18n::decimal(value, digits)` and
  passed as text: "1.5" in English, "1,5" in Turkish.
- **Never transform translated text**: no `to_lowercase`, `to_uppercase`,
  capitalising, or byte-slicing (`&name[..3]`). Turkish `I`/`İ` do not case
  like English, and a slice can cut a character in two. Write the other form
  as its own message.
- **Data is never translated.** Names, chat titles, message text,
  usernames, TDLib's own error text, protocol values, identifiers and log
  lines stay as they are. They go into sentences as variables.
- **Accessible names are wording too**: labels, descriptions and
  announcements are translated like visible text. A label never repeats
  the role ("button", "check box") — the screen reader says that, in the
  user's language.

## Style for Turkish (`tr`)

- Polite address (*siz*): "Telefon numaranızı girin", "Lingram'ı yeniden
  başlatın".
- Sentence case for labels, as in English: "Klavye kısayolları".
  Proper names keep their capitals: "Kayıtlı Mesajlar".
- **No suffix on a variable.** Turkish case endings follow the word's
  vowels, which the catalog cannot know for a name. Write the sentence so
  the name stands alone: "{ $name } adlı kişiyi engelle", "Gönderen:
  { $name }", "{ $name } ile gizli sohbet". Suffixes on fixed words are
  fine, with an apostrophe after proper names: "Lingram'ı", "Telegram'a".
- No plural after a number: "3 mesaj", "5 dakika".
- Numbers: decimal comma ("1,5 MB"), percent sign first ("%50").
- Dates: "15 Ekim 2026", 24-hour clock "14:05".
- Key names: Ctrl, Alt, Shift, Enter, Tab, Esc, Page Up, Home, End, Delete
  stay as printed on the key; Space is "Boşluk"; arrows are "Yukarı ok",
  "Aşağı ok", "Sol ok", "Sağ ok". Where a key is *spoken* rather than
  shown, Control is "Kontrol": a speech synthesizer spells "Ctrl" out.
- Keep "…" and typographic quotes “ ”.

### Terms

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
