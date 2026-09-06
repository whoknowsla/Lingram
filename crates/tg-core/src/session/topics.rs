//! Forum topics: the TDLib boundary of [`crate::topics`].
//!
//! Every write here reports its outcome, and the loaders feed the store so
//! the topic list re-reads it the way every other surface does — ids on the
//! wire, state in the store.

use super::*;
use crate::types::{
    ForumTopic, ForumTopicIcon, ForumTopicId, ForumTopicInfo, ForumTopicPage, MessageTopic,
};

/// The cursor `getForumTopics` pages by. TDLib needs all three parts, and a
/// first request passes the zeroes this default carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ForumTopicOffset {
    pub date: i64,
    pub message_id: MessageId,
    pub topic_id: ForumTopicId,
}

impl Session {
    /// One page of a forum's topics, newest first.
    ///
    /// The page is *returned*, not stored. `Store` is the reducer's mirror
    /// and the reducer is its only writer (ADR-2/3), so a loader cannot put
    /// topics there — the topic list owns its rows, exactly as the members
    /// list owns its page, and a `TopicUpdated` event tells it which row to
    /// re-read.
    pub async fn forum_topics(
        &self,
        chat_id: ChatId,
        query: &str,
        offset: ForumTopicOffset,
        limit: i64,
    ) -> TdResult<ForumTopicPage> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "getForumTopics",
                "chat_id": chat_id,
                "query": query,
                "offset_date": offset.date,
                "offset_message_id": offset.message_id,
                "offset_forum_topic_id": offset.topic_id,
                "limit": limit.clamp(1, 100),
            }))
            .await?;
        let topics: Vec<ForumTopic> = raw["topics"]
            .as_array()
            .map(|items| items.iter().map(ForumTopic::parse).collect())
            .unwrap_or_default();
        Ok(ForumTopicPage {
            total_count: raw["total_count"].as_i64().unwrap_or(topics.len() as i64),
            topics,
            next_offset_date: raw["next_offset_date"].as_i64().unwrap_or(0),
            next_offset_message_id: raw["next_offset_message_id"].as_i64().unwrap_or(0),
            next_offset_topic_id: raw["next_offset_forum_topic_id"].as_i64().unwrap_or(0),
        })
    }

    /// One topic, read back from the server. Used before an editor opens, for
    /// the same reason a member's status is: what the row on screen says may
    /// no longer be what the server will accept.
    pub async fn forum_topic(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
    ) -> TdResult<ForumTopic> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "getForumTopic",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
            }))
            .await?;
        Ok(ForumTopic::parse(&raw))
    }

    /// Creates a topic and returns the scope to open.
    pub async fn create_forum_topic(
        &self,
        chat_id: ChatId,
        name: &str,
        icon: ForumTopicIcon,
    ) -> TdResult<ForumTopicInfo> {
        let raw = self
            .handle
            .send_raw(json!({
                "@type": "createForumTopic",
                "chat_id": chat_id,
                "name": name,
                // Only a chat with a bot names a topic implicitly; a person
                // creating one here always typed the name.
                "is_name_implicit": false,
                "icon": icon.to_json(),
            }))
            .await?;
        Ok(ForumTopicInfo::parse(&raw))
    }

    /// Renames a topic, and optionally changes its custom emoji.
    ///
    /// `edit_icon_custom_emoji` is a separate flag rather than an
    /// `Option<i64>` because TDLib treats "do not touch the icon" and "remove
    /// the icon" as different requests, and collapsing them would clear an
    /// icon every time somebody renamed a topic.
    pub async fn edit_forum_topic(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
        name: &str,
        icon_custom_emoji_id: Option<i64>,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "editForumTopic",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
                "name": name,
                "edit_icon_custom_emoji": icon_custom_emoji_id.is_some(),
                "icon_custom_emoji_id": icon_custom_emoji_id.unwrap_or(0).to_string(),
            }))
            .await
            .map(|_| ())
    }

    pub async fn set_forum_topic_closed(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
        is_closed: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleForumTopicIsClosed",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
                "is_closed": is_closed,
            }))
            .await
            .map(|_| ())
    }

    /// Hiding is the General topic's alone, and its request takes no topic
    /// id — which is why it is not a parameter of the closed toggle above.
    pub async fn set_general_topic_hidden(&self, chat_id: ChatId, is_hidden: bool) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleGeneralForumTopicIsHidden",
                "chat_id": chat_id,
                "is_hidden": is_hidden,
            }))
            .await
            .map(|_| ())
    }

    pub async fn set_forum_topic_pinned(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
        is_pinned: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleForumTopicIsPinned",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
                "is_pinned": is_pinned,
            }))
            .await
            .map(|_| ())
    }

    /// Mutes or unmutes one topic.
    ///
    /// `setForumTopicNotificationSettings` replaces the **whole**
    /// `chatNotificationSettings` object — sixteen fields covering sound,
    /// previews, story notifications and pinned/mention behaviour — so the
    /// current object is read back and only the two mute fields are changed.
    /// Sending a two-field object would silently answer "no" to every other
    /// question, which is the same trap `setChatPermissions` and
    /// `setChatMemberStatus` set.
    ///
    /// `use_default_mute_for` is what makes "unmute" mean *follow the chat*
    /// rather than *override it to zero*.
    pub async fn set_forum_topic_muted(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
        muted: bool,
    ) -> TdResult<()> {
        let topic = self
            .handle
            .send_raw(json!({
                "@type": "getForumTopic",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
            }))
            .await?;
        let mut settings = topic["notification_settings"].clone();
        if !settings.is_object() {
            settings = json!({"@type": "chatNotificationSettings"});
        }
        settings["@type"] = json!("chatNotificationSettings");
        settings["use_default_mute_for"] = json!(!muted);
        settings["mute_for"] = json!(if muted { i32::MAX } else { 0 });
        self.handle
            .send_raw(json!({
                "@type": "setForumTopicNotificationSettings",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
                "notification_settings": settings,
            }))
            .await
            .map(|_| ())
    }

    /// Deletes a topic and every message in it.
    pub async fn delete_forum_topic(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteForumTopic",
                "chat_id": chat_id,
                "forum_topic_id": topic_id,
            }))
            .await
            .map(|_| ())
    }

    /// Marks a topic read. `viewMessages` reports what is on screen, but a
    /// topic list has no messages on screen — this is the request Telegram
    /// uses for "mark as read" from a row.
    pub async fn read_forum_topic(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
        up_to_message_id: MessageId,
    ) -> TdResult<()> {
        if up_to_message_id != 0 {
            self.handle
                .send_raw(json!({
                    "@type": "viewMessages",
                    "chat_id": chat_id,
                    "message_ids": [up_to_message_id],
                    "source": {"@type": "messageSourceForumTopicHistory"},
                    "force_read": true,
                }))
                .await?;
        }
        // All three kinds of unread, because `topics::is_unread` counts all
        // three: clearing only the messages would announce success and leave
        // the row still unread.
        for request in [
            "readAllForumTopicMentions",
            "readAllForumTopicReactions",
            "readAllForumTopicPollVotes",
        ] {
            self.handle
                .send_raw(json!({
                    "@type": request,
                    "chat_id": chat_id,
                    "forum_topic_id": topic_id,
                }))
                .await?;
        }
        Ok(())
    }

    /// Turns a supergroup into a forum, or back. Creator-only in practice;
    /// `chat_admin::edit_sections` decides where the control exists.
    pub async fn set_supergroup_is_forum(
        &self,
        supergroup_id: i64,
        is_forum: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleSupergroupIsForum",
                "supergroup_id": supergroup_id,
                "is_forum": is_forum,
                // Tabs are a visual arrangement of the same topics; this
                // client renders a list either way, so it never asks for
                // them.
                "has_forum_tabs": false,
            }))
            .await
            .map(|_| ())
    }

    /// Whether this chat should open as a topic list.
    ///
    /// Both halves come from different objects — `supergroup.is_forum` and
    /// `chat.view_as_topics` — so the question is answered once, here, rather
    /// than reassembled at each call site.
    pub fn shows_topics(&self, chat_id: ChatId) -> bool {
        let Some(chat) = self.store.chat(chat_id) else {
            return false;
        };
        let group = self.store.supergroup(chat.supergroup_id);
        crate::topics::shows_topics(
            &chat.kind,
            group.as_ref().is_some_and(|group| group.is_forum),
            group.as_ref().is_some_and(|group| group.has_forum_tabs),
            chat.view_as_topics,
        )
    }

    /// The scope a message belongs to inside a forum, for the surfaces that
    /// open a single message (a search hit, a notification) and have to land
    /// in the right topic rather than in the whole forum.
    pub fn topic_of(&self, message: &Message) -> Option<MessageTopic> {
        message.topic
    }
}
