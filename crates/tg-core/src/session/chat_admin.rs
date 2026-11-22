//! Creating groups and channels, and writing the edits an existing one
//! accepts.
//!
//! The decisions all live in `crate::chat_admin`; this file is only the TDLib
//! boundary. Two things it owns and the pure layer cannot:
//!
//! - **Reading the state back.** `chat_edit_state` re-fetches the chat and
//!   its full info every time, never trusting the store, because another
//!   device changes this state and a stale surface would write a value the
//!   user never chose.
//! - **Carrying out an upgrade mid-plan.** `upgradeBasicGroupChatToSupergroup`
//!   returns a *different* chat, so everything after it addresses the new id.

use super::*;
use crate::chat_admin::{
    ChatEditChange, ChatEditState, CreatedChat, NewChatKind, UsernameAvailability,
};

impl Session {
    /// Creates a group or a channel.
    ///
    /// A group is created as a *basic* group, which is what Unigram does when
    /// the member list fits (`NewGroupViewModel.Create`): it needs no
    /// members, it is cheap, and Telegram upgrades it on its own when it
    /// grows. A channel has no basic form and is always a supergroup with
    /// `is_channel` set.
    ///
    /// `members` are invited by `createNewBasicGroupChat` itself.
    /// `createNewSupergroupChat` takes no member list — Unigram's channel
    /// flow invites people afterwards, as a step of its own — so a channel
    /// asked for with members is refused before anything is created, rather
    /// than created without them and reported as made.
    ///
    /// The title is TDLib's to judge: it refuses an empty one itself ("Title
    /// must be non-empty", after stripping the invisible characters a
    /// `trim` here would keep), and that answer is the true one to report.
    ///
    /// The returned id is only handed back once the reducer has seen the
    /// chat, so the caller may open it immediately.
    pub async fn create_chat(
        &self,
        kind: NewChatKind,
        title: &str,
        description: &str,
        members: &[UserId],
        message_auto_delete_time: i64,
    ) -> TdResult<CreatedChat> {
        if kind == NewChatKind::Channel && !members.is_empty() {
            return Err(TdError::InvalidArgument(
                "a channel is created without members; invite them once it exists".into(),
            ));
        }
        let title = title.trim();
        // Trimmed once, so a group and a channel keep the same text.
        let description = description.trim();
        let events = self.subscribe(EventFilter::ChatList);
        let (chat_id, failed_to_add) = match kind {
            NewChatKind::Group => {
                let response = self
                    .handle
                    .send_raw(json!({
                        "@type": "createNewBasicGroupChat",
                        "user_ids": members,
                        "title": title,
                        "message_auto_delete_time": message_auto_delete_time,
                    }))
                    .await?;
                let failed = response["failed_to_add_members"]["failed_to_add_members"]
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .filter_map(|entry| entry["user_id"].as_i64())
                            .collect()
                    })
                    .unwrap_or_default();
                (
                    created_chat_id(&response, "chat_id", "createNewBasicGroupChat")?,
                    failed,
                )
            }
            NewChatKind::Forum | NewChatKind::Channel => {
                let response = self
                    .handle
                    .send_raw(new_supergroup_request(
                        kind,
                        title,
                        description,
                        message_auto_delete_time,
                    ))
                    .await?;
                (
                    created_chat_id(&response, "id", "createNewSupergroupChat")?,
                    Vec::new(),
                )
            }
        };
        self.wait_for_chat(chat_id, events).await?;
        // A basic group holds a description too, but `createNewBasicGroupChat`
        // takes no room for one. Its failure is reported alongside the chat
        // rather than instead of it: the group exists either way.
        let mut description_error = None;
        if kind == NewChatKind::Group && !description.is_empty() {
            if let Err(error) = self.set_chat_description(chat_id, description).await {
                description_error = Some(error);
            }
        }
        // A forum is created empty; its people are invited now, one request
        // each, as the Members tab adds people, so a refusal is the
        // person's own and is reported with its reason. The forum exists
        // whatever they answer.
        let mut refused = Vec::new();
        if kind == NewChatKind::Forum {
            for user_id in members {
                if let Err(error) = self.add_chat_member(chat_id, *user_id).await {
                    refused.push((*user_id, crate::moderation::add_member_refusal(&error)));
                }
            }
        }
        Ok(CreatedChat {
            chat_id,
            failed_to_add,
            refused,
            description_error,
        })
    }

    /// Everything the edit surface shows, read straight from TDLib.
    pub async fn chat_edit_state(&self, chat_id: ChatId) -> TdResult<ChatEditState> {
        let raw_chat = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        let chat = Chat::parse(&raw_chat);
        let has_protected_content = raw_chat["has_protected_content"].as_bool().unwrap_or(false);

        match chat.kind {
            ChatKind::BasicGroup => {
                let (group, full) = self.basic_group_with_full_info(chat.basic_group_id).await?;
                Ok(ChatEditState {
                    kind: chat.kind,
                    title: chat.title,
                    description: full["description"].as_str().unwrap_or("").to_owned(),
                    username: String::new(),
                    // A basic group has no username of any kind.
                    active_usernames: Vec::new(),
                    // A basic group has no such setting. Unigram shows the
                    // hidden answer, because choosing the other one is what
                    // turns the group into a supergroup.
                    is_all_history_available: false,
                    sign_messages: false,
                    show_message_sender: false,
                    has_linked_chat: false,
                    has_protected_content,
                    join_to_send_messages: false,
                    join_by_request: false,
                    permissions: chat.permissions,
                    status: ChatMemberStatus::parse(&group["status"]),
                    invite_link: invite_link(&full),
                    member_count: group["member_count"].as_i64().unwrap_or(0),
                    // A basic group has neither; choosing either one is what
                    // upgrades it, the same way its history choice does.
                    slow_mode_delay: 0,
                    has_aggressive_anti_spam_enabled: false,
                    is_forum: false,
                    can_toggle_aggressive_anti_spam: full["can_toggle_aggressive_anti_spam"]
                        .as_bool()
                        .unwrap_or(false),
                })
            }
            ChatKind::Supergroup { .. } => {
                let (group, full) = self.supergroup_with_full_info(chat.supergroup_id).await?;
                Ok(ChatEditState {
                    kind: chat.kind,
                    title: chat.title,
                    description: full["description"].as_str().unwrap_or("").to_owned(),
                    username: group["usernames"]["editable_username"]
                        .as_str()
                        .unwrap_or("")
                        .to_owned(),
                    active_usernames: parse_active_usernames(&group["usernames"]),
                    is_all_history_available: full["is_all_history_available"]
                        .as_bool()
                        .unwrap_or(false),
                    sign_messages: group["sign_messages"].as_bool().unwrap_or(false),
                    show_message_sender: group["show_message_sender"].as_bool().unwrap_or(false),
                    has_linked_chat: group["has_linked_chat"].as_bool().unwrap_or(false),
                    has_protected_content,
                    join_to_send_messages: group["join_to_send_messages"]
                        .as_bool()
                        .unwrap_or(false),
                    join_by_request: group["join_by_request"].as_bool().unwrap_or(false),
                    permissions: chat.permissions,
                    status: ChatMemberStatus::parse(&group["status"]),
                    invite_link: invite_link(&full),
                    member_count: full["member_count"]
                        .as_i64()
                        .or_else(|| group["member_count"].as_i64())
                        .unwrap_or(0),
                    is_forum: group["is_forum"].as_bool().unwrap_or(false),
                    slow_mode_delay: full["slow_mode_delay"].as_i64().unwrap_or(0),
                    has_aggressive_anti_spam_enabled: full["has_aggressive_anti_spam_enabled"]
                        .as_bool()
                        .unwrap_or(false),
                    can_toggle_aggressive_anti_spam: full["can_toggle_aggressive_anti_spam"]
                        .as_bool()
                        .unwrap_or(false),
                })
            }
            ChatKind::Private { .. } | ChatKind::Secret { .. } => Err(TdError::Decode(
                "only a group or a channel can be edited".into(),
            )),
        }
    }

    /// Asks TDLib whether a public link is free. `chat_id` is 0 while a chat
    /// is still being created, which is the shape TDLib documents for it.
    pub async fn check_chat_username(
        &self,
        chat_id: ChatId,
        username: &str,
    ) -> TdResult<UsernameAvailability> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "checkChatUsername",
                "chat_id": chat_id,
                "username": username,
            }))
            .await?;
        Ok(UsernameAvailability::parse(
            response["@type"].as_str().unwrap_or(""),
        ))
    }

    pub async fn set_chat_title(&self, chat_id: ChatId, title: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "setChatTitle", "chat_id": chat_id, "title": title}))
            .await
            .map(drop)
    }

    pub async fn set_chat_description(&self, chat_id: ChatId, description: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatDescription",
                "chat_id": chat_id,
                "description": description,
            }))
            .await
            .map(drop)
    }

    pub async fn set_chat_permissions(
        &self,
        chat_id: ChatId,
        permissions: ChatPermissions,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatPermissions",
                "chat_id": chat_id,
                "permissions": permissions.to_json(),
            }))
            .await
            .map(drop)
    }

    /// Turns a basic group into a supergroup and returns the new chat id.
    ///
    /// The old chat stops existing as far as the chat list is concerned, so
    /// the caller must use the returned id from here on.
    pub async fn upgrade_to_supergroup(&self, chat_id: ChatId) -> TdResult<ChatId> {
        let events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(json!({
                "@type": "upgradeBasicGroupChatToSupergroupChat",
                "chat_id": chat_id,
            }))
            .await?;
        let upgraded = created_chat_id(&response, "id", "upgradeBasicGroupChatToSupergroupChat")?;
        self.wait_for_chat(upgraded, events).await?;
        Ok(upgraded)
    }

    /// Runs one planned edit against `chat_id`, returning the chat id that
    /// the *next* change applies to — the same one, unless this change was
    /// the upgrade.
    pub async fn apply_chat_edit(
        &self,
        chat_id: ChatId,
        change: &ChatEditChange,
    ) -> TdResult<ChatId> {
        match change {
            ChatEditChange::Title(title) => {
                self.set_chat_title(chat_id, title).await?;
            }
            ChatEditChange::Description(description) => {
                self.set_chat_description(chat_id, description).await?;
            }
            ChatEditChange::Permissions(permissions) => {
                self.set_chat_permissions(chat_id, *permissions).await?;
            }
            ChatEditChange::UpgradeToSupergroup => {
                return self.upgrade_to_supergroup(chat_id).await;
            }
            ChatEditChange::SlowModeDelay(seconds) => {
                self.set_chat_slow_mode_delay(chat_id, *seconds).await?;
            }
            ChatEditChange::AggressiveAntiSpam(enabled) => {
                let supergroup_id = self.supergroup_id(chat_id).await?;
                self.set_aggressive_anti_spam(supergroup_id, *enabled)
                    .await?;
            }
            ChatEditChange::IsForum(is_forum) => {
                let supergroup_id = self.supergroup_id(chat_id).await?;
                self.set_supergroup_is_forum(supergroup_id, *is_forum)
                    .await?;
            }
            ChatEditChange::AllHistoryAvailable(available) => {
                let supergroup_id = self.supergroup_id(chat_id).await?;
                self.handle
                    .send_raw(json!({
                        "@type": "toggleSupergroupIsAllHistoryAvailable",
                        "supergroup_id": supergroup_id,
                        "is_all_history_available": available,
                    }))
                    .await?;
            }
            ChatEditChange::Username(username) => {
                let supergroup_id = self.supergroup_id(chat_id).await?;
                self.handle
                    .send_raw(json!({
                        "@type": "setSupergroupUsername",
                        "supergroup_id": supergroup_id,
                        "username": username,
                    }))
                    .await?;
            }
            ChatEditChange::SignMessages {
                sign_messages,
                show_message_sender,
            } => {
                let supergroup_id = self.supergroup_id(chat_id).await?;
                self.handle
                    .send_raw(json!({
                        "@type": "toggleSupergroupSignMessages",
                        "supergroup_id": supergroup_id,
                        "sign_messages": sign_messages,
                        "show_message_sender": show_message_sender,
                    }))
                    .await?;
            }
            ChatEditChange::ProtectedContent(protected) => {
                self.handle
                    .send_raw(json!({
                        "@type": "toggleChatHasProtectedContent",
                        "chat_id": chat_id,
                        "has_protected_content": protected,
                    }))
                    .await?;
            }
        }
        Ok(chat_id)
    }

    /// The chat's primary invite link, created on demand.
    ///
    /// TDLib only fills `invite_link` in the full info once one exists, so a
    /// group that has never been shared has none to show until this is
    /// called. `replacePrimaryChatInviteLink` is the request that fills that
    /// slot; `createChatInviteLink` would instead add another, ordinary link
    /// each time the editor was opened, and leave the primary one still
    /// missing.
    ///
    /// But "replace" is what it does: it revokes the link in the slot. The
    /// caller's "there is none" comes from when the editor opened, and
    /// another device may have made one since that people are already
    /// using, so the full info is read again first and an existing link is
    /// returned as it is. Only an empty slot is filled.
    pub async fn primary_invite_link(&self, chat_id: ChatId) -> TdResult<String> {
        let chat = self.get_chat(chat_id).await?;
        let full = match chat.kind {
            ChatKind::BasicGroup => json!({
                "@type": "getBasicGroupFullInfo",
                "basic_group_id": chat.basic_group_id,
            }),
            ChatKind::Supergroup { .. } => json!({
                "@type": "getSupergroupFullInfo",
                "supergroup_id": chat.supergroup_id,
            }),
            ChatKind::Private { .. } | ChatKind::Secret { .. } => {
                return Err(TdError::Decode(
                    "only a group or a channel has an invite link".into(),
                ))
            }
        };
        let existing = invite_link(&self.handle.send_raw(full).await?);
        if !existing.is_empty() {
            return Ok(existing);
        }
        let response = self
            .handle
            .send_raw(json!({
                "@type": "replacePrimaryChatInviteLink",
                "chat_id": chat_id,
            }))
            .await?;
        required_text(&response, "invite_link", "replacePrimaryChatInviteLink")
    }

    /// Deletes a group or channel for everyone. Unigram's Delete Group /
    /// Delete Channel, which is the creator's action and not the ordinary
    /// leave that `delete_chat` performs.
    pub async fn delete_chat_for_all(&self, chat_id: ChatId) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "deleteChat", "chat_id": chat_id}))
            .await
            .map(drop)
    }

    /// Resolves the supergroup behind a chat, re-reading it from TDLib when
    /// the store has not caught up — which is exactly the case right after an
    /// upgrade.
    async fn supergroup_id(&self, chat_id: ChatId) -> TdResult<i64> {
        if let Some(chat) = self.store.chat(chat_id) {
            if chat.supergroup_id != 0 {
                return Ok(chat.supergroup_id);
            }
        }
        let raw = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        raw["type"]["supergroup_id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| TdError::Decode("this chat is not a supergroup or channel".into()))
    }
}

