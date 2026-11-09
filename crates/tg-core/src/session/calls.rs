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
        required_id(&response, "createCall")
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
        required_id(&response, "createVideoChat")
    }

    pub async fn get_group_call(&self, group_call_id: GroupCallId) -> TdResult<GroupCall> {
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getGroupCall",
                "group_call_id": group_call_id,
            }))
            .await?;
        // `GroupCall::parse` defaults every field, so anything else would
        // come back as group call 0, inactive — a call to act on that the
        // server never described.
        if response["@type"] != "groupCall" {
            return Err(TdError::Decode(
                "getGroupCall returned no group call".into(),
            ));
        }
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
        // An empty answer is no answer: the engine would fail on it far from
        // here, with nothing tying the failure back to this request.
        required_text(&response, "text", "joinVideoChat")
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
        required_text(&response, "text", "startGroupCallScreenSharing")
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
        required_text(&response, "url", "getVideoChatInviteLink")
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

    /// Hangs up, or declines, a private call. `duration` is in seconds; a
    /// negative one is sent as 0, never into the server's call log.
    ///
    /// `connection_id` is 0, as Unigram sends it (`VoipCall.cs:360`,
    /// `new DiscardCall(Id, false, string.Empty, Duration, IsVideo, 0)`):
    /// NTgCalls does not say which relay connection a call used. The invite
    /// link is empty because no call here is upgraded to a group call.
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
                "duration": duration.max(0),
                "is_video": is_video,
                "connection_id": 0,
            }))
            .await
            .map(drop)
    }
}
