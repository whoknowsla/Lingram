//! The round trips behind the embedded web engine: bots' mini apps, the
//! temporary password a saved card needs, Telegram Premium and Instant View.

use zeroize::Zeroizing;

use crate::events::{HistoryChange, SemanticEvent};

use super::*;

/// How long sharing a phone number waits for the message to arrive before
/// saying it is still on its way.
const PHONE_SHARE_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The least a temporary password must still be valid for to be used. One
/// about to lapse would pass the check, expire while the user reads the
/// payment's review and get the payment refused: it is made again instead.
const TEMPORARY_PASSWORD_MARGIN: i64 = 300;

/// What sharing the account's phone number with a bot came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneShare {
    /// The contact card reached the bot's chat.
    Sent,
    /// TDLib took it and is still sending it.
    Pending,
    /// Nothing was sent: the user blocked the bot.
    BotBlocked,
    /// Nothing was sent: the account has no phone number.
    NoPhone,
    /// The send failed, with TDLib's reason.
    Failed(String),
}

/// A mini app ready to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebAppPage {
    /// Non-zero for an app opened with `openWebApp`, which is closed with
    /// `closeWebApp` when its window goes.
    pub launch_id: i64,
    pub url: String,
    /// The bridge may be used only while the page is on the URL's origin.
    pub require_same_origin: bool,
}

impl WebAppPage {
    fn parse(v: &Value, launch_id: i64) -> TdResult<WebAppPage> {
        let url = v["url"].as_str().unwrap_or("").to_owned();
        if url.is_empty() {
            return Err(TdError::Decode(
                "the mini app came without an address".into(),
            ));
        }
        Ok(WebAppPage {
            launch_id,
            url,
            require_same_origin: v["require_same_origin"].as_bool().unwrap_or(false),
        })
    }
}

/// A named mini app found by a link (`searchWebApp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundWebApp {
    pub title: String,
    pub request_write_access: bool,
    pub skip_confirmation: bool,
}

fn open_parameters(dark: bool) -> Value {
    json!({
        "@type": "webAppOpenParameters",
        "theme": crate::web::theme_parameters(dark),
        "application_name": "Lingram",
        "mode": {"@type": "webAppOpenModeFullSize"},
    })
}

impl Session {
    /// Opens a mini app in a chat from an inline button or a bot's menu.
    pub async fn open_web_app(
        &self,
        chat_id: ChatId,
        bot_user_id: UserId,
        url: &str,
        topic: Option<MessageTopic>,
        dark: bool,
    ) -> TdResult<WebAppPage> {
        let info = self
            .handle
            .send_raw(json!({
                "@type": "openWebApp",
                "chat_id": chat_id,
                "bot_user_id": bot_user_id,
                "url": url,
                "topic_id": topic.map(MessageTopic::to_json),
                "reply_to": null,
                "parameters": open_parameters(dark),
            }))
            .await?;
        let launch_id = crate::types::parse_int64(&info["launch_id"]);
        WebAppPage::parse(&info["url"], launch_id)
    }

