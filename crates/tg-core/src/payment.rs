//! Telegram invoice/payment domain types and provider tokenization.
//!
//! The card number and security code live only in buffers this module wipes
//! when they are dropped: [`CardInput`], the validated card made from it, and
//! the request body each provider is sent. That body is handed to the HTTP
//! client as the same buffer, not a copy, and is wiped once the client lets
//! go of it. The card goes directly to the payment provider selected by
//! Telegram; neither TDLib nor Lingram's logs receive the number or the
//! security code. What the HTTP and TLS layers copy while writing the body to
//! the socket is beyond this crate's reach.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::types::{parse_int32, parse_int64};
use tg_i18n::t;

/// The invoice a checkout is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputInvoice {
    /// An invoice message in a chat: what its Buy button pays.
    Message { chat_id: i64, message_id: i64 },
    /// An invoice by name, from a `t.me/$name` invoice link or from a mini
    /// app (`web_app_open_invoice`).
    Name(String),
}

impl InputInvoice {
    pub fn to_json(&self) -> Value {
        match self {
            InputInvoice::Message {
                chat_id,
                message_id,
            } => json!({
                "@type": "inputInvoiceMessage",
                "chat_id": chat_id,
                "message_id": message_id,
            }),
            InputInvoice::Name(name) => json!({
                "@type": "inputInvoiceName",
                "name": name,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductInfo {
    pub title: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PricePart {
    pub label: String,
    pub amount: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Address {
    pub country_code: String,
    pub state: String,
    pub city: String,
    pub street_line1: String,
    pub street_line2: String,
    pub postal_code: String,
}

impl Address {
    fn to_json(&self) -> Value {
        json!({
            "@type": "address",
            "country_code": self.country_code,
            "state": self.state,
            "city": self.city,
            "street_line1": self.street_line1,
            "street_line2": self.street_line2,
            "postal_code": self.postal_code,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrderInfo {
    pub name: String,
    pub phone_number: String,
    pub email_address: String,
    pub shipping_address: Option<Address>,
}

impl OrderInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "@type": "orderInfo",
            "name": self.name,
            "phone_number": self.phone_number,
            "email_address": self.email_address,
            "shipping_address": self.shipping_address.as_ref().map(Address::to_json),
        })
    }

    fn parse(v: &Value) -> Option<Self> {
        v.as_object()?;
        let shipping_address = v.get("shipping_address").and_then(|address| {
            address.as_object().map(|_| Address {
                country_code: text(address, "country_code"),
                state: text(address, "state"),
                city: text(address, "city"),
                street_line1: text(address, "street_line1"),
                street_line2: text(address, "street_line2"),
                postal_code: text(address, "postal_code"),
            })
        });
        Some(OrderInfo {
            name: text(v, "name"),
            phone_number: text(v, "phone_number"),
            email_address: text(v, "email_address"),
            shipping_address,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    pub currency: String,
    pub price_parts: Vec<PricePart>,
    pub subscription_period: i32,
    pub max_tip_amount: i64,
    pub suggested_tip_amounts: Vec<i64>,
    pub recurring_terms_url: String,
    pub terms_url: String,
    pub is_test: bool,
    pub need_name: bool,
    pub need_phone_number: bool,
    pub need_email_address: bool,
    pub need_shipping_address: bool,
    pub is_flexible: bool,
}

impl Invoice {
    fn parse(v: &Value) -> Self {
        Invoice {
            currency: text(v, "currency"),
            price_parts: price_parts(&v["price_parts"]),
            subscription_period: parse_int32(&v["subscription_period"]),
            max_tip_amount: v["max_tip_amount"].as_i64().unwrap_or(0),
            suggested_tip_amounts: i64_list(&v["suggested_tip_amounts"]),
            recurring_terms_url: text(v, "recurring_payment_terms_of_service_url"),
            terms_url: text(v, "terms_of_service_url"),
            is_test: v["is_test"].as_bool().unwrap_or(false),
            need_name: v["need_name"].as_bool().unwrap_or(false),
            need_phone_number: v["need_phone_number"].as_bool().unwrap_or(false),
            need_email_address: v["need_email_address"].as_bool().unwrap_or(false),
            need_shipping_address: v["need_shipping_address"].as_bool().unwrap_or(false),
            is_flexible: v["is_flexible"].as_bool().unwrap_or(false),
        }
    }

    /// The sum of the price parts. [`PaymentForm::parse`] refuses a form
    /// whose parts overflow, so for a parsed invoice this is exact; the
    /// saturating sum only keeps a hand-built one from panicking or wrapping.
    pub fn subtotal(&self) -> i64 {
        saturating_total(&self.price_parts)
    }

    pub fn needs_order_info(&self) -> bool {
        self.need_name
            || self.need_phone_number
            || self.need_email_address
            || self.need_shipping_address
    }
}

/// What an order still lacks before it may go to the seller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrderProblem {
    Name,
    PhoneNumber,
    EmailAddress,
    Country,
    City,
    Street,
    PostalCode,
}

/// `order` with every field the invoice did not ask for left out.
///
/// `validateOrderInfo` sends whatever it is given to the seller's bot. The
/// rows for fields the invoice does not need are hidden, but a saved order
/// filled them anyway, so a seller asking only for an address also received
/// the saved name, phone number and e-mail. This is the one place the form's
/// contents become the request, and it is cut to the request here.
pub fn requested_order_info(order: &OrderInfo, invoice: &Invoice) -> OrderInfo {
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

/// The first thing `invoice` asks for that `order` lacks, in the order the
/// form asks for them: the form names it and keeps its Continue button
/// disabled until there is none.
pub fn order_problem(order: &OrderInfo, invoice: &Invoice) -> Option<OrderProblem> {
    if invoice.need_name && order.name.trim().is_empty() {
        return Some(OrderProblem::Name);
    }
    if invoice.need_phone_number && order.phone_number.trim().is_empty() {
        return Some(OrderProblem::PhoneNumber);
    }
    if invoice.need_email_address && !plausible_email(&order.email_address) {
        return Some(OrderProblem::EmailAddress);
    }
    if let Some(address) = &order.shipping_address {
        if address.country_code.len() != 2
            || !address
                .country_code
                .bytes()
                .all(|byte| byte.is_ascii_alphabetic())
        {
            return Some(OrderProblem::Country);
        }
        if address.city.trim().is_empty() {
            return Some(OrderProblem::City);
        }
        if address.street_line1.trim().is_empty() {
            return Some(OrderProblem::Street);
        }
        if address.postal_code.trim().is_empty() {
            return Some(OrderProblem::PostalCode);
        }
    }
    None
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentProvider {
    Stripe {
        publishable_key: String,
        need_country: bool,
        need_postal_code: bool,
        need_cardholder_name: bool,
    },
    SmartGlocal {
        public_token: String,
        tokenize_url: String,
    },
    Other {
        url: String,
    },
    Unsupported(String),
}

impl PaymentProvider {
    fn parse(v: &Value) -> Self {
        match v["@type"].as_str().unwrap_or("") {
            "paymentProviderStripe" => PaymentProvider::Stripe {
                publishable_key: text(v, "publishable_key"),
                need_country: v["need_country"].as_bool().unwrap_or(false),
                need_postal_code: v["need_postal_code"].as_bool().unwrap_or(false),
                need_cardholder_name: v["need_cardholder_name"].as_bool().unwrap_or(false),
            },
            "paymentProviderSmartGlocal" => PaymentProvider::SmartGlocal {
                public_token: text(v, "public_token"),
                tokenize_url: text(v, "tokenize_url"),
            },
            "paymentProviderOther" => PaymentProvider::Other {
                url: text(v, "url"),
            },
            other => PaymentProvider::Unsupported(other.to_owned()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCredentials {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentOption {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegularPaymentForm {
    pub invoice: Invoice,
    pub payment_provider_user_id: i64,
    pub provider: PaymentProvider,
    pub additional_options: Vec<PaymentOption>,
    pub saved_order_info: Option<OrderInfo>,
    pub saved_credentials: Vec<SavedCredentials>,
    pub can_save_credentials: bool,
    pub need_password: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentFormKind {
    Regular(Box<RegularPaymentForm>),
    Stars { star_count: i64 },
    StarSubscription { star_count: i64, period: i32 },
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentForm {
    pub id: i64,
    pub seller_bot_user_id: i64,
    pub product: ProductInfo,
    pub kind: PaymentFormKind,
}

impl PaymentForm {
    pub fn parse(v: &Value) -> Result<Self, PaymentError> {
        let id = parse_int64(&v["id"]);
        if id == 0 {
            return Err(PaymentError::InvalidForm);
        }
        let product = ProductInfo {
            title: spoken_text(&v["product_info"], "title"),
            description: spoken_text(&v["product_info"]["description"], "text"),
        };
        let form_type = &v["type"];
        let kind = match form_type["@type"].as_str().unwrap_or("") {
            "paymentFormTypeRegular" => PaymentFormKind::Regular(Box::new(RegularPaymentForm {
                invoice: Invoice::parse(&form_type["invoice"]),
                payment_provider_user_id: form_type["payment_provider_user_id"]
                    .as_i64()
                    .unwrap_or(0),
                provider: PaymentProvider::parse(&form_type["payment_provider"]),
                additional_options: form_type["additional_payment_options"]
                    .as_array()
                    .map(|options| {
                        options
                            .iter()
                            .map(|option| PaymentOption {
                                title: text(option, "title"),
                                url: text(option, "url"),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                saved_order_info: OrderInfo::parse(&form_type["saved_order_info"]),
                saved_credentials: form_type["saved_credentials"]
                    .as_array()
                    .map(|credentials| {
                        credentials
                            .iter()
                            .map(|credential| SavedCredentials {
                                id: text(credential, "id"),
                                title: text(credential, "title"),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                can_save_credentials: form_type["can_save_credentials"].as_bool().unwrap_or(false),
                need_password: form_type["need_password"].as_bool().unwrap_or(false),
            })),
            "paymentFormTypeStars" => PaymentFormKind::Stars {
                star_count: form_type["star_count"].as_i64().unwrap_or(0),
            },
            "paymentFormTypeStarSubscription" => PaymentFormKind::StarSubscription {
                star_count: form_type["pricing"]["star_count"].as_i64().unwrap_or(0),
                period: parse_int32(&form_type["pricing"]["period"]),
            },
            other => PaymentFormKind::Unsupported(other.to_owned()),
        };
        if let PaymentFormKind::Regular(regular) = &kind {
            if checked_total(&regular.invoice.price_parts).is_none() {
                return Err(PaymentError::InvalidForm);
            }
        }
        Ok(PaymentForm {
            id,
            seller_bot_user_id: v["seller_bot_user_id"].as_i64().unwrap_or(0),
            product,
            kind,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedOrderInfo {
    pub id: String,
    pub shipping_options: Vec<ShippingOption>,
}

impl ValidatedOrderInfo {
    pub fn parse(v: &Value) -> Self {
        ValidatedOrderInfo {
            id: text(v, "order_info_id"),
            // An option whose price overflows cannot be shown truthfully, so
            // it is not offered at all.
            shipping_options: v["shipping_options"]
                .as_array()
                .map(|options| {
                    options
                        .iter()
                        .map(ShippingOption::parse)
                        .filter(|option| checked_total(&option.price_parts).is_some())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShippingOption {
    pub id: String,
    pub title: String,
    pub price_parts: Vec<PricePart>,
}

impl ShippingOption {
    fn parse(v: &Value) -> Self {
        ShippingOption {
            id: text(v, "id"),
            title: spoken_text(v, "title"),
            price_parts: price_parts(&v["price_parts"]),
        }
    }

    /// The sum of the price parts; exact for every option
    /// [`ValidatedOrderInfo::parse`] keeps.
    pub fn total(&self) -> i64 {
        saturating_total(&self.price_parts)
    }
}

/// The sum of a price, or `None` when the amounts — the seller's and the
/// server's numbers — overflow, which no real price does. Such a price is
/// refused rather than shown wrapped around to some other amount.
fn checked_total(parts: &[PricePart]) -> Option<i64> {
    parts
        .iter()
        .try_fold(0_i64, |total, part| total.checked_add(part.amount))
}

fn saturating_total(parts: &[PricePart]) -> i64 {
    parts
        .iter()
        .fold(0_i64, |total, part| total.saturating_add(part.amount))
}

#[derive(Clone, PartialEq, Eq)]
pub enum PaymentCredentials {
    New { data: String, allow_save: bool },
    Saved { id: String },
}

impl std::fmt::Debug for PaymentCredentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PaymentCredentials::New { allow_save, .. } => formatter
                .debug_struct("NewPaymentCredentials")
                .field("data", &"<redacted>")
                .field("allow_save", allow_save)
                .finish(),
            PaymentCredentials::Saved { .. } => formatter
                .debug_struct("SavedPaymentCredentials")
                .field("id", &"<redacted>")
                .finish(),
        }
    }
}

impl PaymentCredentials {
    pub fn to_json(&self) -> Value {
        match self {
            PaymentCredentials::New { data, allow_save } => json!({
                "@type": "inputCredentialsNew",
                "data": data,
                "allow_save": allow_save,
            }),
            PaymentCredentials::Saved { id } => json!({
                "@type": "inputCredentialsSaved",
                "saved_credentials_id": id,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentResult {
    pub success: bool,
    pub verification_url: String,
}

impl PaymentResult {
    pub fn parse(v: &Value) -> Self {
        PaymentResult {
            success: v["success"].as_bool().unwrap_or(false),
            verification_url: text(v, "verification_url"),
        }
    }
}

/// Unvalidated card fields. Number and security code are wiped when dropped.
pub struct CardInput {
    pub number: Zeroizing<String>,
    pub expiry: String,
    pub security_code: Zeroizing<String>,
    pub cardholder_name: String,
    pub country_code: String,
    pub postal_code: String,
}

struct ValidatedCard {
    number: Zeroizing<String>,
    expiry_month: u32,
    expiry_year: u32,
    security_code: Zeroizing<String>,
    cardholder_name: String,
    country_code: String,
    postal_code: String,
}

impl CardInput {
    fn validate(
        self,
        provider: &PaymentProvider,
        now: (u32, u32),
    ) -> Result<ValidatedCard, CardProblem> {
        // Built in a buffer sized up front: a `collect` that grows would
        // free each outgrown buffer, digits and all, without wiping it.
        let mut number = Zeroizing::new(String::with_capacity(self.number.len()));
        number.extend(
            self.number
                .chars()
                .filter(|character| !character.is_whitespace() && *character != '-'),
        );
        if !(12..=19).contains(&number.len())
            || !number.bytes().all(|byte| byte.is_ascii_digit())
            || !passes_luhn(&number)
        {
            return Err(CardProblem::Number);
        }

        let (expiry_month, expiry_year) = parse_expiry(&self.expiry).ok_or(CardProblem::Expiry)?;
        if expiry_year < now.0 || (expiry_year == now.0 && expiry_month < now.1) {
            return Err(CardProblem::Expiry);
        }
        if !(3..=4).contains(&self.security_code.len())
            || !self.security_code.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(CardProblem::SecurityCode);
        }

        let (need_name, need_country, need_postal) = match provider {
            PaymentProvider::Stripe {
                need_country,
                need_postal_code,
                need_cardholder_name,
                ..
            } => (*need_cardholder_name, *need_country, *need_postal_code),
            _ => (false, false, false),
        };
        let cardholder_name = self.cardholder_name.trim().to_owned();
        if need_name && cardholder_name.is_empty() {
            return Err(CardProblem::CardholderName);
        }
        let country_code = self.country_code.trim().to_ascii_uppercase();
        if need_country
            && (country_code.len() != 2
                || !country_code.bytes().all(|byte| byte.is_ascii_alphabetic()))
        {
            return Err(CardProblem::Country);
        }
        let postal_code = self.postal_code.trim().to_owned();
        if need_postal && postal_code.is_empty() {
            return Err(CardProblem::PostalCode);
        }

        Ok(ValidatedCard {
            number,
            expiry_month,
            expiry_year,
            security_code: self.security_code,
            cardholder_name,
            country_code,
            postal_code,
        })
    }
}

/// Performs the same local checks as tokenization without retaining any card
/// field. GTK uses this to keep the dialog's Continue response truthful.
pub fn validate_card(input: CardInput, provider: &PaymentProvider) -> Result<(), CardProblem> {
    input.validate(provider, current_year_month()).map(drop)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardProblem {
    Number,
    Expiry,
    SecurityCode,
    CardholderName,
    Country,
    PostalCode,
}

impl CardProblem {
    pub fn message(self) -> String {
        match self {
            CardProblem::Number => t!("core-payment-card-number"),
            CardProblem::Expiry => t!("core-payment-card-expiry"),
            CardProblem::SecurityCode => t!("core-payment-card-security-code"),
            CardProblem::CardholderName => t!("core-payment-card-holder"),
            CardProblem::Country => t!("core-payment-card-country"),
            CardProblem::PostalCode => t!("core-payment-card-postal-code"),
        }
    }
}

/// Why a checkout step failed. Its `Display` is the sentence the checkout
/// window shows and speaks.
#[derive(Debug)]
pub enum PaymentError {
    InvalidForm,
    Card(CardProblem),
    InsecureProvider,
    Network,
    /// The provider's own explanation, as it gave it.
    Provider(String),
    InvalidProviderResponse,
    /// A provider this client cannot tokenize a card for. Nothing was sent.
    UnsupportedProvider,
}

impl std::fmt::Display for PaymentError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            PaymentError::InvalidForm => t!("core-payment-error-invalid-form"),
            PaymentError::Card(problem) => problem.message(),
            PaymentError::InsecureProvider => t!("core-payment-error-insecure"),
            PaymentError::Network => t!("core-payment-error-network"),
            PaymentError::Provider(reason) => {
                t!("core-payment-error-rejected", reason = reason.as_str())
            }
            PaymentError::InvalidProviderResponse => t!("core-payment-error-invalid-response"),
            PaymentError::UnsupportedProvider => t!("core-payment-error-unsupported-provider"),
        };
        formatter.write_str(&text)
    }
}

impl std::error::Error for PaymentError {}

impl std::fmt::Display for CardProblem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenizedCard {
    pub credentials: PaymentCredentials,
    pub title: String,
}

pub async fn tokenize_card(
    provider: PaymentProvider,
    card: CardInput,
    allow_save: bool,
) -> Result<TokenizedCard, PaymentError> {
    let validated = card
        .validate(&provider, current_year_month())
        .map_err(PaymentError::Card)?;
    let title = t!(
        "core-payment-card-title",
        brand = card_brand(&validated.number),
        digits = &validated.number[validated.number.len().saturating_sub(4)..]
    );
    let data = match provider {
        PaymentProvider::Stripe {
            publishable_key, ..
        } => stripe_token(&publishable_key, &validated).await?,
        PaymentProvider::SmartGlocal {
            public_token,
            tokenize_url,
        } => smart_glocal_token(&public_token, &tokenize_url, &validated).await?,
        PaymentProvider::Other { .. } | PaymentProvider::Unsupported(_) => {
            return Err(PaymentError::UnsupportedProvider);
        }
    };
    Ok(TokenizedCard {
        credentials: PaymentCredentials::New { data, allow_save },
        title,
    })
}

async fn stripe_token(key: &str, card: &ValidatedCard) -> Result<String, PaymentError> {
    let endpoint = secure_url("https://api.stripe.com/v1/tokens")?;
    let response = http_client()?
        .post(endpoint)
        .basic_auth(key, Some(""))
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(wiped_body(stripe_body(card)))
        .send()
        .await
        .map_err(|_| PaymentError::Network)?;
    let body = provider_answer(response).await?;
    let id = body["id"].as_str().unwrap_or("");
    let kind = body["type"].as_str().unwrap_or("");
    if id.is_empty() || kind.is_empty() {
        return Err(PaymentError::InvalidProviderResponse);
    }
    Ok(json!({"type": kind, "id": id}).to_string())
}

async fn smart_glocal_token(
    public_token: &str,
    tokenize_url: &str,
    card: &ValidatedCard,
) -> Result<String, PaymentError> {
    let endpoint = smart_glocal_endpoint(tokenize_url)?;
    let body = smart_glocal_body(card)?;
    let response = http_client()?
        .post(endpoint)
        .header("X-PUBLIC-TOKEN", public_token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(wiped_body(body))
        .send()
        .await
        .map_err(|_| PaymentError::Network)?;
    let body = provider_answer(response).await?;
    let token = body["data"]["token"].as_str().unwrap_or("");
    if token.is_empty() {
        return Err(PaymentError::InvalidProviderResponse);
    }
    Ok(json!({"type": "card", "token": token}).to_string())
}

/// SmartGlocal's request body, serialized straight from borrowed strings
/// into a buffer this function owns, sized up front, and wipes.
///
/// Not through `json!`: that copies the number and the security code into a
/// `Value` nobody zeroizes, and `serde_json::to_vec` grows its buffer by
/// reallocating, freeing each outgrown copy unwiped. With the capacity
/// reserved here the one buffer is never reallocated, and [`wiped_body`]
/// hands that same buffer to the request.
fn smart_glocal_body(card: &ValidatedCard) -> Result<Zeroizing<Vec<u8>>, PaymentError> {
    #[derive(serde::Serialize)]
    struct Body<'a> {
        card: Card<'a>,
    }
    #[derive(serde::Serialize)]
    struct Card<'a> {
        number: &'a str,
        expiration_month: &'a str,
        expiration_year: &'a str,
        security_code: &'a str,
    }
    let expiration_month = format!("{:02}", card.expiry_month);
    let expiration_year = format!("{:02}", card.expiry_year % 100);
    let body = Body {
        card: Card {
            number: &card.number,
            expiration_month: &expiration_month,
            expiration_year: &expiration_year,
            security_code: &card.security_code,
        },
    };
    let mut buffer = Zeroizing::new(Vec::with_capacity(SMART_GLOCAL_BODY_CAPACITY));
    serde_json::to_writer(&mut *buffer, &body).map_err(|_| PaymentError::InvalidForm)?;
    Ok(buffer)
}

/// Room for SmartGlocal's body with the longest number and code a validated
/// card holds (19 and 4 digits) and the field names, with margin: about 110
/// bytes are ever written.
const SMART_GLOCAL_BODY_CAPACITY: usize = 256;

/// Stripe's form body, percent-encoded from borrowed strings straight into
/// one wiped buffer whose exact length is worked out first, so it is never
/// reallocated — the reason [`smart_glocal_body`] gives. reqwest's own
/// `.form()` would serialize the number and the security code into a
/// growing `String` and give the request that, unwiped.
///
/// The encoding is the one `.form()` used, so Stripe receives the same bytes
/// as before.
fn stripe_body(card: &ValidatedCard) -> Zeroizing<Vec<u8>> {
    let expiry_month = card.expiry_month.to_string();
    let expiry_year = card.expiry_year.to_string();
    let mut fields = vec![
        ("card[number]", card.number.as_str()),
        ("card[cvc]", card.security_code.as_str()),
        ("card[exp_month]", expiry_month.as_str()),
        ("card[exp_year]", expiry_year.as_str()),
    ];
    if !card.cardholder_name.is_empty() {
        fields.push(("card[name]", &card.cardholder_name));
    }
    if !card.country_code.is_empty() {
        fields.push(("card[address_country]", &card.country_code));
    }
    if !card.postal_code.is_empty() {
        fields.push(("card[address_zip]", &card.postal_code));
    }

    let encoded_length = |text: &str| -> usize {
        form_urlencoded::byte_serialize(text.as_bytes())
            .map(str::len)
            .sum()
    };
    let length = fields
        .iter()
        .map(|(name, value)| encoded_length(name) + 1 + encoded_length(value))
        .sum::<usize>()
        + fields.len().saturating_sub(1);
    let mut body = Zeroizing::new(Vec::with_capacity(length));
    for (index, (name, value)) in fields.iter().enumerate() {
        if index > 0 {
            body.push(b'&');
        }
        for chunk in form_urlencoded::byte_serialize(name.as_bytes()) {
            body.extend_from_slice(chunk.as_bytes());
        }
        body.push(b'=');
        for chunk in form_urlencoded::byte_serialize(value.as_bytes()) {
            body.extend_from_slice(chunk.as_bytes());
        }
    }
    body
}

/// A request body that is the wiped buffer itself. reqwest keeps the bytes
/// it is given until the request is done; given this, what it drops is the
/// `Zeroizing` buffer, which wipes itself, rather than a plain copy.
fn wiped_body(buffer: Zeroizing<Vec<u8>>) -> reqwest::Body {
    reqwest::Body::from(bytes::Bytes::from_owner(buffer))
}

/// The most of a tokenizer's answer this client reads. A token, or a
/// refusal and its reason, is a few hundred bytes; past this it is not an
/// answer, and an endpoint that keeps sending must not fill memory with it.
const MAX_PROVIDER_ANSWER: usize = 64 * 1024;

/// A tokenizer's answer as JSON, its HTTP status looked at first: a refusal
/// whose body is not JSON (a proxy's error page, an outage) is still a
/// refusal or an unreachable provider, not "an invalid response". A body
/// larger than [`MAX_PROVIDER_ANSWER`] counts as one that is not JSON.
async fn provider_answer(mut response: reqwest::Response) -> Result<Value, PaymentError> {
    let status = response.status();
    let body = read_capped(&mut response)
        .await
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    match (status.is_success(), body) {
        (true, Some(body)) => Ok(body),
        (true, None) => Err(PaymentError::InvalidProviderResponse),
        (false, Some(body)) => Err(PaymentError::Provider(provider_message(&body))),
        (false, None) if status.is_server_error() => Err(PaymentError::Network),
        (false, None) => Err(PaymentError::Provider(status.to_string())),
    }
}

/// The answer's body, or `None` when it cannot be read or is larger than
/// [`MAX_PROVIDER_ANSWER`] — whether it says so up front or not.
async fn read_capped(response: &mut reqwest::Response) -> Option<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PROVIDER_ANSWER as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if !append_capped(&mut body, &chunk) {
            return None;
        }
    }
    Some(body)
}

/// Appends `chunk` unless that would take `body` past
/// [`MAX_PROVIDER_ANSWER`]; `false`, with `body` unchanged, when it would.
fn append_capped(body: &mut Vec<u8>, chunk: &[u8]) -> bool {
    if chunk.len() > MAX_PROVIDER_ANSWER.saturating_sub(body.len()) {
        return false;
    }
    body.extend_from_slice(chunk);
    true
}

/// The client every tokenization request goes through.
///
/// It follows no redirect. The address is checked before the request is sent
/// (`secure_url`, `smart_glocal_endpoint`), and a 307 or 308 would re-send the
/// card to a location that check never saw; no tokenizer answers a card with
/// a redirect.
///
/// Built once and shared, so the system trust store is loaded once rather
/// than for every card, and a second card after a refusal reuses the
/// connection. A pooled connection belongs to the runtime that opened it;
/// every tokenization runs on the tg-core runtime (`tg_core::runtime`),
/// which is the one runtime this client is used from.
fn http_client() -> Result<reqwest::Client, PaymentError> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| PaymentError::Network)?;
    Ok(CLIENT.get_or_init(|| client).clone())
}

fn secure_url(value: &str) -> Result<reqwest::Url, PaymentError> {
    let url = reqwest::Url::parse(value).map_err(|_| PaymentError::InsecureProvider)?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(PaymentError::InsecureProvider);
    }
    Ok(url)
}

/// The host SmartGlocal tokenization is allowed to reach.
const SMART_GLOCAL_DOMAIN: &str = "smart-glocal.com";
/// The one path on it that takes a card.
const SMART_GLOCAL_PATH: &str = "/cds/v1/tokenize/card";

/// Validates the server-supplied SmartGlocal tokenization address against the
/// **parsed** URL, not against the string.
///
/// TDLib gates `tokenize_url` with `begins_with("https://")` and
/// `ends_with(".smart-glocal.com/cds/v1/tokenize/card")`
/// (`td/telegram/Payments.cpp`), both of which are raw string tests. A
/// merchant that sets
///
/// ```text
/// https://attacker.example/collect?x=.smart-glocal.com/cds/v1/tokenize/card
/// ```
///
/// passes both — the suffix is in the query string — and the request body
/// carries the full card number, expiry and security code. A `#` fragment
/// does the same. So the host and path are checked here, after parsing, and
/// this client does not wait on upstream for it: tokenization exists
/// precisely so cardholder data never reaches anybody but the tokenizer.
///
/// The address must also be the plain one: HTTPS's own port (an explicit
/// `:443` parses to the same thing) and no `user:password@`. The tokenizer is
/// reached by neither, and this check is the last thing between the card and
/// the network, so it accepts nothing it has no reason to.
fn smart_glocal_endpoint(value: &str) -> Result<reqwest::Url, PaymentError> {
    let url = secure_url(value)?;
    let host = url.host_str().ok_or(PaymentError::InsecureProvider)?;
    let host_matches = host == SMART_GLOCAL_DOMAIN
        || host
            .strip_suffix(SMART_GLOCAL_DOMAIN)
            .is_some_and(|prefix| prefix.ends_with('.'));
    let plain_address =
        url.port().is_none() && url.username().is_empty() && url.password().is_none();
    if !host_matches || url.path() != SMART_GLOCAL_PATH || !plain_address {
        tracing::warn!("refusing a SmartGlocal tokenization address outside its own domain");
        return Err(PaymentError::InsecureProvider);
    }
    Ok(url)
}

/// The longest provider reason passed on, in characters: a sentence or two.
const MAX_PROVIDER_REASON_CHARS: usize = 200;

/// The provider's reason for a refusal, in its own words — but remote text
/// all the same, shown in the checkout window and spoken. So it is filtered
/// as other remote strings are ([`crate::text::sanitize_spoken`]: no bidi
/// overrides, invisible characters or stray controls), folded onto one line,
/// and cut to [`MAX_PROVIDER_REASON_CHARS`], so a provider can neither
/// disguise the sentence around it nor fill the window and the speech queue.
fn provider_message(body: &Value) -> String {
    let reason = body["error"]["message"]
        .as_str()
        .or_else(|| body["message"].as_str())
        .unwrap_or("");
    let reason = crate::text::sanitize_spoken(reason)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if reason.is_empty() {
        return t!("core-payment-no-reason");
    }
    match reason.char_indices().nth(MAX_PROVIDER_REASON_CHARS) {
        Some((cut, _)) => format!("{}…", &reason[..cut]),
        None => reason,
    }
}

fn parse_expiry(value: &str) -> Option<(u32, u32)> {
    let (month, year) = value.trim().split_once('/')?;
    let month: u32 = month.trim().parse().ok()?;
    let mut year: u32 = year.trim().parse().ok()?;
    if year < 100 {
        year += 2000;
    }
    ((1..=12).contains(&month) && (2000..=2199).contains(&year)).then_some((month, year))
}

/// Whether `number`, a string of ASCII digits, passes the Luhn check. A
/// byte that is not a digit fails it, rather than being read as one.
fn passes_luhn(number: &str) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for digit in number.bytes().rev() {
        if !digit.is_ascii_digit() {
            return false;
        }
        let mut value = u32::from(digit - b'0');
        if double {
            value *= 2;
            if value > 9 {
                value -= 9;
            }
        }
        sum += value;
        double = !double;
    }
    sum != 0 && sum.is_multiple_of(10)
}

/// The card network's name, which stays as the network writes it, or the
/// word for a card when the number names no network this client knows.
fn card_brand(number: &str) -> String {
    if number.starts_with('4') {
        "Visa".to_owned()
    } else if number.starts_with("34") || number.starts_with("37") {
        "American Express".to_owned()
    } else if prefix_in(number, 2, 51..=55) || prefix_in(number, 4, 2221..=2720) {
        // 2221–2720 is Mastercard's second range, in use since 2017.
        "Mastercard".to_owned()
    } else {
        t!("core-payment-card-generic")
    }
}

/// Whether the first `digits` digits of `number` fall in `range`.
fn prefix_in(number: &str, digits: usize, range: std::ops::RangeInclusive<u32>) -> bool {
    number
        .get(..digits)
        .and_then(|prefix| prefix.parse::<u32>().ok())
        .is_some_and(|prefix| range.contains(&prefix))
}

fn current_year_month() -> (u32, u32) {
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
        / 86_400;
    // Howard Hinnant's civil-from-days algorithm, with Unix day zero as
    // 1970-01-01. It avoids bringing a calendar library into the domain layer.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    let year = year + i64::from(month <= 2);
    (year as u32, month as u32)
}

/// TDLib's `labeledPricePart` array: what an invoice or a shipping option is
/// made of, in the order the server listed it.
fn price_parts(v: &Value) -> Vec<PricePart> {
    v.as_array()
        .map(|parts| {
            parts
                .iter()
                .map(|part| PricePart {
                    label: spoken_text(part, "label"),
                    amount: part["amount"].as_i64().unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").to_owned()
}

/// A string the seller wrote that the checkout shows and speaks: the
/// product, a price part's label, a shipping option's title. Filtered with
/// [`crate::text::sanitize_spoken`], so it cannot reorder the amount beside
/// it in the dialog that confirms the charge. Identifiers, addresses and
/// URLs keep [`text`]: they go back to a server as they came.
fn spoken_text(v: &Value, key: &str) -> String {
    crate::text::sanitize_spoken(v[key].as_str().unwrap_or(""))
}

fn i64_list(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

/// Formats Telegram's smallest-unit amount without depending on a process
/// locale. The ISO code remains visible/spoken, so an unfamiliar symbol can
/// never be mistaken for another currency.
/// Reads an amount typed in the currency's ordinary units ("2.50", "2,5",
/// "3") as its smallest units, the way `format_amount` writes it back.
/// `None` for anything that is not a plain non-negative number with no more
/// decimals than the currency has.
pub fn parse_amount(text: &str, currency: &str) -> Option<i64> {
    let decimals = currency_decimals(currency) as usize;
    let text = text.trim().replace(',', ".");
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole.to_owned(), fraction.to_owned()),
        None => (text.clone(), String::new()),
    };
    let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty())
        || !digits(&whole)
        || !digits(&fraction)
        || fraction.len() > decimals
    {
        return None;
    }
    let scale = 10_i64.checked_pow(decimals as u32)?;
    let whole: i64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let fraction: i64 = if fraction.is_empty() {
        0
    } else {
        format!("{fraction:0<decimals$}").parse().ok()?
    };
    whole.checked_mul(scale)?.checked_add(fraction)
}

/// The tip a checkout may add: what the user chose, refused when it is
/// negative or above the invoice's maximum.
pub fn valid_tip(tip: i64, invoice: &Invoice) -> bool {
    tip == 0 || (tip > 0 && tip <= invoice.max_tip_amount)
}

pub fn format_amount(amount: i64, currency: &str) -> String {
    let decimals = currency_decimals(currency);
    // The ISO code is a protocol value, never wording, so upper-casing it is
    // no case change to translated text.
    let currency = currency.to_ascii_uppercase();
    if decimals == 0 {
        return t!(
            "core-payment-amount-whole",
            whole = amount.to_string(),
            currency = currency
        );
    }
    let scale = 10_u64.pow(decimals);
    let sign = if amount < 0 { "-" } else { "" };
    // Unsigned, so even `i64::MIN` is written as itself.
    let absolute = amount.unsigned_abs();
    // Digits are passed as text: they are exact, and the catalog decides
    // only the separator between them.
    t!(
        "core-payment-amount",
        whole = format!("{sign}{}", absolute / scale),
        fraction = format!("{:0width$}", absolute % scale, width = decimals as usize),
        currency = currency
    )
}

fn currency_decimals(currency: &str) -> u32 {
    match currency.to_ascii_uppercase().as_str() {
        // ISO 4217 currencies whose minor unit is not the usual two digits.
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX"
        | "UYI" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        "CLF" | "UYW" => 4,
        _ => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// These are the tokens `sendPaymentForm` carries: usable by anyone who
    /// reads a log line holding one.
    #[test]
    fn payment_credentials_never_print_their_token() {
        let token = "tok_sentinel_4242";
        for credentials in [
            PaymentCredentials::New {
                data: format!(r#"{{"id":"{token}"}}"#),
                allow_save: false,
            },
            PaymentCredentials::Saved { id: token.into() },
        ] {
            let printed = format!("{credentials:?}");
            assert!(!printed.contains(token), "{printed}");
            assert!(printed.contains("<redacted>"), "{printed}");
        }
    }

    #[test]
    fn a_typed_amount_is_read_in_the_currencys_smallest_units() {
        assert_eq!(parse_amount("2.50", "USD"), Some(250));
        assert_eq!(parse_amount("2,5", "eur"), Some(250));
        assert_eq!(parse_amount(" 3 ", "USD"), Some(300));
        assert_eq!(parse_amount(".75", "USD"), Some(75));
        assert_eq!(parse_amount("150", "JPY"), Some(150));
        for bad in [
            "",
            ".",
            "-1",
            "1.234",
            "1e3",
            "abc",
            "1.2.3",
            "99999999999999999999",
        ] {
            assert_eq!(parse_amount(bad, "USD"), None, "{bad}");
        }
        assert_eq!(parse_amount("1.5", "JPY"), None);
    }

    fn stripe() -> PaymentProvider {
        PaymentProvider::Stripe {
            publishable_key: "pk_test".into(),
            need_country: true,
            need_postal_code: true,
            need_cardholder_name: true,
        }
    }

    fn card(number: &str) -> CardInput {
        CardInput {
            number: Zeroizing::new(number.into()),
            expiry: "12/40".into(),
            security_code: Zeroizing::new("123".into()),
            cardholder_name: "Ada Lovelace".into(),
            country_code: "gb".into(),
            postal_code: "SW1A 1AA".into(),
        }
    }

    #[test]
    fn parses_regular_payment_form_without_guessing_provider_fields() {
        let form = PaymentForm::parse(&json!({
            "id": "99",
            "seller_bot_user_id": 7,
            "product_info": {
                "title": "Premium",
                "description": {"text": "One year"}
            },
            "type": {
                "@type": "paymentFormTypeRegular",
                "invoice": {
                    "currency": "TRY",
                    "price_parts": [{"label": "Premium", "amount": 149900}],
                    "subscription_period": 0,
                    "max_tip_amount": 0,
                    "suggested_tip_amounts": [],
                    "is_test": false
                },
                "payment_provider_user_id": 8,
                "payment_provider": {
                    "@type": "paymentProviderStripe",
                    "publishable_key": "pk_live_value",
                    "need_country": false,
                    "need_postal_code": true,
                    "need_cardholder_name": true
                },
                "additional_payment_options": [],
                "saved_credentials": [],
                "can_save_credentials": true,
                "need_password": false
            }
        }))
        .unwrap();
        assert_eq!(form.id, 99);
        assert_eq!(form.product.title, "Premium");
        let PaymentFormKind::Regular(regular) = form.kind else {
            panic!("regular form expected")
        };
        assert_eq!(regular.invoice.currency, "TRY");
        assert_eq!(regular.invoice.subtotal(), 149900);
        assert!(matches!(regular.provider, PaymentProvider::Stripe { .. }));
    }

    fn regular_form_with_parts(parts: Value) -> Value {
        json!({
            "id": "99",
            "type": {
                "@type": "paymentFormTypeRegular",
                "invoice": {"currency": "USD", "price_parts": parts},
                "payment_provider": {"@type": "paymentProviderStripe"}
            }
        })
    }

    /// A price that overflows cannot be shown as itself, so the form is
    /// refused rather than read as a wrapped-around amount.
    #[test]
    fn a_price_that_overflows_is_refused() {
        let overflowing = json!([
            {"label": "a", "amount": i64::MAX},
            {"label": "b", "amount": 1}
        ]);
        assert!(matches!(
            PaymentForm::parse(&regular_form_with_parts(overflowing)),
            Err(PaymentError::InvalidForm)
        ));
        let fine = json!([{"label": "a", "amount": 100}, {"label": "b", "amount": -20}]);
        assert!(PaymentForm::parse(&regular_form_with_parts(fine)).is_ok());

        let validated = ValidatedOrderInfo::parse(&json!({
            "order_info_id": "o",
            "shipping_options": [
                {"id": "huge", "title": "Huge", "price_parts": [
                    {"label": "a", "amount": i64::MAX},
                    {"label": "b", "amount": i64::MAX}
                ]},
                {"id": "post", "title": "Post", "price_parts": [{"label": "a", "amount": 500}]}
            ]
        }));
        let ids: Vec<&str> = validated
            .shipping_options
            .iter()
            .map(|option| option.id.as_str())
            .collect();
        assert_eq!(ids, ["post"]);
        assert_eq!(validated.shipping_options[0].total(), 500);
    }

    /// What the seller wrote is spoken in the dialog that decides the
    /// charge, so it cannot carry an override that reorders the amount.
    #[test]
    fn the_sellers_strings_are_cleaned_and_the_identifiers_kept() {
        let mut form = regular_form_with_parts(json!([{"label": "Fee\u{202E}", "amount": 100}]));
        form["product_info"] = json!({
            "title": "Pro\u{200F}duct",
            "description": {"text": "One\u{2066} year"}
        });
        let form = PaymentForm::parse(&form).unwrap();
        assert_eq!(form.product.title, "Product");
        assert_eq!(form.product.description, "One year");
        let PaymentFormKind::Regular(regular) = form.kind else {
            panic!("regular form expected")
        };
        assert_eq!(regular.invoice.price_parts[0].label, "Fee");

        let validated = ValidatedOrderInfo::parse(&json!({
            "order_info_id": "o\u{200B}",
            "shipping_options": [{"id": "post\u{200B}", "title": "Post\u{202E}", "price_parts": [
                {"label": "Box\u{200B}", "amount": 500}
            ]}]
        }));
        let option = &validated.shipping_options[0];
        assert_eq!(option.title, "Post");
        assert_eq!(option.price_parts[0].label, "Box");
        // Identifiers go back to the server exactly as they came.
        assert_eq!(option.id, "post\u{200B}");
        assert_eq!(validated.id, "o\u{200B}");
    }

    /// The card goes into one buffer that never reallocates, so no
    /// outgrown copy is freed unwiped.
    #[test]
    fn the_smart_glocal_body_is_written_into_one_wiped_buffer() {
        let card = card("4242 4242 4242 4242")
            .validate(&stripe(), (2030, 1))
            .unwrap();
        let body = smart_glocal_body(&card).unwrap();
        assert_eq!(body.capacity(), SMART_GLOCAL_BODY_CAPACITY);
        let parsed: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            parsed,
            json!({"card": {
                "number": "4242424242424242",
                "expiration_month": "12",
                "expiration_year": "40",
                "security_code": "123"
            }})
        );
    }

    /// Stripe's form is encoded exactly as reqwest's `.form()` encoded it,
    /// into one buffer that was never outgrown.
    #[test]
    fn the_stripe_body_is_the_same_form_in_one_wiped_buffer() {
        let validated = card("4242 4242 4242 4242")
            .validate(&stripe(), (2030, 1))
            .unwrap();
        let body = stripe_body(&validated);
        assert_eq!(
            std::str::from_utf8(&body).unwrap(),
            "card%5Bnumber%5D=4242424242424242&card%5Bcvc%5D=123\
             &card%5Bexp_month%5D=12&card%5Bexp_year%5D=2040\
             &card%5Bname%5D=Ada+Lovelace&card%5Baddress_country%5D=GB\
             &card%5Baddress_zip%5D=SW1A+1AA"
        );
        assert_eq!(body.capacity(), body.len());

        let mut accented = card("4242 4242 4242 4242");
        accented.cardholder_name = "Zoë & Co".into();
        accented.country_code = String::new();
        accented.postal_code = String::new();
        let body = stripe_body(
            &accented
                .validate(&stripe_without_address(), (2030, 1))
                .unwrap(),
        );
        assert!(std::str::from_utf8(&body)
            .unwrap()
            .ends_with("&card%5Bname%5D=Zo%C3%AB+%26+Co"));
        assert_eq!(body.capacity(), body.len());
    }

    fn stripe_without_address() -> PaymentProvider {
        PaymentProvider::Stripe {
            publishable_key: "pk_test".into(),
            need_country: false,
            need_postal_code: false,
            need_cardholder_name: true,
        }
    }

    /// An endpoint that keeps sending is cut off at the cap instead of
    /// being read into memory whole.
    #[test]
    fn a_provider_answer_is_read_only_up_to_its_cap() {
        let mut body = Vec::new();
        assert!(append_capped(&mut body, &[b'a'; MAX_PROVIDER_ANSWER - 1]));
        assert!(append_capped(&mut body, b"b"));
        assert_eq!(body.len(), MAX_PROVIDER_ANSWER);
        assert!(!append_capped(&mut body, b"c"));
        assert_eq!(
            body.len(),
            MAX_PROVIDER_ANSWER,
            "a refused chunk is not kept"
        );
    }

    /// The provider's own words reach the user, but not its control
    /// characters, its direction overrides, its line breaks or its length.
    #[test]
    fn a_provider_reason_is_filtered_folded_and_cut() {
        assert_eq!(
            provider_message(&json!({"error": {"message": "Your card was declined."}})),
            "Your card was declined."
        );
        assert_eq!(
            provider_message(&json!({"message": "Card\u{202E}detcelfer\n\u{1b}[2Jdeclined\t "})),
            "Carddetcelfer [2Jdeclined"
        );
        let long = provider_message(&json!({"message": "x".repeat(10_000)}));
        assert_eq!(long.chars().count(), MAX_PROVIDER_REASON_CHARS + 1);
        assert!(long.ends_with('…'));
        assert_eq!(
            provider_message(&json!({"message": "\u{200B} \n"})),
            t!("core-payment-no-reason")
        );
    }

    #[test]
    fn luhn_fails_anything_that_is_not_a_digit_without_panicking() {
        assert!(passes_luhn("4242424242424242"));
        assert!(!passes_luhn("42424242424a4242"));
        assert!(!passes_luhn("4242 4242 4242 4242"));
        assert!(!passes_luhn(""));
    }

    /// A period outside TDLib's `int32` is read as none, not wrapped round
    /// onto some other term.
    #[test]
    fn a_subscription_period_out_of_range_is_not_wrapped() {
        let form = PaymentForm::parse(&json!({
            "id": "5",
            "type": {
                "@type": "paymentFormTypeStarSubscription",
                "pricing": {"period": 4_294_967_296_i64 + 30, "star_count": 10}
            }
        }))
        .unwrap();
        assert_eq!(
            form.kind,
            PaymentFormKind::StarSubscription {
                star_count: 10,
                period: 0
            }
        );
    }

    #[test]
    fn mastercard_includes_its_two_series() {
        for number in ["5105105105105100", "2221000000000009", "2720990000000007"] {
            assert_eq!(card_brand(number), "Mastercard", "{number}");
        }
        assert_ne!(card_brand("2220990000000000"), "Mastercard");
        assert_ne!(card_brand("2721000000000000"), "Mastercard");
    }

    #[test]
    fn an_unsupported_provider_is_not_called_an_invalid_answer() {
        assert_ne!(
            PaymentError::UnsupportedProvider.to_string(),
            PaymentError::InvalidProviderResponse.to_string()
        );
    }

    #[test]
    fn card_validation_is_luhn_expiry_and_provider_requirement_aware() {
        assert!(card("4242 4242 4242 4242")
            .validate(&stripe(), (2030, 1))
            .is_ok());
        assert!(matches!(
            card("4242 4242 4242 4241").validate(&stripe(), (2030, 1)),
            Err(CardProblem::Number)
        ));
        let mut expired = card("4242 4242 4242 4242");
        expired.expiry = "01/29".into();
        assert!(matches!(
            expired.validate(&stripe(), (2030, 1)),
            Err(CardProblem::Expiry)
        ));
    }

    #[test]
    fn insecure_provider_urls_are_never_given_card_details() {
        assert!(matches!(
            secure_url("http://payments.example/token"),
            Err(PaymentError::InsecureProvider)
        ));
        assert!(secure_url("https://payments.example/token").is_ok());
    }

    /// The bypass this check exists for: TDLib's own gate is a prefix/suffix
    /// test on the raw string, so the allowed suffix in a query string or
    /// fragment satisfies it while the request goes somewhere else entirely.
    #[test]
    fn smart_glocal_rejects_a_host_that_only_looks_right() {
        for hostile in [
            "https://attacker.example/collect?x=.smart-glocal.com/cds/v1/tokenize/card",
            "https://attacker.example/collect#.smart-glocal.com/cds/v1/tokenize/card",
            "https://attacker.example/.smart-glocal.com/cds/v1/tokenize/card",
            "https://notsmart-glocal.com/cds/v1/tokenize/card",
            "https://smart-glocal.com.attacker.example/cds/v1/tokenize/card",
            "http://api.smart-glocal.com/cds/v1/tokenize/card",
            "https://api.smart-glocal.com/cds/v1/collect",
            "https://api.smart-glocal.com:8443/cds/v1/tokenize/card",
            "https://user:pass@api.smart-glocal.com/cds/v1/tokenize/card",
            "https://user@api.smart-glocal.com/cds/v1/tokenize/card",
        ] {
            assert!(
                matches!(
                    smart_glocal_endpoint(hostile),
                    Err(PaymentError::InsecureProvider)
                ),
                "accepted {hostile}"
            );
        }
    }

    #[test]
    fn smart_glocal_accepts_its_own_domain() {
        for allowed in [
            "https://api.smart-glocal.com/cds/v1/tokenize/card",
            "https://smart-glocal.com/cds/v1/tokenize/card",
            // HTTPS's own port, written out, is the same address.
            "https://api.smart-glocal.com:443/cds/v1/tokenize/card",
        ] {
            assert!(smart_glocal_endpoint(allowed).is_ok(), "refused {allowed}");
        }
    }

    #[test]
    fn amounts_keep_the_currency_and_its_minor_unit() {
        assert_eq!(format_amount(149900, "try"), "1499.00 TRY");
        assert_eq!(format_amount(500, "JPY"), "500 JPY");
        assert_eq!(format_amount(-1234, "KWD"), "-1.234 KWD");
        // Every representable amount is written as itself.
        assert_eq!(format_amount(i64::MIN, "USD"), "-92233720368547758.08 USD");
        assert_eq!(format_amount(i64::MIN, "JPY"), "-9223372036854775808 JPY");
    }

    /// Amounts keep their exact digits; only the separator is the
    /// language's.
    #[test]
    fn amounts_and_card_errors_read_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(format_amount(1250, "usd"), "12,50 USD");
            assert_eq!(format_amount(-5, "EUR"), "-0,05 EUR");
            assert_eq!(format_amount(1500, "JPY"), "1500 JPY");
            assert_eq!(
                PaymentError::Provider("declined".to_owned()).to_string(),
                "Ödeme sağlayıcısı kartı reddetti: declined"
            );
            assert_eq!(card_brand("6011000000000004"), "kart");
        });
        assert_eq!(format_amount(-5, "EUR"), "-0.05 EUR");
        assert_eq!(
            PaymentError::Card(CardProblem::Number).to_string(),
            "Enter a valid card number"
        );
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
        let invoice = invoice_needing(true, true, true, false);
        assert_eq!(
            order_problem(&OrderInfo::default(), &invoice),
            Some(OrderProblem::Name)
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
