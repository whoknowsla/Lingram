//! A bot's mini app: what each bridge message asks for, and the answers the
//! page is owed.
//!
//! Every message the page sends ([`crate::web::BridgeMessage`]) becomes one
//! [`MiniAppRequest`]. The ones Lingram carries out are modelled with their
//! arguments checked. The ones it does not — sensors, biometry, location,
//! device storage, home-screen shortcuts — are answered with the failure
//! event the page's script library waits for, so a page asking for them is
//! told no instead of waiting forever. Anything unknown is ignored.

use serde_json::{json, Value};

use crate::text::sanitize_spoken;
use crate::web::BridgeMessage;

/// How the mini app was opened, which decides what it may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MiniAppLaunch {
    /// From an inline button or a menu, with `openWebApp`: closed with
    /// `closeWebApp(launch_id)`.
    Session { launch_id: i64 },
    /// From a reply keyboard button (`getWebAppUrl`): the only kind that may
    /// send data back as the button's message (`sendWebAppData`).
    KeyboardButton { button_text: String },
}

impl MiniAppLaunch {
    pub fn can_send_data(&self) -> bool {
        matches!(self, MiniAppLaunch::KeyboardButton { .. })
    }
}

/// A button the app draws at the bottom of its window: Lingram shows it as a
/// real button under the page, named by the app's text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ButtonSetup {
    pub visible: bool,
    pub active: bool,
    /// The app is working; the button cannot be pressed meanwhile.
    pub progress: bool,
    pub text: String,
}

impl ButtonSetup {
    /// Shown only when the app wants it and gave it a name to be read by.
    pub fn is_shown(&self) -> bool {
        self.visible && !self.text.is_empty()
    }

    pub fn is_pressable(&self) -> bool {
        self.is_shown() && self.active && !self.progress
    }

    fn parse(data: &Value) -> ButtonSetup {
        ButtonSetup {
            visible: data["is_visible"].as_bool().unwrap_or(false),
            active: data["is_active"].as_bool().unwrap_or(true),
            progress: data["is_progress_visible"].as_bool().unwrap_or(false),
            text: short_text(&data["text"], 64),
        }
    }
}

/// One button of a popup the app asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PopupButton {
    pub id: String,
    pub kind: PopupButtonKind,
    /// The app's label; empty for the kinds Lingram names itself.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupButtonKind {
    Default,
    Destructive,
    Ok,
    Close,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Popup {
    pub title: String,
    pub message: String,
    pub buttons: Vec<PopupButton>,
}

