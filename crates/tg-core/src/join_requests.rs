//! Requests to join a group or channel, and what an administrator may do
//! with them.
//!
//! An invite link can be made to ask an administrator first
//! (`creates_join_request`), and so can a public chat (`join_by_request`).
//! The people waiting are listed by `getChatJoinRequests` and answered one
//! at a time with `processChatJoinRequest`, or all at once with
//! `processChatJoinRequests`. Declining someone does not stop them asking
//! again; banning them does, which is a second request with a right of its
//! own.

use serde_json::Value;

use crate::types::{ChatKind, ChatMemberStatus, UserId};

/// One person waiting to be let in (`chatJoinRequest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    pub user_id: UserId,
    /// When they asked, as a Unix time.
    pub date: i64,
    /// Their bio as the request carries it, cleaned for speech: the one
    /// thing an administrator has to go on besides the name.
    pub bio: String,
}

impl JoinRequest {
    fn parse(v: &Value) -> Option<JoinRequest> {
        let user_id = v["user_id"].as_i64().filter(|id| *id > 0)?;
        Some(JoinRequest {
            user_id,
            date: v["date"].as_i64().unwrap_or(0),
            bio: crate::text::sanitize_spoken(v["bio"].as_str().unwrap_or("").trim()),
        })
    }

    /// The request as `getChatJoinRequests` takes it back as the place to
    /// continue from (`offset_request`).
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "@type": "chatJoinRequest",
            "user_id": self.user_id,
            "date": self.date,
            "bio": self.bio,
        })
    }
}

/// One page of `chatJoinRequests`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequestPage {
    /// TDLib calls it approximate, so it is said, never relied on to stop.
    pub total_count: i64,
    pub requests: Vec<JoinRequest>,
}

impl JoinRequestPage {
    pub fn parse(v: &Value) -> JoinRequestPage {
        let requests: Vec<JoinRequest> = v["requests"]
            .as_array()
            .map(|list| list.iter().filter_map(JoinRequest::parse).collect())
            .unwrap_or_default();
        JoinRequestPage {
            total_count: v["total_count"]
                .as_i64()
                .unwrap_or(requests.len() as i64)
                .max(requests.len() as i64),
            requests,
        }
    }
}

/// How many people are waiting, from `chat.pending_join_requests`, which
/// TDLib leaves null when nobody is.
pub fn pending_count(chat: &Value) -> i64 {
    chat["pending_join_requests"]["total_count"]
        .as_i64()
        .unwrap_or(0)
        .max(0)
}

/// Whether this account may answer the chat's join requests: an owner, or
/// an administrator with `can_invite_users`, the right TDLib asks for. A
/// one-to-one chat has nobody to let in.
pub fn can_manage(kind: ChatKind, status: ChatMemberStatus) -> bool {
    matches!(kind, ChatKind::BasicGroup | ChatKind::Supergroup { .. })
        && status.is_privileged()
        && status.rights().can_invite_users
}

/// What can be done with one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinRequestAction {
    Approve,
    Decline,
    /// Decline, then ban them, so they cannot ask again. Banning takes
    /// `can_restrict_members`, which answering requests does not.
    DeclineAndBan,
}

impl JoinRequestAction {
    pub fn id(self) -> &'static str {
        match self {
            JoinRequestAction::Approve => "approve",
            JoinRequestAction::Decline => "decline",
            JoinRequestAction::DeclineAndBan => "decline-and-ban",
        }
    }

    pub fn from_id(id: &str) -> Option<JoinRequestAction> {
        [
            JoinRequestAction::Approve,
            JoinRequestAction::Decline,
            JoinRequestAction::DeclineAndBan,
        ]
        .into_iter()
        .find(|action| action.id() == id)
    }
}

/// The actions a request offers this account, in menu order. A ban keeps
/// someone from asking again only in a supergroup or channel
/// (`banChatMember`); in a basic group it would remove a non-member and stop
/// nothing, so it is not offered there.
pub fn request_actions(status: ChatMemberStatus, is_supergroup: bool) -> Vec<JoinRequestAction> {
    let mut actions = vec![JoinRequestAction::Approve, JoinRequestAction::Decline];
    if is_supergroup && status.is_privileged() && status.rights().can_restrict_members {
        actions.push(JoinRequestAction::DeclineAndBan);
    }
    actions
}

