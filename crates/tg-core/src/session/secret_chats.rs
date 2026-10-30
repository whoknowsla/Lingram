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
        let events = self.subscribe(EventFilter::ChatList);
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
        self.wait_for_chat(chat_id, events).await?;
        Ok(chat_id)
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
                "message_auto_delete_time": auto_delete_seconds(seconds)?,
            }))
            .await
            .map(drop)
    }
}

/// `message_auto_delete_time` is a non-negative `int32`. Anything else is
/// refused here, with a reason, rather than by the server as an opaque
/// parse error.
fn auto_delete_seconds(seconds: i64) -> TdResult<i32> {
    i32::try_from(seconds)
        .ok()
        .filter(|seconds| *seconds >= 0)
        .ok_or_else(|| {
            TdError::Decode(format!(
                "an auto-delete time of {seconds} seconds is out of range"
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_auto_delete_time_must_fit_tdlibs_field() {
        assert_eq!(auto_delete_seconds(0).ok(), Some(0));
        assert_eq!(auto_delete_seconds(86_400).ok(), Some(86_400));
        assert!(auto_delete_seconds(-1).is_err());
        assert!(auto_delete_seconds(i64::from(i32::MAX) + 1).is_err());
    }
}