/// A feature the app asked for that Lingram does not offer, said once so the
/// user knows why nothing happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingFeature {
    Location,
    QrScanner,
    ShareToStory,
    InlineQuery,
    FullScreen,
    EmojiStatus,
    PreparedMessage,
    ChooseChat,
    Clipboard,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MiniAppRequest {
    Close,
    SendData(String),
    MainButton(ButtonSetup),
    SecondaryButton(ButtonSetup),
    BackButton {
        visible: bool,
    },
    SettingsButton {
        visible: bool,
    },
    ClosingConfirmation {
        needed: bool,
    },
    RequestTheme,
    RequestViewport,
    RequestSafeArea,
    RequestContentSafeArea,
    /// An ordinary web address, for the browser under Lingram's link rules.
    OpenLink(String),
    /// A Telegram link, as the whole `https://t.me/…` address.
    OpenTelegramLink(String),
    OpenInvoice {
        slug: String,
    },
    OpenPopup(Popup),
    RequestWriteAccess,
    RequestPhone,
    CustomMethod {
        request_id: Value,
        method: String,
        parameters: String,
    },
    /// Answered with `reply`; `missing` is said when the user should know.
    Refused {
        reply: Option<(&'static str, Value)>,
        missing: Option<MissingFeature>,
    },
    /// Nothing to do and nothing owed: readiness, colours, haptics.
    Ignored,
}

/// Reads one bridge message.
pub fn parse_request(message: &BridgeMessage) -> MiniAppRequest {
    let data = &message.data;
    let refuse = |name: &'static str, payload: Value| MiniAppRequest::Refused {
        reply: Some((name, payload)),
        missing: None,
    };
    let refuse_said =
        |name: &'static str, payload: Value, missing: MissingFeature| MiniAppRequest::Refused {
            reply: Some((name, payload)),
            missing: Some(missing),
        };
    let unsupported = json!({"error": "UNSUPPORTED"});
    let request_id = || data.get("req_id").cloned().unwrap_or(Value::Null);
    match message.name.as_str() {
        "web_app_close" => MiniAppRequest::Close,
        "web_app_data_send" => match data["data"].as_str() {
            // Bot API caps the data at 4096 bytes.
            Some(text) if !text.is_empty() && text.len() <= 4096 => {
                MiniAppRequest::SendData(text.to_owned())
            }
            _ => MiniAppRequest::Ignored,
        },
        "web_app_setup_main_button" => MiniAppRequest::MainButton(ButtonSetup::parse(data)),
        "web_app_setup_secondary_button" => {
            MiniAppRequest::SecondaryButton(ButtonSetup::parse(data))
        }
        "web_app_setup_back_button" => MiniAppRequest::BackButton {
            visible: data["is_visible"].as_bool().unwrap_or(false),
        },
        "web_app_setup_settings_button" => MiniAppRequest::SettingsButton {
            visible: data["is_visible"].as_bool().unwrap_or(false),
        },
        "web_app_setup_closing_behavior" => MiniAppRequest::ClosingConfirmation {
            needed: data["need_confirmation"].as_bool().unwrap_or(false),
        },
        "web_app_request_theme" => MiniAppRequest::RequestTheme,
        "web_app_request_viewport" => MiniAppRequest::RequestViewport,
        "web_app_request_safe_area" => MiniAppRequest::RequestSafeArea,
        "web_app_request_content_safe_area" => MiniAppRequest::RequestContentSafeArea,
        "web_app_open_link" => match data["url"].as_str() {
            Some(url) if url.len() <= 2048 => MiniAppRequest::OpenLink(url.to_owned()),
            _ => MiniAppRequest::Ignored,
        },
        "web_app_open_tg_link" => match data["path_full"].as_str() {
            // A path on t.me, never a whole address the app chose.
            Some(path)
                if path.starts_with('/') && !path.starts_with("//") && path.len() <= 2048 =>
            {
                MiniAppRequest::OpenTelegramLink(format!("https://t.me{path}"))
            }
            _ => MiniAppRequest::Ignored,
        },
        "web_app_open_invoice" => match data["slug"].as_str() {
            Some(slug) if !slug.is_empty() && slug.len() <= 256 => MiniAppRequest::OpenInvoice {
                slug: slug.to_owned(),
            },
            _ => MiniAppRequest::Ignored,
        },
        "web_app_open_popup" => parse_popup(data)
            .map(MiniAppRequest::OpenPopup)
            .unwrap_or(MiniAppRequest::Ignored),
        "web_app_request_write_access" => MiniAppRequest::RequestWriteAccess,
        "web_app_request_phone" => MiniAppRequest::RequestPhone,
        "web_app_invoke_custom_method" => match data["method"].as_str() {
            Some(method) if !method.is_empty() && method.len() <= 128 => {
                MiniAppRequest::CustomMethod {
                    request_id: request_id(),
                    method: method.to_owned(),
                    parameters: serde_json::to_string(&data["params"])
                        .unwrap_or_else(|_| "null".to_owned()),
                }
            }
            _ => MiniAppRequest::Ignored,
        },
        // Reading the clipboard would hand a page whatever the user last
        // copied — a password, a code. It is never offered.
        "web_app_read_text_from_clipboard" => refuse_said(
            "clipboard_text_received",
            json!({"req_id": request_id()}),
            MissingFeature::Clipboard,
        ),
        "web_app_start_accelerometer" => refuse("accelerometer_failed", unsupported),
        "web_app_start_device_orientation" => refuse("device_orientation_failed", unsupported),
        "web_app_start_gyroscope" => refuse("gyroscope_failed", unsupported),
        "web_app_biometry_get_info" | "web_app_biometry_request_access" => {
            refuse("biometry_info_received", json!({"available": false}))
        }
        "web_app_biometry_request_auth" => {
            refuse("biometry_auth_requested", json!({"status": "failed"}))
        }
        "web_app_biometry_update_token" => {
            refuse("biometry_token_updated", json!({"status": "failed"}))
        }
        "web_app_check_location" => refuse("location_checked", json!({"available": false})),
        "web_app_request_location" => refuse_said(
            "location_requested",
            json!({"available": false}),
            MissingFeature::Location,
        ),
        "web_app_request_file_download" => {
            refuse("file_download_requested", json!({"status": "cancelled"}))
        }
        "web_app_check_home_screen" => {
            refuse("home_screen_checked", json!({"status": "unsupported"}))
        }
        "web_app_add_to_home_screen" => refuse("home_screen_failed", unsupported),
        "web_app_request_fullscreen" => {
            refuse_said("fullscreen_failed", unsupported, MissingFeature::FullScreen)
        }
        "web_app_request_emoji_status_access" => refuse(
            "emoji_status_access_requested",
            json!({"status": "cancelled"}),
        ),
        "web_app_set_emoji_status" => refuse_said(
            "emoji_status_failed",
            unsupported,
            MissingFeature::EmojiStatus,
        ),
        "web_app_send_prepared_message" => refuse_said(
            "prepared_message_failed",
            unsupported,
            MissingFeature::PreparedMessage,
        ),
        "web_app_request_chat" => refuse_said(
            "requested_chat_failed",
            json!({"req_id": request_id(), "error": "UNSUPPORTED"}),
            MissingFeature::ChooseChat,
        ),
        "web_app_device_storage_save_key"
        | "web_app_device_storage_get_key"
        | "web_app_device_storage_clear" => refuse(
            "device_storage_failed",
            json!({"req_id": request_id(), "error": "UNSUPPORTED"}),
        ),
        "web_app_secure_storage_save_key"
        | "web_app_secure_storage_get_key"
        | "web_app_secure_storage_restore_key"
        | "web_app_secure_storage_clear" => refuse(
            "secure_storage_failed",
            json!({"req_id": request_id(), "error": "UNSUPPORTED"}),
        ),
        "web_app_open_scan_qr_popup" => refuse_said(
            "scan_qr_popup_closed",
            Value::Null,
            MissingFeature::QrScanner,
        ),
        "web_app_share_to_story" => MiniAppRequest::Refused {
            reply: None,
            missing: Some(MissingFeature::ShareToStory),
        },
        "web_app_switch_inline_query" => MiniAppRequest::Refused {
            reply: None,
            missing: Some(MissingFeature::InlineQuery),
        },
        _ => MiniAppRequest::Ignored,
    }
}

