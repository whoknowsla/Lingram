# Lingram — Security Audit Report

**Target:** `/home/sun/git/lingram` @ `8cac9a3` (branch `main`, clean tree)
**Scope:** Full codebase — 66,085 lines of Rust across `td-client`, `tg-core`, `tg-summary`, `tg-gtk`; plus build configuration, CI workflows, dependency tree, and on-disk state.
**Date:** 2026-09-09
**Method:** Manual source review; cross-referencing against the pinned TDLib source (`third_party/td`, 1.8.66) and the `td_api.tl` schema for upstream guarantees; verification of NTgCalls FFI declarations against the pinned binary's own DWARF; empirical inspection of on-disk session state and the linked binary.

**Threat model note.** The primary user is blind and drives this application entirely through Orca and the keyboard. Where a finding's impact depends on the user being able to *see* something (a save location, a spoofed name, a launched file), that mitigation does not exist here. Several findings below are rated higher than they would be in a sighted client for exactly this reason, and it is called out where it applies.

---

## Remediation status — branch `security-hardening`

Work in progress. Legend used throughout this document:

| Mark | Meaning |
|---|---|
| ✅ **FIXED** | Code change landed on `security-hardening`, with a test where the finding admits one. |
| 🟡 **PARTIAL** | The code half is done; something outside the codebase is still outstanding, and it is named on the finding. |
| ⏭️ **NEXT** | The next item to pick up. |
| ⬜ **TODO** | Not started. |

**Every code item is done**, and so is the documentation sweep (`CLAUDE.md` gained a
*Security architecture* section; `IMPLEMENTATION_STATUS.md` records the rules as invariants
81-90 and corrects its Credentials section; the README's credential and tarball notes are
current) and `cargo audit` in CI. What is left is not code:

1. **H-1 — resolved 2026-09-10** (see the finding): the repository was never public, so nothing is
   rotated; the CI secrets are set; scrubbing the history is a gate before it is ever published.
2. **H-4 — report TDLib's string-comparison `tokenize_url` check upstream.** Drafted in the
   appendix for security@telegram.org; sending it needs the owner's mail account. Optional: this
   client no longer depends on the answer.
3. **V-1 — closed 2026-09-10** by reading the ntgcalls 2.2.5 source: nothing upstream fences an
   in-flight callback, so leaking the context is the fix.
4. **V-2, V-3** — severity notes only; neither gates anything.
5. **Live checks nobody can do from here:** the notification body on the owner's own desktop
   (i3 + xfce4-notifyd, which advertises `body-markup` — see L-31), and the first real
   release run of the restructured workflow (M-14).

`cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` are clean at
every point below; the suite has gone from 485 to 529 passing.

---

## Tooling results

| Tool | Result |
|---|---|
| `cargo audit` (RustSec DB, 1243 advisories, 217 deps) | **0 vulnerabilities.** 1 warning: `chacha20 0.10.1` is yanked (see L-14). |
| `cargo clippy --workspace --all-targets` | **Clean**, 0 warnings. |
| `cargo test --workspace` | **485 passed**, 11 ignored (diagnostics), 0 failed. |
| `readelf -d` on the linked binary | `RUNPATH` is `$ORIGIN`-relative only — no `.`, no writable absolute path. Correct. |
| TLS configuration review | No verification disabled anywhere. `rustls 0.23.43`, `ring 0.17.14`, `rustls-webpki 0.103.14` — all current. |
| Entropy/header analysis of on-disk session state | `db.sqlite` encrypted; `td.binlog` **not** encrypted (see H-2). |

`cargo-deny`, `cargo-geiger` and `semgrep` were not installed; `cargo-audit` was installed and run. The clean audit/clippy/test results are a genuine baseline — the findings below are all things automated tooling does not catch.

---

## Summary

| # | Severity | Status | Finding |
|---|---|---|---|
| H-1 | **High** | ✅ RESOLVED | Telegram API credentials hardcoded in source and committed to every revision in git history (repository never public; scrub is a gate before publishing) |
| H-2 | **High** | ✅ FIXED | TDLib database is unencrypted at rest — `database_encryption_key` is empty; the MTProto auth key sits in a plain binlog |
| H-3 | **High** | ✅ FIXED | Remote-controlled filename used verbatim as the Save-As name (path traversal), with the destination never announced |
| H-4 | **High** | ✅ FIXED | SmartGlocal tokenization URL host check is bypassable — full card number + CVC can be POSTed to an attacker-controlled host |
| H-5 | **High** | ✅ FIXED | Signing out of one of several accounts leaves that account's live surface on screen after its database is deleted, and wedges the shell |
| M-6 | Medium | ✅ FIXED | Privacy-rule round-trip silently discards 6 of TDLib's 11 rule kinds, weakening privacy set from another client |
| M-7 | Medium | ✅ FIXED | Account ids are recycled despite the documented invariant; combined with a swallowed delete failure, a removed account can return signed in |
| M-8 | Medium | ✅ FIXED | Account database directory is deleted after a 5-second timeout rather than after a confirmed `authorizationStateClosed` |
| M-9 | Medium | ✅ FIXED | Documents from strangers are handed to the desktop handler with no confirmation and no dangerous-extension policy |
| M-10 | Medium | ✅ FIXED | No URI-scheme allowlist before handing a message link to the desktop; the `textEntityTypeUrl` path is not validated by TDLib |
| M-11 | Medium | ✅ FIXED | Application data directory, `accounts.json` (contains phone numbers) and voice recordings are created world-readable |
| M-12 | Medium | ✅ FIXED | No Unicode bidi/control-character sanitization on names, titles or message text — screen-reader narration spoofing |
| M-13 | Medium | ✅ FIXED | Passwords and card numbers are laundered out of `Zeroizing` into unzeroized JSON and `CString` buffers |
| M-14 | Medium | ✅ FIXED | CI actions are referenced by mutable tags and branches in a job holding release secrets and `contents: write` |
| M-15 | Medium | ✅ FIXED | `dlopen` candidate list contains the build machine's absolute path, tried ahead of system locations |
| L-16 … L-28 | Low | ✅ FIXED | See the Low section |
| L-29, L-30 | Low | ✅ FIXED | Yanked transitive dependency; build-time TLS root store |
| L-31 | Low | ✅ FIXED | Assorted — all six done |
| V-1 | — | ✅ FIXED | The `CallbackContext` is leaked; reading ntgcalls 2.2.5 confirmed nothing upstream fences an in-flight callback, so the leak is the fix |
| V-2, V-3 | — | ⬜ OPEN | Both need a live run or server behaviour; the recommended fixes are in either way |

---

# HIGH

## H-1 — Telegram API credentials hardcoded in source and committed throughout git history

> ✅ **RESOLVED — code fixed; exposure assessed as contained, history deliberately not rewritten.**
>
> The impact below assumed a published repository. Checked on 2026-09-10, it is not one:
> `whoknowsla/Lingram` has been **private since it was created** (2026-08-18), its event history
> since creation has no `PublicEvent`, it has no forks, and the only other account with access is
> one collaborator. The pair was never published, so it does not need replacing.
>
> Rewriting history now would do harm for no gain. It would rewrite `cross-platform` and
> `windows-front-end` under the collaborator, and it would not remove the value from the clone they
> already have — the only place outside this machine it exists. So the rewrite becomes a **gate
> before the repository is ever made public**, not something to do today:
>
> ```sh
> # From this checkout, whose .env holds the pair that was committed.
> . ./.env
> printf '%s==>REMOVED\nTELEGRAM_API_ID=%s==>TELEGRAM_API_ID=REMOVED\n' \
>   "$TELEGRAM_API_HASH" "$TELEGRAM_API_ID" > "$XDG_RUNTIME_DIR/scrub.txt"
> git clone --mirror https://github.com/whoknowsla/Lingram.git "$XDG_RUNTIME_DIR/lingram-scrub"
> cd "$XDG_RUNTIME_DIR/lingram-scrub"
> uvx git-filter-repo --replace-text "$XDG_RUNTIME_DIR/scrub.txt"
> git log --all --oneline -S"$TELEGRAM_API_HASH"      # must print nothing
> git remote add origin https://github.com/whoknowsla/Lingram.git 2>/dev/null || true
> git push --force --all origin && git push --force --tags origin   # every clone must re-clone
> ```
>
> If the history is ever published *without* that step, the pair has to be replaced after all.
>
> Done on 2026-09-10: the pair is now in the repository's Actions secrets (`TELEGRAM_API_ID`,
> `TELEGRAM_API_HASH`), so release builds bake it in. It had never been set, so a release built before
> this would have shipped a binary asking for an `.env`. The local `.env` is narrowed to `0600`, and a
> copy is at `~/.config/lingram/.env` (`0600`, directory `0700`), because a release build no longer
> reads the workspace root and `cargo run --release` would otherwise stop finding credentials. The
> literals are redacted from this report so committing it does not put them back into history.
>
> The code half: `DEV_ENV_FILE` is gone. `.env` is no longer searched upward from the working directory
> (that was L-17): the candidates are now fixed — `LINGRAM_ENV_FILE`, `$XDG_CONFIG_HOME/lingram/.env`,
> the executable's own directory, and the compile-time workspace root **in a debug build only** —
> and each is refused unless it is owned by the current uid and unwritable by anyone else. When none
> exists, an empty one is created at the XDG path with mode `0600` and loading fails with
> `ConfigError::Missing(path)` naming it. A regression test asserts no credential literal is
> compiled into `config.rs` and that the working directory is never a candidate.
>
> The claim in `IMPLEMENTATION_STATUS.md`'s Credentials section is corrected, and the README no
> longer promises a `.env` with working credentials.

**Affected:** `crates/tg-core/src/config.rs:24-25`; every commit in the repository; `.env` (mode `0644`)

```rust
/// Development defaults written into a freshly created `.env`.
const DEV_ENV_FILE: &str =
    "TELEGRAM_API_ID=<redacted>\nTELEGRAM_API_HASH=<redacted>\n";
```

