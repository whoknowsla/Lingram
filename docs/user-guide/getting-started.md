# First launch and signing in

This page takes you from starting Lingram for the first time to your chat
list: the sign-in steps Telegram may ask for, what the messages about your
password store mean, how the connection status is announced, and where
Lingram keeps its data.

## Starting Lingram

Start Lingram from your desktop's application launcher, where it is called
**Lingram**, or from a terminal with `lingram` (`flatpak run
dev.lingram.Lingram` for the Flatpak). The first time you run a copy you built yourself, start it from a terminal:
if it has no Telegram API credentials it explains this there and exits (see
[Telegram API credentials for a copy you build yourself](installation.md#telegram-api-credentials-for-a-copy-you-build-yourself)).

The window opens on the sign-in screen. While Lingram opens its database and
contacts Telegram, the screen says **Connecting to Telegram…**. When Telegram
is ready for your phone number, the phone number page appears and focus is
in its field.

Each sign-in step is one page with a heading, one field (or a small group of
fields) and its buttons. When a page appears, focus moves to its field, so
your screen reader reads the field's name, which says what to type. Enter in
a field does the same as the page's main button.

## Signing in with your phone number

Signing in with your phone number is the default.

1. In the **Phone number** field, type your number in international format,
   starting with `+` and the country code, for example `+1 555 123 4567`.
2. Press `Enter`, or press `Tab` to reach the **Next** button and press
   `Enter`.
3. Telegram sends you a login code. The next page asks for it; see
   [Entering the login code](#entering-the-login-code).

## Signing in with a QR code

Instead of a phone number you can sign in by scanning a code with Telegram on
a phone where you are already signed in. This is a secondary method; the
phone number is always offered first.

1. On the phone number page, press `Tab` until you reach the
   **Sign in with QR code** button, and press `Enter`.
2. The QR page appears with the heading
   **Scan this QR code with Telegram on your phone**. Focus is on the
   **Copy sign-in link** button.
3. On your phone, open Telegram and go to Settings, Devices,
   Link Desktop Device, then point the phone's camera at the code on screen.
4. Confirm the sign-in on the phone. If your account has two-step
   verification, the password page follows.

The page holds:

- the code itself, an image named **Telegram sign-in QR code**;
- a read-only field, **QR sign-in link, read only**, holding the same sign-in
  link as text. You can move through it and select it like any text field;
- the **Copy sign-in link** button, which copies the link to the clipboard and
  says **Sign-in link copied**;
- the **Use a phone number instead** button.

Telegram replaces the code with a new one every so often. Lingram updates the
image and the link in place, without moving focus or interrupting you.

**Use a phone number instead** starts the sign-in over from the phone number
page. The QR code you were shown stops working, and Lingram says
**Starting sign-in again…** while it restarts.

## Entering the login code

The code page's heading, which is also the name of its field, says how many
digits the code has and how it was sent, for example by the Telegram app on
your other device, by SMS or by a phone call.

1. Type the code in the field.
2. Press `Enter`, or `Tab` to the **Sign in** button and press `Enter`.

If no code arrives, the **Resend code** button asks Telegram for a new one
and says **A new code was requested**.

## Email address and email code

Telegram sometimes asks for an email address before it sends a code, or sends
the code by email. Lingram shows these steps only when Telegram asks for them.

- **Enter your email address**: type it in the **Email address** field and
  press `Enter` or the **Next** button.
- **Enter the email code**: the heading names the address the code went to,
  with part of it hidden, and how many digits it has. Type the code and press
  `Enter` or the **Sign in** button. **Resend email code** asks for a new one.

## Two-step verification password

If your account has two-step verification, Telegram asks for its password
after the code. The heading is
**Enter your two-step verification password**, or, when you set a hint, it
includes the hint: "Enter your password (hint: …)".

1. Type the password in the **Two-step password** field.
2. Press `Enter`, or `Tab` to the **Sign in** button and press `Enter`.

## Recovering a forgotten password

The **Forgot password?** button is on the password page only when your
account has a recovery email address.

1. Press **Forgot password?**. Telegram sends a recovery code to your
   recovery email address.
2. The next page's heading names the address, with part of it hidden. Type the
   code in the **Password recovery code** field and press `Enter` or the
   **Next** button.
3. The **Choose a new password** page has two fields, in a group named
   **New password details**: the new password, named
   **New two-step password, leave empty to remove it**, and
   **New password hint**.
4. Press **Recover account**.

Both recovery pages also have a **Back to password** button.

If you leave the new password empty, Lingram first asks
**Remove two-step verification?**, because recovering without a new password
turns two-step verification off. **Cancel** is the default; choose
**Remove password** only if that is what you want.

## Registering a new account

If no Telegram account exists for the phone number, the page
**Create your account** appears, with a group of fields named **Your name**.

1. Type your first name in the **First name** field and press `Enter`; focus
   moves to **Last name**.
2. Type your last name, which may be left empty, and press `Enter`, or press
   the **Register** button.

## Correcting the phone number

Every step after the phone number, that is the code, email address, email
code, password and registration pages, has a **Change phone number** button.
Its description names the number you are signing in with, so you can hear a
typing mistake before waiting for a code that will never arrive.

1. Press **Change phone number**. The phone number page appears again with
   your number still in the field.
2. Correct the number and press `Enter`, or press
   **Back without changing the number** to return to the step you left.

## When a step goes wrong

A problem is shown under the field and spoken at once. Telegram's answers
include **Invalid phone number**, **Incorrect code**,
**Code expired, request a new one**, **Incorrect password**,
**Too many attempts, please wait** followed by a number of seconds,
**Connection problem, please try again** and
**This phone number is banned**.

If Telegram asks for a sign-in step that this version of Lingram does not
know, the screen says **Unsupported authorization step:** followed by the
step's internal name. See [Troubleshooting](troubleshooting.md).

## After you sign in

When sign-in completes, Lingram says **Signed in, chat list**, shows the
**Chats** tab and puts focus on the first chat in the chat list once the list
has filled. From here, [Finding your way around](navigation.md) explains the
window.

## The message database and your password store

Lingram keeps a local copy of your messages, chats and downloaded files in a
database for each account. The database is encrypted with a key that Lingram
keeps in your desktop's password store, such as GNOME Keyring or KWallet,
under the name "Lingram message database" followed by the account's folder
number.

Settings, Privacy and security has a row,
**Messages stored on this device**, that says either
**Encrypted with a key kept in your password store** or **Not encrypted:**
followed by the reason.

### When there is no password store

If no password store is running when Lingram creates an account's database,
or it cannot save the key, Lingram still signs in and works, but the database
is not encrypted. It says so once, as an urgent announcement: "Your messages
are stored on this device without encryption, because" and the reason,
followed by "Anyone who can read the files can use this account." When a
password store is available the next time Lingram starts, Lingram encrypts the
database then.

### When the database cannot be opened

An encrypted database can be opened only with its key. When Lingram cannot
get the key, the sign-in screen says why in place of
**Connecting to Telegram…**. The reasons are:

- the key is no longer in your password store;
- the key in your password store does not unlock the database;
- no password store is running, so you need to start one, such as GNOME
  Keyring or KWallet;
- the password store is locked, so you need to unlock it;
- the key could not be read from the password store;
- another error, which the screen names.

Focus moves to the **Try again** button, whose description is the reason, so
you hear it straight away. The screen has two buttons:

- **Try again** opens the database again. Use it after you have started or
  unlocked your password store.
- **Set aside and sign in again** keeps the old database folder under a new
  name, such as `3.set-aside`, and starts the account over from the sign-in
  screen. After you sign in, your chats come back from Telegram, but secret
  chats and downloaded files stay in the old folder in case its key turns up.
  Lingram says where the old database was kept. Nothing is deleted.

## Connection status

Under the navigation menu, at the top of the chat list's panel, a status line
says **Waiting for network…**, **Connecting…** or **Updating…** while
Lingram is not fully connected, and is empty when it is.

Changes are also spoken. To avoid a stream of announcements when the
connection flickers, a change is held for up to ten seconds and the latest
state is said at the end, unless the connection is back where it was. When the
connection returns after a problem, Lingram says **Connected**. Only the
account on screen is announced; see [Several accounts](navigation.md#several-accounts).

## Where Lingram keeps your data

Lingram's files live in `~/.local/share/lingram`, or in `lingram` inside
`XDG_DATA_HOME` when that variable is set. Lingram makes this folder readable
by you alone. It holds:

- one numbered folder per account (`0`, `1` and so on), with that account's
  message database and the files you have downloaded;
- `accounts.json`, the list of accounts;
- `settings.json`, Lingram's own preferences, such as the sound cues, how
  much is announced, the theme and text size, which key sends a message,
  split view, the audio devices, changed keyboard shortcuts and the language;
- `tdlib.log`, a log of errors from Telegram's client library.

Settings that belong to your Telegram account, such as privacy rules and
notification settings, are kept by Telegram, not in these files; see
[Settings](settings.md).

Logging out of an account from Settings, Account erases that account's folder
from this computer. The credentials file of a self-built copy is
`~/.config/lingram/.env`.