fn parse_popup(data: &Value) -> Option<Popup> {
    let message = short_text(&data["message"], 256);
    if message.is_empty() {
        return None;
    }
    let buttons: Vec<PopupButton> = data["buttons"]
        .as_array()?
        .iter()
        .filter_map(|button| {
            let id = button["id"].as_str().unwrap_or("");
            if id.len() > 64 {
                return None;
            }
            let kind = match button["type"].as_str().unwrap_or("default") {
                "default" => PopupButtonKind::Default,
                "destructive" => PopupButtonKind::Destructive,
                "ok" => PopupButtonKind::Ok,
                "close" => PopupButtonKind::Close,
                "cancel" => PopupButtonKind::Cancel,
                _ => return None,
            };
            let text = short_text(&button["text"], 64);
            let needs_text = matches!(
                kind,
                PopupButtonKind::Default | PopupButtonKind::Destructive
            );
            if needs_text && text.is_empty() {
                return None;
            }
            Some(PopupButton {
                id: id.to_owned(),
                kind,
                text,
            })
        })
        .collect();
    if buttons.is_empty() || buttons.len() > 3 {
        return None;
    }
    Some(Popup {
        title: short_text(&data["title"], 64),
        message,
        buttons,
    })
}

/// A remote string as it may be shown and spoken: invisible and direction
/// characters removed, trimmed, cut at `limit` characters.
fn short_text(value: &Value, limit: usize) -> String {
    let text = value.as_str().unwrap_or("");
    sanitize_spoken(text).trim().chars().take(limit).collect()
}

