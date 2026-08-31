//! Secret chats: creation, closing, and the self-destruct timer.

use super::*;

impl Session {
    /// Creates a secret chat with a user and returns the chat to open, the
    /// port of Unigram's `CreateSecretChat` (`ProfileViewModel.cs:918`). Like
    /// Saved Messages this subscribes *before* the request: TDLib emits
    /// `updateNewChat` (and `updateSecretChat`) ahead of the response, and
    /// opening the returned id before the reducer has applied them would find
    /// an empty store.
    ///
    /// A new secret chat starts in `SecretChatState::Pending` — the other
    /// device has to come online — so the conversation that opens is
    /// deliberately one with no message box yet.
    pub async fn create_secret_chat(&self, user_id: UserId) -> TdResult<ChatId> {
        if user_id == 0 {
            return Err(TdError::Decode(
                "cannot create a secret chat without a user".into(),
            ));
        }
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(json!({"@type": "createNewSecretChat", "user_id": user_id}))
            .await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                TdError::Decode("createNewSecretChat returned no chat identifier".into())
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

    /// Cancels a secret chat. The chat itself stays in the list, in
    /// `SecretChatState::Closed`; removing it is `delete_chat`.
    pub async fn close_secret_chat(&self, secret_chat_id: SecretChatId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "closeSecretChat",
                "secret_chat_id": secret_chat_id,
            }))
            .await
            .map(drop)
    }

    /// Sets the self-destruct timer, in seconds; 0 turns it off. TDLib
    /// answers with `updateChatMessageAutoDeleteTime` plus a service message,
    /// so nothing is written locally here.
    pub async fn set_message_auto_delete_time(
        &self,
        chat_id: ChatId,
        seconds: i64,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setChatMessageAutoDeleteTime",
                "chat_id": chat_id,
                "message_auto_delete_time": seconds,
            }))
            .await
            .map(drop)
    }
}