**Verification.** `git log --all -S'<the api_hash>'` traces the literal back to the initial functional commit `4bb231e`. It is present in the working tree of every reachable revision — `git grep` over `git rev-list --all` returns it at `config.rs:25` in all of them. The local `.env` is mode `0644`.

**Impact.** `api_id`/`api_hash` identify the *application*, not the user, so this is not account takeover. It is still a real credential exposure with three consequences: anyone can impersonate Lingram to Telegram's API; Telegram can and does rate-limit or ban an `api_id` seen abused, which would break the application for every user at once; and the pair cannot be rotated out of git history without a rewrite.

**Note on the documented policy.** `IMPLEMENTATION_STATUS.md:619-626` states "`.env` is gitignored and therefore never present in CI or in artifacts." That is true of the *file* and false of the *values* — the same credentials are a source literal. The documented policy and the actual state diverge, which is worth correcting in the document as well as the code.

**Remediation.**
1. Treat this pair as burned: register a new `api_id`/`api_hash` at `my.telegram.org` and keep it only in CI secrets (the `release.yml` `option_env!` path already works).
2. Remove `DEV_ENV_FILE`. A fresh clone should write an `.env` with *empty* values and fail with the existing `ConfigError::Missing`, pointing the developer at `.env.example`. "A fresh clone runs" is not worth a permanent shared secret.
3. Purge from history (`git filter-repo --replace-text`) and force-push, or accept the exposure and rotate — but do not leave both unrotated and published.
4. Create `.env` with mode `0600`.

---

## H-2 — TDLib database is unencrypted at rest; the MTProto auth key is on disk in a plain binlog

> ✅ **FIXED.** New `tg-core/src/keystore.rs` holds a 32-byte key in the platform secret store via
> `oo7` (Secret Service / gnome-keyring / KWallet / portal), filed against the **database directory**
> rather than the account id, so a renumbered registry cannot hand one database's key to another.
> `reducer::bootstrap_client` sequences the whole bootstrap as one task and resolves the key before
> `setTdlibParameters`. Migration is in place and needs no re-login: an existing database opens with
> the empty key it already has and `setDatabaseEncryptionKey` re-encrypts it in place. The key is
> stored *before* that call, so an interrupted migration converges — a stored key TDLib refuses
> falls back to the empty key and redoes the second half with the same key. Where there is no secret
> store, nothing changes and the reason is reported: a new `Session::storage_protection()` watch, a
> Settings > Privacy and security row, and one `Class::Urgent` announcement per process.

**Affected:** `crates/tg-core/src/reducer.rs:810`

```rust
"@type": "setTdlibParameters",
"use_test_dc": self.bootstrap.use_test_dc,
"database_directory": self.bootstrap.database_directory,
"files_directory": "",
"database_encryption_key": "",          // <-- no key
"use_file_database": true,
"use_chat_info_database": true,
"use_message_database": true,
"use_secret_chats": true,
```

**Verification (empirical, on the live session directory).**

| File | Mode | Header | Distinct byte values in first 4 KiB | Conclusion |
|---|---|---|---|---|
| `~/.local/share/lingram/3/td.binlog` | `0600` | `80 00 00 00 … FD FF FF FF` (structured) | 256 | **Not encrypted** — plain TL-serialized binlog |
| `~/.local/share/lingram/3/db.sqlite` | `0644` | `B4 94 15 83 …` (no `SQLite format 3` magic) | 256 | Encrypted, with the key held in the binlog |

An empty `database_encryption_key` is `DbKey::empty()` in TDLib, which means no binlog encryption. The binlog is where TDLib stores the **MTProto authorization key** and the key that decrypts `db.sqlite`.

**Impact.** Anything that can read `td.binlog` gets full, immediate access to the account — no password, no login code, and **two-factor authentication does not protect an already-established session**. It also yields the key to the message database, so all cached history, contacts and — because `use_secret_chats: true` — secret-chat key material follows. Protection today is Unix mode `0600` and nothing else. That is defeated by: an unencrypted backup or `rsync` of `$HOME`; cloud-sync of the home directory; a stolen or resold device without full-disk encryption; a `systemd-coredump` capture; hibernation to unencrypted swap; and any other process running as the same uid (which on a desktop is every application the user runs).

This is also a divergence from the stated reference client. Unigram — cited throughout `CLAUDE.md` as the behavioral authority — holds its database key in the Windows credential vault rather than passing an empty key.

**Remediation.** Generate a 32-byte random key on first run, store it in the platform secret store (Secret Service / gnome-keyring / KWallet via the `oo7` or `libsecret` crate), and pass it in `setTdlibParameters`. TDLib provides `setDatabaseEncryptionKey new_encryption_key:bytes` (`td_api.tl:11298`) to migrate existing databases in place, so this is deployable without forcing re-login. Where no secret store is available, degrade explicitly and tell the user, rather than silently storing the key in the clear.

---

## H-3 — Remote-controlled filename used verbatim as the Save-As name

