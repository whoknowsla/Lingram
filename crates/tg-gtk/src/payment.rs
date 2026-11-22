//! Accessible checkout for bot invoices.
//!
//! Every field is a real labelled row, every changing validation message is a
//! status, and every irreversible send has a cancel-default review dialog.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::gio;
use tg_core::mini_app::InvoiceStatus;
use tg_core::payment::{
    self, Address, CardInput, InputInvoice, Invoice, OrderInfo, PaymentCredentials, PaymentForm,
    PaymentFormKind, PaymentProvider, RegularPaymentForm, SavedCredentials, ShippingOption,
    ValidatedOrderInfo,
};
use tg_core::session::PaymentSubmission;
use tg_core::types::{ChatId, MessageId};
use tg_core::web::WebPurpose;
use tg_core::Session;
use tg_i18n::t;
use zeroize::Zeroizing;

use crate::announcer::{Announcer, Class};
use crate::web_window::{WebWindow, WebWindowConfig};

struct Ctx {
    window: gtk::Window,
    session: Arc<Session>,
    announcer: Announcer,
    invoice: InputInvoice,
    set_modal: Rc<dyn Fn(bool)>,
    restore_focus: Rc<dyn Fn()>,
}

/// Starts checkout for an invoice message without blocking GTK. `set_modal`
/// plugs the whole flow into the chat's Escape ladder, including the short
/// provider-network step.
pub(crate) fn start(
    window: &gtk::Window,
    session: &Arc<Session>,
    announcer: &Announcer,
    chat_id: ChatId,
    message_id: MessageId,
    set_modal: Rc<dyn Fn(bool)>,
    restore_focus: Rc<dyn Fn()>,
) {
    start_invoice(
        window,
        session,
        announcer,
        InputInvoice::Message {
            chat_id,
            message_id,
        },
        set_modal,
        restore_focus,
        None,
    );
}

/// Starts checkout for any invoice: a message's, one named by a link, or a
/// mini app's. `on_finished` is told how it ended — a mini app waits for that
/// answer.
pub(crate) fn start_invoice(
    window: &gtk::Window,
    session: &Arc<Session>,
    announcer: &Announcer,
    invoice: InputInvoice,
    set_modal: Rc<dyn Fn(bool)>,
    restore_focus: Rc<dyn Fn()>,
    on_finished: Option<Rc<dyn Fn(InvoiceStatus)>>,
) {
    let ctx = Rc::new(Ctx {
        window: window.clone(),
        session: Arc::clone(session),
        announcer: announcer.clone(),
        invoice,
        set_modal,
        restore_focus,
    });
    (ctx.set_modal)(true);
    ctx.announcer.announce(Class::Info, &t!("payment-loading"));
    glib::spawn_future_local(async move {
        // The provider's own form, if there is one, follows the light or
        // dark appearance in force.
        let theme = tg_core::web::theme_parameters(adw::StyleManager::default().is_dark());
        let result = match ctx.session.payment_form(&ctx.invoice, Some(theme)).await {
            Ok(form) => checkout(&ctx, form).await,
            Err(error) => Err(t!("payment-form-failed", error = error.to_string())),
        };
        (ctx.set_modal)(false);
        (ctx.restore_focus)();
        let status = match &result {
            Ok(status) => *status,
            Err(_) => InvoiceStatus::Failed,
        };
        if let Err(message) = result {
            tracing::warn!("payment flow failed");
            ctx.announcer.announce(Class::Urgent, &message);
        }
        if let Some(on_finished) = on_finished {
            on_finished(status);
        }
    });
}

async fn checkout(ctx: &Rc<Ctx>, form: PaymentForm) -> Result<InvoiceStatus, String> {
    match form.kind.clone() {
        PaymentFormKind::Regular(regular) => regular_checkout(ctx, &form, *regular).await,
        PaymentFormKind::Stars { star_count } => stars_checkout(ctx, &form, star_count, None).await,
        PaymentFormKind::StarSubscription { star_count, period } => {
            stars_checkout(ctx, &form, star_count, Some(period)).await
        }
        PaymentFormKind::Unsupported(_) => Err(t!("payment-form-unsupported")),
    }
}

async fn stars_checkout(
    ctx: &Rc<Ctx>,
    form: &PaymentForm,
    star_count: i64,
    period: Option<i32>,
) -> Result<InvoiceStatus, String> {
    // Two sentences of their own: the cost, then how often it renews.
    let cost = t!("payment-stars-cost", count = star_count);
    let cost = match period.filter(|seconds| *seconds > 0) {
        Some(seconds) => format!("{cost} {}", tg_summary::star_subscription_renewal(seconds)),
        None => cost,
    };
    let body = format!("{}\n\n{cost}", form.product.description);
    let dialog = review_dialog(
        &form.product.title,
        &body,
        &t!("payment-stars-pay", count = star_count),
    );
    if dialog.choose_future(Some(&ctx.window)).await != "pay" {
        return Ok(InvoiceStatus::Cancelled);
    }
    // A Stars form: no order information, nothing shipped, no credentials.
    submit(
        ctx,
        PaymentSubmission {
            payment_form_id: form.id,
            order_info_id: "",
            shipping_option_id: "",
            credentials: None,
            tip_amount: 0,
        },
    )
    .await
}

