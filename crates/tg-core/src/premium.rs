//! Telegram Premium as the Settings page shows it: whether the account has
//! it, what it unlocks, its limits, and the ways to subscribe.
//!
//! Every subscription is bought through its `payment_link`, an internal link
//! that leads to an ordinary invoice or bot: the checkout that follows is the
//! one every invoice uses. The link is kept as the object Telegram sends and
//! followed as one; it is usually an autostart link to Telegram's Premium
//! bot, which TDLib cannot write as an address. Feature and limit kinds stay
//! TDLib's constructor names here; `tg_summary` words them.

use serde_json::Value;

use crate::links::TelegramLink;
use crate::text::sanitize_spoken;
use crate::types::parse_int64;

#[derive(Debug, Clone, PartialEq)]
pub struct PremiumPage {
    pub is_premium: bool,
    /// Telegram's own sentence about the account's subscription.
    pub state: String,
    /// `premiumFeature…` constructor names, in Telegram's order.
    pub features: Vec<String>,
    pub limits: Vec<PremiumLimit>,
    pub options: Vec<PremiumOption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PremiumLimit {
    /// A `premiumLimitType…` constructor name.
    pub kind: String,
    pub default_value: i32,
    pub premium_value: i32,
}

/// One way to subscribe.
#[derive(Debug, Clone, PartialEq)]
pub struct PremiumOption {
    pub currency: String,
    /// The whole price, in the currency's smallest units.
    pub amount: i64,
    pub month_count: i32,
    pub discount_percentage: i32,
    pub is_current: bool,
    /// The internal link to follow; `None` when Telegram gave none, or one
    /// Lingram cannot follow, and the option cannot be bought here.
    pub payment_link: Option<TelegramLink>,
}

impl PremiumOption {
    /// The price per month, rounded down, for comparing options.
    pub fn monthly_amount(&self) -> i64 {
        if self.month_count > 0 {
            self.amount / i64::from(self.month_count)
        } else {
            self.amount
        }
    }

    pub fn can_be_bought(&self) -> bool {
        self.payment_link.is_some() && self.amount > 0 && !self.is_current
    }
}

impl PremiumPage {
    /// Reads `premiumState` and `premiumFeatures`. App icons are left out:
    /// they change a phone's home screen, which this client has none of.
    pub fn parse(state: &Value, features: &Value, is_premium: bool) -> PremiumPage {
        let features_list = features["features"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|feature| feature["@type"].as_str())
                    .filter(|kind| *kind != "premiumFeatureAppIcons")
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let limits = features["limits"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|limit| {
                        let kind = limit["type"]["@type"].as_str()?.to_owned();
                        Some(PremiumLimit {
                            kind,
                            default_value: limit["default_value"].as_i64().unwrap_or(0) as i32,
                            premium_value: limit["premium_value"].as_i64().unwrap_or(0) as i32,
                        })
                    })
                    .filter(|limit| limit.premium_value > limit.default_value)
                    .collect()
            })
            .unwrap_or_default();
        let options = state["payment_options"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|entry| {
                        let option = &entry["payment_option"];
                        PremiumOption {
                            currency: option["currency"].as_str().unwrap_or("").to_owned(),
                            amount: parse_int64(&option["amount"]),
                            month_count: option["month_count"].as_i64().unwrap_or(0) as i32,
                            discount_percentage: option["discount_percentage"].as_i64().unwrap_or(0)
                                as i32,
                            is_current: entry["is_current"].as_bool().unwrap_or(false),
                            payment_link: option
                                .get("payment_link")
                                .filter(|link| link.is_object())
                                .map(TelegramLink::parse)
                                .filter(|link| !matches!(link, TelegramLink::Unsupported { .. })),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        PremiumPage {
            is_premium,
            state: sanitize_spoken(state["state"]["text"].as_str().unwrap_or("")),
            features: features_list,
            limits,
            options,
        }
    }

    /// The options that can be bought here, cheapest per month first.
    pub fn purchasable(&self) -> Vec<&PremiumOption> {
        let mut options: Vec<&PremiumOption> = self
            .options
            .iter()
            .filter(|option| option.can_be_bought())
            .collect();
        options.sort_by_key(|option| (option.monthly_amount(), -option.month_count));
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page() -> PremiumPage {
        PremiumPage::parse(
            &json!({
                "@type": "premiumState",
                "state": {"@type": "formattedText", "text": "Premium\u{202e} is not active", "entities": []},
                "payment_options": [
                    {"payment_option": {"currency": "USD", "amount": "499", "discount_percentage": 0,
                        "month_count": 1, "store_product_id": "",
                        "payment_link": {"@type": "internalLinkTypeBotStart", "bot_username": "PremiumBot", "start_parameter": "m1", "autostart": true}},
                     "is_current": false, "is_upgrade": false, "last_transaction_id": ""},
                    {"payment_option": {"currency": "USD", "amount": "4799", "discount_percentage": 20,
                        "month_count": 12, "store_product_id": "", "payment_link": null},
                     "is_current": false, "is_upgrade": false, "last_transaction_id": ""},
                ],
            }),
            &json!({
                "@type": "premiumFeatures",
                "features": [
                    {"@type": "premiumFeatureIncreasedLimits"},
                    {"@type": "premiumFeatureAppIcons"},
                    {"@type": "premiumFeatureVoiceRecognition"},
                ],
                "limits": [
                    {"type": {"@type": "premiumLimitTypePinnedChatCount"}, "default_value": 5, "premium_value": 10},
                    {"type": {"@type": "premiumLimitTypeBioLength"}, "default_value": 70, "premium_value": 70},
                ],
            }),
            false,
        )
    }

    #[test]
    fn the_page_reads_features_limits_and_options() {
        let page = page();
        assert_eq!(page.state, "Premium is not active");
        assert_eq!(
            page.features,
            vec![
                "premiumFeatureIncreasedLimits",
                "premiumFeatureVoiceRecognition"
            ]
        );
        // A limit Premium does not raise says nothing.
        assert_eq!(page.limits.len(), 1);
        assert_eq!(page.limits[0].premium_value, 10);
        assert_eq!(page.options.len(), 2);
        assert_eq!(page.options[0].amount, 499);
        assert_eq!(page.options[1].monthly_amount(), 399);
    }

    #[test]
    fn only_options_with_a_link_can_be_bought_here() {
        let page = page();
        let options = page.purchasable();
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].month_count, 1);
    }

    /// Telegram's Premium bot link has no address TDLib will write, so it is
    /// kept as the link it is, autostart included.
    #[test]
    fn the_payment_link_is_kept_as_the_link_telegram_sent() {
        let page = page();
        assert_eq!(
            page.options[0].payment_link,
            Some(TelegramLink::BotStart {
                bot_username: "PremiumBot".into(),
                start_parameter: "m1".into(),
                autostart: true,
            })
        );
    }

    #[test]
    fn a_link_lingram_cannot_follow_cannot_be_bought_here() {
        let page = PremiumPage::parse(
            &json!({
                "payment_options": [
                    {"payment_option": {"currency": "USD", "amount": "499", "month_count": 1,
                        "payment_link": {"@type": "internalLinkTypeSomethingNew"}},
                     "is_current": false},
                ],
            }),
            &json!({}),
            false,
        );
        assert_eq!(page.options[0].payment_link, None);
        assert!(page.purchasable().is_empty());
    }
}
