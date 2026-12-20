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
        // read exists to prevent — so an unknown status is an error, naming
        // the status it was.
        known_member_status(&raw["status"]).ok_or_else(|| {
            TdError::Decode(format!(
                "getChatMember returned an unknown status: {}",
                raw["status"]["@type"].as_str().unwrap_or("none")
            ))
        })
    }

    /// One member as the Members tab would list them, read from the server:
    /// for acting on somebody met outside that list, such as on a line of
    /// the event log. The status is read as [`Session::chat_member`] reads
    /// it, so a menu built from this is as fresh as an editor's.
    pub async fn chat_member_entry(
        &self,
        chat_id: ChatId,
        member_id: MessageSender,
    ) -> TdResult<ChatMemberEntry> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "getChatMember",
                "chat_id": chat_id,
                "member_id": member_id.to_json(),
            }))
            .await?;
        if known_member_status(&raw["status"]).is_none() {
            return Err(TdError::Decode(format!(
                "getChatMember returned an unknown status: {}",
                raw["status"]["@type"].as_str().unwrap_or("none")
            )));
        }
        let user = match member_id {
            MessageSender::User(user_id) => self.fetch_user(user_id).await.ok(),
            MessageSender::Chat(_) => None,
        };
        super::chats::member_entry(&raw, user, |id| {
            self.store.with_chat(id, |chat| chat.title.clone())
        })
        .ok_or_else(|| TdError::Decode("getChatMember returned no member".into()))
    }

    /// How many people are waiting to join, read from TDLib rather than the
    /// store: `chat.pending_join_requests` is not mirrored there.
    pub async fn pending_join_requests(&self, chat_id: ChatId) -> TdResult<i64> {
        let raw = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        Ok(crate::join_requests::pending_count(&raw))
    }

    /// One page of the people waiting to join, every invite link's at once
    /// (`invite_link` empty), continuing after `after` when given.
    pub async fn join_requests(
        &self,
        chat_id: ChatId,
        after: Option<&crate::join_requests::JoinRequest>,
        limit: i64,
    ) -> TdResult<crate::join_requests::JoinRequestPage> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "getChatJoinRequests",
                "chat_id": chat_id,
                "invite_link": "",
                "query": "",
                "offset_request": after.map_or(Value::Null, |request| request.to_json()),
                "limit": limit.clamp(1, 100),
            }))
            .await?;
        Ok(crate::join_requests::JoinRequestPage::parse(&raw))
    }

    /// Approves or declines one request. When `ban` is set the person is
    /// then removed for good (`chatMemberStatusBanned` with no end), which
    /// is what stops them asking again; the two requests are reported
    /// separately, because the second can fail after the first did not.
    pub async fn answer_join_request(
        &self,
        chat_id: ChatId,
        user_id: UserId,
        action: crate::join_requests::JoinRequestAction,
    ) -> crate::join_requests::JoinRequestOutcome {
        use crate::join_requests::{JoinRequestAction, JoinRequestOutcome};
        let answered = self
            .handle
            .send_raw(process_join_request(chat_id, user_id, action))
            .await;
        if let Err(error) = answered {
            return JoinRequestOutcome::Failed(error.to_string());
        }
        match action {
            JoinRequestAction::Approve => JoinRequestOutcome::Approved,
            JoinRequestAction::Decline => JoinRequestOutcome::Declined,
            // The banned status carries one field, its end, and 0 is never:
            // there is nothing else of theirs to carry through.
            JoinRequestAction::DeclineAndBan => match self
                .set_chat_member_status(
                    chat_id,
                    MessageSender::User(user_id),
                    ChatMemberStatus::Banned {
                        banned_until_date: 0,
                    },
                )
                .await
            {
                Ok(()) => JoinRequestOutcome::DeclinedAndBanned,
                Err(error) => JoinRequestOutcome::DeclinedNotBanned(error.to_string()),
            },
        }
    }

    /// Approves or declines every pending request at once.
    pub async fn answer_all_join_requests(&self, chat_id: ChatId, approve: bool) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "processChatJoinRequests",
                "chat_id": chat_id,
                "invite_link": "",
                "approve": approve,
            }))
            .await
            .map(drop)
    }

    /// Adds one person to a group or channel.
    ///
    /// `addChatMember` answers `failedToAddMembers` rather than an error when
    /// privacy settings refuse (`added_or_refused`), so the surface never
    /// claims somebody was added who was not.
    pub async fn add_chat_member(&self, chat_id: ChatId, user_id: UserId) -> TdResult<()> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "addChatMember",
                "chat_id": chat_id,
                "user_id": user_id,
                // A basic group could forward up to 100 earlier messages to
                // the new member (supergroups ignore this); 0 shares no
                // history, which is the safer default and the only one this
                // client can explain.
                "forward_limit": 0,
            }))
            .await?;
        added_or_refused(&raw)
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
    ///
    /// `supergroup_id` here and in the two anti-spam calls below is the
    /// supergroup's own identifier (`Chat::supergroup_id`), not its chat's.
    /// They are different numbers in the same type, so a chat id passed by
    /// mistake compiles and is refused only by the server.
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
    ///
    /// `limit` is held to the schema's range, 1 to 100 ("up to 100"): a
    /// larger one asks for 100 and a smaller one for 1, so a page can be
    /// shorter than a caller's page size without the log having ended.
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