async fn regular_checkout(
    ctx: &Rc<Ctx>,
    form: &PaymentForm,
    regular: RegularPaymentForm,
) -> Result<InvoiceStatus, String> {
    let invoice = &regular.invoice;
    let initial_total = payment::format_amount(invoice.subtotal(), &invoice.currency);
    let test_notice = if invoice.is_test {
        format!("\n\n{}", t!("payment-test-invoice"))
    } else {
        String::new()
    };
    let body = format!(
        "{}\n\n{}{}",
        form.product.description,
        price_breakdown(invoice),
        test_notice
    );
    let dialog = continue_dialog(
        &form.product.title,
        &body,
        &t!("payment-continue-amount", amount = initial_total),
    );
    if dialog.choose_future(Some(&ctx.window)).await != "continue" {
        return Ok(InvoiceStatus::Cancelled);
    }

    // Asked before anything is collected: an invoice paid only in a way this
    // client has no means for is said so at once.
    let methods = payment_methods(&regular);
    if methods.is_empty() {
        return Err(match regular.provider {
            PaymentProvider::Other { .. } => t!("payment-provider-web-form"),
            _ => t!("payment-provider-unknown"),
        });
    }

    if !accept_terms(ctx, invoice).await {
        return Ok(InvoiceStatus::Cancelled);
    }

    let Some((order_info_id, shipping_id, shipping_amount)) =
        collect_order(ctx, invoice, regular.saved_order_info.as_ref()).await?
    else {
        return Ok(InvoiceStatus::Cancelled);
    };
    let Some(tip) = choose_tip(ctx, invoice).await else {
        return Ok(InvoiceStatus::Cancelled);
    };
    // Checked, not saturated: a capped total would be reviewed as a sum the
    // server will not charge. Worked out before any card is asked for.
    let total = invoice
        .subtotal()
        .checked_add(shipping_amount)
        .and_then(|total| total.checked_add(tip))
        .ok_or_else(|| t!("payment-total-invalid"))?;

    let Some(method) = choose_method(ctx, &methods).await else {
        return Ok(InvoiceStatus::Cancelled);
    };
    let Some((credentials, card_title)) = credentials_for(ctx, &regular, method).await? else {
        return Ok(InvoiceStatus::Cancelled);
    };

    if !review_regular_payment(ctx, form, &regular, &card_title, total, tip).await {
        return Ok(InvoiceStatus::Cancelled);
    }
    submit(
        ctx,
        PaymentSubmission {
            payment_form_id: form.id,
            order_info_id: &order_info_id,
            shipping_option_id: &shipping_id,
            credentials: Some(&credentials),
            tip_amount: tip,
        },
    )
    .await
}

/// One way to pay a regular invoice.
#[derive(Debug, Clone)]
enum PaymentMethod {
    /// A card saved with Telegram before; needs the temporary password.
    Saved(SavedCredentials),
    /// A new card typed into Lingram's own form, for a provider whose
    /// tokenization this client performs.
    NewCard,
    /// The provider's own web form, or one of the invoice's additional
    /// payment options: title and address.
    WebForm { title: String, url: String },
}

/// Every way the invoice can be paid here, saved cards first.
fn payment_methods(regular: &RegularPaymentForm) -> Vec<PaymentMethod> {
    let mut methods: Vec<PaymentMethod> = regular
        .saved_credentials
        .iter()
        .filter(|saved| !saved.id.is_empty())
        .cloned()
        .map(PaymentMethod::Saved)
        .collect();
    match &regular.provider {
        PaymentProvider::Stripe { .. } | PaymentProvider::SmartGlocal { .. } => {
            methods.push(PaymentMethod::NewCard);
        }
        PaymentProvider::Other { url } if !url.is_empty() => methods.push(PaymentMethod::WebForm {
            title: t!("payment-method-new-card"),
            url: url.clone(),
        }),
        PaymentProvider::Other { .. } | PaymentProvider::Unsupported(_) => {}
    }
    methods.extend(
        regular
            .additional_options
            .iter()
            .filter(|option| !option.url.is_empty())
            .map(|option| PaymentMethod::WebForm {
                title: tg_core::text::sanitize_spoken(&option.title),
                url: option.url.clone(),
            }),
    );
    methods
}

fn method_label(method: &PaymentMethod) -> String {
    match method {
        PaymentMethod::Saved(saved) => {
            let card = tg_core::text::sanitize_spoken(&saved.title);
            t!("payment-method-saved", card = card.as_str())
        }
        PaymentMethod::NewCard => t!("payment-method-new-card"),
        PaymentMethod::WebForm { title, .. } => title.clone(),
    }
}