/// `viewport_changed`: the page's height in pixels, always settled and
/// expanded, since the window has one size.
pub fn viewport_payload(height: i32) -> Value {
    json!({"height": height.max(0), "is_state_stable": true, "is_expanded": true})
}

/// `safe_area_changed` and `content_safe_area_changed`: nothing covers the
/// page.
pub fn safe_area_payload() -> Value {
    json!({"top": 0, "bottom": 0, "left": 0, "right": 0})
}

/// `popup_closed`: the id of the button chosen, or `None` when the popup was
/// dismissed.
pub fn popup_closed_payload(button_id: Option<&str>) -> Value {
    match button_id {
        Some(id) => json!({"button_id": id}),
        None => json!({}),
    }
}

/// `custom_method_invoked`: TDLib's answer as JSON, or the error.
pub fn custom_method_payload(request_id: &Value, result: Result<&str, &str>) -> Value {
    match result {
        Ok(text) => match serde_json::from_str::<Value>(text) {
            Ok(value) => json!({"req_id": request_id, "result": value}),
            Err(_) => json!({"req_id": request_id, "error": "Could not parse response."}),
        },
        Err(error) => json!({"req_id": request_id, "error": error}),
    }
}

/// How an invoice opened from the app ended, for `invoice_closed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceStatus {
    Paid,
    Cancelled,
    Failed,
    /// Paid, but the bank's check is still to be confirmed.
    Pending,
}

pub fn invoice_closed_payload(slug: &str, status: InvoiceStatus) -> Value {
    let status = match status {
        InvoiceStatus::Paid => "paid",
        InvoiceStatus::Cancelled => "cancelled",
        InvoiceStatus::Failed => "failed",
        InvoiceStatus::Pending => "pending",
    };
    json!({"slug": slug, "status": status})
}

