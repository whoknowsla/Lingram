//! Freedesktop desktop notifications backed by TDLib notification ids.
//!
//! The reducer owns notification state; this module only renders a current
//! store snapshot. IDs include the account and TDLib group so withdrawals do
//! not collide across accounts.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gtk::gio;
use tg_core::types::{
    ChatKind, NotificationGroupKind, NotificationItem, NotificationKey, NotificationPayload,
};
use tg_core::Session;

const MAX_NOTIFICATION_AGE_SECONDS: i64 = 60 * 60;

pub fn is_stale(item: &NotificationItem) -> bool {
    if item.date <= 0 {
        return false;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(item.date);
    now.saturating_sub(item.date) > MAX_NOTIFICATION_AGE_SECONDS
}

pub fn send(
    app: &adw::Application,
    account_id: u32,
    session: &Arc<Session>,
    item: &NotificationItem,
) {
    let (title, body) = notification_text(session, item);
    let notification = gio::Notification::new(&title);
    notification.set_body(Some(&body));
    if item.is_silent {
        notification.set_priority(gio::NotificationPriority::Low);
    }
    notification.set_default_action_and_target_value(
        "app.open-notification",
        Some(&(account_id, item.chat_id, item.message_id()).to_variant()),
    );
    app.send_notification(Some(&desktop_id(account_id, item.key)), &notification);
}

pub fn withdraw(app: &adw::Application, account_id: u32, key: NotificationKey) {
    app.withdraw_notification(&desktop_id(account_id, key));
}

fn desktop_id(account_id: u32, key: NotificationKey) -> String {
    format!(
        "account-{account_id}-group-{}-notification-{}",
        key.group_id, key.id
    )
}

fn notification_text(session: &Session, item: &NotificationItem) -> (String, String) {
    match &item.payload {
        NotificationPayload::Call => {
            return ("Telegram call".to_owned(), "Incoming call".to_owned());
        }
        NotificationPayload::SecretChat => {
            return (
                "Telegram".to_owned(),
                "You have a new secret message".to_owned(),
            );
        }
        _ if item.group_kind == NotificationGroupKind::SecretChat => {
            return (
                "Telegram".to_owned(),
                "You have a new secret message".to_owned(),
            );
        }
        _ => {}
    }
    if !item.permits_preview() {
        return ("Telegram".to_owned(), "You have a new message".to_owned());
    }

    let chat = session.store.chat(item.chat_id);
    let title = chat
        .as_ref()
        .map(|chat| chat.title.trim())
        .filter(|title| !title.is_empty())
        .unwrap_or("Telegram")
        .to_owned();
    let (sender, summary) = match &item.payload {
        NotificationPayload::Message { message, .. } => (
            session.store.sender_name(message),
            tg_summary::content_summary(&message.content),
        ),
        NotificationPayload::PushMessage {
            sender_name,
            summary,
            ..
        } => (sender_name.clone(), summary.clone()),
        _ => (String::new(), "You have a new message".to_owned()),
    };
    let names_sender = chat.as_ref().is_some_and(|chat| {
        matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { .. }
        )
    });
    let body = if names_sender && !sender.trim().is_empty() {
        format!("{}: {summary}", sender.trim())
    } else {
        summary
    };
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_ids_do_not_collide_between_accounts_or_groups() {
        let key = NotificationKey { group_id: 2, id: 3 };
        assert_ne!(desktop_id(1, key), desktop_id(2, key));
        assert_ne!(
            desktop_id(1, key),
            desktop_id(1, NotificationKey { group_id: 4, id: 3 })
        );
    }
}