/// Asks how to pay when there is more than one way; one way is taken as it
/// is. `None` when the user cancelled.
async fn choose_method(ctx: &Rc<Ctx>, methods: &[PaymentMethod]) -> Option<PaymentMethod> {
    if let [only] = methods {
        return Some(only.clone());
    }
    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-method-heading")),
        Some(&t!("payment-method-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    for (index, method) in methods.iter().enumerate() {
        dialog.add_response(&format!("method-{index}"), &method_label(method));
    }
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let answer = dialog.choose_future(Some(&ctx.window)).await;
    let index: usize = answer.strip_prefix("method-")?.parse().ok()?;
    methods.get(index).cloned()
}

/// The credentials and the card's title for the chosen method. `Ok(None)`
/// when the user stopped.
async fn credentials_for(
    ctx: &Rc<Ctx>,
    regular: &RegularPaymentForm,
    method: PaymentMethod,
) -> Result<Option<(PaymentCredentials, String)>, String> {
    match method {
        PaymentMethod::Saved(saved) => {
            let title = tg_core::text::sanitize_spoken(&saved.title);
            if !unlock_saved_card(ctx, &title).await? {
                return Ok(None);
            }
            Ok(Some((PaymentCredentials::Saved { id: saved.id }, title)))
        }
        PaymentMethod::NewCard => {
            let Some((card, allow_save)) =
                collect_card(ctx, &regular.provider, regular.can_save_credentials).await
            else {
                return Ok(None);
            };
            ctx.announcer
                .announce(Class::Info, &t!("payment-checking-card"));
            let tokenized = tg_core::runtime()
                .spawn(payment::tokenize_card(
                    regular.provider.clone(),
                    card,
                    allow_save,
                ))
                .await
                .map_err(|_| t!("payment-provider-task-stopped"))?
                .map_err(|error| error.to_string())?;
            Ok(Some((tokenized.credentials, tokenized.title)))
        }
        PaymentMethod::WebForm { url, .. } => {
            web_form_credentials(ctx, &url, regular.can_save_credentials).await
        }
    }
}

/// Opens the provider's own card form in Lingram's web window and waits for
/// it to hand back its token (`payment_form_submit`), or for the window to
/// close. The card number is typed into the provider's page and never seen
/// by Lingram; what comes back is the provider's token for Telegram.
async fn web_form_credentials(
    ctx: &Rc<Ctx>,
    url: &str,
    can_save: bool,
) -> Result<Option<(PaymentCredentials, String)>, String> {
    let (sender, receiver) =
        tokio::sync::oneshot::channel::<Option<tg_core::web::WebFormCredentials>>();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let handle: Rc<RefCell<Option<crate::web_window::WeakWebWindow>>> = Rc::new(RefCell::new(None));
    let window = WebWindow::open(
        &ctx.window,
        &ctx.announcer,
        WebWindowConfig {
            purpose: WebPurpose::PaymentForm,
            heading: t!("payment-web-form-heading"),
            // A provider that sends the page back to Telegram has finished
            // without a card for this checkout.
            on_telegram_link: Rc::new({
                let handle = Rc::clone(&handle);
                move |_| {
                    if let Some(window) = handle.borrow().as_ref().and_then(|weak| weak.upgrade()) {
                        window.close();
                    }
                }
            }),
            on_bridge: Some(Rc::new({
                let sender = Rc::clone(&sender);
                let handle = Rc::clone(&handle);
                move |raw: String| {
                    let Some(relayed) = tg_core::web::parse_relay(&raw) else {
                        return;
                    };
                    let Some(credentials) = tg_core::web::payment_form_submit(&relayed.message)
                    else {
                        return;
                    };
                    if let Some(sender) = sender.borrow_mut().take() {
                        let _ = sender.send(Some(credentials));
                    }
                    if let Some(window) = handle.borrow().as_ref().and_then(|weak| weak.upgrade()) {
                        window.close();
                    }
                }
            })),
        },
    )
    .map_err(|error| t!("payment-web-unavailable", error = error.as_str()))?;
    *handle.borrow_mut() = Some(window.weak());
    // Escape is the window's key before it is the page's, so the one press
    // meant for a suggestion list in the form would throw the card away.
    // Closing is asked, and staying is the default; the provider finishing
    // closes it without asking.
    window.set_close_guard(Some(Rc::new({
        let handle = Rc::clone(&handle);
        let asking = Rc::new(std::cell::Cell::new(false));
        move || {
            let Some(window) = handle.borrow().as_ref().and_then(|weak| weak.upgrade()) else {
                return true;
            };
            if asking.replace(true) {
                return false;
            }
            let dialog = adw::AlertDialog::new(
                Some(&t!("payment-web-form-close-heading")),
                Some(&t!("payment-web-form-close-body")),
            );
            dialog.add_response("stay", &t!("web-stay"));
            dialog.add_response("close", &t!("payment-web-form-close-confirm"));
            dialog.set_default_response(Some("stay"));
            dialog.set_close_response("stay");
            let parent = window.window();
            let weak = window.weak();
            let asking = Rc::clone(&asking);
            glib::spawn_future_local(async move {
                let answer = dialog.choose_future(Some(&parent)).await;
                asking.set(false);
                if answer == "close" {
                    if let Some(window) = weak.upgrade() {
                        window.close();
                    }
                }
            });
            false
        }
    })));
    window.connect_closed({
        let sender = Rc::clone(&sender);
        move || {
            if let Some(sender) = sender.borrow_mut().take() {
                let _ = sender.send(None);
            }
        }
    });
    window.load_uri(url);
    let Some(credentials) = receiver.await.ok().flatten() else {
        return Ok(None);
    };
    let title = if credentials.title.is_empty() {
        t!("payment-web-card")
    } else {
        credentials.title.clone()
    };
    let allow_save = can_save && ask_save_card(ctx, &title).await;
    Ok(Some((
        PaymentCredentials::New {
            data: credentials.data.as_str().to_owned(),
            allow_save,
        },
        title,
    )))
}

/// Whether to keep a card typed into a provider's form for later payments.
/// No is the default: keeping it is a choice to make, not a side effect.
async fn ask_save_card(ctx: &Rc<Ctx>, title: &str) -> bool {
    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-save-card-heading")),
        Some(&t!("payment-save-card-body", card = title)),
    );
    dialog.add_response("no", &t!("payment-save-card-no"));
    dialog.add_response("yes", &t!("payment-save-card-yes"));
    dialog.set_default_response(Some("no"));
    dialog.set_close_response("no");
    dialog.choose_future(Some(&ctx.window)).await == "yes"
}

/// A saved card is paid with only while a temporary password is set, made
/// from the account's two-step verification password. Asks for it when none
/// is valid; a wrong password is said and asked again. `Ok(false)` when the
/// user cancelled.
async fn unlock_saved_card(ctx: &Rc<Ctx>, card: &str) -> Result<bool, String> {
    if ctx
        .session
        .temporary_password_is_valid()
        .await
        .unwrap_or(false)
    {
        return Ok(true);
    }
    let mut problem: Option<String> = None;
    loop {
        let dialog = adw::AlertDialog::new(
            Some(&t!("payment-password-heading")),
            Some(&t!("payment-password-body", card = card)),
        );
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("continue", &t!("common-continue"));
        dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("continue"));
        dialog.set_close_response("cancel");
        let entry = gtk::PasswordEntry::builder()
            .show_peek_icon(false)
            .activates_default(true)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&t!(
            "payment-password-field"
        ))]);
        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        if let Some(problem) = &problem {
            let label = status_label();
            label.set_label(problem);
            // Re-readable, not only said once.
            label.set_visible(true);
            content.append(&label);
        }
        content.append(&entry);
        dialog.set_extra_child(Some(&content));
        if let Some(problem) = &problem {
            ctx.announcer.announce(Class::Urgent, problem);
        }
        let answer = dialog.choose_future(Some(&ctx.window)).await;
        let password = secret_text(&entry);
        crate::member_edit::wipe_password(&entry);
        if answer != "continue" {
            return Ok(false);
        }
        if password.is_empty() {
            problem = Some(t!("payment-password-empty"));
            continue;
        }
        match ctx.session.create_temporary_password(password).await {
            Ok(()) => return Ok(true),
            Err(error) if error.to_string().contains("PASSWORD_HASH_INVALID") => {
                problem = Some(t!("payment-password-wrong"));
            }
            Err(error) => {
                return Err(t!("payment-password-failed", error = error.to_string()));
            }
        }
    }
}

/// The tip, when the invoice takes one: no tip, a suggested amount or
/// another amount up to the invoice's maximum. `None` when the user
/// cancelled.
async fn choose_tip(ctx: &Rc<Ctx>, invoice: &Invoice) -> Option<i64> {
    if invoice.max_tip_amount <= 0 {
        return Some(0);
    }
    let maximum = payment::format_amount(invoice.max_tip_amount, &invoice.currency);
    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-tip-heading")),
        Some(&t!("payment-tip-body", maximum = maximum.as_str())),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("none", &t!("payment-tip-none"));
    let suggested: Vec<i64> = invoice
        .suggested_tip_amounts
        .iter()
        .copied()
        .filter(|tip| payment::valid_tip(*tip, invoice) && *tip > 0)
        .take(4)
        .collect();
    for (index, tip) in suggested.iter().enumerate() {
        dialog.add_response(
            &format!("tip-{index}"),
            &payment::format_amount(*tip, &invoice.currency),
        );
    }
    dialog.add_response("other", &t!("payment-tip-other"));
    dialog.set_default_response(Some("none"));
    dialog.set_close_response("cancel");
    let answer = dialog.choose_future(Some(&ctx.window)).await;
    match answer.as_str() {
        "none" => Some(0),
        "other" => custom_tip(ctx, invoice).await,
        other => other
            .strip_prefix("tip-")
            .and_then(|index| index.parse::<usize>().ok())
            .and_then(|index| suggested.get(index).copied()),
    }
}

