//! Moderation: the TDLib boundary of [`crate::moderation`] and of the event
//! log.
//!
//! Every write here reports its outcome to the caller rather than logging and
//! returning `Ok`. A moderation write that failed silently is the worst kind
//! in this client: the member list would redraw with the status the user
//! chose while the server kept the old one, and the next thing they learn is
//! that somebody they removed is still posting.

use super::*;
use crate::types::{ChatEvent, ChatEventLogFilters, MessageSender};

impl Session {
    /// Writes a member's whole status. TDLib replaces the object, which is
    /// why `ChatMemberStatus` models every field it carries.
    pub async fn set_chat_member_status(
        &self,
        chat_id: ChatId,
        member_id: MessageSender,
        status: ChatMemberStatus,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatMemberStatus",
                "chat_id": chat_id,
                "member_id": member_id.to_json(),
                "status": status.to_json(),
            }))
            .await
            .map(|_| ())
    }

    /// One member's current standing, read back from the server.
    ///
    /// Read before every editor opens, never taken from the list on screen:
    /// `can_be_edited` and the rights themselves decide what the editor may
    /// offer, and a page built from a stale row would offer a control the
    /// server refuses — the same rule the delete dialog follows for
    /// `can_be_deleted_for_all_users`.
    pub async fn chat_member(
        &self,
        chat_id: ChatId,
        member_id: MessageSender,
    ) -> TdResult<ChatMemberStatus> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "getChatMember",
                "chat_id": chat_id,
                "member_id": member_id.to_json(),
            }))
            .await?;
        // `ChatMemberStatus::parse` reads anything it does not know as an
        // ordinary member. Here that would open an editor on rights and a
        // `can_be_edited` the server never sent — the stale-row mistake this
        // read exists to prevent — so an unknown status is an error.
        known_member_status(&raw["status"])
            .ok_or_else(|| TdError::Decode("getChatMember returned no known status".into()))
    }

    /// Adds one person to a group or channel.
    ///
    /// `addChatMember` answers `failedToAddMembers` rather than an error when
    /// privacy settings refuse: an empty list is the only success, and a
    /// non-empty one is reported as a failure so the surface never claims
    /// somebody was added who was not.
    pub async fn add_chat_member(&self, chat_id: ChatId, user_id: UserId) -> TdResult<()> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "addChatMember",
                "chat_id": chat_id,
                "user_id": user_id,
                // Unigram passes 0 here for a supergroup and 100 for a basic
                // group; 0 shares no history, which is the safer default and
                // the only one this client can explain.
                "forward_limit": 0,
            }))
            .await?;
        let failed = raw["failed_to_add_members"]
            .as_array()
            .is_some_and(|items| !items.is_empty());
        if failed {
            return Err(TdError::Api {
                code: 400,
                message: "USER_PRIVACY_RESTRICTED".to_owned(),
            });
        }
        Ok(())
    }

    /// An administrator's custom title, or an ordinary member's tag. TDLib
    /// caps it at 16 characters without emoji and refuses anything else, so
    /// the surface enforces the same limit before asking.
    pub async fn set_chat_member_tag(
        &self,
        chat_id: ChatId,
        user_id: UserId,
        tag: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatMemberTag",
                "chat_id": chat_id,
                "user_id": user_id,
                "tag": tag,
            }))
            .await
            .map(|_| ())
    }

    /// Deletes every message a sender posted in this chat.
    pub async fn delete_chat_messages_by_sender(
        &self,
        chat_id: ChatId,
        sender: MessageSender,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteChatMessagesBySender",
                "chat_id": chat_id,
                "sender_id": sender.to_json(),
            }))
            .await
            .map(|_| ())
    }

    /// Reports messages to a supergroup's own administrators as spam.
    pub async fn report_supergroup_spam(
        &self,
        supergroup_id: i64,
        message_ids: &[MessageId],
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "reportSupergroupSpam",
                "supergroup_id": supergroup_id,
                "message_ids": message_ids,
            }))
            .await
            .map(|_| ())
    }

    /// Tells Telegram that the aggressive anti-spam filter deleted something
    /// it should not have. Callable only for a message that came out of the
    /// event log saying so.
    pub async fn report_supergroup_anti_spam_false_positive(
        &self,
        supergroup_id: i64,
        message_id: MessageId,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "reportSupergroupAntiSpamFalsePositive",
                "supergroup_id": supergroup_id,
                "message_id": message_id,
            }))
            .await
            .map(|_| ())
    }

    /// The minimum interval between two members' messages, in seconds.
    pub async fn set_chat_slow_mode_delay(&self, chat_id: ChatId, seconds: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatSlowModeDelay",
                "chat_id": chat_id,
                "slow_mode_delay": seconds,
            }))
            .await
            .map(|_| ())
    }

    pub async fn set_aggressive_anti_spam(
        &self,
        supergroup_id: i64,
        enabled: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleSupergroupHasAggressiveAntiSpamEnabled",
                "supergroup_id": supergroup_id,
                "has_aggressive_anti_spam_enabled": enabled,
            }))
            .await
            .map(|_| ())
    }

    /// Whether this account is in a position to hand a chat over at all.
    ///
    /// Asked *before* the password is requested, because three of TDLib's
    /// four answers are refusals the user can do something about — and two
    /// of them are "come back later", which is worth saying before somebody
    /// types their password rather than after.
    pub async fn can_transfer_ownership(&self) -> TdResult<OwnershipTransferReadiness> {
        let raw = self
            .handle
            .send_raw(json!({"@type": "canTransferOwnership"}))
            .await?;
        let retry = raw["retry_after"].as_i64().unwrap_or(0);
        Ok(match raw["@type"].as_str().unwrap_or("") {
            "canTransferOwnershipResultOk" => OwnershipTransferReadiness::Ready,
            "canTransferOwnershipResultPasswordNeeded" => {
                OwnershipTransferReadiness::PasswordNeeded
            }
            "canTransferOwnershipResultPasswordTooFresh" => {
                OwnershipTransferReadiness::PasswordTooFresh { retry_after: retry }
            }
            "canTransferOwnershipResultSessionTooFresh" => {
                OwnershipTransferReadiness::SessionTooFresh { retry_after: retry }
            }
            other => {
                return Err(TdError::Decode(format!(
                    "canTransferOwnership answered {other}"
                )))
            }
        })
    }

    /// Hands the chat over. Irreversible, and the password never leaves this
    /// call: it arrives as a `Zeroizing` value from the surface and is
    /// dropped with the request.
    pub async fn transfer_chat_ownership(
        &self,
        chat_id: ChatId,
        user_id: UserId,
        password: &str,
    ) -> TdResult<()> {
        self.handle
            .send_secret(json!({
                "@type": "transferChatOwnership",
                "chat_id": chat_id,
                "user_id": user_id,
                "password": password,
            }))
            .await
            .map(|_| ())
    }

    /// One page of the chat's event log, newest first.
    ///
    /// `from_event_id` is 0 for the first page and the last event's id for
    /// every page after it — TDLib pages this log by id rather than by
    /// offset, so a log that grows while it is being read does not skip or
    /// repeat entries.
    ///
    /// `filters` is an `Option` because the schema says "pass **null** to get
    /// chat events of all types". An all-false `chatEventLogFilters` is not
    /// the same request: it asks for none of them, and the log comes back
    /// empty.
    pub async fn chat_event_log(
        &self,
        chat_id: ChatId,
        query: &str,
        from_event_id: i64,
        limit: i64,
        filters: Option<ChatEventLogFilters>,
        user_ids: &[UserId],
    ) -> TdResult<Vec<ChatEvent>> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "getChatEventLog",
                "chat_id": chat_id,
                "query": query,
                "from_event_id": from_event_id,
                "limit": limit.clamp(1, 100),
                "filters": filters.map(ChatEventLogFilters::to_json),
                "user_ids": user_ids,
            }))
            .await?;
        Ok(parse_list(&raw["events"], ChatEvent::parse))
    }

    /// The administrators of a chat, which is the one member list a basic
    /// group can produce — `getSupergroupMembers` needs a supergroup, but
    /// `getChatAdministrators` takes any chat.
    pub async fn chat_administrators(&self, chat_id: ChatId) -> TdResult<Vec<ChatAdministrator>> {
        let raw = self
            .handle
            .send_raw(json!({"@type": "getChatAdministrators", "chat_id": chat_id}))
            .await?;
        parse_chat_administrators(&raw)
    }
}

