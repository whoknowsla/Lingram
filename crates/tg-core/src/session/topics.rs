//! Forum topics: the TDLib boundary of [`crate::topics`].
//!
//! Every write here reports its outcome, and the loaders feed the store so
//! the topic list re-reads it the way every other surface does — ids on the
//! wire, state in the store.

use super::*;
use crate::types::{ForumTopic, ForumTopicIcon, ForumTopicId, ForumTopicInfo, ForumTopicPage};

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
    ///
    /// `limit` is held to TDLib's ceiling of 100 topics a page. One below 1
    /// is a caller's mistake, and it is sent as it is so that TDLib refuses
    /// it ("Invalid limit specified") — rather than quietly asking for a
    /// single topic, which reads as a list that ends after one row.
    pub async fn forum_topics(
        &self,
        chat_id: ChatId,
        query: &str,
        offset: ForumTopicOffset,
        limit: i64,
    ) -> TdResult<ForumTopicPage> {
        let raw = self
            .handle
            .send_raw(forum_topics_request(chat_id, query, offset, limit))
            .await?;
        parse_forum_topic_page(&raw, self.forum_is_muted(chat_id))
    }

    /// Whether a forum chat's own notifications are off, which its topics on
    /// their default follow. TDLib sends no topic update when the chat's
    /// mute changes, so a topic row learns it when it is next read.
    fn forum_is_muted(&self, chat_id: ChatId) -> bool {
        self.store
            .with_chat(chat_id, |chat| chat.is_muted)
            .unwrap_or(false)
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
        Ok(ForumTopic::parse_in(&raw, self.forum_is_muted(chat_id)))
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
    /// `icon_custom_emoji_id` carries TDLib's three answers:
    ///
    /// - `None` leaves the icon alone (`edit_icon_custom_emoji: false`);
    /// - `Some(0)` removes it — TDLib's own convention, "pass 0 to remove";
    /// - `Some(id)` sets that custom emoji.
    ///
    /// "Leave alone" and "remove" have to stay different requests: collapsing
    /// them would clear an icon every time somebody renamed a topic.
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
    ///
    /// A topic read back without its settings is an error: writing a
    /// stand-in object is exactly the trap above. The read and the write are
    /// two requests, and TDLib has no single-field one, so a setting another
    /// device changes between them is overwritten; the read is made right
    /// before the write to keep that window small.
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
        let settings = muted_topic_settings(&topic, muted)?;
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
    ///
    /// `up_to_message_id` is the topic's last message; 0 means it has none,
    /// so there are no messages to mark and only the other counters are
    /// cleared. Every request is sent whatever the others answer, and the
    /// first refusal is the result: an error therefore means the topic may
    /// be read in part, never that nothing was tried.
    pub async fn read_forum_topic(
        &self,
        chat_id: ChatId,
        topic_id: ForumTopicId,
        up_to_message_id: MessageId,
    ) -> TdResult<()> {
        self.send_all(read_forum_topic_requests(
            chat_id,
            topic_id,
            up_to_message_id,
        ))
        .await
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
}

/// TDLib's most topics in one `getForumTopics` page.
const MAX_FORUM_TOPICS_PER_PAGE: i64 = 100;

/// The `getForumTopics` request [`Session::forum_topics`] sends.
fn forum_topics_request(
    chat_id: ChatId,
    query: &str,
    offset: ForumTopicOffset,
    limit: i64,
) -> Value {
    json!({
        "@type": "getForumTopics",
        "chat_id": chat_id,
        "query": query,
        "offset_date": offset.date,
        "offset_message_id": offset.message_id,
        "offset_forum_topic_id": offset.topic_id,
        "limit": limit.min(MAX_FORUM_TOPICS_PER_PAGE),
    })
}

/// `forumTopics`, with its cursor checked.
///
/// TDLib takes the next cursor from the page's last topic
/// (`ForumTopicManager::on_get_forum_topics`), so a page with topics always
/// carries a topic id to continue from — and an all-zero cursor is the
/// *first* page. A page with topics but no cursor is therefore refused
/// rather than handed on, where "Load more" would start the list again. (The
/// message id may be 0: a topic need not have a last message.) The end of
/// the list is an empty page.
///
/// `forum_muted` is whether the forum chat itself is muted, which every
/// topic left on its default follows.
fn parse_forum_topic_page(raw: &Value, forum_muted: bool) -> TdResult<ForumTopicPage> {
    let topics: Vec<ForumTopic> = raw["topics"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|topic| ForumTopic::parse_in(topic, forum_muted))
                .collect()
        })
        .unwrap_or_default();
    let next_offset_date = raw["next_offset_date"].as_i64();
    let next_offset_message_id = raw["next_offset_message_id"].as_i64();
    let next_offset_topic_id = raw["next_offset_forum_topic_id"].as_i64();
    let cursor = match (
        next_offset_date,
        next_offset_message_id,
        next_offset_topic_id,
    ) {
        (Some(date), Some(message_id), Some(topic_id)) if topics.is_empty() || topic_id != 0 => {
            (date, message_id, topic_id)
        }
        _ if topics.is_empty() => (0, 0, 0),
        _ => {
            return Err(TdError::Decode(
                "getForumTopics returned topics without a cursor to the next page".into(),
            ))
        }
    };
    Ok(ForumTopicPage {
        total_count: raw["total_count"].as_i64().unwrap_or(topics.len() as i64),
        topics,
        next_offset_date: cursor.0,
        next_offset_message_id: cursor.1,
        next_offset_topic_id: cursor.2,
    })
}