/// Another tip, typed in the currency's ordinary units and checked against
/// the maximum before the dialog closes.
async fn custom_tip(ctx: &Rc<Ctx>, invoice: &Invoice) -> Option<i64> {
    let maximum = payment::format_amount(invoice.max_tip_amount, &invoice.currency);
    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-tip-other-heading")),
        Some(&t!("payment-tip-body", maximum = maximum.as_str())),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("continue", &t!("common-continue"));
    dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("continue"));
    dialog.set_close_response("cancel");
    dialog.set_response_enabled("continue", false);
    let entry = adw::EntryRow::builder()
        .title(t!(
            "payment-tip-amount",
            currency = invoice.currency.to_ascii_uppercase()
        ))
        .build();
    let status = status_label();
    let group = form_group(&t!("payment-tip-heading"));
    group.append(&entry);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&group);
    content.append(&status);
    dialog.set_extra_child(Some(&content));
    let invoice_for_check = invoice.clone();
    entry.connect_changed({
        let dialog = dialog.downgrade();
        let status = status.downgrade();
        move |entry| {
            let (Some(dialog), Some(status)) = (dialog.upgrade(), status.upgrade()) else {
                return;
            };
            let parsed = payment::parse_amount(&entry.text(), &invoice_for_check.currency);
            let problem = match parsed {
                None if entry.text().trim().is_empty() => Some(String::new()),
                None => Some(t!("payment-tip-not-a-number")),
                Some(tip) if !payment::valid_tip(tip, &invoice_for_check) => {
                    Some(t!("payment-tip-too-high"))
                }
                Some(_) => None,
            };
            let text = problem.as_deref().unwrap_or("");
            status.set_label(text);
            // A hidden label is not in the accessibility tree: the reason
            // Continue cannot be pressed has to be there to be read.
            status.set_visible(!text.is_empty());
            dialog.set_response_enabled("continue", problem.is_none());
        }
    });
    if dialog.choose_future(Some(&ctx.window)).await != "continue" {
        return None;
    }
    payment::parse_amount(&entry.text(), &invoice.currency)
        .filter(|tip| payment::valid_tip(*tip, invoice))
}

fn continue_dialog(heading: &str, body: &str, action: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("continue", action);
    dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog
}

fn review_dialog(heading: &str, body: &str, action: &str) -> adw::AlertDialog {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("pay", action);
    dialog.set_response_appearance("pay", adw::ResponseAppearance::Suggested);
    // Enter must never charge merely because the dialog appeared.
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog
}

fn price_breakdown(invoice: &Invoice) -> String {
    let mut lines: Vec<String> = invoice
        .price_parts
        .iter()
        .map(|part| {
            t!(
                "payment-price-part",
                label = part.label.as_str(),
                amount = payment::format_amount(part.amount, &invoice.currency)
            )
        })
        .collect();
    lines.push(t!(
        "payment-total",
        amount = payment::format_amount(invoice.subtotal(), &invoice.currency)
    ));
    lines.join("\n")
}

async fn accept_terms(ctx: &Rc<Ctx>, invoice: &Invoice) -> bool {
    let url = if !invoice.recurring_terms_url.is_empty() {
        &invoice.recurring_terms_url
    } else if !invoice.terms_url.is_empty() {
        &invoice.terms_url
    } else {
        return true;
    };
    // The terms must be readable before they can be accepted, and the link is
    // the seller's own string: a non-web address is refused, not opened.
    let Some(url) = tg_core::launch::web_url(url) else {
        ctx.announcer
            .announce(Class::Urgent, &t!("payment-terms-not-web"));
        return false;
    };

    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-terms-heading")),
        Some(&if invoice.recurring_terms_url.is_empty() {
            t!("payment-terms-body")
        } else {
            t!("payment-terms-body-recurring")
        }),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("continue", &t!("common-continue"));
    dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    dialog.set_response_enabled("continue", false);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let link = gtk::LinkButton::builder()
        .label(t!("payment-terms-read"))
        .uri(url)
        .halign(gtk::Align::Start)
        .build();
    let accepted = adw::SwitchRow::builder()
        .title(t!("payment-terms-accept"))
        .active(false)
        .build();
    // Weak, like every handler in these dialogs: the row is inside the dialog,
    // and a strong dialog here is a cycle that outlives the checkout.
    accepted.connect_active_notify({
        let dialog = dialog.downgrade();
        move |row| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_enabled("continue", row.is_active());
            }
        }
    });
    let group = form_group(&t!("payment-terms-group"));
    group.append(&accepted);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&link);
    content.append(&group);
    dialog.set_extra_child(Some(&form_scroller(&content)));
    dialog.choose_future(Some(&ctx.window)).await == "continue"
}