/// A member status TDLib actually sent, or `None` for a missing or unknown
/// one.
fn known_member_status(status: &Value) -> Option<ChatMemberStatus> {
    matches!(
        status["@type"].as_str()?,
        "chatMemberStatusCreator"
            | "chatMemberStatusAdministrator"
            | "chatMemberStatusMember"
            | "chatMemberStatusRestricted"
            | "chatMemberStatusLeft"
            | "chatMemberStatusBanned"
    )
    .then(|| ChatMemberStatus::parse(status))
}

/// `chatAdministrators`. An answer without the list is an error, not a chat
/// with no administrators, and an entry without a user is left out rather
/// than listed as user 0.
fn parse_chat_administrators(raw: &Value) -> TdResult<Vec<ChatAdministrator>> {
    let items = raw["administrators"].as_array().ok_or_else(|| {
        TdError::Decode("getChatAdministrators returned no administrators".into())
    })?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let user_id = item["user_id"].as_i64().filter(|id| *id != 0)?;
            Some(ChatAdministrator {
                user_id,
                custom_title: item["custom_title"].as_str().unwrap_or("").to_owned(),
                is_owner: item["is_owner"].as_bool().unwrap_or(false),
                can_be_edited: item["can_be_edited"].as_bool().unwrap_or(false),
            })
        })
        .collect())
}

