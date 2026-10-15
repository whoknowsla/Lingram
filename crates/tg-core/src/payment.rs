//! Telegram invoice/payment domain types and provider tokenization.
//!
//! Card details exist only in [`CardInput`] and are zeroized on drop. They are
//! sent directly to the payment provider selected by Telegram; neither TDLib
//! nor Lingram's logs receive the card number or security code.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::types::parse_int64;
use tg_i18n::t;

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
            subscription_period: v["subscription_period"].as_i64().unwrap_or(0) as i32,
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

    pub fn subtotal(&self) -> i64 {
        self.price_parts.iter().map(|part| part.amount).sum()
    }

    pub fn needs_order_info(&self) -> bool {
        self.need_name
            || self.need_phone_number
            || self.need_email_address
            || self.need_shipping_address
    }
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
            title: text(&v["product_info"], "title"),
            description: text(&v["product_info"]["description"], "text"),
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
                period: form_type["pricing"]["period"].as_i64().unwrap_or(0) as i32,
            },
            other => PaymentFormKind::Unsupported(other.to_owned()),
        };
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
            shipping_options: v["shipping_options"]
                .as_array()
                .map(|options| options.iter().map(ShippingOption::parse).collect())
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
            title: text(v, "title"),
            price_parts: price_parts(&v["price_parts"]),
        }
    }

    pub fn total(&self) -> i64 {
        self.price_parts.iter().map(|part| part.amount).sum()
    }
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
        let number = Zeroizing::new(
            self.number
                .chars()
                .filter(|character| !character.is_whitespace() && *character != '-')
                .collect::<String>(),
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
            return Err(PaymentError::InvalidProviderResponse);
        }
    };
    Ok(TokenizedCard {
        credentials: PaymentCredentials::New { data, allow_save },
        title,
    })
}

async fn stripe_token(key: &str, card: &ValidatedCard) -> Result<String, PaymentError> {
    let endpoint = secure_url("https://api.stripe.com/v1/tokens")?;
    let mut form = vec![
        ("card[number]", card.number.as_str()),
        ("card[cvc]", card.security_code.as_str()),
    ];
    let expiry_month = card.expiry_month.to_string();
    let expiry_year = card.expiry_year.to_string();
    form.push(("card[exp_month]", &expiry_month));
    form.push(("card[exp_year]", &expiry_year));
    if !card.cardholder_name.is_empty() {
        form.push(("card[name]", &card.cardholder_name));
    }
    if !card.country_code.is_empty() {
        form.push(("card[address_country]", &card.country_code));
    }
    if !card.postal_code.is_empty() {
        form.push(("card[address_zip]", &card.postal_code));
    }

    let response = http_client()?
        .post(endpoint)
        .basic_auth(key, Some(""))
        .form(&form)
        .send()
        .await
        .map_err(|_| PaymentError::Network)?;
    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|_| PaymentError::InvalidProviderResponse)?;
    if !status.is_success() {
        return Err(PaymentError::Provider(provider_message(&body)));
    }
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
    // Serialized into a buffer this function owns and wipes, rather than
    // through `.json(&json!(...))`. That path leaves the number and the
    // security code in a `Value` and in serde's own buffer, neither of which
    // is zeroized, on top of the copy reqwest keeps. Only reqwest's own copy
    // is out of reach from here.
    let body = Zeroizing::new(
        serde_json::to_vec(&json!({
            "card": {
                "number": card.number.as_str(),
                "expiration_month": format!("{:02}", card.expiry_month),
                "expiration_year": format!("{:02}", card.expiry_year % 100),
                "security_code": card.security_code.as_str(),
            }
        }))
        .map_err(|_| PaymentError::InvalidProviderResponse)?,
    );
    let response = http_client()?
        .post(endpoint)
        .header("X-PUBLIC-TOKEN", public_token)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .body(body.to_vec())
        .send()
        .await
        .map_err(|_| PaymentError::Network)?;
    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|_| PaymentError::InvalidProviderResponse)?;
    if !status.is_success() {
        return Err(PaymentError::Provider(provider_message(&body)));
    }
    let token = body["data"]["token"].as_str().unwrap_or("");
    if token.is_empty() {
        return Err(PaymentError::InvalidProviderResponse);
    }
    Ok(json!({"type": "card", "token": token}).to_string())
}

/// The client every tokenization request goes through.
///
/// It follows no redirect. The address is checked before the request is sent
/// (`secure_url`, `smart_glocal_endpoint`), and a 307 or 308 would re-send the
/// card to a location that check never saw; no tokenizer answers a card with
/// a redirect.
fn http_client() -> Result<reqwest::Client, PaymentError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| PaymentError::Network)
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
fn smart_glocal_endpoint(value: &str) -> Result<reqwest::Url, PaymentError> {
    let url = secure_url(value)?;
    let host = url.host_str().ok_or(PaymentError::InsecureProvider)?;
    let host_matches = host == SMART_GLOCAL_DOMAIN
        || host
            .strip_suffix(SMART_GLOCAL_DOMAIN)
            .is_some_and(|prefix| prefix.ends_with('.'));
    if !host_matches || url.path() != SMART_GLOCAL_PATH {
        tracing::warn!("refusing a SmartGlocal tokenization address outside its own domain");
        return Err(PaymentError::InsecureProvider);
    }
    Ok(url)
}

fn provider_message(body: &Value) -> String {
    body["error"]["message"]
        .as_str()
        .or_else(|| body["message"].as_str())
        .filter(|message| !message.trim().is_empty())
        .map_or_else(|| t!("core-payment-no-reason"), str::to_owned)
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

fn passes_luhn(number: &str) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for digit in number.bytes().rev() {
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
    } else if number
        .get(..2)
        .and_then(|prefix| prefix.parse::<u32>().ok())
        .is_some_and(|prefix| (51..=55).contains(&prefix))
    {
        "Mastercard".to_owned()
    } else {
        t!("core-payment-card-generic")
    }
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
                    label: text(part, "label"),
                    amount: part["amount"].as_i64().unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").to_owned()
}

fn i64_list(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

/// Formats Telegram's smallest-unit amount without depending on a process
/// locale. The ISO code remains visible/spoken, so an unfamiliar symbol can
/// never be mistaken for another currency.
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
    let scale = 10_i64.pow(decimals);
    let sign = if amount < 0 { "-" } else { "" };
    let absolute = amount.saturating_abs();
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
        ] {
            assert!(smart_glocal_endpoint(allowed).is_ok(), "refused {allowed}");
        }
    }

    #[test]
    fn amounts_keep_the_currency_and_its_minor_unit() {
        assert_eq!(format_amount(149900, "try"), "1499.00 TRY");
        assert_eq!(format_amount(500, "JPY"), "500 JPY");
        assert_eq!(format_amount(-1234, "KWD"), "-1.234 KWD");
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
            assert_eq!(card_brand("6011000000000004"), "Kart");
        });
        assert_eq!(format_amount(-5, "EUR"), "-0.05 EUR");
        assert_eq!(
            PaymentError::Card(CardProblem::Number).to_string(),
            "Enter a valid card number"
        );
    }
}