/// The order information and shipping choice: their ids and the shipping
/// cost, `Ok(None)` when the user cancelled — which is said by nobody, unlike
/// an `Err`, whose message is announced.
async fn collect_order(
    ctx: &Rc<Ctx>,
    invoice: &Invoice,
    saved: Option<&OrderInfo>,
) -> Result<Option<(String, String, i64)>, String> {
    if !invoice.needs_order_info() {
        return Ok(Some((String::new(), String::new(), 0)));
    }

    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-order-heading")),
        Some(&t!("payment-order-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("continue", &t!("common-continue"));
    dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let name = entry(&t!("payment-order-name"), invoice.need_name);
    let phone = entry(&t!("payment-order-phone"), invoice.need_phone_number);
    let email = entry(&t!("payment-order-email"), invoice.need_email_address);
    let country = entry(&t!("payment-order-country"), invoice.need_shipping_address);
    let state = entry(&t!("payment-order-state"), invoice.need_shipping_address);
    let city = entry(&t!("payment-order-city"), invoice.need_shipping_address);
    let street1 = entry(&t!("payment-order-street1"), invoice.need_shipping_address);
    let street2 = entry(&t!("payment-order-street2"), invoice.need_shipping_address);
    let postal = entry(&t!("payment-order-postal"), invoice.need_shipping_address);
    // Only what this invoice asks for is filled in. A saved phone number in a
    // row nobody sees is a phone number nobody agreed to hand over.
    if let Some(saved) = saved.map(|saved| requested_order_info(saved, invoice)) {
        name.set_text(&saved.name);
        phone.set_text(&saved.phone_number);
        email.set_text(&saved.email_address);
        if let Some(address) = &saved.shipping_address {
            country.set_text(&address.country_code);
            state.set_text(&address.state);
            city.set_text(&address.city);
            street1.set_text(&address.street_line1);
            street2.set_text(&address.street_line2);
            postal.set_text(&address.postal_code);
        }
    }
    let save = adw::SwitchRow::builder()
        .title(t!("payment-order-save"))
        .subtitle(t!("payment-order-save-subtitle"))
        .active(saved.is_some())
        .build();

    let group = form_group(&t!("payment-order-group"));
    for row in [
        &name, &phone, &email, &country, &state, &city, &street1, &street2, &postal,
    ] {
        group.append(row);
    }
    group.append(&save);
    let problem = status_label();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&group);
    content.append(&problem);
    dialog.set_extra_child(Some(&form_scroller(&content)));

    // The rows are read weakly: this closure is reached from their own
    // `changed` handlers, and the rows are owned by the dialog. The strong
    // references are this function's own, held until the dialog answers.
    let order = {
        let rows = [
            &name, &phone, &email, &country, &state, &city, &street1, &street2, &postal,
        ]
        .map(|row| row.downgrade());
        let invoice = (*invoice).clone();
        move || {
            // Trimmed here, where the form becomes the request: the checks
            // below already ignore surrounding spaces, so what is validated
            // and what the seller's bot receives are the same text.
            let [name, phone, email, country, state, city, street1, street2, postal] =
                rows.each_ref().map(|row| {
                    row.upgrade()
                        .map(|row| row.text().trim().to_owned())
                        .unwrap_or_default()
                });
            let entered = OrderInfo {
                name,
                phone_number: phone,
                email_address: email,
                shipping_address: Some(Address {
                    country_code: country.to_ascii_uppercase(),
                    state,
                    city,
                    street_line1: street1,
                    street_line2: street2,
                    postal_code: postal,
                }),
            };
            requested_order_info(&entered, &invoice)
        }
    };
    let order: Rc<dyn Fn() -> OrderInfo> = Rc::new(order);
    let revalidate: Rc<dyn Fn()> = {
        let dialog = dialog.downgrade();
        let problem = problem.downgrade();
        let order = Rc::clone(&order);
        let invoice = (*invoice).clone();
        Rc::new(move || {
            let (Some(dialog), Some(problem)) = (dialog.upgrade(), problem.upgrade()) else {
                return;
            };
            let order = order();
            let message = order_problem(&order, &invoice).unwrap_or_default();
            problem.set_label(&message);
            problem.set_visible(!message.is_empty());
            dialog.set_response_enabled("continue", message.is_empty());
        })
    };
    for row in [
        &name, &phone, &email, &country, &state, &city, &street1, &street2, &postal,
    ] {
        row.connect_changed({
            let revalidate = Rc::clone(&revalidate);
            move |_| revalidate()
        });
    }
    revalidate();

    if dialog.choose_future(Some(&ctx.window)).await != "continue" {
        return Ok(None);
    }
    let order = order();
    let validated = ctx
        .session
        .validate_order_info(&ctx.invoice, &order, save.is_active())
        .await
        .map_err(|error| t!("payment-order-refused", error = error.to_string()))?;
    choose_shipping(ctx, invoice, validated).await
}

/// `order` with every field the invoice did not ask for left out.
///
/// `validateOrderInfo` sends whatever it is given to the seller's bot. The
/// rows for fields the invoice does not need are hidden, but a saved order
/// filled them anyway, so a seller asking only for an address also received
/// the saved name, phone number and e-mail. This is the one place the form's
/// contents become the request, and it is cut to the request here.
fn requested_order_info(order: &OrderInfo, invoice: &Invoice) -> OrderInfo {
    let wanted = |needed: bool, value: &str| {
        if needed {
            value.to_owned()
        } else {
            String::new()
        }
    };
    OrderInfo {
        name: wanted(invoice.need_name, &order.name),
        phone_number: wanted(invoice.need_phone_number, &order.phone_number),
        email_address: wanted(invoice.need_email_address, &order.email_address),
        shipping_address: order
            .shipping_address
            .clone()
            .filter(|_| invoice.need_shipping_address),
    }
}

fn entry(title: &str, visible: bool) -> adw::EntryRow {
    adw::EntryRow::builder()
        .title(title)
        .visible(visible)
        .build()
}

fn status_label() -> gtk::Label {
    let label = gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .css_classes(["dim-label"])
        .visible(false)
        .build();
    label.set_accessible_role(gtk::AccessibleRole::Status);
    label
}

fn order_problem(order: &OrderInfo, invoice: &Invoice) -> Option<String> {
    if invoice.need_name && order.name.trim().is_empty() {
        return Some(t!("payment-order-need-name"));
    }
    if invoice.need_phone_number && order.phone_number.trim().is_empty() {
        return Some(t!("payment-order-need-phone"));
    }
    if invoice.need_email_address && !plausible_email(&order.email_address) {
        return Some(t!("payment-order-need-email"));
    }
    if let Some(address) = &order.shipping_address {
        if address.country_code.len() != 2
            || !address
                .country_code
                .bytes()
                .all(|byte| byte.is_ascii_alphabetic())
        {
            return Some(t!("payment-order-need-country"));
        }
        if address.city.trim().is_empty() {
            return Some(t!("payment-order-need-city"));
        }
        if address.street_line1.trim().is_empty() {
            return Some(t!("payment-order-need-street"));
        }
        if address.postal_code.trim().is_empty() {
            return Some(t!("payment-order-need-postal"));
        }
    }
    None
}

/// Whether `address` is shaped like an e-mail address: something before the
/// first `@`, and after it a domain with no space and no second `@`. Only
/// the shape — the seller's bot is the judge of the rest — so that a visibly
/// broken address (`a@`, `a@ @b`) is named here rather than refused later.
fn plausible_email(address: &str) -> bool {
    address
        .trim()
        .split_once('@')
        .is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.is_empty()
                && !domain.contains('@')
                && !domain.chars().any(char::is_whitespace)
        })
}