/// `addChatMember`'s `failedToAddMembers`: an empty list is the only success.
///
/// The list is mandatory in the schema, so an answer without one is an error
/// rather than a success nobody confirmed. An entry in it is a refusal by
/// the person's privacy settings — TDLib reports one the same way where it
/// adds a member itself (`USER_PRIVACY_RESTRICTED`,
/// `DialogParticipantManager::set_chat_participant_status`) — including when
/// Premium would have let the invitation through, which is still their
/// setting refusing this account.
fn added_or_refused(raw: &Value) -> TdResult<()> {
    let failed = raw["failed_to_add_members"].as_array().ok_or_else(|| {
        TdError::Decode(format!(
            "addChatMember answered {} without a failed_to_add_members list",
            raw["@type"].as_str().unwrap_or("nothing")
        ))
    })?;
    if failed.is_empty() {
        Ok(())
    } else {
        Err(TdError::Api {
            code: 400,
            message: "USER_PRIVACY_RESTRICTED".to_owned(),
        })
    }
}

/// `chatAdministrators`. An answer without the list is an error, not a chat
/// with no administrators, and an entry without a user is left out rather
/// than listed as user 0.
fn parse_chat_administrators(raw: &Value) -> TdResult<Vec<ChatAdministrator>> {
    let items = raw["administrators"].as_array().ok_or_else(|| {
        TdError::Decode(format!(
            "getChatAdministrators answered {} without an administrators list",
            raw["@type"].as_str().unwrap_or("nothing")
        ))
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

/// The request answering one join request: approved only when approving;
/// declining, with or without the ban that follows, declines it.
fn process_join_request(
    chat_id: ChatId,
    user_id: UserId,
    action: crate::join_requests::JoinRequestAction,
) -> Value {
    json!({
        "@type": "processChatJoinRequest",
        "chat_id": chat_id,
        "user_id": user_id,
        "approve": action == crate::join_requests::JoinRequestAction::Approve,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_approving_approves_a_join_request() {
        use crate::join_requests::JoinRequestAction;
        for (action, approve) in [
            (JoinRequestAction::Approve, true),
            (JoinRequestAction::Decline, false),
            (JoinRequestAction::DeclineAndBan, false),
        ] {
            let request = process_join_request(-100, 7, action);
            assert_eq!(request["approve"], approve, "{action:?}");
            assert_eq!(
                (request["chat_id"].as_i64(), request["user_id"].as_i64()),
                (Some(-100), Some(7))
            );
        }
    }

    /// A request that never reached Telegram is never reported as
    /// answered: an administrator told "approved" would not look again.
    #[test]
    fn an_unanswered_join_request_is_reported_as_failed() {
        use crate::join_requests::{JoinRequestAction, JoinRequestOutcome};
        let session = Session::refusing();
        for action in [
            JoinRequestAction::Approve,
            JoinRequestAction::Decline,
            JoinRequestAction::DeclineAndBan,
        ] {
            let outcome = crate::test_support::block_on(
                session.answer_join_request(-100, 7, action),
                std::time::Duration::from_secs(5),
            )
            .expect("a refusal answers at once");
            assert!(
                matches!(outcome, JoinRequestOutcome::Failed(_)),
                "{action:?}: {outcome:?}"
            );
        }
    }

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

    /// Only an empty list is somebody added. An answer without the list is
    /// not a success nobody refused: it is an answer this client cannot read.
    #[test]
    fn a_member_is_added_only_when_nobody_was_refused() {
        assert!(added_or_refused(&json!({
            "@type": "failedToAddMembers",
            "failed_to_add_members": [],
        }))
        .is_ok());
        let refused = added_or_refused(&json!({
            "@type": "failedToAddMembers",
            "failed_to_add_members": [{
                "@type": "failedToAddMember",
                "user_id": 7,
                "premium_would_allow_invite": true,
                "premium_required_to_send_messages": false,
            }],
        }));
        assert!(matches!(
            refused,
            Err(TdError::Api { ref message, .. }) if message == "USER_PRIVACY_RESTRICTED"
        ));
        assert!(matches!(
            added_or_refused(&json!({"@type": "ok"})),
            Err(TdError::Decode(_))
        ));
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