    /// Tells TDLib the app opened with [`Session::open_web_app`] is closed.
    pub async fn close_web_app(&self, launch_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "closeWebApp",
                "web_app_launch_id": launch_id.to_string(),
            }))
            .await
            .map(drop)
    }

    /// The address of a mini app opened from a reply keyboard button.
    pub async fn web_app_url(
        &self,
        bot_user_id: UserId,
        url: &str,
        dark: bool,
    ) -> TdResult<WebAppPage> {
        let page = self
            .handle
            .send_raw(json!({
                "@type": "getWebAppUrl",
                "bot_user_id": bot_user_id,
                "url": url,
                "parameters": open_parameters(dark),
            }))
            .await?;
        WebAppPage::parse(&page, 0)
    }

    /// A bot's main mini app (`t.me/bot?startapp`).
    pub async fn main_web_app(
        &self,
        chat_id: ChatId,
        bot_user_id: UserId,
        start_parameter: &str,
        dark: bool,
    ) -> TdResult<WebAppPage> {
        let app = self
            .handle
            .send_raw(json!({
                "@type": "getMainWebApp",
                "chat_id": chat_id,
                "bot_user_id": bot_user_id,
                "start_parameter": start_parameter,
                "parameters": open_parameters(dark),
            }))
            .await?;
        WebAppPage::parse(&app["url"], 0)
    }

    /// A bot's named mini app, before it is opened.
    pub async fn find_web_app(
        &self,
        bot_user_id: UserId,
        short_name: &str,
    ) -> TdResult<FoundWebApp> {
        let found = self
            .handle
            .send_raw(json!({
                "@type": "searchWebApp",
                "bot_user_id": bot_user_id,
                "web_app_short_name": short_name,
            }))
            .await?;
        Ok(FoundWebApp {
            title: crate::text::sanitize_spoken(found["web_app"]["title"].as_str().unwrap_or("")),
            request_write_access: found["request_write_access"].as_bool().unwrap_or(false),
            skip_confirmation: found["skip_confirmation"].as_bool().unwrap_or(false),
        })
    }

    /// The address of a named mini app (`t.me/bot/app`).
    pub async fn web_app_link_url(
        &self,
        chat_id: ChatId,
        bot_user_id: UserId,
        short_name: &str,
        start_parameter: &str,
        allow_write_access: bool,
        dark: bool,
    ) -> TdResult<WebAppPage> {
        let page = self
            .handle
            .send_raw(json!({
                "@type": "getWebAppLinkUrl",
                "chat_id": chat_id,
                "bot_user_id": bot_user_id,
                "web_app_short_name": short_name,
                "start_parameter": start_parameter,
                "allow_write_access": allow_write_access,
                "parameters": open_parameters(dark),
            }))
            .await?;
        WebAppPage::parse(&page, 0)
    }

    /// Sends what a keyboard button's app hands back, as the button's
    /// message.
    pub async fn send_web_app_data(
        &self,
        bot_user_id: UserId,
        button_text: &str,
        data: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "sendWebAppData",
                "bot_user_id": bot_user_id,
                "button_text": button_text,
                "data": data,
            }))
            .await
            .map(drop)
    }

    /// A mini app's call to its bot's server (`web_app_invoke_custom_method`,
    /// which its cloud storage uses); the answer is JSON text.
    pub async fn web_app_custom_request(
        &self,
        bot_user_id: UserId,
        method: &str,
        parameters: &str,
    ) -> TdResult<String> {
        let result = self
            .handle
            .send_raw(json!({
                "@type": "sendWebAppCustomRequest",
                "bot_user_id": bot_user_id,
                "method": method,
                "parameters": parameters,
            }))
            .await?;
        Ok(result["result"].as_str().unwrap_or("null").to_owned())
    }

    /// Whether the bot may already message this account.
    pub async fn can_bot_send_messages(&self, bot_user_id: UserId) -> bool {
        self.handle
            .send_raw(json!({"@type": "canBotSendMessages", "bot_user_id": bot_user_id}))
            .await
            .is_ok()
    }

    pub async fn allow_bot_to_send_messages(&self, bot_user_id: UserId) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "allowBotToSendMessages", "bot_user_id": bot_user_id}))
            .await
            .map(drop)
    }

    /// Sends this account's own contact card to the bot, after the user
    /// agreed. A bot the user blocked is not unblocked to receive it: that
    /// is refused instead. `sendMessage` answers with the message still
    /// being sent, and the user is not in the bot's chat to see it fail, so
    /// the outcome waits for the send's own end, for a while.
    pub async fn share_phone_number_with_bot(&self, bot_user_id: UserId) -> TdResult<PhoneShare> {
        let me = self.handle.send_raw(json!({"@type": "getMe"})).await?;
        let phone = me["phone_number"].as_str().unwrap_or("").to_owned();
        if phone.is_empty() {
            return Ok(PhoneShare::NoPhone);
        }
        let chat = self
            .handle
            .send_raw(json!({"@type": "createPrivateChat", "user_id": bot_user_id, "force": false}))
            .await?;
        if chat["block_list"]["@type"].as_str() == Some("blockListMain") {
            return Ok(PhoneShare::BotBlocked);
        }
        let chat_id = chat["id"].as_i64().unwrap_or(0);
        // Before the send, so its end cannot slip past.
        let mut events = self.subscribe(EventFilter::Chat(chat_id));
        let message = self
            .handle
            .send_raw(json!({
                "@type": "sendMessage",
                "chat_id": chat_id,
                "input_message_content": {
                    "@type": "inputMessageContact",
                    "contact": {
                        "@type": "contact",
                        "phone_number": phone,
                        "first_name": me["first_name"].as_str().unwrap_or(""),
                        "last_name": me["last_name"].as_str().unwrap_or(""),
                        "vcard": "",
                        "user_id": me["id"].as_i64().unwrap_or(0),
                    },
                },
            }))
            .await?;
        if message["sending_state"].is_null() {
            return Ok(PhoneShare::Sent);
        }
        let sent_id = message["id"].as_i64().unwrap_or(0);
        // A Tokio timer, so the wait runs on the tg-core runtime; it is the
        // caller's, and cancelled with it.
        let outcome = RuntimeTask::spawn(async move {
            let ended = async {
                while let Some(event) = events.recv().await {
                    let SemanticEvent::HistoryChanged { change, .. } = event else {
                        continue;
                    };
                    match change {
                        HistoryChange::SendSucceeded { old_id, .. } if old_id == sent_id => {
                            return PhoneShare::Sent;
                        }
                        HistoryChange::SendFailed { old_id, error, .. } if old_id == sent_id => {
                            return PhoneShare::Failed(error);
                        }
                        _ => {}
                    }
                }
                PhoneShare::Pending
            };
            tokio::time::timeout(PHONE_SHARE_WAIT, ended)
                .await
                .unwrap_or(PhoneShare::Pending)
        })
        .await;
        Ok(outcome.unwrap_or(PhoneShare::Pending))
    }

    /// Starts a bot's chat with a parameter (`t.me/bot?start=…`).
    pub async fn send_bot_start(
        &self,
        bot_user_id: UserId,
        chat_id: ChatId,
        parameter: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "sendBotStartMessage",
                "bot_user_id": bot_user_id,
                "chat_id": chat_id,
                "parameter": parameter,
            }))
            .await
            .map(drop)
    }

    /// Whether a temporary password is set and still valid: what paying
    /// with a saved card needs.
    pub async fn temporary_password_is_valid(&self) -> TdResult<bool> {
        let state = self
            .handle
            .send_raw(json!({"@type": "getTemporaryPasswordState"}))
            .await?;
        Ok(state["has_password"].as_bool().unwrap_or(false)
            && state["valid_for"].as_i64().unwrap_or(0) >= TEMPORARY_PASSWORD_MARGIN)
    }

    /// Sets a temporary password for half an hour from the account's
    /// two-step verification password, which is sent in a wiped buffer.
    pub async fn create_temporary_password(&self, password: Zeroizing<String>) -> TdResult<()> {
        self.handle
            .send_secret(json!({
                "@type": "createTemporaryPassword",
                "password": &*password,
                "valid_for": 1800,
            }))
            .await
            .map(drop)
    }

    /// `getPremiumState` and `getPremiumFeatures`, read together for the
    /// Telegram Premium page.
    pub async fn premium_page(&self) -> TdResult<crate::premium::PremiumPage> {
        let (state, features) = tokio::join!(
            self.handle.send_raw(json!({"@type": "getPremiumState"})),
            self.handle.send_raw(json!({
                "@type": "getPremiumFeatures",
                "source": {"@type": "premiumSourceSettings"},
            })),
        );
        let state = state?;
        let features = features?;
        let is_premium = self
            .store
            .user(self.store.my_id())
            .is_some_and(|me| me.is_premium);
        Ok(crate::premium::PremiumPage::parse(
            &state, &features, is_premium,
        ))
    }

    /// Tells Telegram the subscribe button was pressed, as its apps do
    /// before following the payment link.
    pub async fn click_premium_subscription_button(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "clickPremiumSubscriptionButton"}))
            .await
            .map(drop)
    }

    /// Resolves an internal link object (such as a Premium payment link) to
    /// its `t.me` address, which Lingram's link handling then follows.
    pub async fn internal_link_url(&self, link: &Value) -> TdResult<String> {
        let text = self
            .handle
            .send_raw(json!({"@type": "getInternalLink", "type": link, "is_http": true}))
            .await?;
        let url = text["url"].as_str().unwrap_or("").to_owned();
        if url.is_empty() {
            return Err(TdError::Decode("the link has no address".into()));
        }
        Ok(url)
    }

    /// The Instant View of a web page, as TDLib's page blocks.
    pub async fn instant_view(&self, url: &str) -> TdResult<Value> {
        self.handle
            .send_raw(json!({
                "@type": "getWebPageInstantView",
                "url": url,
                "only_local": false,
            }))
            .await
    }
}