/// The shipping step of `collect_order`, with its meaning of `Ok(None)`.
async fn choose_shipping(
    ctx: &Rc<Ctx>,
    invoice: &Invoice,
    validated: ValidatedOrderInfo,
) -> Result<Option<(String, String, i64)>, String> {
    if validated.shipping_options.is_empty() {
        return Ok(Some((validated.id, String::new(), 0)));
    }
    let labels: Vec<String> = validated
        .shipping_options
        .iter()
        .map(|option| shipping_label(option, &invoice.currency))
        .collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let model = gtk::StringList::new(&label_refs);
    let drop_down = gtk::DropDown::builder().model(&model).selected(0).build();
    let label = gtk::Label::builder()
        .label(t!("payment-shipping-method"))
        .xalign(0.0)
        .build();
    drop_down.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&label);
    content.append(&drop_down);

    let dialog = continue_dialog(
        &t!("payment-shipping-method"),
        &t!("payment-shipping-body"),
        &t!("common-continue"),
    );
    dialog.set_extra_child(Some(&content));
    if dialog.choose_future(Some(&ctx.window)).await != "continue" {
        return Ok(None);
    }
    let index = drop_down.selected() as usize;
    let option = validated
        .shipping_options
        .get(index)
        .ok_or_else(|| t!("payment-shipping-none"))?;
    Ok(Some((validated.id, option.id.clone(), option.total())))
}

fn shipping_label(option: &ShippingOption, currency: &str) -> String {
    t!(
        "payment-shipping-option",
        title = option.title.as_str(),
        amount = payment::format_amount(option.total(), currency)
    )
}

async fn collect_card(
    ctx: &Rc<Ctx>,
    provider: &PaymentProvider,
    can_save: bool,
) -> Option<(CardInput, bool)> {
    let dialog = adw::AlertDialog::new(
        Some(&t!("payment-card-heading")),
        Some(&t!("payment-card-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("continue", &t!("common-continue"));
    dialog.set_response_appearance("continue", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let form = build_card_form(
        provider,
        can_save,
        Rc::new({
            // Weak: this is called from the card fields' own handlers, and
            // they are inside the dialog.
            let dialog = dialog.downgrade();
            move |valid| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.set_response_enabled("continue", valid);
                }
            }
        }),
    );
    dialog.set_extra_child(Some(&form_scroller(&form.content)));

    if dialog.choose_future(Some(&ctx.window)).await != "continue" {
        form.clear();
        return None;
    }
    let result = form.read();
    let allow_save = can_save && form.save.is_active();
    form.clear();
    Some((result, allow_save))
}

struct CardForm {
    content: gtk::Box,
    number: adw::EntryRow,
    expiry: adw::EntryRow,
    security_code: gtk::PasswordEntry,
    cardholder: adw::EntryRow,
    country: adw::EntryRow,
    postal: adw::EntryRow,
    save: adw::SwitchRow,
}

/// A field's text copied straight into a buffer that is wiped when dropped.
///
/// `EditableExt::text` hands back a `GString` — a second heap copy of the
/// card number or security code, freed without being cleared — and the
/// `String` made from it is a third. Reading GTK's own buffer here leaves one
/// copy, and that one is zeroized.
fn secret_text(editable: &impl IsA<gtk::Editable>) -> Zeroizing<String> {
    use gtk::glib::translate::ToGlibPtr;
    // SAFETY: `gtk_editable_get_text` returns the editable's own NUL-terminated
    // buffer, valid until the text next changes — which cannot happen before
    // this block ends, on the main thread that owns the widget. The borrow of
    // that buffer is copied out inside the block and never leaves it.
    unsafe {
        let raw = gtk::ffi::gtk_editable_get_text(editable.as_ref().to_glib_none().0);
        if raw.is_null() {
            return Zeroizing::new(String::new());
        }
        let bytes = std::ffi::CStr::from_ptr(raw).to_bytes();
        // GTK keeps an editable's text in UTF-8, so this copies the bytes
        // as they are. Were that ever broken, the replacement characters
        // would be refused by validation as what they are — not digits —
        // rather than the field reading as empty.
        Zeroizing::new(String::from_utf8_lossy(bytes).into_owned())
    }
}

impl CardForm {
    /// The one place the card fields are read, for validation as the user
    /// types and for the card that is finally tokenized.
    fn read(&self) -> CardInput {
        CardInput {
            number: secret_text(&self.number),
            expiry: self.expiry.text().to_string(),
            security_code: secret_text(&self.security_code),
            cardholder_name: self.cardholder.text().to_string(),
            country_code: self.country.text().to_string(),
            postal_code: self.postal.text().to_string(),
        }
    }

    /// Empties every field once the card has been read or abandoned.
    ///
    /// The visible fields sit on ordinary `GtkEntryBuffer`s, which overwrite
    /// deleted and reallocated text themselves, so emptying them is enough
    /// there. The security code's `GtkPasswordEntryBuffer` does not: it
    /// leaves deleted bytes behind its terminator until it is freed, so it is
    /// overwritten first, as the ownership transfer's password is.
    ///
    /// What GTK copies elsewhere is out of reach: the text layout and the
    /// undo history of the visible fields hold their own copies of what was
    /// typed, freed by GTK without being wiped, and no API offers to clear
    /// them.
    fn clear(&self) {
        self.number.set_text("");
        self.expiry.set_text("");
        crate::member_edit::wipe_password(&self.security_code);
        self.cardholder.set_text("");
        self.country.set_text("");
        self.postal.set_text("");
    }
}

fn build_card_form(
    provider: &PaymentProvider,
    can_save: bool,
    on_valid: Rc<dyn Fn(bool)>,
) -> Rc<CardForm> {
    let (need_name, need_country, need_postal) = match provider {
        PaymentProvider::Stripe {
            need_country,
            need_postal_code,
            need_cardholder_name,
            ..
        } => (*need_cardholder_name, *need_country, *need_postal_code),
        _ => (false, false, false),
    };
    let number = adw::EntryRow::builder()
        .title(t!("payment-card-number"))
        .input_purpose(gtk::InputPurpose::Digits)
        .build();
    let expiry = adw::EntryRow::builder()
        .title(t!("payment-card-expiry"))
        .input_purpose(gtk::InputPurpose::Digits)
        .build();
    let security_code = gtk::PasswordEntry::builder().show_peek_icon(false).build();
    let security_label = gtk::Label::builder()
        .label(t!("payment-card-security-code"))
        .xalign(0.0)
        .build();
    security_code.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        security_label.upcast_ref()
    ])]);
    let security_field = gtk::Box::new(gtk::Orientation::Vertical, 4);
    security_field.set_margin_top(6);
    security_field.set_margin_bottom(6);
    security_field.set_margin_start(12);
    security_field.set_margin_end(12);
    security_field.append(&security_label);
    security_field.append(&security_code);
    let security_row = gtk::ListBoxRow::builder()
        .child(&security_field)
        .activatable(false)
        .selectable(false)
        .focusable(false)
        .build();
    let cardholder = entry(&t!("payment-card-holder"), need_name);
    let country = entry(&t!("payment-card-country"), need_country);
    let postal = entry(&t!("payment-card-postal"), need_postal);
    let save = adw::SwitchRow::builder()
        .title(t!("payment-card-save"))
        .subtitle(t!("payment-card-save-subtitle"))
        .active(can_save)
        .visible(can_save)
        .build();

    let group = form_group(&t!("payment-card-group"));
    group.append(&number);
    group.append(&expiry);
    group.append(&security_row);
    group.append(&cardholder);
    group.append(&country);
    group.append(&postal);
    group.append(&save);
    let problem = status_label();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.append(&group);
    content.append(&problem);
    let form = Rc::new(CardForm {
        content,
        number,
        expiry,
        security_code,
        cardholder,
        country,
        postal,
        save,
    });
    // The fields' own handlers reach the form weakly: it owns them, and a
    // strong handle back would keep the whole card form — the security-code
    // field included — alive after the checkout had closed.
    let revalidate: Rc<dyn Fn()> = {
        let form = Rc::downgrade(&form);
        let problem = problem.downgrade();
        let provider = provider.clone();
        let on_valid = Rc::clone(&on_valid);
        Rc::new(move || {
            let (Some(form), Some(problem)) = (form.upgrade(), problem.upgrade()) else {
                return;
            };
            let message = payment::validate_card(form.read(), &provider)
                .err()
                .map(|problem| problem.message())
                .unwrap_or_default();
            problem.set_label(&message);
            problem.set_visible(!message.is_empty());
            on_valid(message.is_empty());
        })
    };
    let editables: [&gtk::Editable; 6] = [
        form.number.upcast_ref(),
        form.expiry.upcast_ref(),
        form.security_code.upcast_ref(),
        form.cardholder.upcast_ref(),
        form.country.upcast_ref(),
        form.postal.upcast_ref(),
    ];
    for editable in editables {
        editable.connect_changed({
            let revalidate = Rc::clone(&revalidate);
            move |_| revalidate()
        });
    }
    revalidate();
    form
}

