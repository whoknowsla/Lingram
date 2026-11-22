# Signing in to Telegram, and paying a bot's invoice.

## Sign-in: the phone number

# An example shown in the empty phone number field.
auth-phone-placeholder = +1 555 123 4567
auth-phone-label = Phone number
auth-phone-heading = Enter your phone number
auth-qr-choice = Sign in with QR code
auth-qr-choice-description = Secondary sign-in method. Phone number is the default
auth-change-phone = Change phone number
auth-keep-phone = Back without changing the number

## Sign-in: the QR code

auth-qr-image = Telegram sign-in QR code
# The path through the Telegram app on the phone; it names that app's own
# menu items as they appear there.
auth-qr-image-description = Scan this code from Settings, Devices, Link Desktop Device in Telegram on your phone
auth-qr-link = QR sign-in link, read only
auth-qr-heading = Scan this QR code with Telegram on your phone
auth-qr-copy = Copy sign-in link
# The Copy sign-in link button's description. It repeats the instruction the
# QR code itself carries (auth-qr-image-description), so someone who reaches
# the button first hears it too; it names the same menu items of the Telegram
# app on the phone.
auth-qr-copy-description = Scan the QR code from Settings, Devices, Link Desktop Device in Telegram on your phone
auth-qr-copied = Sign-in link copied
auth-qr-not-drawn = The QR code could not be drawn. Copy the sign-in link instead.
# The way back from the QR code to the phone number. Telegram takes no number
# at this step, so the sign-in is started over; the description says what
# that costs.
auth-qr-use-phone = Use a phone number instead
auth-qr-use-phone-description = This QR code stops working and sign-in starts again from the phone number
# Shown, and said, while the sign-in is being started over.
auth-restarting = Starting sign-in again…
# $reason says why, completing the sentence: accounts-busy and the messages
# beside it, or Telegram's own error.
auth-restart-failed = Could not go back to the phone number: { $reason }

## Sign-in: the code

auth-code-heading = Enter the code
# $length is the number of digits; $via is how the code was delivered:
# "Telegram", "SMS", "phone call"…
auth-code-heading-length = Enter the { $length }-digit code sent via { $via }
auth-code-heading-via = Enter the code sent via { $via }
auth-sign-in = Sign in
auth-code-resend = Resend code
auth-code-resent = A new code was requested

## Sign-in: the email address

# An example shown in the empty email field.
auth-email-placeholder = name@example.com
auth-email-label = Email address
auth-email-heading = Enter your email address
auth-email-code-heading = Enter the email code
# $length is the number of digits; $pattern is the email address with part of
# it hidden: "j***@example.com".
auth-email-code-heading-length-pattern = Enter the { $length }-digit code sent to { $pattern }
auth-email-code-heading-length = Enter the { $length }-digit email code
auth-email-code-heading-pattern = Enter the code sent to { $pattern }
auth-email-code-resend = Resend email code
auth-email-code-resent = A new email code was requested

## Sign-in: the two-step verification password

auth-password-label = Two-step password
auth-password-heading = Enter your two-step verification password
# $hint is the hint the user chose for their own password.
auth-password-heading-hint = Enter your password (hint: { $hint })
auth-password-forgot = Forgot password?
auth-recovery-code-label = Password recovery code
auth-recovery-code-heading = Enter the recovery code
# $pattern is the recovery email address with part of it hidden.
auth-recovery-code-heading-pattern = Enter the recovery code sent to { $pattern }
auth-back-to-password = Back to password
auth-new-password-group = New password details
auth-new-password-label = New two-step password, leave empty to remove it
auth-new-password-hint = New password hint
auth-new-password-heading = Choose a new password
auth-recover-account = Recover account
# Asked when the new two-step password was left empty, which TDLib takes as
# removing two-step verification.
auth-remove-password-question = Remove two-step verification?
auth-remove-password-body = No new password was typed. Recovering the account without one turns two-step verification off, and signing in will then need only the code Telegram sends.
auth-remove-password = Remove password