/// `write_access_requested` and `phone_requested`.
pub fn consent_payload(granted: bool, granted_word: &'static str) -> Value {
    json!({"status": if granted { granted_word } else { "cancelled" }})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::parse_bridge;

    fn request(raw: &str) -> MiniAppRequest {
        parse_request(&parse_bridge(raw).expect("bridge message"))
    }

    #[test]
    fn a_main_button_is_shown_only_with_a_name_and_pressed_only_when_ready() {
        let MiniAppRequest::MainButton(button) = request(
            r#"["web_app_setup_main_button","{\"is_visible\":true,\"is_active\":true,\"text\":\"  Pay \\u202e\"}"]"#,
        ) else {
            panic!("main button");
        };
        assert_eq!(button.text, "Pay");
        assert!(button.is_shown() && button.is_pressable());
        let busy = ButtonSetup {
            progress: true,
            ..button.clone()
        };
        assert!(busy.is_shown() && !busy.is_pressable());
        let nameless = ButtonSetup {
            text: String::new(),
            ..button
        };
        assert!(!nameless.is_shown());
    }

    #[test]
    fn a_telegram_link_is_a_path_on_t_me_and_nothing_else() {
        assert_eq!(
            request(r#"["web_app_open_tg_link","{\"path_full\":\"/somebot?start=1\"}"]"#),
            MiniAppRequest::OpenTelegramLink("https://t.me/somebot?start=1".to_owned())
        );
        for bad in [r#"//evil.example/x"#, "evil.example", ""] {
            let raw = format!(
                r#"["web_app_open_tg_link","{}"]"#,
                serde_json::to_string(&json!({"path_full": bad}).to_string())
                    .unwrap()
                    .trim_matches('"')
            );
            assert_eq!(request(&raw), MiniAppRequest::Ignored, "{bad}");
        }
    }

    #[test]
    fn popups_follow_the_library_limits() {
        let ok = request(
            r#"["web_app_open_popup","{\"message\":\"Delete?\",\"buttons\":[{\"id\":\"y\",\"type\":\"destructive\",\"text\":\"Delete\"},{\"id\":\"n\",\"type\":\"cancel\"}]}"]"#,
        );
        let MiniAppRequest::OpenPopup(popup) = ok else {
            panic!("popup");
        };
        assert_eq!(popup.buttons.len(), 2);
        assert_eq!(popup.buttons[1].kind, PopupButtonKind::Cancel);
        // No message, or a nameless default button, or four buttons: none.
        assert_eq!(
            request(
                r#"["web_app_open_popup","{\"message\":\"\",\"buttons\":[{\"id\":\"a\",\"type\":\"ok\"}]}"]"#
            ),
            MiniAppRequest::Ignored
        );
        assert_eq!(
            request(
                r#"["web_app_open_popup","{\"message\":\"m\",\"buttons\":[{\"id\":\"a\",\"type\":\"default\"}]}"]"#
            ),
            MiniAppRequest::Ignored
        );
        assert_eq!(
            request(
                r#"["web_app_open_popup","{\"message\":\"m\",\"buttons\":[{\"type\":\"ok\"},{\"type\":\"ok\"},{\"type\":\"ok\"},{\"type\":\"ok\"}]}"]"#
            ),
            MiniAppRequest::Ignored
        );
    }

    #[test]
    fn what_lingram_does_not_offer_is_answered_not_left_waiting() {
        assert_eq!(
            request(r#"["web_app_read_text_from_clipboard","{\"req_id\":\"7\"}"]"#),
            MiniAppRequest::Refused {
                reply: Some(("clipboard_text_received", json!({"req_id": "7"}))),
                missing: Some(MissingFeature::Clipboard),
            }
        );
        assert_eq!(
            request(r#"["web_app_device_storage_get_key","{\"req_id\":3,\"key\":\"k\"}"]"#),
            MiniAppRequest::Refused {
                reply: Some((
                    "device_storage_failed",
                    json!({"req_id": 3, "error": "UNSUPPORTED"})
                )),
                missing: None,
            }
        );
        assert_eq!(request(r#"["web_app_ready",""]"#), MiniAppRequest::Ignored);
        assert_eq!(request(r#"["something_new",""]"#), MiniAppRequest::Ignored);
    }

    #[test]
    fn only_a_keyboard_button_app_may_send_data() {
        assert!(MiniAppLaunch::KeyboardButton {
            button_text: "Order".into()
        }
        .can_send_data());
        assert!(!MiniAppLaunch::Session { launch_id: 1 }.can_send_data());
        assert_eq!(
            request(r#"["web_app_data_send","{\"data\":\"x\"}"]"#),
            MiniAppRequest::SendData("x".to_owned())
        );
    }

    #[test]
    fn custom_method_answers_carry_the_request_id() {
        let id = json!("r1");
        assert_eq!(
            custom_method_payload(&id, Ok(r#"{"a":1}"#)),
            json!({"req_id": "r1", "result": {"a": 1}})
        );
        assert_eq!(
            custom_method_payload(&id, Err("METHOD_INVALID")),
            json!({"req_id": "r1", "error": "METHOD_INVALID"})
        );
        assert_eq!(
            invoice_closed_payload("abc", InvoiceStatus::Pending),
            json!({"slug": "abc", "status": "pending"})
        );
    }
}