fn form_scroller(content: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    gtk::ScrolledWindow::builder()
        .child(content)
        .focusable(false)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .max_content_height(440)
        .propagate_natural_height(true)
        .build()
}

fn form_group(name: &str) -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label(name)]);
    list
}

/// Actual checkout widgets, embedded by the account-free AT-SPI fixture.
pub(crate) fn accessibility_fixture() -> gtk::Widget {
    build_card_form(
        &PaymentProvider::Stripe {
            publishable_key: "fixture".into(),
            need_country: true,
            need_postal_code: true,
            need_cardholder_name: true,
        },
        true,
        Rc::new(|_| {}),
    )
    .content
    .clone()
    .upcast()
}

async fn review_regular_payment(
    ctx: &Rc<Ctx>,
    form: &PaymentForm,
    regular: &RegularPaymentForm,
    card_title: &str,
    total: i64,
    tip: i64,
) -> bool {
    let amount = payment::format_amount(total, &regular.invoice.currency);
    let mut body = review_body(
        &amount,
        user_name(ctx, form.seller_bot_user_id).as_deref(),
        &form.product.title,
        card_title,
        user_name(ctx, regular.payment_provider_user_id).as_deref(),
    );
    if tip > 0 {
        body = format!(
            "{body} {}",
            t!(
                "payment-review-tip",
                tip = payment::format_amount(tip, &regular.invoice.currency)
            )
        );
    }
    review_dialog(
        &t!("payment-review-heading"),
        &body,
        &t!("payment-pay-amount", amount = amount.as_str()),
    )
    .choose_future(Some(&ctx.window))
    .await
        == "pay"
}

/// The review's three sentences: what is paid to whom, who processes it, and
/// the warning. A seller or provider with no name known here is spoken of as
/// "the seller" / "the payment provider", in sentences of their own.
fn review_body(
    amount: &str,
    seller: Option<&str>,
    product: &str,
    card: &str,
    provider: Option<&str>,
) -> String {
    let pay = match seller {
        Some(seller) => t!(
            "payment-review-pay",
            amount = amount,
            seller = seller,
            product = product,
            card = card
        ),
        None => t!(
            "payment-review-pay-unknown-seller",
            amount = amount,
            product = product,
            card = card
        ),
    };
    let processed = match provider {
        Some(provider) => t!("payment-review-provider", provider = provider),
        None => t!("payment-review-provider-unknown"),
    };
    [pay, processed, t!("payment-review-trust")].join(" ")
}

fn user_name(ctx: &Rc<Ctx>, user_id: i64) -> Option<String> {
    ctx.session
        .store
        .user(user_id)
        .map(|user| user.full_name())
        .filter(|name| !name.trim().is_empty())
}

async fn submit(ctx: &Rc<Ctx>, submission: PaymentSubmission<'_>) -> Result<InvoiceStatus, String> {
    ctx.announcer
        .announce(Class::Info, &t!("payment-submitting"));
    let result = ctx
        .session
        .send_payment_form(&ctx.invoice, &submission)
        .await
        .map_err(|error| t!("payment-failed", error = error.to_string()))?;
    if result.success {
        ctx.announcer
            .announce(Class::Info, &t!("payment-successful"));
        return Ok(InvoiceStatus::Paid);
    }
    if result.verification_url.is_empty() {
        return Err(t!("payment-not-completed"));
    }
    let Some(verification_url) = tg_core::launch::web_url(&result.verification_url) else {
        return Err(t!("payment-verification-not-web"));
    };
    verify(ctx, verification_url).await?;
    Ok(InvoiceStatus::Pending)
}