## Sign-in: a new account

auth-register-group = Your name
auth-first-name = First name
auth-last-name = Last name
auth-register-heading = Create your account
auth-register = Register

## Sign-in: waiting, and the way out

auth-connecting = Connecting to Telegram…
# $name is TDLib's internal name for the step, shown as it is.
auth-unsupported-step = Unsupported authorization step: { $name }
# The button that keeps a database that will not open under a new name and
# starts the account over.
auth-set-aside = Set aside and sign in again
# The description of the button that cancels adding an account.
auth-cancel-description = Escape does the same

## Payment: loading and the first step

payment-loading = Loading secure checkout
# $error is the reason Telegram gave.
payment-form-failed = Could not load the payment form: { $error }
payment-form-unsupported = Telegram returned a payment form this version cannot process
# $count is a number of Telegram Stars, the in-app currency.
payment-stars-cost = { $count ->
    [one] Cost: { $count } Telegram Star.
   *[other] Cost: { $count } Telegram Stars.
}
# The button that pays; $count is the same number of Telegram Stars, passed as
# a number so the variants can choose by it.
payment-stars-pay = { $count ->
    [one] Pay { $count } Star
   *[other] Pay { $count } Stars
}
payment-test-invoice = This is a test invoice; no real charge will be made.
# The button that goes on to pay; $amount is the price with its currency.
payment-continue-amount = Continue, { $amount }
payment-provider-web-form = This payment provider gives no form to pay with, so the invoice cannot be paid here
payment-provider-unknown = This invoice uses an unknown payment provider
payment-checking-card = Checking card details with the payment provider
payment-provider-task-stopped = The payment provider task stopped unexpectedly
# One line of the price list: $label is the seller's name for the part,
# $amount its price.
payment-price-part = { $label }: { $amount }
# The last line of the price list; $amount is the total with its currency.
payment-total = Total: { $amount }

## Payment: the terms

payment-terms-not-web = The seller's payment terms are not a web address, so this payment cannot continue
payment-terms-heading = Payment terms
payment-terms-body = Read and accept the seller's payment terms before continuing.
payment-terms-body-recurring = This is a recurring payment. Read and accept its recurring-payment terms before continuing.
payment-terms-read = Read payment terms in browser
payment-terms-accept = I accept the payment terms
payment-terms-group = Payment terms acceptance

## Payment: order information

payment-order-heading = Order information
payment-order-body = The seller needs these details to process the invoice.
payment-order-name = Name
payment-order-phone = Phone number
payment-order-email = Email address
payment-order-country = Shipping country code
# Not every address has one, so this field may be left empty; if the address
# needs one, checking the order information says so.
payment-order-state = Shipping state or region (if any)
payment-order-city = Shipping city
payment-order-street1 = Shipping address line 1
payment-order-street2 = Shipping address line 2 (optional)
payment-order-postal = Shipping postal code
payment-order-save = Save order information
payment-order-save-subtitle = Telegram can fill it in for a future payment
payment-order-group = Order information fields
payment-order-need-name = Enter your name
payment-order-need-phone = Enter your phone number
payment-order-need-email = Enter a valid email address
payment-order-need-country = Enter a two-letter shipping country code
payment-order-need-city = Enter the shipping city
payment-order-need-street = Enter the first shipping address line
payment-order-need-postal = Enter the shipping postal code
# $error is the reason the seller's bot gave.
payment-order-refused = The seller did not accept the order information: { $error }

## Payment: shipping

payment-shipping-method = Shipping method
payment-shipping-body = Choose one delivery method. Use Up and Down to change the selection.
payment-shipping-none = Choose a shipping method
# $title is the seller's name for the option, $amount its price.
payment-shipping-option = { $title }, { $amount }

## Payment: the card

