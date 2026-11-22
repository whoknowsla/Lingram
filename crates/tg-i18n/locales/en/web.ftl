# The window Lingram shows web pages in: payment forms, bank checks, mini
# apps and Instant View articles.

## The window's own controls.

web-back = Back
web-reload = Reload page
# The bar under a mini app's page that holds the buttons the app asked for.
web-app-buttons = App buttons
web-ok = OK
# The window's title. $heading says what the page is for, $host is the
# server the page comes from.
web-window-title = { $heading }, { $host }

## What the status line says, and what is announced.

web-loading = Loading a secure page from { $host }
web-loading-article = Loading the article
# $title is the page's title, $host the server it comes from.
web-loaded = { $title }, page from { $host } loaded
web-loaded-article = { $title }, article loaded
web-load-failed = The page from { $host } could not be loaded: { $error }
web-certificate-refused = The connection to { $host } is not secure: its certificate is not trusted, so nothing was loaded
web-download-refused = The page tried to download a file. Lingram does not download files from web pages.
web-crashed = The page stopped working. Close the window and open it again.
# $address is the address that was refused.
web-refused = Lingram did not open { $address }: only secure web pages open here
web-unavailable = Lingram cannot show web pages because WebKitGTK 6.0 is not installed. Install the webkitgtk-6.0 package and try again.
web-engine-failed = The web engine could not set up this page. Try again; if it keeps failing, restart Lingram.

## A question from the page itself.

# $host is the server the page comes from.
web-dialog-heading = The page from { $host } says
web-leave-page = Leave this page? Changes you made may not be saved.
web-stay = Stay
web-leave = Leave
# Offered from a page's second question on, so a page that keeps asking
# cannot hold the keyboard.
web-dialog-block = Stop this page's questions
web-dialogs-blocked = This page's further questions are dismissed until it loads again.

## Bots' mini apps.

# $bot is the bot's name.
web-app-heading = Mini app of { $bot }
web-app-unknown-bot = the bot
web-app-open-heading = Open the mini app of { $bot }?
web-app-open-body = The mini app is a web page run by { $bot }, not by Telegram. It can see your IP address and basic information about this device. It opens in a Lingram window.
web-app-failed = The mini app could not be opened: { $error }
web-app-settings = App settings
# Said when the app shows one of its buttons under the page; $button is its name.
web-app-button-shown = The app shows a button: { $button }
web-app-button-working = The app is working on it
# The description of an app button the app has turned off for now.
web-app-button-unavailable = Not available right now
web-app-data-sent = The app sent its answer to the bot
web-app-data-failed = The app's answer could not be sent: { $error }
web-app-write-heading = Allow messages?
web-app-write-body = { $bot } asks to send you messages.
web-app-allow = Allow
web-app-deny = Don't allow
web-app-phone-heading = Share your phone number?
web-app-phone-body = { $bot } asks for your phone number. If you share it, the bot receives your contact card with your number.
web-app-phone-share = Share phone number
web-app-phone-sent = Your phone number was sent to the bot
web-app-phone-pending = Your phone number is on its way to the bot; it has not arrived yet
# $bot is the bot's name.
web-app-phone-bot-blocked = Your phone number was not sent: you blocked { $bot }. Unblock the bot first.
web-app-phone-none = Your phone number was not sent: this account has none to share.
web-app-phone-failed = Your phone number could not be sent: { $error }
web-app-consent-failed = That could not be done: { $error }
# Said once when an app tries to open a web link the user did not ask for.
web-app-link-refused = The app tried to open a link by itself. Lingram did not open it.
# Offered from a mini app's second popup on, so an app that keeps opening
# popups cannot hold the keyboard.
web-app-popups-stop = Stop this app's popups
web-app-popups-stopped = This app's further popups are dismissed until it is opened again.
web-app-close-heading = Close the mini app of { $bot }?
web-app-close-body = Changes you made in it may not be saved.
web-app-close-anyway = Close anyway
web-app-missing-location = The app asked for your location. Lingram does not share it with mini apps.
web-app-missing-qr = The app asked to scan a QR code, which Lingram cannot do.
web-app-missing-story = The app asked to share to a story, which Lingram does not support.
web-app-missing-inline = The app asked to start an inline query in another chat, which Lingram does not support.
web-app-missing-fullscreen = The app asked for full screen, which Lingram does not use.
web-app-missing-emoji-status = The app asked to set your emoji status, which Lingram does not support.
web-app-missing-prepared = The app asked to send a prepared message, which Lingram does not support.
web-app-missing-chat = The app asked you to choose a chat, which Lingram does not support.
web-app-missing-clipboard = The app asked to read your clipboard. Lingram does not allow that.