/// TDLib's `CanTransferOwnershipResult`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnershipTransferReadiness {
    Ready,
    /// The account has no two-step password, which Telegram requires before
    /// anything can be handed over.
    PasswordNeeded,
    PasswordTooFresh {
        retry_after: i64,
    },
    SessionTooFresh {
        retry_after: i64,
    },
}

/// One entry of `getChatAdministrators`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAdministrator {
    pub user_id: UserId,
    pub custom_title: String,
    pub is_owner: bool,
    pub can_be_edited: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_status_tdlib_sent_is_read_as_one() {
        assert_eq!(
            known_member_status(&json!({"@type": "chatMemberStatusMember"})),
            Some(ChatMemberStatus::Member)
        );
        assert_eq!(
            known_member_status(&json!({"@type": "chatMemberStatusLeft"})),
            Some(ChatMemberStatus::Left)
        );
        // `parse` would call both of these an ordinary member.
        assert_eq!(known_member_status(&Value::Null), None);
        assert_eq!(
            known_member_status(&json!({"@type": "chatMemberStatusSomethingNew"})),
            None
        );
    }

    #[test]
    fn administrators_without_a_user_are_left_out_and_a_missing_list_is_an_error() {
        let admins = parse_chat_administrators(&json!({
            "@type": "chatAdministrators",
            "administrators": [
                {"@type": "chatAdministrator", "user_id": 7, "custom_title": "Mod",
                 "is_owner": false, "can_be_edited": true},
                {"@type": "chatAdministrator", "custom_title": "Ghost"},
            ],
        }))
        .expect("a list");
        assert_eq!(
            admins,
            [ChatAdministrator {
                user_id: 7,
                custom_title: "Mod".to_owned(),
                is_owner: false,
                can_be_edited: true,
            }]
        );
        assert!(parse_chat_administrators(&json!({"@type": "error"})).is_err());
    }
}
