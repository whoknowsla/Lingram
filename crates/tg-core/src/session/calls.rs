//! Private calls and group calls (video chats): TDLib's signalling side.
//! The Linux media integration lives in `tg-gtk`.

use super::*;

impl Session {
    pub async fn create_call(
        &self,
        user_id: UserId,
        protocol: &CallProtocol,
        is_video: bool,
    ) -> TdResult<CallId> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "createCall",
                "user_id": user_id,
                "protocol": protocol.to_json(),
                "is_video": is_video,
            }))
            .await?;
        Ok(response["id"].as_i64().unwrap_or(0) as CallId)
    }

    // ----------------------------------------------------------------
    // Group calls (video chats)
    // ----------------------------------------------------------------

    /// Creates a chat's video chat. `start_date` of 0 starts it now.
    pub async fn create_video_chat(
        &self,
        chat_id: ChatId,
        title: &str,
        start_date: i32,
    ) -> TdResult<GroupCallId> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "createVideoChat",
                "chat_id": chat_id,
                "title": title,
                "start_date": start_date,
                "is_rtmp_stream": false,
            }))
            .await?;
        Ok(response["id"].as_i64().unwrap_or(0) as GroupCallId)
    }

    pub async fn get_group_call(&self, group_call_id: GroupCallId) -> TdResult<GroupCall> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getGroupCall",
                "group_call_id": group_call_id,
            }))
            .await?;
        Ok(GroupCall::parse(&response))
    }

    /// Joins a chat-bound video chat. `payload` is the join payload the call
    /// engine produced; the reply is the response payload it needs back.
    pub async fn join_video_chat(
        &self,
        group_call_id: GroupCallId,
        participant_id: Option<MessageSender>,
        audio_source_id: i32,
        payload: &str,
        is_muted: bool,
    ) -> TdResult<String> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "joinVideoChat",
                "group_call_id": group_call_id,
                "participant_id": participant_id.map(MessageSender::to_json),
                "join_parameters": {
                    "@type": "groupCallJoinParameters",
                    "audio_source_id": audio_source_id,
                    "payload": payload,
                    "is_muted": is_muted,
                    "is_my_video_enabled": false,
                },
                "invite_hash": "",
            }))
            .await?;
        Ok(response["text"].as_str().unwrap_or("").to_owned())
    }

    /// Announces a screen share to the server and returns its answer.
    ///
    /// The presentation is a *second* connection to the same call, with its own
    /// join payload and its own synchronization source — Unigram's
    /// `RejoinScreenSharing` emits one from a separate manager and trades it
    /// here (`VoipGroupCall.cs`). The answer goes back to the engine exactly as
    /// `joinVideoChat`'s does, only flagged as the presentation.
    pub async fn start_group_call_screen_sharing(
        &self,
        group_call_id: GroupCallId,
        audio_source_id: i32,
        payload: &str,
    ) -> TdResult<String> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "startGroupCallScreenSharing",
                "group_call_id": group_call_id,
                "audio_source_id": audio_source_id,
                "payload": payload,
            }))
            .await?;
        Ok(response["text"].as_str().unwrap_or("").to_owned())
    }

    pub async fn end_group_call_screen_sharing(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "endGroupCallScreenSharing",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    pub async fn leave_group_call(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "leaveGroupCall",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    /// Ends the call for everyone. Requires `can_be_managed`.
    pub async fn end_group_call(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "endGroupCall",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    pub async fn start_scheduled_video_chat(&self, group_call_id: GroupCallId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "startScheduledVideoChat",
                "group_call_id": group_call_id,
            }))
            .await
            .map(drop)
    }

    pub async fn toggle_video_chat_start_notification(
        &self,
        group_call_id: GroupCallId,
        enabled: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleVideoChatEnabledStartNotification",
                "group_call_id": group_call_id,
                "enabled_start_notification": enabled,
            }))
            .await
            .map(drop)
    }

    /// Asks TDLib for more participants; they arrive as
    /// `updateGroupCallParticipant`, never as a reply.
    pub async fn load_group_call_participants(
        &self,
        group_call_id: GroupCallId,
        limit: i32,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "loadGroupCallParticipants",
                "group_call_id": group_call_id,
                "limit": limit,
            }))
            .await
            .map(drop)
    }

    /// Mutes or unmutes a participant. For oneself this is the server half of
    /// the mute button; for anyone else it needs `can_be_managed`.
    pub async fn toggle_group_call_participant_is_muted(
        &self,
        group_call_id: GroupCallId,
        participant_id: MessageSender,
        is_muted: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleGroupCallParticipantIsMuted",
                "group_call_id": group_call_id,
                "participant_id": participant_id.to_json(),
                "is_muted": is_muted,
            }))
            .await
            .map(drop)
    }

    pub async fn toggle_group_call_participant_hand(
        &self,
        group_call_id: GroupCallId,
        participant_id: MessageSender,
        is_hand_raised: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleGroupCallParticipantIsHandRaised",
                "group_call_id": group_call_id,
                "participant_id": participant_id.to_json(),
                "is_hand_raised": is_hand_raised,
            }))
            .await
            .map(drop)
    }

    /// Tells TDLib this source is speaking, which is what moves a participant
    /// up the list and fills `recent_speakers`.
    pub async fn set_group_call_participant_is_speaking(
        &self,
        group_call_id: GroupCallId,
        audio_source: i32,
        is_speaking: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setGroupCallParticipantIsSpeaking",
                "group_call_id": group_call_id,
                "audio_source": audio_source,
                "is_speaking": is_speaking,
            }))
            .await
            .map(drop)
    }

    pub async fn set_video_chat_title(
        &self,
        group_call_id: GroupCallId,
        title: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setVideoChatTitle",
                "group_call_id": group_call_id,
                "title": title,
            }))
            .await
            .map(drop)
    }

    pub async fn toggle_video_chat_mute_new_participants(
        &self,
        group_call_id: GroupCallId,
        mute_new_participants: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleVideoChatMuteNewParticipants",
                "group_call_id": group_call_id,
                "mute_new_participants": mute_new_participants,
            }))
            .await
            .map(drop)
    }

    pub async fn get_video_chat_invite_link(
        &self,
        group_call_id: GroupCallId,
        can_self_unmute: bool,
    ) -> TdResult<String> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getVideoChatInviteLink",
                "group_call_id": group_call_id,
                "can_self_unmute": can_self_unmute,
            }))
            .await?;
        Ok(response["url"].as_str().unwrap_or("").to_owned())
    }

    /// The identities this chat lets the user join a video chat as. A channel
    /// admin can appear as the channel; most chats answer with just oneself.
    pub async fn video_chat_available_participants(
        &self,
        chat_id: ChatId,
    ) -> TdResult<Vec<MessageSender>> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getVideoChatAvailableParticipants",
                "chat_id": chat_id,
            }))
            .await?;
        Ok(response["senders"]
            .as_array()
            .map(|items| items.iter().filter_map(MessageSender::parse).collect())
            .unwrap_or_default())
    }

    pub async fn set_video_chat_default_participant(
        &self,
        chat_id: ChatId,
        participant_id: MessageSender,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setVideoChatDefaultParticipant",
                "chat_id": chat_id,
                "default_participant_id": participant_id.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn accept_call(&self, call_id: CallId, protocol: &CallProtocol) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "acceptCall",
                "call_id": call_id,
                "protocol": protocol.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn send_call_signaling_data(&self, call_id: CallId, data: &[u8]) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "sendCallSignalingData",
                "call_id": call_id,
                "data": crate::waveform::base64(data),
            }))
            .await
            .map(drop)
    }

    pub async fn discard_call(
        &self,
        call_id: CallId,
        disconnected: bool,
        duration: i32,
        is_video: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "discardCall",
                "call_id": call_id,
                "is_disconnected": disconnected,
                "invite_link": "",
                "duration": duration,
                "is_video": is_video,
                "connection_id": 0,
            }))
            .await
            .map(drop)
    }

    pub async fn move_chat_to_list(&self, chat_id: ChatId, list: ChatListKey) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "addChatToList",
                "chat_id": chat_id,
                "chat_list": list.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn set_chat_pinned(
        &self,
        chat_id: ChatId,
        list: ChatListKey,
        pinned: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleChatIsPinned",
                "chat_list": list.to_json(),
                "chat_id": chat_id,
                "is_pinned": pinned,
            }))
            .await
            .map(drop)
    }

    /// Preserves every per-chat notification flag while changing only the
    /// mute duration, as Unigram's notification service does.
    pub async fn set_chat_muted(&self, chat_id: ChatId, muted: bool) -> TdResult<()> {
        let chat = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        let mut settings = chat["notification_settings"].clone();
        if !settings.is_object() {
            return Err(TdError::Decode(
                "getChat returned no notification settings".into(),
            ));
        }
        settings["use_default_mute_for"] = Value::Bool(false);
        // Unigram uses this long-but-valid duration for "mute indefinitely".
        settings["mute_for"] = Value::from(if muted { 632_053_052_i64 } else { 0 });
        self.handle
            .send_raw(json!({
                "@type": "setChatNotificationSettings",
                "chat_id": chat_id,
                "notification_settings": settings,
            }))
            .await
            .map(drop)
    }

    /// Unigram's chat-list mark command: real unread counters are cleared
    /// with their dedicated requests; otherwise the manual unread flag is
    /// toggled.
    pub async fn toggle_chat_read(&self, chat: &Chat) -> TdResult<()> {
        let has_counters = chat.unread_count > 0
            || chat.unread_mention_count > 0
            || chat.unread_reaction_count > 0;
        if !has_counters {
            return self
                .handle
                .send_raw(json!({
                    "@type": "toggleChatIsMarkedAsUnread",
                    "chat_id": chat.id,
                    "is_marked_as_unread": !chat.is_marked_as_unread,
                }))
                .await
                .map(drop);
        }
        if chat.unread_count > 0 {
            if let Some(last) = &chat.last_message {
                self.handle
                    .send_raw(json!({
                        "@type": "viewMessages",
                        "chat_id": chat.id,
                        "message_ids": [last.id],
                        "source": {"@type": "messageSourceChatList"},
                        "force_read": true,
                    }))
                    .await?;
            }
        }
        if chat.unread_mention_count > 0 {
            self.handle
                .send_raw(json!({"@type": "readAllChatMentions", "chat_id": chat.id}))
                .await?;
        }
        if chat.unread_reaction_count > 0 {
            self.handle
                .send_raw(json!({"@type": "readAllChatReactions", "chat_id": chat.id}))
                .await?;
        }
        Ok(())
    }

    /// Delete/leave semantics ported from Unigram's `DeleteChat`: group and
    /// channel rows leave membership before removing history; private chats
    /// remove their history; secret chats use TDLib's dedicated deletion.
    ///
    /// `revoke` is the "Also delete for {name}" choice and only reaches
    /// TDLib on a private chat — the only shape where
    /// `permissions::delete_offers_revoke` lets it be asked. Leaving a group
    /// is not a revoke, and `deleteChat` has no such flag.
    pub async fn delete_chat(&self, chat: &Chat, revoke: bool) -> TdResult<()> {
        match chat.kind {
            ChatKind::BasicGroup | ChatKind::Supergroup { .. } => {
                self.handle
                    .send_raw(json!({"@type": "leaveChat", "chat_id": chat.id}))
                    .await?;
                self.handle
                    .send_raw(json!({
                        "@type": "deleteChatHistory",
                        "chat_id": chat.id,
                        "remove_from_chat_list": true,
                        "revoke": false,
                    }))
                    .await
                    .map(drop)
            }
            ChatKind::Secret { .. } => self
                .handle
                .send_raw(json!({"@type": "deleteChat", "chat_id": chat.id}))
                .await
                .map(drop),
            ChatKind::Private { .. } => self
                .handle
                .send_raw(json!({
                    "@type": "deleteChatHistory",
                    "chat_id": chat.id,
                    "remove_from_chat_list": true,
                    "revoke": revoke,
                }))
                .await
                .map(drop),
        }
    }

    /// Returns the private chat with the signed-in user: Telegram's Saved
    /// Messages. Subscribe before requesting it because TDLib guarantees
    /// `updateNewChat` before the response, and the reducer must apply that
    /// update before GTK is allowed to open the returned identifier.
    pub async fn saved_messages_chat_id(&self) -> TdResult<ChatId> {
        let me = self.get_me().await?;
        if me.id == 0 {
            return Err(TdError::Decode("getMe returned no user identifier".into()));
        }
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(create_private_chat_request(me.id))
            .await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                TdError::Decode("createPrivateChat returned no chat identifier".into())
            })?;

        while self.store.chat(chat_id).is_none() {
            match events.recv().await {
                Some(event) if event.chat_id() == Some(chat_id) => {}
                Some(_) => continue,
                None => return Err(TdError::ClientClosed),
            }
        }
        Ok(chat_id)
    }
}