/// The bank's check after a card payment (3-D Secure), in Lingram's web
/// window, or in the browser when no web engine is installed. Its outcome is
/// not reported to this client: the seller's bot confirms a payment that
/// went through in the chat, so that is what is said when the check closes.
async fn verify(ctx: &Rc<Ctx>, url: &str) -> Result<(), String> {
    let (sender, receiver) = tokio::sync::oneshot::channel::<bool>();
    let sender = Rc::new(RefCell::new(Some(sender)));
    let handle: Rc<RefCell<Option<crate::web_window::WeakWebWindow>>> = Rc::new(RefCell::new(None));
    let opened = WebWindow::open(
        &ctx.window,
        &ctx.announcer,
        WebWindowConfig {
            purpose: WebPurpose::PaymentVerification,
            heading: t!("payment-verification-heading"),
            // The bank sends the page back to Telegram when it is done.
            on_telegram_link: Rc::new({
                let sender = Rc::clone(&sender);
                let handle = Rc::clone(&handle);
                move |_| {
                    if let Some(sender) = sender.borrow_mut().take() {
                        let _ = sender.send(true);
                    }
                    if let Some(window) = handle.borrow().as_ref().and_then(|weak| weak.upgrade()) {
                        window.close();
                    }
                }
            }),
            on_bridge: None,
        },
    );
    let window = match opened {
        Ok(window) => window,
        Err(_) => {
            // No web engine: the browser, as before.
            gio::AppInfo::launch_default_for_uri(url, None::<&gio::AppLaunchContext>)
                .map_err(|error| t!("payment-verification-failed", error = error.to_string()))?;
            ctx.announcer
                .announce(Class::Info, &t!("payment-verification-opened"));
            return Ok(());
        }
    };
    *handle.borrow_mut() = Some(window.weak());
    window.connect_closed({
        let sender = Rc::clone(&sender);
        move || {
            if let Some(sender) = sender.borrow_mut().take() {
                let _ = sender.send(false);
            }
        }
    });
    ctx.announcer
        .announce(Class::Info, &t!("payment-verification-in-app"));
    window.load_uri(url);
    let returned = receiver.await.unwrap_or(false);
    ctx.announcer.announce(
        Class::Info,
        &if returned {
            t!("payment-verification-returned")
        } else {
            t!("payment-verification-closed")
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The review is three sentences, and a seller or provider without a
    /// name is not spliced into the sentence written for a name.
    #[test]
    fn the_review_reads_whole_sentences_in_english_and_turkish() {
        assert_eq!(
            review_body(
                "5 USD",
                Some("Shop"),
                "Tea",
                "Visa ending in 4242",
                Some("Stripe")
            ),
            "Pay 5 USD to Shop for Tea using Visa ending in 4242. \
             Payment is processed by Stripe. Only continue if you trust the seller."
        );
        assert_eq!(
            review_body("5 USD", None, "Tea", "Visa ending in 4242", None),
            "Pay 5 USD to the seller for Tea using Visa ending in 4242. \
             Payment is processed by the payment provider. Only continue if you trust the seller."
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                review_body("5 USD", None, "Çay", "4242 ile biten Visa", Some("Stripe")),
                "Çay için satıcıya 5 USD ödenecek. Kart: 4242 ile biten Visa. \
                 Ödemeyi işleyen: Stripe. Yalnızca satıcıya güveniyorsanız devam edin."
            );
            assert_eq!(
                t!("payment-stars-cost", count = 50_i64),
                "Tutar: 50 Telegram Yıldızı."
            );
        });
    }

    fn invoice_needing(name: bool, phone: bool, email: bool, address: bool) -> Invoice {
        Invoice {
            currency: "USD".into(),
            price_parts: Vec::new(),
            subscription_period: 0,
            max_tip_amount: 0,
            suggested_tip_amounts: Vec::new(),
            recurring_terms_url: String::new(),
            terms_url: String::new(),
            is_test: false,
            need_name: name,
            need_phone_number: phone,
            need_email_address: email,
            need_shipping_address: address,
            is_flexible: false,
        }
    }

    #[test]
    fn a_seller_receives_only_the_fields_its_invoice_asks_for() {
        let saved = OrderInfo {
            name: "Ayşe".into(),
            phone_number: "+90 555 000 00 00".into(),
            email_address: "ayse@example.com".into(),
            shipping_address: Some(Address {
                country_code: "TR".into(),
                city: "İzmir".into(),
                street_line1: "Kordon 1".into(),
                postal_code: "35000".into(),
                ..Address::default()
            }),
        };
        // An address-only invoice: the saved phone and e-mail stay here.
        let sent = requested_order_info(&saved, &invoice_needing(false, false, false, true));
        assert_eq!(
            sent,
            OrderInfo {
                shipping_address: saved.shipping_address.clone(),
                ..OrderInfo::default()
            }
        );
        // And the other way round: no address goes to a seller that asked
        // for a phone number.
        let sent = requested_order_info(&saved, &invoice_needing(false, true, false, false));
        assert_eq!(sent.phone_number, saved.phone_number);
        assert!(sent.name.is_empty() && sent.email_address.is_empty());
        assert_eq!(sent.shipping_address, None);
    }

    #[test]
    fn required_order_fields_report_the_first_spoken_problem() {
        let invoice = Invoice {
            currency: "USD".into(),
            price_parts: Vec::new(),
            subscription_period: 0,
            max_tip_amount: 0,
            suggested_tip_amounts: Vec::new(),
            recurring_terms_url: String::new(),
            terms_url: String::new(),
            is_test: false,
            need_name: true,
            need_phone_number: true,
            need_email_address: true,
            need_shipping_address: false,
            is_flexible: false,
        };
        assert_eq!(
            order_problem(&OrderInfo::default(), &invoice).as_deref(),
            Some("Enter your name")
        );
    }

    #[test]
    fn an_e_mail_address_needs_a_local_part_and_a_domain() {
        let invoice = invoice_needing(false, false, true, false);
        let problem = |email: &str| {
            order_problem(
                &OrderInfo {
                    email_address: email.into(),
                    ..OrderInfo::default()
                },
                &invoice,
            )
        };
        for broken in [
            "",
            "ayse",
            "@example.com",
            "ayse@",
            "a@ @b",
            "a@b@c",
            "  @ ",
        ] {
            assert!(problem(broken).is_some(), "{broken:?} was accepted");
        }
        for fine in ["ayse@example.com", " ayse@example.com ", "a@b"] {
            assert_eq!(problem(fine), None, "{fine:?} was refused");
        }
    }
}