/// What marking a topic read sends: its messages up to the last one, when
/// there is one, and every other kind of unread `topics::is_unread` counts
/// — clearing only the messages would announce success and leave the row
/// unread.
fn read_forum_topic_requests(
    chat_id: ChatId,
    topic_id: ForumTopicId,
    up_to_message_id: MessageId,
) -> Vec<Value> {
    let mut requests = Vec::new();
    if up_to_message_id != 0 {
        requests.push(json!({
            "@type": "viewMessages",
            "chat_id": chat_id,
            "message_ids": [up_to_message_id],
            "source": {"@type": "messageSourceForumTopicHistory"},
            "force_read": true,
        }));
    }
    for request in [
        "readAllForumTopicMentions",
        "readAllForumTopicReactions",
        "readAllForumTopicPollVotes",
    ] {
        requests.push(json!({
            "@type": request,
            "chat_id": chat_id,
            "forum_topic_id": topic_id,
        }));
    }
    requests
}

/// The topic's notification settings, whole, with only its mute changed:
/// `setForumTopicNotificationSettings` replaces every field.
fn muted_topic_settings(topic: &Value, muted: bool) -> TdResult<Value> {
    let mut settings = topic["notification_settings"].clone();
    if !settings.is_object() {
        return Err(TdError::Decode(
            "getForumTopic returned no notification settings".into(),
        ));
    }
    settings["@type"] = json!("chatNotificationSettings");
    settings["use_default_mute_for"] = json!(!muted);
    settings["mute_for"] = json!(if muted { i32::MAX } else { 0 });
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A whole-object write: what is not being changed goes back as it was.
    #[test]
    fn muting_a_topic_carries_its_other_notification_settings() {
        let topic = json!({"notification_settings": {
            "use_default_mute_for": true, "mute_for": 0,
            "use_default_sound": false, "sound_id": "42",
            "use_default_show_preview": false, "show_preview": false,
            "disable_mention_notifications": true,
            "a_field_from_a_later_schema": 7,
        }});
        for (muted, use_default, mute_for) in [(true, false, i64::from(i32::MAX)), (false, true, 0)]
        {
            let settings = muted_topic_settings(&topic, muted).expect("settings");
            assert_eq!(settings["@type"], "chatNotificationSettings");
            assert_eq!(settings["use_default_mute_for"], use_default);
            assert_eq!(settings["mute_for"], mute_for);
            for field in [
                "use_default_sound",
                "sound_id",
                "use_default_show_preview",
                "show_preview",
                "disable_mention_notifications",
                "a_field_from_a_later_schema",
            ] {
                assert_eq!(
                    settings[field], topic["notification_settings"][field],
                    "{field}"
                );
            }
        }
        assert!(muted_topic_settings(&json!({"notification_settings": null}), true).is_err());
    }

    fn topic(id: i64) -> Value {
        json!({
            "@type": "forumTopic",
            "info": {"@type": "forumTopicInfo", "forum_topic_id": id, "name": "Topic"},
        })
    }

    #[test]
    fn a_page_continues_from_tdlibs_cursor() {
        let page = parse_forum_topic_page(
            &json!({
                "@type": "forumTopics",
                "total_count": 40,
                "topics": [topic(3), topic(9)],
                "next_offset_date": 1_700_000_000,
                "next_offset_message_id": 0,
                "next_offset_forum_topic_id": 9,
            }),
            false,
        )
        .expect("a page");
        assert_eq!(page.topics.len(), 2);
        assert_eq!(
            (
                page.next_offset_date,
                page.next_offset_message_id,
                page.next_offset_topic_id
            ),
            (1_700_000_000, 0, 9)
        );
    }

    #[test]
    fn topics_without_a_cursor_never_restart_the_list() {
        let missing = json!({"@type": "forumTopics", "total_count": 40, "topics": [topic(3)]});
        assert!(parse_forum_topic_page(&missing, false).is_err());
        let zero = json!({
            "@type": "forumTopics", "total_count": 40, "topics": [topic(3)],
            "next_offset_date": 0, "next_offset_message_id": 0, "next_offset_forum_topic_id": 0,
        });
        assert!(parse_forum_topic_page(&zero, false).is_err());
        // The end of the list is an empty page, cursor or not.
        let end = json!({"@type": "forumTopics", "total_count": 40, "topics": []});
        assert!(parse_forum_topic_page(&end, false)
            .expect("the end")
            .topics
            .is_empty());
    }

    /// Past TDLib's ceiling the page is held to it; below 1 the request goes
    /// as asked, for TDLib to refuse, rather than as a one-topic page.
    #[test]
    fn a_page_limit_is_capped_but_never_raised() {
        let limit = |asked: i64| {
            forum_topics_request(1, "", ForumTopicOffset::default(), asked)["limit"].as_i64()
        };
        assert_eq!(limit(40), Some(40));
        assert_eq!(limit(500), Some(100));
        assert_eq!(limit(0), Some(0));
        assert_eq!(limit(-3), Some(-3));
    }

    #[test]
    fn reading_a_topic_clears_every_counter_and_messages_only_when_there_are_some() {
        let types = |requests: Vec<Value>| -> Vec<String> {
            requests
                .iter()
                .map(|r| r["@type"].as_str().unwrap_or("").to_owned())
                .collect()
        };
        assert_eq!(
            types(read_forum_topic_requests(1, 2, 300)),
            [
                "viewMessages",
                "readAllForumTopicMentions",
                "readAllForumTopicReactions",
                "readAllForumTopicPollVotes",
            ]
        );
        assert_eq!(
            types(read_forum_topic_requests(1, 2, 0)),
            [
                "readAllForumTopicMentions",
                "readAllForumTopicReactions",
                "readAllForumTopicPollVotes",
            ]
        );
    }
}