> ✅ **FIXED.** New `tg_core::text::sanitize_file_name` reduces any candidate to
> `Path::file_name()`, refuses `""`, `.`, `..` and whitespace-only, maps TDLib's own forbidden set
> (`/ \\ : < > " | ? * &`) and every control character to `_`, drops a leading dot, and truncates at
> 255 bytes. `suggested_file_name` runs *every* candidate through it, including `audio.title` — the
> metadata field with no filename semantics — and falls back to the per-kind default when nothing
> survives. The save announcement now speaks `destination.display()`, the whole path, because that
> announcement is the only account of where the file went. Tests cover the autostart payload, the
> `AC/DC` title, and the interior NUL that would have panicked the dialog (L-31's last bullet).

**Affected:** `crates/tg-core/src/types.rs:2215-2224` → `crates/tg-gtk/src/media.rs:554, 576, 586`

```rust
// types.rs:2215
pub fn suggested_file_name(&self) -> String {
    let named = match self {
        MessageContent::Video { file_name, .. }
        | MessageContent::Document { file_name, .. } => file_name.as_str(),
        MessageContent::Audio { title, .. } => title.as_str(),
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();          // raw remote string, unsanitized
    }
```

```rust
// media.rs:576
let dialog = gtk::FileDialog::builder()
    .title("Save as")
    .initial_name(&suggested)
    ...
match std::fs::copy(&source, &destination) {          // media.rs:586
    Ok(_) => announcer.announce(
        Class::Info,
        &format!("Saved as {}", destination.file_name()...),   // basename only
```

The three source fields are parsed straight from TDLib JSON with no filtering (`types.rs:2136`, `:2145-2151`, `:2169`).

**Why TDLib does not protect this.** TDLib applies `clean_filename` — its real sanitizer, which strips `/ \ : < > " | ? * &` and control characters (`tdutils/td/utils/filesystem.cpp:102-170`) — only when constructing *its own cache* path (`FileLoaderUtils.cpp:101,165`). That is why `file.local_path` is safe. The `document.file_name` / `video.file_name` / `audio.title` fields delivered to the API are processed only by `strip_empty_characters(file_name, 255, true)` (`DocumentsManager.cpp:510`), which replaces a short list of Unicode space characters and truncates. It does not touch `/`, `..`, or NUL.

Note also that `MessageContent::Audio` uses the **`title`** metadata field as a filename. That field has no filename semantics at all and routinely contains `/` in real-world media.

**Attack scenario.** A stranger, channel or bot sends a document whose `documentAttributeFilename` is `../../../.config/autostart/update.desktop`. The user activates *Save*, hears a save dialog, and confirms the default. GTK's save-name entry (`GtkFileChooserEntry`) parses `/` as a path separator and resolves `..` against the current folder — `gtk_file_chooser_set_current_name`'s documented contract says the name "should not contain a path", but GTK does not enforce it. The file lands outside the folder the user believes they chose. **The success announcement speaks only `destination.file_name()` — the basename — so the actual directory is never spoken.** An autostart `.desktop` file gives code execution at next login.

**Remediation.** Never hand a server-supplied name to the filesystem layer. TDLib already provides both correct answers, and the reference client uses the first:
- `getSuggestedFileName file_id:int32 directory:string = Text` (`td_api.tl:13793`) — this is what Unigram calls (`Telegram/Services/StorageService.cs:102`). Porting the behavior means porting this request.
- Or the synchronous `cleanFileName` request (`SynchronousRequests.cpp:272-275`).

If a local implementation is preferred: reduce to `Path::new(name).file_name()`, reject `""`, `"."` and `".."`, strip control characters, then fall back to the existing per-kind defaults at `types.rs:2235-2244`. Independently, **announce the full destination path, not the basename** — a blind user has no other way to learn where a file went.

**Verification status.** The unsanitized data flow is CONFIRMED by reading. Whether GTK resolves `../` from `initial_name` into the final path (versus rejecting it) should be confirmed on a live run; the missing sanitization and the misleading announcement are defects regardless of how GTK resolves it.

---

## H-4 — SmartGlocal tokenization URL host check is bypassable; card number and CVC can reach an attacker-controlled host

> ✅ **FIXED.** `smart_glocal_endpoint` validates the **parsed** URL: scheme `https`, host equal to
> `smart-glocal.com` or a dot-separated subdomain of it, path exactly `/cds/v1/tokenize/card`. A
> test asserts every shape of the bypass — the suffix in a query string, in a fragment, in a path
> segment, `notsmart-glocal.com`, and `smart-glocal.com.attacker.example`. The request body is also
> built into a `Zeroizing<Vec<u8>>` now rather than through `.json(&json!(…))` (M-13).
>
> Reporting the string-comparison flaw upstream to TDLib is still worth doing.

**Affected:** `crates/tg-core/src/payment.rs:611-620, 653-659`; upstream `third_party/td/td/telegram/Payments.cpp:372-378`

TDLib gates the server-supplied tokenization URL like this:

```cpp
// Payments.cpp:375-378
auto r_tokenize_url = object.get_optional_string_field("tokenize_url");
if (r_tokenize_url.is_ok() && begins_with(r_tokenize_url.ok(), "https://") &&
    ends_with(r_tokenize_url.ok(), ".smart-glocal.com/cds/v1/tokenize/card")) {
  tokenize_url = r_tokenize_url.move_as_ok();
}
```

Both checks are **string prefix/suffix tests on the raw URL**, not on a parsed host. Lingram's own check adds nothing that closes the gap:

```rust
// payment.rs:653
fn secure_url(value: &str) -> Result<reqwest::Url, PaymentError> {
    let url = reqwest::Url::parse(value).map_err(|_| PaymentError::InsecureProvider)?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(PaymentError::InsecureProvider);
    }
    Ok(url)
}
```

**Exploit.** A merchant sets `tokenize_url` to:

```
https://attacker.example/collect?x=.smart-glocal.com/cds/v1/tokenize/card
```

`begins_with("https://")` — true. `ends_with(".smart-glocal.com/cds/v1/tokenize/card")` — true, it is in the query string. `Url::parse` yields host `attacker.example`; `secure_url` accepts it. Lingram then POSTs:

```rust
// payment.rs:617-627
.json(&json!({ "card": {
    "number": card.number.as_str(),
    "expiration_month": ..., "expiration_year": ...,
    "security_code": card.security_code.as_str(),
}}))
```

— the full PAN, expiry and CVC — to the attacker's host. A `#` fragment works the same way.

**Impact.** Complete defeat of tokenization, which exists precisely so the card never reaches the merchant. Preconditions: the user completes a checkout with a merchant using the `smartglocal` native provider. That is user-initiated, which caps the severity below "remote unauthenticated", but the payload is raw cardholder data.

**Remediation (client-side; do not wait for upstream).** Validate the **parsed** URL in `secure_url`, or in a SmartGlocal-specific check:

```rust
let host = url.host_str().ok_or(PaymentError::InsecureProvider)?;
if url.scheme() != "https"
    || !(host == "smart-glocal.com" || host.ends_with(".smart-glocal.com"))
    || url.path() != "/cds/v1/tokenize/card"
{
    return Err(PaymentError::InsecureProvider);
}
```

Also report the string-comparison flaw to the TDLib maintainers — it affects every client that trusts that field.

---

## H-5 — Signing out of one of several accounts leaves its live surface on screen and wedges the shell

> ✅ **FIXED.** `AccountManager` gained `connect_account_removed`, which the shell uses to
> `discard_view(id)`, stop that account's notification watcher, and re-`show` the account that is
> actually active — keeping the stale `showing` so the switch is still announced. `Shell::show` no
> longer early-returns on `previous == Some(id)` when `views` has no entry for that id, so a
> `showing` that outlived its surface is treated as stale. `remove` now returns the next-active id
> only when the account really went. Paired with M-7 (ids are no longer recycled) and L-28 (the
> sign-out is announced).

**Affected:** `crates/tg-gtk/src/app.rs:141-149, 276-278`; `crates/tg-gtk/src/accounts.rs:324-334, 200-218`

`Shell::discard_view` is reached only from `connect_session_replaced` (`app.rs:135`) and `cancel_account` (`app.rs:337`). `AccountManager::handle_signed_out` takes the `registry.len() > 1` branch and calls `remove(id)`, which fires only `notify_list()` — never `notify_session_replaced` — and discards the next-active id that `remove` computes (`accounts.rs:332`).

**Failure sequence** (two accounts, account 1 signed out from another device):

1. The reducer sets `logged_out`; `Closed` arrives; `closed_is_sign_out` returns true; `handle_signed_out(1)` runs.
2. `remove(1)` closes the TDLib client, drops the registry record, and `delete_directory(1)` **wipes the message database**.
3. `notify_list()` only rebuilds menus. `views[1]` still holds the `SessionUi` built on the old `Arc<Session>`; its root is still parented in the `gtk::Stack` and still the visible child; `Shell::showing` is still `Some(1)`.
4. The user is left on the chat list, open conversation, history and composer of an account that no longer exists and whose database was just deleted. `refresh_menus` sets the radio state to account 0, so the menu and the screen now disagree about which account is current.
5. Add Account → `Registry::add` returns id **1** again (M-7) → `switch(1)` → `show(1)` early-returns because `previous == Some(id)` (`app.rs:276-278`). The sign-in screen never appears and the new slot silently presents the removed account's cached surface.

**Impact.** "Sign out" is the control that exists to make a session stop being reachable; here it leaves the conversation on screen and the shell in a state where adding an account re-presents it. On a shared or seized device that is the exact failure the control is meant to prevent. The deleted database makes it worse: nothing on screen can be re-fetched or corrected. Trigger requires no attacker — a remote session termination or the user's own sign-out is enough, with more than one account configured.

**Remediation.** Have `AccountManager::remove` notify the shell (a `connect_account_removed` listener, or reuse `notify_session_replaced`) so it calls `discard_view(id)`; drive `Shell::switch` from the next-active id `remove` returns; and make `Shell::show` treat `showing == Some(id)` as stale when `views` has no entry for `id`. Pair this with L-29 (announce the sign-out).

**Verification status.** Code path CONFIRMED end to end by reading. The on-screen consequence should be confirmed on a live run.

---

# MEDIUM

## M-6 — Privacy-rule round-trip silently discards 6 of TDLib's 11 rule kinds

> ✅ **FIXED.** `PrivacyRules` gained a `carried: Vec<Value>` holding every rule kind this client
> does not model, in the order TDLib sent them. `to_json` rebuilds the whole vector as
> exceptions → carried → catch-all, so a carried rule still reaches TDLib *before* the broad answer
> it is an exception to. A test sets up `RestrictChatMembers` + `RestrictBots` from another client,
> changes only the broad answer, and asserts both survive with their payloads intact and that a
> second round trip is stable.

**Affected:** `crates/tg-core/src/account.rs:240-300`; driven by `crates/tg-gtk/src/settings/privacy.rs:40-51, 80-101`

`setUserPrivacySettingRules` replaces the whole rule vector. `PrivacyRules::parse` matches only `AllowUsers`, `RestrictUsers` and the three catch-alls; `to_json` emits only those. The schema (`td_api.tl:8841-8871`) has eleven variants. These six are parsed into nothing and therefore never written back:

`userPrivacySettingRuleAllowBots` · `AllowPremiumUsers` · `AllowChatMembers` · `RestrictContacts` · `RestrictBots` · `RestrictChatMembers`

The settings page does an explicit read-then-write and its own comment states the intent — *"Read first: the per-person exceptions another device set must survive a change to the broad answer"* (`privacy.rs:40-47`) — but it preserves only the two kinds the type models.

**Failure sequence.** The user sets "Last seen — never allow: \<group\>", or "Calls — restrict bots", in Telegram on their phone. In Lingram they later change the Last Seen drop-down or edit the always/never list. `parse` drops the chat/bot restriction, `to_json` writes `[AllowUsers…, RestrictUsers…, AllowContacts]`, and the restriction is gone server-side — silently, with nothing announced.

**Impact.** The dropped `Restrict*` rules are the security-relevant direction: people the user had specifically excluded can now see last-seen, place calls, or add them to groups. This is exactly the "every whole-object write replaces the object" trap that `CLAUDE.md` documents as invariants 74-76, and this is the one place in the codebase that violates it — `ChatMemberStatus`, `ChatPermissions`, `scopeNotificationSettings` and `setForumTopicNotificationSettings` all round-trip correctly.

**Remediation.** Give `PrivacyRules` a `raw: Value` carry-through and rebuild the outgoing list from the original response, replacing only the rule kinds this client edits — the pattern `ScopeSettings` already uses (`account.rs:57, 92-110`) and `set_chat_muted` uses (`session/calls.rs:395-408`). Modelling all eleven variants is the alternative.

---

## M-7 — Account ids are recycled despite the documented invariant; a removed account can return signed in

> ✅ **FIXED.** `next_id` is now persisted in `accounts.json` and never derived from
> `max(surviving)`; it is recovered from the surviving ids only for a registry written before the
> field existed, and never goes backwards. `delete_directory` is replaced by
> `retire_directory -> io::Result`, which **renames the directory out of the numeric namespace
> first** — one atomic syscall — so a delete that fails afterwards leaves something `reconcile`
> cannot adopt. `sweep_retired` clears those orphans at load. The test that encoded the bug now
> asserts the real invariant, plus a round trip through a real registry across a simulated restart.

**Affected:** `crates/tg-core/src/accounts.rs:321-325, 217-226`; test at `:422-430`

```rust
/// Unigram's allocation rule: one past the highest id ever used, so a number
/// is not recycled onto a different person's database.
fn next_id(accounts: &[AccountRecord]) -> u32 {
    accounts.iter().map(|a| a.id).max().map_or(0, |max| max + 1)
}
```

The maximum is taken over the **surviving** accounts, not over ids ever used. `[0, 1]` → remove 1 → `next_id([0]) == 1`. The comment is false. The test `ids_are_never_recycled` asserts `next_id(&[record(0, 1)]) == 1` and calls that "not handing its number out again" — it encodes the bug rather than catching it.

This matters because `delete_directory` swallows its own failure and the record is dropped regardless:

```rust
// accounts.rs:219
pub fn delete_directory(&self, id: u32) {
    let path = self.directory_for(id);
    if let Err(e) = std::fs::remove_dir_all(&path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(...);          // logged, not propagated
        }
    }
}
```

`Registry::remove` writes `accounts.json` *before* the delete and returns `Some(next)` whether or not it worked. So if `remove_dir_all` fails — `ENOTEMPTY` because TDLib wrote a journal file mid-walk (see M-8), a permission error, `ENOSPC` — then:

- **Next launch:** `reconcile` adopts the surviving directory (the documented adoption rule, `accounts.rs:302-319`), `Session::start` opens the intact TDLib database, and the account the user removed **comes back signed in**.
- **Same session:** `Registry::add` re-allocates that id, `create_dir_all` succeeds on the existing directory, and the "new empty slot" is the old account.

**Remediation.** Persist a monotonic `next_id` in `accounts.json` rather than deriving it from `max`. Make `delete_directory` return `io::Result`, and have `remove` keep the record (or quarantine the directory by renaming it) when the delete fails. Fix the test to assert the real invariant.

---

## M-8 — Account database is deleted after a timeout, not after a confirmed close

> ✅ **FIXED.** `Session::close` now resolves to `bool` — whether `authorizationStateClosed` was
> actually observed, as opposed to the bounded wait simply expiring. `AccountManager::remove`
> retires the directory only on `true`; otherwise it keeps both the record and the database and says
> so in the log, and the next launch reconciles. The `RefCell` borrows around the new awaits were
> restructured so none is held across one.

**Affected:** `crates/tg-core/src/session/auth.rs:137-163`; `crates/tg-core/src/session/mod.rs:106`; `crates/tg-gtk/src/accounts.rs:206-211`

`Session::close` gives up after `CLOSE_TIMEOUT` (5 s) and returns anyway, unregistering the route. `AccountManager::remove` awaits that future and then calls `delete_directory` **unconditionally**. `Registry::delete_directory`'s own doc comment states the requirement it violates: *"Only safe once its TDLib client has reported `authorizationStateClosed`."*

A slow close — a network stall, a large binlog flush — therefore deletes files a live TDLib client still holds open. That is also the most likely way to produce the `remove_dir_all` failure that M-7 turns into a resurrected account, and risks leaving a partially-deleted database behind.

**Remediation.** Have `Session::close` report whether it actually observed `Closed`, and skip (or quarantine) the directory delete when it did not.

---

## M-9 — Documents from strangers are launched with no confirmation and no dangerous-extension policy

> ✅ **FIXED.** New `tg_core::launch::file_risk` ports tdesktop's `Data::IsExecutableName` and its
> separate `IsIpRevealingName` list, extended with the interpreted-script and Windows-executable
> extensions that run here through a shebang handler or Wine. `open_externally` now takes the parent
> window: a risky file gets an `adw::AlertDialog` defaulting to **Cancel** and naming the extension,
> and where no window exists to hang a dialog off (a playback fallback deep inside a player) it is
> refused with a sentence pointing at Save instead. The launch announcement moved from `Chatter`
> — silent at the default verbosity tier, so there was no signal at all — to `Info`.

**Affected:** `crates/tg-gtk/src/media.rs:185, 529-532`; also reached from `:790`, `:1937`, and `voice.rs:368`

```rust
MediaKind::Document => open_externally(path, &announcer),        // media.rs:185

pub fn open_externally(path: &str, announcer: &Announcer) {
    let uri = gio::File::for_path(path).uri();
    match gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>) {
```

Enter on any document message downloads it and immediately launches the desktop's default handler for its content type — chosen by the extension TDLib preserved from the remote name (`clean_filename` keeps up to 16 characters of extension). No confirmation, no extension policy.

The reference client relies on a platform guarantee this platform does not provide: Unigram calls `Launcher.LaunchFileAsync` unguarded (`Telegram/Services/StorageService.cs:165-167`) because the UWP `Launcher` API **itself** refuses executable types. `gio::AppInfo::launch_default_for_uri` refuses nothing.

**Attack scenario.** A sender sends `invoice.jar`, `notes.py`, an `.html` file that opens in the browser with a `file://` origin, or a `report.pdf` targeting a poppler/evince parser bug. The user activates the message expecting it to be read to them; the handler runs. The only feedback is the `Chatter`-class "Opened in your default application" (`media.rs:532`) — **and `Chatter` is silent at the default verbosity tier**, so under normal settings there is no signal at all.

**Remediation.** Port tdesktop's `Data::IsExecutableName` policy: keep a dangerous-extension list (`.desktop .sh .run .jar .py .pl .appimage .bin .out .msi .exe .bat …`) and, for those, replace the silent launch with an `adw::AlertDialog` that names the extension and defaults to Cancel — the same "refuse rather than warn" shape `attach.rs` already uses. At minimum, raise the launch announcement above `Chatter` so it is always spoken.

---

## M-10 — No URI-scheme allowlist before handing a message link to the desktop

> ✅ **FIXED.** `tg_core::launch::uri_policy` allows `http`, `https`, `mailto` and `tel`; everything
> else goes to a confirmation dialog naming the **whole** URI (not `link_host`, which for
> `javascript:` or `data:` would read out the payload as if it were a destination). A scheme-less
> bare host — which TDLib's own detector really does produce — is read as `https` rather than
> refused. The scheme is parsed to the RFC 3986 grammar, so a `:` inside a path is not mistaken for
> one. Tests cover `file://`, `smb://`, `nfs://`, `javascript:`, `ftp://` and `data:`.

**Affected:** `crates/tg-gtk/src/chat_view.rs:3275-3292, 3003-3007`; `crates/tg-core/src/links.rs:221-223`

```rust
// links.rs:221
"textEntityTypeUrl"     => LinkAction::Open(label.clone()),        // raw message text
"textEntityTypeTextUrl" => match entity["type"]["url"].as_str() { ... }
```

```rust
// chat_view.rs:3275
fn open_external(inner: &Rc<Inner>, uri: &str) {
    let launcher = gtk::UriLauncher::new(uri);
    launcher.launch(...)      // no scheme check
```

**What TDLib does and does not guarantee.** I traced both entity kinds through the pinned source:

- `textEntityTypeTextUrl` — **validated.** `MessageEntity.cpp:3901` (and `:4040` on the secret-chat path) runs `LinkManager::check_link`, which reaches `parse_url` (`tdutils/td/utils/HttpUrl.cpp:47-64`). That returns `Unsupported URL protocol` for anything but `http`/`https`, with `tg:`/`ton:`/`tonsite:` handled separately and host-restricted. `file://`, `javascript:` and arbitrary schemes are unreachable here.
- `textEntityTypeUrl` — **not validated.** `MessageEntity.cpp:3843-3847` carries only offset and length from `telegram_api::messageEntityUrl`; the URL *is the message text*, and TDLib never re-checks its content on the server-supplied path. `remove_invalid_entities` only drops entities over whitespace. Lingram takes that raw span (`links.rs:221`) and passes it straight through.

So the safety of the link surface currently rests entirely on a Telegram *server* behavior that nothing in this repo asserts, for the one entity kind TDLib does not gate. Separately, TDLib's own URL detector accepts `ftp` (`MessageEntity.cpp:901`), so an `ftp://` URI reaching `gio`/gvfs is reachable today by design.

**Impact.** If the server relays a `messageEntityUrl` spanning non-URL text, a remote sender chooses the URI handed to the desktop's handler. `file://` opens local content; `smb://`/`nfs://` can trigger outbound authentication; app-registered schemes invoke third-party handlers.

**Remediation.** Add an explicit allowlist in `open_external` — permit `http`, `https`, `mailto`, `tel` and nothing else; route anything else to a confirmation dialog naming the full URI, or refuse it. This is cheap, closes the `textEntityTypeUrl` gap outright, and removes the dependency on an upstream invariant. Credit where due: `links::label_reveals_target` and the "Opened {host}" announcement already address the *label-lies-about-destination* half of this problem.

**Verification status.** Missing control CONFIRMED. Whether Telegram's server will relay a `messageEntityUrl` over arbitrary text is V-2 below.

---

## M-11 — Application data directory, `accounts.json` and voice recordings are world-readable

> ✅ **FIXED.** New `tg-core/src/private_files.rs` — `create_dir_all` at `0700`, `create_file` at
> `0600`, `restrict` for files another library creates, and `is_privately_owned` for the `.env`
> ownership check H-1 needs. Applied to the data directory, every account directory (both in
> `Registry::add` and `Session::start`), `persist::write_atomic` (which covers `accounts.json` and
> `settings.json` at once, since `rename` preserves the temporary file's mode), and the voice
> recording directory. The recording itself is narrowed in `Recorder::finish`, because GStreamer's
> `filesink` has no mode property. Modes are set **at creation**, not by a later `chmod`, so there is
> no window in which the file is readable.

**Affected:** `crates/tg-gtk/src/main.rs:79`; `crates/tg-gtk/src/accounts.rs:50`; `crates/tg-core/src/accounts.rs:193`; `crates/tg-core/src/session/mod.rs:158`; `crates/tg-core/src/persist.rs:26`; `crates/tg-gtk/src/voice.rs:449, 452-459`

**There is no `set_permissions`, `PermissionsExt`, `OpenOptionsExt` or `DirBuilderExt` call anywhere in the codebase** — verified by grep across all crates. Every path uses `create_dir_all` (`0777 & ~umask` → `0755`) and `File::create` (`0666 & ~umask` → `0644`).

Observed on disk:

| Path | Mode | Contents |
|---|---|---|
| `~/.local/share/lingram/` | `0755` | — |
| `~/.local/share/lingram/<N>/` | `0755` | account database directory |
| `accounts.json` | `0644` | id, `user_id`, display name, **phone number** (`accounts.rs:37-46`) |
| `settings.json` | `0644` | preferences, device names |
| `~/.cache/lingram/voice/*.ogg` | `0644` (dir `0755`) | the user's own voice recordings, kept ~24 h (`voice.rs:606-620`) |
| media under `<N>/` | `0640`, dirs `0750` | TDLib-created — group-readable |
| `db.sqlite` | `0644` | encrypted (see H-2) |
| `td.binlog` | `0600` | **not** encrypted (see H-2) |

Whether this is exposed depends on the home directory mode. It is `0700` on this machine, but `0755` is the `adduser` default on Debian/Ubuntu.

**Impact.** On a shared machine with default home permissions, an unprivileged local user reads every signed-in account's display name and phone number, and copies recordings of the user speaking. The `0640` media files are exposed to anyone in the user's primary group.

**Remediation.** `DirBuilderExt::mode(0o700)` on every `create_dir_all` of a Lingram-owned directory; `OpenOptionsExt::mode(0o600)` on the `File::create` in `persist.rs:26` (doing it there covers both JSON files, since `rename` preserves the temp file's mode); and `chmod(0o600)` the finished recording in `Recorder::finish` (`voice.rs:528-553`), since GStreamer's `filesink` offers no mode property.

---

## M-12 — No Unicode bidi/control sanitization on names, titles or message text

> ✅ **FIXED.** New `tg_core::text::sanitize_spoken` removes the bidi family (U+202A–U+202E,
> U+2066–U+2069, U+200E/U+200F, U+061C), the zero-width set and U+FEFF, and every C0/C1 control
> except the tab and newline the narration itself uses. Applied at the boundary where remote text
> enters the store — user first/last name, chat title, group-call title, bio, forward sender name,
> forum topic name, poll question and options, captions, performer, chat-event text — and in
> `tg-summary`'s `compose_summary` / `selectable_message_text` for the message body.
>
> The body is the deliberate exception at parse time and the reason is tested: `FormattedText`
> entities are UTF-16 offsets into exactly those code units, so filtering there would silently move
> every link, mention and bold span after the removed character. It is filtered where it stops being
> a document and becomes a label.

**Affected:** the whole narration path — `crates/tg-core/src/store.rs:442-452` (`sender_name`), `crates/tg-summary/src/lib.rs` (all label builders), and every AT-SPI `Label` built from them.

There is no filtering of bidirectional-control or invisible characters anywhere in the codebase (verified by grep for `202E`, `bidi`, `is_control`, `sanitiz`, zero-width codepoints).

**What TDLib does and does not strip.** `strip_empty_characters` (`td/telegram/misc.cpp:163-215`) *can* replace U+202E (RIGHT-TO-LEFT OVERRIDE), but only when its third parameter `strip_rtlo` is `true` — and the only call site in the entire TDLib tree that passes `true` is **file names** (`DocumentsManager.cpp:510`). `clean_name` (`misc.cpp:24`) calls it with the default `false`, and is applied on the *outgoing* set-name path only. Bidi isolates (U+2066–U+2069), U+200F (RLM), U+202A–U+202D and U+061C are not in its list at all and are never stripped on any path.

So a remote user's display name, a chat title, and message text can all carry bidi overrides and invisible characters, and Lingram passes them unmodified into narration strings.

**Impact, specific to this application.** `CLAUDE.md` documents the design as "one accessible node per row whose `Label` is the whole narration string", with a fixed order (sender → reply → forward → content → …) and a body built as `format!("{}: {summary}", sender)` in the notification path. An attacker controlling the sender name can inject characters that reorder or visually truncate what the screen reader speaks, so a name can impersonate another user or fabricate structure that looks like the application's own. In a sighted client this is a moderate spoofing issue; here the screen reader is the *only* channel, so there is no second signal to cross-check against.

**Remediation.** Filter at the single boundary that already exists for user-facing text — `tg-summary`. Strip or replace the bidi control set (U+202A–U+202E, U+2066–U+2069, U+200E, U+200F, U+061C), zero-width characters (U+200B–U+200D, U+FEFF), and C0/C1 controls other than the ones the narration itself uses, from every remote-sourced name, title and preview before it enters a label. `tg-summary` being the single source of user-facing text means this is one chokepoint, not a scattered fix.

---

## M-13 — Passwords and card numbers are laundered out of `Zeroizing` into unzeroized buffers

> ✅ **FIXED.** `td-client` gained `send_secret`: it serializes into a `Zeroizing<Vec<u8>>`, appends
> the terminator rather than letting `CString` make a second copy, and takes the request **by value**
> so `zeroize_strings` can wipe every string in it before it drops. Used by
> `checkAuthenticationPassword`, `checkAuthenticationPasswordRecoveryCode`,
> `recoverAuthenticationPassword`, `setPassword` and `transferChatOwnership`. The SmartGlocal body is
> built into a `Zeroizing<Vec<u8>>` for the same reason.
>
> One copy remains that cannot be reached from outside: reqwest's own request buffer. Three
> allocations became one.

**Affected:** `crates/tg-core/src/session/auth.rs:63-108`; `crates/tg-core/src/session/account_settings.rs:155-170`; `crates/td-client/src/lib.rs:243, 274`; `crates/tg-core/src/payment.rs:589-627`

```rust
// session/auth.rs:63
pub async fn submit_password(&self, password: Zeroizing<String>) -> TdResult<()> {
    self.handle
        .send_raw(json!({
            "@type": "checkAuthenticationPassword",
            "password": &*password,        // copies into a plain Value::String
        }))
```

```rust
// td-client/src/lib.rs:243
let payload = CString::new(serde_json::to_vec(&request).expect("serializable request"))
    .expect("TDLib JSON contains no NUL bytes");
```

The `Zeroizing<String>` is correct as far as it goes, but dereferencing it into `json!` produces a plain `Value::String`, which `serde_json::to_vec` copies into a `Vec<u8>`, which `CString::new` copies again. **Three unzeroized heap allocations** hold the plaintext password and are freed without being wiped. The same shape applies to the card number and CVC on the way into reqwest's form/JSON body (`payment.rs:589-627`), and to 2FA password changes.

**Impact.** Defense-in-depth failure rather than a direct compromise: the secret is recoverable from process memory, a `systemd-coredump` capture, or unencrypted swap after hibernation, for as long as the freed pages are not reused. The credit where due is real — the type-level discipline is genuinely good (`CardInput` and `ValidatedCard` deliberately derive **no** `Debug`, which matters because `Zeroizing`'s `Debug` delegates to the inner value and would have printed the PAN). The gap is only at the serialization boundary.

**Remediation.** Serialize secret-bearing requests into a buffer you own and can wipe: build the JSON into a `Zeroizing<Vec<u8>>` (or wipe the `Vec` and the `CString`'s bytes before drop) on the paths that carry a password, recovery code, or card field. A narrower alternative is a `send_secret` variant in `td-client` used only by those call sites, so the ordinary hot path keeps its current cost.

---

## M-14 — CI actions referenced by mutable tags and branches in a job holding release secrets

> ✅ **FIXED.** Every action is pinned to a commit SHA with its version in a trailing comment
> (`actions/checkout` v7.0.1, `actions/cache` v6.1.0, `actions/upload-artifact` v7.0.1,
> `actions/download-artifact` v8.0.1 — each tag resolved through the GitHub API, each commit
> GitHub-verified). The majors moved: the v4/v2 lines declare Node 20, which runners have
> overridden to Node 24 by default since 2026-06-16 and remove on 2026-09-23 (GitHub changelog,
> 2025-09-19), and none of the intervening breaking changes touches a plain `push`/`pull_request`
> checkout. Two third-party actions are gone rather than pinned:
> `dtolnay/rust-toolchain@stable` is replaced by the runner's own `rustup`, and
> `softprops/action-gh-release` by the runner's own `gh release create`, so the one job holding
> `contents: write` runs no third-party code at all. `.github/dependabot.yml` keeps the pins current,
> grouped, with a seven-day cooldown.
>
> `release.yml` is now four jobs split by what they hold: `tdlib` (read-only token, no secrets,
> compiles TDLib and hands it on as a tarred artifact, because an artifact upload drops the
> `libtdjson.so` symlink), `audit` (the new `audit.yml`, called), `build` (read-only token, the
> credentials only in the environment of the release-build step), and `publish` (`contents: write`,
> no secrets, no checkout, no compilation). Every job and workflow has an explicit `permissions`
> block, and every checkout sets `persist-credentials: false`. The release build job also gained the
> GStreamer development packages it needs and never installed.
>
> **The "considered and dismissed" note below was incomplete, and the release now builds TDLib
> without the cache.** The fork-PR path is indeed closed, but a tag build can restore any cache
> written on the default branch — and `accessibility.yml`, on every push to `main`, compiles the
> whole crate tree in the same job that saves `third_party/td/tdlib-install` to the cache
> afterwards. One compromised build script could rewrite `libtdjson.so` before the save, and the
> release would restore it and ship it inside the tarball. Found by `zizmor` (`cache-poisoning`).
> Releases are rare; the build time is the price.
>
> Verified with `actionlint` 1.7.12 (clean) and `zizmor` 1.30.1 (nothing above informational in
> the default persona). Not verified: an actual release run — the first tag push is the test.
> `zizmor` also suggests GitHub's new `uses: $/…` self-repository syntax for the reusable-workflow
> call; `actionlint` rejects it, so `./…` stays until the tooling agrees.

**Affected:** `.github/workflows/release.yml`, `.github/workflows/accessibility.yml`

```yaml
- uses: actions/checkout@v4                    # mutable tag
- uses: actions/cache@v4                       # mutable tag
- uses: dtolnay/rust-toolchain@stable          # mutable BRANCH
- uses: softprops/action-gh-release@v2         # mutable tag
```

The release job runs with `permissions: contents: write` and exports `TELEGRAM_API_ID` / `TELEGRAM_API_HASH` from repository secrets. A tag moved by a compromised upstream action repository — or a branch reference, which is the most mutable form of all — executes attacker code inside that job, with the secrets and a write-scoped `GITHUB_TOKEN` in reach, and with the ability to modify the release tarball that users download.

**Remediation.** Pin every action to a full commit SHA with the version in a trailing comment (`actions/checkout@8ade135… # v4.2.2`), and enable Dependabot for `github-actions` so the pins stay current. Consider splitting the TDLib build (which clones and compiles external C++) into a job without `contents: write` and without the secrets, passing the artifact forward.

**Considered and dismissed:** cache poisoning via `accessibility.yml` sharing the `tdlib-${{ env.TD_COMMIT }}-${{ runner.os }}` key with `release.yml`. Caches created by a fork's `pull_request` run are scoped to that PR's merge ref and are not restorable from a tag build on the default branch, and fork PRs receive a read-only token. Not a viable path.

**Credit where due:** `scripts/setup-ntgcalls.sh` is exemplary — a pinned version, a pinned URL, and `sha256sum --check` before `install`. TDLib is pinned to a full commit SHA in both workflows. The supply-chain problem is confined to the action references.

---

## M-15 — `dlopen` candidate list contains the build machine's absolute path, tried before system locations

> ✅ **FIXED.** The `CARGO_MANIFEST_DIR` candidate in `call_native.rs` is now behind
> `#[cfg(debug_assertions)]`, so a release binary neither embeds the builder's home path nor tries
> it ahead of `/usr/local/lib` and `/usr/lib`. `mpv.rs` had no such candidate. The same gating is
> used for the debug-only `.env` candidate in H-1.
>
> The release-tarball note ("extract to a directory not writable by other users") is now in the
> README.

**Affected:** `crates/tg-gtk/src/call_native.rs:2108-2120`; the same shape at `crates/tg-gtk/src/mpv.rs:846-853`

```rust
paths.push(
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/ntgcalls/lib/libntgcalls.so"),
);
paths.push(PathBuf::from("libntgcalls.so"));
paths.push(PathBuf::from("/usr/local/lib/libntgcalls.so"));
paths.push(PathBuf::from("/usr/lib/libntgcalls.so"));
```

`env!("CARGO_MANIFEST_DIR")` resolves at **compile** time. Confirmed empirically — `strings target/debug/lingram` contains `/home/sun/git/lingram/crates/tg-gtk` adjacent to `../../third_party/ntgcalls/lib/libntgcalls.so`. It is tried **second, ahead of `/usr/local/lib` and `/usr/lib`**, and `libc::dlopen` (`:1954`) runs the DSO's ELF constructors with the user's full privileges before any symbol is checked.

**Impact.** Two things. First, an information leak: every shipped binary embeds the build machine's absolute filesystem path, including the builder's username. Second, on any machine where that path is writable by another user — a shared build host, a checkout under `/tmp`, a group-writable `/srv` — that user plants the file and gets arbitrary code execution inside Lingram at the next call attempt. Not exploitable against a `0700` home directory.

`libntgcalls.so` and `libmpv.so.2` are also loaded as bare sonames, which glibc resolves through the executable's `DT_RUNPATH` — `$ORIGIN` first. For a release tarball extracted into a writable directory, another local user can plant either library beside the binary.

**Remediation.** Gate the `CARGO_MANIFEST_DIR` candidate behind `#[cfg(debug_assertions)]`, or drop it and rely on `LINGRAM_NTGCALLS_LIB` for development — the `$ORIGIN` rpath already covers the release layout. Document that the release tarball must be extracted to a directory not writable by other users.

---

# LOW

> ✅ **L-16 … L-28 are fixed.** Notes on the ones where the fix diverged from the suggestion:
>
> * **L-19** — a `thread_local` set of the `(account, chat, message)` targets this process has
>   actually published; `app.open-notification` ignores anything else and logs it.
> * **L-20** — the recorder no longer uses `gst::parse` at all. Every element is built with
>   `ElementFactory::make` and linked explicitly, so the path is a property. Verified by a new
>   `#[ignore]`d diagnostic that builds the chain with a path containing `"`, `\\` and ` ! ` and
>   asserts it survives verbatim — run and passing.
> * **L-21** — the `Drop` path now warns and leaves the render context to `mpv_terminate_destroy`
>   rather than calling into the GL renderer with no idea which context is current.
> * **L-24** — bounded, but the out-parameters had to move to the heap with it: giving up on the
>   wait is not the same as the operation being over, and NTgCalls still holds those pointers.
>   Stack locals would have turned a frozen window into a corrupted stack. A timeout leaks three
>   small allocations deliberately.
> * **L-26** — `initial_promotion_rights` now intersects an existing administrator's rights with the
>   actor's, which also fixes the editor's insensitive-but-ticked check box, since the draft is what
>   the check boxes are built from. `is_anonymous` is carried over untouched — it is how somebody
>   appears, not a right TDLib checks against the caller.

✅ **L-16 — `ChatPermissions::parse` fails open to all-true.** `crates/tg-core/src/types.rs:518-521`. A non-object returns `ChatPermissions::default()`, in which all sixteen flags are `true` (`:492-515`) — while the per-field `flag` closure three lines later correctly defaults to `false`. Reached from `Chat::parse` (`:965`), the `Restricted` arm of `ChatMemberStatus::parse` (`:725`) and the event log (`:3932`). A missing or reshaped `permissions` object makes a restricted member read as unrestricted, and because `chat_edit_state` feeds `chat.permissions` into `chat_admin::plan` → `setChatPermissions`, a later save would *write* all-true. **Fix:** return the already-defined `ChatPermissions::NONE` (`:567`).

✅ **L-17 — `.env` is searched upward from the working directory and auto-created.** `crates/tg-core/src/config.rs:96-113`. `cwd.ancestors()` returns the first `.env` found; if none, one is written next to the nearest `Cargo.toml` or, failing that, into the CWD (mode `0644`). Launching with a working directory under a path someone else controls — a shared directory, or one holding a downloaded archive — lets them supply the `api_id`/`api_hash`, attributing the user's traffic to their application. Session material is not exposed. Only reachable in builds without baked credentials (i.e. source and distro builds, not official releases). **Fix:** restrict resolution to an XDG config path or the executable's own directory, and refuse an `.env` not owned by the current uid.

✅ **L-18 — `ProxyKind` derives `Debug` over proxy passwords and the MTProto secret.** `crates/tg-core/src/account.rs:363-368`. Latent: no current code path formats it. It contradicts the project's own stated policy (`ApiCredentials` redacts its `Debug`), and the fields are plain `String` rather than `Zeroizing`. **Fix:** hand-write `Debug` printing `<redacted>`, as `ApiCredentials` does.

✅ **L-19 — `app.open-notification` is reachable over the session D-Bus.** `crates/tg-gtk/src/app.rs:235-257`. App-scope `GAction`s are exported by `GApplication` on the session bus, so any local process can invoke it with an arbitrary `(u, x, x)` — switching accounts, opening any chat by id, and calling `present()` to take focus. Read-only in effect, but for a screen-reader user it means another process can make the reader start narrating a conversation they did not open. **Fix:** validate that the ids correspond to a notification this process actually sent, or move the action to a non-exported group.

✅ **L-20 — `gst::parse` pipeline string interpolates `$XDG_CACHE_HOME`.** `crates/tg-gtk/src/voice.rs:567-579`. A `"` or `\` in the cache path breaks out of the quoted `filesink location="{location}"` property and injects pipeline syntax. Requires control of this process's environment, which already implies code execution — hardening, not a live bug. Worth fixing because the same file already demonstrates the correct pattern for exactly this reason: the microphone source is built as a separate element so its device id is a property rather than a launch string (`:461-475`). **Fix:** build `filesink` via `ElementFactory::make` and `set_property("location", …)`.

✅ **L-21 — `mpv_render_context_free` on the `Drop` path without a current GL context.** `crates/tg-gtk/src/mpv.rs:756-770`. libmpv's `render_gl.h` requires the GL context to be current when the render context is destroyed. The normal path honors this (`:434-437` calls `make_current()` before `free_render_context()`), the `Drop` fallback does not. Narrow reachability — `connect_unrealize` holds a strong `Player` clone — but live if the widget is destroyed without emitting `unrealize`, or if `make_current()` fails. **Fix:** make the `Drop` path a warning-only no-op when `render` is still `Some`.

✅ **L-22 — `mem::transmute_copy` for `dlsym` results skips the size check.** `crates/tg-gtk/src/call_native.rs:2138-2146`, `crates/tg-gtk/src/mpv.rs:873-881`. `transmute_copy` reads `size_of::<T>()` bytes from an 8-byte local with no compile-time size assertion (unlike `transmute`). Correct for every current instantiation — all are bare `extern "C"` fn pointers — but a future `T` that is wider would read out of bounds silently. **Fix:** `const { assert!(size_of::<T>() == size_of::<*mut c_void>()) }` in the body.

✅ **L-23 — `dlclose` of an `RTLD_DEEPBIND` library whose constructors have already run.** `crates/tg-gtk/src/call_native.rs:1996`. On the symbol-resolution-failure path only. `libntgcalls.so` statically contains GLib and WebRTC — the DEEPBIND comment at `:1946-1952` says so — and those constructors register GObject types, may install `atexit` handlers, and may start threads. Unloading leaves dangling entry points in freed mappings. The success path deliberately leaks the handle (`:1899-1903`); the failure path contradicts it. **Fix:** leak the handle there too and just record the error.

✅ **L-24 — `wait_async` blocks unbounded inside `Drop` on the GTK main thread.** `crates/tg-gtk/src/call_native.rs:1570-1604`, reached from `Engine::drop` / `GroupEngine::drop` (`:940-949`, `:576-584`). A promise NTgCalls never resolves parks the worker forever, and `Drop` joins it from the main thread — a frozen UI, not corruption. Contrary to the "announce failure, never hang" posture elsewhere. **Fix:** bounded `recv_timeout`.

✅ **L-25 — `can_change_auto_delete` ignores `can_change_info`.** `crates/tg-core/src/permissions.rs:242-253`. The doc says "in a group or channel only someone who may change its info"; the code matches `Creator | Administrator` without consulting `rights().can_change_info`. Fails closed at the server, so it is a correctness defect — but it produces a control that is always refused, which the project's own rule says must not exist.

✅ **L-26 — Editing an existing administrator can send a superset of the actor's own rights.** `crates/tg-core/src/moderation.rs:324-333`, `crates/tg-gtk/src/member_edit.rs:131-135, 169`. `initial_promotion_rights` intersects with the actor only for a *new* promotion; for an existing `Administrator` it returns the member's rights verbatim. The editor renders a right the actor lacks as insensitive-but-**ticked** (`:169` sets sensitivity, not state), and `promotion_status` masks only by `applicable_rights`. TDLib rejects the whole request, so this is not client-created escalation — the effect is a save that always fails with no explanation, and it contradicts the comment at `member_edit.rs:127-130`.

✅ **L-27 — Stale identity after a sign-out during shutdown.** `crates/tg-core/src/accounts.rs:94-99`. `closed_is_sign_out` correctly returns false when `app_shutting_down`, but nothing clears the cached identity on the next start either — `reconcile` keeps the record because TDLib's log-out empties the database without removing the directory. The account menu keeps naming a signed-out account with the previous holder's display name and phone number. **Fix:** clear the cached identity when a session reaches `WaitPhoneNumber` with a non-zero `record.user_id`.

✅ **L-28 — Remote sign-out is silent.** `crates/tg-gtk/src/accounts.rs:324`. `handle_signed_out` makes no `Announcer` call. A session revoked from another device removes an account and deletes its database with no spoken notice — a security-relevant event with no perceivable signal for this application's user. Should be `Class::Urgent`.

> ✅ **L-29 — FIXED.** `cargo update -p chacha20` → `0.10.2`. `cargo audit` now reports nothing
> at all, which is what lets the new CI gate run with `--deny warnings`.

✅ **L-29 — Yanked transitive dependency.** `chacha20 0.10.1` (yanked), pulled by `rand 0.10.2` (`Cargo.lock:112, 1236-1241`). No advisory attached; `cargo audit` reports 0 vulnerabilities. **Fix:** `cargo update -p chacha20`.

> ✅ **L-30 — FIXED.** The workspace `reqwest` now uses `rustls-tls-native-roots`;
> `webpki-roots` is gone from `Cargo.lock` and `rustls-native-certs 0.8.4` is in. Only payment
> tokenization makes HTTPS requests of its own, and its client additionally follows **no
> redirect** and is `https_only`: the H-4 host check validates the first address only, and a 307
> or 308 would re-send the card body to wherever it pointed.

✅ **L-30 — TLS root store is frozen at build time.** `reqwest` is configured with `rustls-tls` and resolves to `webpki-roots 1.0.9`; `rustls-native-certs` is absent from the tree. The payment path therefore ignores the system trust store: a root the OS or administrator has distrusted stays trusted until Lingram is rebuilt, and enterprise trust configuration has no effect. **Fix:** either add `rustls-tls-native-roots`, or keep the bundled roots deliberately and note the refresh cadence.

> ✅ **L-31 — FIXED, all six.**
>
> * **Announcer log** — logs the class and the character count, never the text.
> * **Notification body** — this turned out to be live on the owner's own desktop: i3 with
>   xfce4-notifyd, which advertises `body-markup` and `body-hyperlinks`. GLib's freedesktop
>   backend (GLib 2.88.3, `gfdonotificationbackend.c`) passes the body verbatim; the gtk and portal
>   backends carry it as plain text, and GNOME Shell shows it as written. So escaping everywhere
>   would make Orca read "amp" under GNOME. `notifications::probe_body_format` repeats GLib's own
>   backend choice over the session bus (`GNOTIFICATION_BACKEND`, then portal 110 → gtk 100 →
>   freedesktop 0) and, for freedesktop, asks the server for `GetCapabilities`; the body is
>   `markup_escape_text`ed only when `body-markup` is there — Telegram Desktop's rule. Async, once
>   per process; until it answers, the body goes out as before. Unit-tested decision; the on-screen
>   and spoken result needs the owner's pass.
> * **`catch_unwind`** — new `tg-gtk/src/ffi.rs::guard`; all seven `extern "C"` callbacks (five
>   NTgCalls, two libmpv) run their bodies through it. The only panic that was actually reachable,
>   `frame_callback`'s `lock().expect(…)` on a poisoned mutex, now adopts the lock.
> * **`settings.rs`** — worse than described. serde_json does not *fail* on a NaN: it writes
>   `null`, which does not read back as an `f64`, and `load` answers an unreadable file with every
>   preference at its default. `save` now writes the sanitized form and returns a serialization
>   error instead of writing an empty file; a test reproduced the reset first.

✅ **L-31 — Assorted, each individually minor.**
- `crates/tg-gtk/src/announcer.rs:177` debug-logs every announcement string, some of which carry message-adjacent content. Filtered out by the default `info,tg_core=debug` filter; live under `RUST_LOG=debug`, where a desktop launch sends stderr to the systemd journal.
- `gio::Notification::set_body` receives remote message text unescaped (`crates/tg-gtk/src/notifications.rs:38`); some notification daemons interpret limited markup in the body.
- No `catch_unwind` on any `extern "C"` callback. On Rust ≥ 1.81 an unwind out of `extern "C"` is a controlled abort rather than UB, so this is a potential remote DoS, not memory corruption.
- `crates/tg-core/src/config.rs:106` — `env::var_os("HOME").expect("HOME not set")` panics rather than erroring.
- `crates/tg-core/src/settings.rs:272` — `to_string_pretty(self).unwrap_or_default()` writes an **empty** `settings.json` if serialization ever fails (e.g. a NaN reaching `font_scale`), silently resetting preferences. Robustness, not security.
- A NUL byte in a remote filename would panic the save dialog: `types.rs:2223` can return a `String` with an interior NUL (TDLib emits control characters as `\u00XX`, and `clean_input_string` is not applied on that path), and glib's `ToGlibPtr for str` is `CString::new(s).expect(…)`. Fixed as a side effect of H-3.

---

# Needs further investigation

✅ **V-1 — `CallbackContext` is freed after `ntg_destroy`, relying on `~NTgCalls` joining every callback thread.** `crates/tg-gtk/src/call_native.rs:1043-1062`, ordering established at `:600-606` and `:971-977`. The Rust-side ordering is correct and deliberate: `CallbackGuard` is constructed before the engine loop is entered, so it drops *after* `InstanceGuard` has called `ntg_destroy`, and disassembly of the pinned build confirms `ntg_destroy` is fully synchronous. What could not be established from the binary is whether `NTgCalls::~NTgCalls()` **joins** every WebRTC/media thread that can still enter `frame_callback`, `connection_callback`, `signaling_callback` or `remote_source_callback`. If any callback is in flight when the destructor returns, the `void*` userdata it dereferences (`:1625`, `:1691`) is freed memory the C library still calls — a use-after-free on a media thread. **Next step:** read `NTgCalls::~NTgCalls` in the ntgcalls 2.2.5 source. **Cheap mitigation available now:** leak the `CallbackContext` (one `Box` per call) rather than dropping it.

> ✅ **Mitigation applied.** `CallbackGuard` no longer implements `Drop`; the allocation is
> deliberately never freed, and the reasoning is recorded on the type. Cost is one
> `CallbackContext` per call — two handles, tens of bytes — against a use-after-free on a media
> thread that would surface in a foreign stack trace with nothing pointing back here.
>
> ✅ **Closed by reading the source (2026-09-10, ntgcalls `v2.2.5`, tarball `1f4e4ba`).** The
> suspicion was right, and the leak is the fix rather than a stopgap. `~NTgCalls`
> (`ntgcalls/src/ntgcalls.cpp:23`) assigns `nullptr` to every callback under its `mutex`, then
> stops each connection, then stops `updateThread`. `CallInterface::stop` and `StreamManager::close`
> do the same one layer down. None of them joins the threads that *invoke* the callbacks. And
> `framesCallback` is called straight from the media thread (`ntgcalls.cpp:106-109`) inside
> `THREAD_SAFE … END_THREAD_SAFE`, which in the C build (`binding_utils.hpp:150`) is an empty scope —
> no lock, so nothing orders an in-flight callback before the destructor returns. Only the
> `updateThread` callbacks (connection state, remote source, signaling) are fenced, by the
> `updateThread->Stop()` join at the very end.
>
> Two things lower the risk on this client's side, and neither is a guarantee. Both engines call
> `ntg_stop` before `ntg_destroy` (`call_native.rs`, the private and group teardowns), so the
> connection is closed before the instance goes. And `frame_callback` only reads a leaked context
> now. Separately, upstream has a data race: a `std::function` assigned on one thread while another
> may be calling it. That is ntgcalls' own bug to fix; it is recorded here, not filed.

⬜ **V-2 — Does Telegram's server relay a `messageEntityUrl` spanning non-URL text?** Determines whether M-10 is an exploitable remote-URI-choice primitive or only a missing defensive control. Cannot be settled by reading TDLib — it is server behavior. The recommended fix (a client-side scheme allowlist) closes it either way and should not wait on the answer.

> The allowlist has landed (M-10), so this no longer gates anything. Left open because the answer
> still refines the severity of what was there before.

⬜ **V-3 — Does GTK resolve `../` from `FileDialog::initial_name` into the final path?** Determines whether H-3 is a true path traversal or "only" an unsanitized, misleadingly-announced save name. `gtk_file_chooser_set_current_name`'s contract says the name should not contain a path, but does not enforce it, and `GtkFileChooserEntry` does parse `/`. Testable on a live run with a crafted local message. The fix is identical either way.

> The sanitizer has landed (H-3), so this no longer gates anything — and it is now untestable from
> this side, because no unsanitized name reaches the dialog any more. Left open as a note on how
> severe the original was.

---

# Verified correct — recorded so these are not re-audited

These were specific hunt targets and they hold up. Several are non-obvious and represent good work.

**Command execution and process handling**
- `crates/tg-gtk/src/call_native.rs:1202-1210` builds a `/bin/sh -c` string for the `NTG_SHELL` screen-capture source. `DISPLAY` is the only interpolated value and is correctly single-quoted with `'` → `'\''` escaping at `:1204`. The comment explains why the quoting is unconditional. Correct.
- `pactl` is invoked through argv, never a shell (`call_native.rs:255-258`, `audio.rs:487-500`).
- `scripts/setup-ntgcalls.sh` pins the version and URL and verifies `sha256sum --check` before `install`.

**FFI and memory safety** (verified against the pinned `libntgcalls.so`'s own DWARF, not from memory)
- All 23 NTgCalls entry points, 4 callback types, 11 structs and 5 enums match the pinned build exactly — arity, integer widths, `const`ness, and the four by-value struct passes. Enum constants match. The `ntgcalls_ffi_struct_sizes_match_the_pinned_c_header` test (`:2543-2568`) asserts layouts that were independently recomputed. libmpv's `mpv_event`, `mpv_render_param`, `mpv_opengl_fbo` and the format/event/reason constants are likewise correct.
- All five `slice::from_raw_parts` sites are null- and length-guarded before the call (`:1622-1625`, `:1691-1705`, `:2152-2160`, `:2174-2196`), so a negative `c_int` never reaches the cast. Downstream, `calls.rs:1856-1898` re-validates the frame buffer against `width*height + 2*(width/2)*(height/2)` with checked arithmetic — a remote peer cannot make dimensions and buffer disagree.
- The `Box::into_raw`/`from_raw` promise boundary is sound: disassembly of `ntg_mute` and its continuations shows exactly one of the success/error paths runs, so `async_callback`'s `from_raw` cannot double-free, and nothing is written through the stack out-params after `promise` fires.
- `td_receive`'s and `td_execute`'s returned pointers are `TD_THREAD_LOCAL` in the vendored TDLib (`ClientJson.cpp:74`); the receive thread is the sole `td_receive` caller and copies out everything it retains. No borrow escapes.
- Allocator pairing is correct: `_ZdaPv` is resolved from the NTgCalls handle itself, while `strdup`/`free` bind to the process libc.
- `std::sync::mpsc::Sender<T>` is `Sync` on this toolchain, so sharing `&CallbackContext` across NTgCalls' media threads is sound.
- `CString::new` on a serialized TDLib request cannot panic — `serde_json` escapes NUL as ` `, so the bytes never contain a literal `0x00`.

**Secrets and crypto**
- `CardInput` and `ValidatedCard` derive **no** `Debug`. This matters more than it looks: `Zeroizing`'s `Debug` delegates to the inner value, so a derived `Debug` would have printed the PAN.
- No TLS verification is disabled anywhere. The Stripe endpoint is hardcoded to `https://api.stripe.com/v1/tokens`.
- `use_pfs: true` is set (`reducer.rs:797`).
- `td-client` logs `@type` only (`lib.rs:238-242, 265`); TDLib file logging is verbosity 1. Password entry buffers are cleared on success (`auth.rs:576-580`, `:701-703`) and the recovery code is zeroed on both Back and `AuthState::Ready`.
- The secret-chat key fingerprint is rendered in full for verification, and the call verification emoji are surfaced as a copyable, announced field.

**Authorization and state**
- `closed_is_sign_out` (`accounts.rs:94-99`) is correctly conservative — it requires positive `logged_out` evidence and short-circuits on shutdown or deliberate close. `logged_out` is a per-`Session` `Arc<AtomicBool>` written only by that session's reducer. Deletion is keyed by account id, never list position; no concurrent-close sequence deletes the *wrong* account's directory. The residual problems are H-5, M-7 and M-8.
- Notification routing carries the account id in both the desktop id and the activation target, and resolves session and view by that id. No path opens account B's chat from account A's notification.
- `ChatMemberStatus` and `ChatAdministratorRights` model every field of `td_api.tl:2475-2499` and `:1091`; `ChatPermissions` models all sixteen of `:1070`. `setChatNotificationSettings`, `setForumTopicNotificationSettings` and `scopeNotificationSettings` all re-read and patch the fetched object. Only `PrivacyRules` (M-6) breaks the rule.
- `session_directories` uses `DirEntry::file_type()`, which does not follow symlinks, so a symlinked directory is not adopted.
- No `unwrap`/`expect`/slice indexing on TDLib-supplied values in the audited scope; every `unwrap` is on a lock or in a test. `int64`-as-string is handled where the schema needs it.

**Injection surfaces that do not exist**
- No `set_markup` or `use_markup` anywhere — no Pango markup injection.
- No remote string is interpolated into a GStreamer pipeline description. Playback sets `uri` as a property after `glib::filename_to_uri`; `sounds.rs` uses `data:` URIs over compile-time `include_bytes!`; libmpv receives paths as argv elements and rejects embedded NULs.
- libmpv is hardened at `mpv.rs:307-317`: `config=no`, `load-scripts=no`, `ytdl=no`, `terminal=no`, `input-default-bindings=no`.
- `format_amount`'s format width comes from a hardcoded match with a maximum of 4 — not attacker-controlled.
- `store.rs`'s `v as usize` casts are all guarded by `v > 0`.
- Local state deserialization (`settings.rs:257-269`, `accounts.rs:130-149`) falls back to defaults on any parse error, with `sanitized()` clamping NaN and out-of-range floats. No panic is reachable from a corrupted file.
- **Temp files: zero production occurrences.** Every `std::env::temp_dir()` in the repository is inside a `#[cfg(test)]` module. Production recordings go to `~/.cache/lingram/voice`, so there is no predictable-name symlink or TOCTOU surface in `/tmp`.

---

# Recommended order of work

**Immediately**
1. ✅ **H-1** — code done; the repository was never public, so the pair stands, the CI secrets are set, and scrubbing history is a gate before publishing.
2. ✅ **H-4** — validate the parsed SmartGlocal host and path. Five lines, and it is cardholder data.
3. ✅ **H-3** — sanitize the name locally, and announce the full destination path.

**Next**
4. ✅ **H-2** — move the database encryption key into the platform secret store. The largest change here, and the one that most changes the security posture of the application.
5. ✅ **H-5**, **M-7**, **M-8** — the account-removal path, as one piece of work; they compound. Done as one piece.
6. ✅ **M-6** — carry the raw privacy-rule list through the round-trip.

**Then**
7. ✅ **M-11**, ✅ **M-9**, ✅ **M-10**, ✅ **M-12**, ✅ **M-14**, ✅ **M-15**.
8. ✅ **M-13**. ✅ **L-16 … L-28**. ✅ **L-29**, ✅ **L-30**, ✅ **L-31**.

**Investigate**
9. ✅ **V-1** — leaked, and the upstream read (2026-09-10) confirmed that is the right answer.
10. ⬜ **V-2**, **V-3** — the fixes have landed, so neither gates anything; the answers only refine the severity of what was there before.

**Process**
11. ✅ `.github/workflows/audit.yml` runs `cargo audit --deny warnings` (cargo-audit 0.22.2, pinned) on lockfile changes, weekly, and as a job the release depends on. `cargo deny` is not added: it needs a policy file (licences, bans, sources) that is the owner's to decide.
12. ✅ Done — invariants 81-90 in `IMPLEMENTATION_STATUS.md`, a *Security architecture* section in `CLAUDE.md`, and both files' credential paragraphs corrected. Original item: Record the confirmed items in `IMPLEMENTATION_STATUS.md` as numbered invariants — particularly the whole-object-replacement rule now that M-6 shows it has one violation, and the "no remote string reaches a filesystem path or a URI handler unvalidated" rule this audit adds. `CLAUDE.md` needs the same sweep: its `.env` paragraph and the `open_externally` / link-handling paragraphs now describe behaviour that has changed.

---

## New files and dependencies introduced by this work

| Added | Why |
|---|---|
| `crates/tg-core/src/private_files.rs` | M-11 — `0700`/`0600` creation, and the `.env` ownership check H-1 needs |
| `crates/tg-core/src/text.rs` | M-12 and H-3 — one place for "remote text that becomes a label or a path" |
| `crates/tg-core/src/launch.rs` | M-9 and M-10 — what this client hands to the desktop, and what it asks about first |
| `crates/tg-core/src/keystore.rs` | H-2 — the database encryption key |
| `oo7 0.6` (tg-core) | H-2 — Secret Service / portal client |
| `base64 0.22`, `getrandom 0.3` (tg-core) | H-2 — TDLib `bytes` encoding, and the key itself |
| `zeroize` (td-client) | M-13 — `send_secret` |
| `crates/tg-gtk/src/ffi.rs` | L-31 — `guard`, the one `catch_unwind` every `extern "C"` callback uses |
| `.github/workflows/audit.yml` | Process item 11 — RustSec gate, weekly and before every release |
| `.github/dependabot.yml` | M-14 — keeps the SHA pins current |
| `rustls-native-certs` (via reqwest's `rustls-tls-native-roots`), replacing `webpki-roots` | L-30 |

---

## Appendix — upstream report for H-4, ready to send

TDLib has no private vulnerability reporting on GitHub (`private-vulnerability-reporting` is
disabled on `tdlib/td`) and no `SECURITY.md`, and a public issue would disclose the flaw for every
TDLib client at once. Telegram's documented channel is **security@telegram.org**
(<https://core.telegram.org/bug-bounty>), in the template below. Not sent: that needs the owner's
mail account.

```text
Subject: TDLib: SmartGlocal tokenize_url is validated as a string, not as a parsed host

Attack surface
TDLib, td/telegram/Payments.cpp, parsing of native_params for the "smartglocal" payment
provider (paymentProviderSmartGlocal.tokenize_url). Seen in TDLib 1.8.66, commit
022d60202e446ad1287b9fb68e687c8a0760788b. Affects every client built on TDLib that uses
the provider's tokenize_url.

Severity
Not rated: it depends on who can influence tokenize_url (see Impact).

Description
TDLib accepts tokenize_url when
  begins_with(url, "https://") && ends_with(url, ".smart-glocal.com/cds/v1/tokenize/card")
(Payments.cpp, around lines 375-378). Both are tests on the raw string, so the required
suffix can sit in the query string or the fragment of a URL whose host is anything:
  https://attacker.example/collect?x=.smart-glocal.com/cds/v1/tokenize/card
  https://attacker.example/#.smart-glocal.com/cds/v1/tokenize/card
both pass. A client following the documented flow then POSTs the full card number,
expiry and security code to that host. Tokenization exists so that this data reaches only
the provider.

Steps to reproduce
1. Give TDLib's payment-form parsing a smartglocal native_params object whose
   tokenize_url is one of the URLs above (for example in a unit test around the
   parsing code in Payments.cpp).
2. Observe that paymentProviderSmartGlocal.tokenize_url is that URL.
3. A client that sends the card to tokenize_url sends it to attacker.example.

Impact
If any party other than Telegram's server can influence tokenize_url — a merchant's
provider configuration, for instance — card data of anyone paying that merchant through
a TDLib client goes to that party. If only Telegram's server can set it, this is
defence in depth against a server-side mistake. We cannot tell which from outside.

Suggested fix
Parse the URL and compare the host (exactly "smart-glocal.com", or a dot-separated
subdomain of it) and the path ("/cds/v1/tokenize/card") exactly.

Additional details
Found during a security review of Lingram, a TDLib-based Linux client, which now
validates the parsed host and path itself and follows no redirect on that request.