payment-card-heading = Card information
payment-card-body = Card details go directly to Telegram's selected payment provider and are not stored by Lingram.
payment-card-number = Card number
payment-card-expiry = Expiry date, month slash year
payment-card-security-code = Security code
payment-card-holder = Cardholder name
payment-card-country = Billing country code
payment-card-postal = Billing postal code
payment-card-save = Save card with Telegram
payment-card-save-subtitle = Lingram never stores the card details
payment-card-group = Card information fields

## Payment: review and result
## The review reads these sentences one after another.

payment-review-heading = Review payment
# $amount is the total with its currency, $seller the seller's name,
# $product what is bought, $card the card: "Visa ending in 4242".
payment-review-pay = Pay { $amount } to { $seller } for { $product } using { $card }.
payment-review-pay-unknown-seller = Pay { $amount } to the seller for { $product } using { $card }.
# $provider is the payment provider's name.
payment-review-provider = Payment is processed by { $provider }.
payment-review-provider-unknown = Payment is processed by the payment provider.
payment-review-trust = Only continue if you trust the seller.
# The review's confirm button; $amount is the total with its currency.
payment-pay-amount = Pay { $amount }
payment-submitting = Submitting payment
# $error is the reason Telegram gave for refusing the payment, as it gave it.
payment-failed = Payment failed: { $error }
payment-successful = Payment successful
payment-not-completed = The payment was not completed
# The invoice's price and shipping add up to more than can be represented.
payment-total-invalid = The total of this invoice cannot be worked out, so it cannot be paid
payment-verification-not-web = The payment provider asked to open something that is not a web page; it was not opened and the payment was not completed
# $error is the desktop's own reason.
payment-verification-failed = Could not open payment verification: { $error }
payment-verification-opened = Payment verification opened in your web browser

## Paying in other ways: saved cards, the provider's own form, tips and the
## bank's check, which open in Lingram's web window.

payment-method-heading = How do you want to pay?
payment-method-body = Choose a saved card, a new card, or another way the seller offers.
payment-method-new-card = New card
# $card is the saved card's title, such as "Visa *4242".
payment-method-saved = Saved card { $card }
payment-web-form-heading = Card details
# $error says why no web page can be shown.
payment-web-unavailable = The payment provider's card form could not be opened: { $error }
payment-web-card = Card from the payment provider's form
payment-web-form-close-heading = Close the card form?
payment-web-form-close-body = What you typed in it is lost, and nothing is paid.
payment-web-form-close-confirm = Close form
payment-save-card-heading = Save this card?
payment-save-card-body = Telegram can keep { $card } for later payments. You will need your two-step verification password to use it.
payment-save-card-no = Don't save
payment-save-card-yes = Save card
payment-password-heading = Two-step verification password
payment-password-body = To pay with { $card }, enter your two-step verification password. Paying with saved cards is then allowed for half an hour.
payment-password-field = Two-step verification password
payment-password-empty = Enter your password
payment-password-wrong = That password is not correct
payment-password-failed = Paying with the saved card was refused: { $error }
payment-tip-heading = Add a tip?
# $maximum is the largest tip the seller accepts, with its currency.
payment-tip-body = The seller accepts a tip of up to { $maximum }.
payment-tip-none = No tip
payment-tip-other = Other amount…
payment-tip-other-heading = Tip amount
# $currency is the invoice's currency code.
payment-tip-amount = Tip in { $currency }
payment-tip-not-a-number = Enter an amount, for example 2.50
payment-tip-too-high = That is more than the seller accepts
# Added to the review when a tip was chosen.
payment-review-tip = This includes a tip of { $tip }.
payment-verification-heading = Payment check
payment-verification-in-app = Your bank asks you to confirm the payment. The check opens in a Lingram window.
payment-verification-returned = The bank's check is finished. When the payment goes through, the seller's bot confirms it in the chat.
payment-verification-closed = The bank's check was closed. If you completed it, the seller's bot confirms the payment in the chat.