/// What answering one request came to. Declining and banning are two
/// requests, and the second can fail after the first went through: that is
/// its own outcome, never reported as either a success or a plain failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinRequestOutcome {
    Approved,
    Declined,
    DeclinedAndBanned,
    /// Declined, but the ban was refused: they can ask again.
    DeclinedNotBanned(String),
    Failed(String),
}

impl JoinRequestOutcome {
    /// Whether the request is answered and its row can go.
    pub fn answered(&self) -> bool {
        !matches!(self, JoinRequestOutcome::Failed(_))
    }

    /// Whether anything went wrong, which is said `Urgent`.
    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            JoinRequestOutcome::Failed(_) | JoinRequestOutcome::DeclinedNotBanned(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ChatAdministratorRights;
    use serde_json::json;

    #[test]
    fn a_page_is_read_and_a_bio_cleaned() {
        let page = JoinRequestPage::parse(&json!({
            "@type": "chatJoinRequests",
            "total_count": 1,
            "requests": [
                {"@type": "chatJoinRequest", "user_id": 5, "date": 100, "bio": " hi\u{202e}there "},
                {"@type": "chatJoinRequest", "user_id": 0, "date": 1, "bio": ""},
                {"@type": "chatJoinRequest", "user_id": 6, "date": 90, "bio": ""},
            ],
        }));
        assert_eq!(
            page.requests,
            vec![
                JoinRequest {
                    user_id: 5,
                    date: 100,
                    bio: "hithere".into(),
                },
                JoinRequest {
                    user_id: 6,
                    date: 90,
                    bio: String::new(),
                },
            ]
        );
        // Never fewer than were listed, whatever the approximate count says.
        assert_eq!(page.total_count, 2);
        assert_eq!(page.requests[0].to_json()["@type"], "chatJoinRequest");
        assert_eq!(page.requests[0].to_json()["user_id"], 5);
    }

    #[test]
    fn the_pending_count_is_zero_when_tdlib_sends_none() {
        assert_eq!(
            pending_count(&json!({"pending_join_requests": {"total_count": 3, "user_ids": [1]}})),
            3
        );
        assert_eq!(pending_count(&json!({"pending_join_requests": null})), 0);
        assert_eq!(pending_count(&json!({})), 0);
    }

    /// The owner and an administrator who may invite answer requests; a
    /// member does not, and the ban needs the right to restrict.
    #[test]
    fn who_may_answer_and_who_may_ban() {
        let group = ChatKind::Supergroup { is_channel: false };
        let inviter = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_invite_users: true,
            ..ChatAdministratorRights::default()
        });
        assert!(can_manage(group, ChatMemberStatus::OWNER));
        assert!(can_manage(group, inviter));
        assert!(!can_manage(group, ChatMemberStatus::Member));
        assert!(!can_manage(
            ChatKind::Private { user_id: 3 },
            ChatMemberStatus::OWNER
        ));
        // The profile offers them only while somebody is waiting.
        let profile = |pending, can_manage_join_requests| crate::types::ChatProfile {
            pending_join_requests: pending,
            can_manage_join_requests,
            ..crate::types::ChatProfile::bare(1, group, "Team".into())
        };
        assert!(profile(2, true).offers_join_requests());
        assert!(!profile(0, true).offers_join_requests());
        assert!(!profile(2, false).offers_join_requests());

        assert_eq!(
            request_actions(inviter, true),
            vec![JoinRequestAction::Approve, JoinRequestAction::Decline]
        );
        assert_eq!(
            request_actions(ChatMemberStatus::OWNER, true).last(),
            Some(&JoinRequestAction::DeclineAndBan)
        );
        assert_eq!(
            request_actions(ChatMemberStatus::OWNER, false).last(),
            Some(&JoinRequestAction::Decline)
        );
        for action in request_actions(ChatMemberStatus::OWNER, true) {
            assert_eq!(JoinRequestAction::from_id(action.id()), Some(action));
        }
    }

    #[test]
    fn a_ban_that_failed_after_a_decline_is_its_own_outcome() {
        let half = JoinRequestOutcome::DeclinedNotBanned("CHAT_ADMIN_REQUIRED".into());
        assert!(half.answered() && half.is_failure());
        let failed = JoinRequestOutcome::Failed("timeout".into());
        assert!(!failed.answered() && failed.is_failure());
        assert!(!JoinRequestOutcome::DeclinedAndBanned.is_failure());
    }
}