/// `usernames.active_usernames` — the links a chat can actually be reached
/// by, which is a different question from which one this client may edit.
fn parse_active_usernames(usernames: &Value) -> Vec<String> {
    parse_string_list(&usernames["active_usernames"])
}

/// The id of the chat a creating request made, named after that request
/// when it is missing. A made-up 0 would only be refused later, by
/// `wait_for_chat`, with nothing to say which request failed to answer.
fn created_chat_id(response: &Value, field: &str, request: &str) -> TdResult<ChatId> {
    response[field]
        .as_i64()
        .filter(|id| *id != 0)
        .ok_or_else(|| TdError::Decode(format!("{request} returned no chat identifier")))
}

/// `createNewSupergroupChat` for a channel or a group with topics. TDLib
/// ignores `is_channel` when `is_forum` is set, so each kind sets exactly
/// the one it means. `location` is left out, which is TDLib's "an ordinary
/// supergroup rather than a location-based one".
fn new_supergroup_request(
    kind: NewChatKind,
    title: &str,
    description: &str,
    message_auto_delete_time: i64,
) -> Value {
    json!({
        "@type": "createNewSupergroupChat",
        "title": title,
        "is_forum": kind == NewChatKind::Forum,
        "is_channel": kind == NewChatKind::Channel,
        "description": description,
        "message_auto_delete_time": message_auto_delete_time,
        "for_import": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_with_topics_is_a_forum_and_a_channel_is_not() {
        let forum = new_supergroup_request(NewChatKind::Forum, "Team", "Ours", 0);
        assert_eq!(forum["@type"], "createNewSupergroupChat");
        assert_eq!(forum["is_forum"], true);
        assert_eq!(forum["is_channel"], false);
        assert_eq!(forum["description"], "Ours");
        let channel = new_supergroup_request(NewChatKind::Channel, "News", "", 86_400);
        assert_eq!(channel["is_forum"], false);
        assert_eq!(channel["is_channel"], true);
        assert_eq!(channel["message_auto_delete_time"], 86_400);
        assert!(channel.get("location").is_none());
    }

    #[test]
    fn a_created_chat_without_an_id_names_the_request() {
        let created = json!({"@type": "chat", "id": 42});
        assert_eq!(
            created_chat_id(&created, "id", "createNewSupergroupChat").ok(),
            Some(42)
        );
        for missing in [json!({"@type": "chat"}), json!({"@type": "chat", "id": 0})] {
            let error = created_chat_id(&missing, "id", "createNewSupergroupChat")
                .expect_err("no id is not an id");
            assert!(
                error.to_string().contains("createNewSupergroupChat"),
                "{error}"
            );
        }
    }
}
