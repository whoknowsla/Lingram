//! Secret chats: creation, closing, and the self-destruct timer.

use super::*;

/// Why a secret chat could not be opened, and whether it exists anyway.
#[derive(Debug)]
pub struct SecretChatFailure {
    pub error: TdError,
    /// The chat TDLib had already created when the failure came: the wait
    /// for the reducer to hold it is what failed. It exists on the server
    /// all the same, and the user must be told so rather than that nothing
    /// was started.
    pub created: Option<ChatId>,
}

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
    pub async fn create_secret_chat(&self, user_id: UserId) -> Result<ChatId, SecretChatFailure> {
        let (chat_id, events) = self
            .request_user_chat(
                user_id,
                json!({"@type": "createNewSecretChat", "user_id": user_id}),
            )
            .await
            .map_err(|error| SecretChatFailure {
                error,
                created: None,
            })?;
        match self.wait_for_chat(chat_id, events).await {
            Ok(()) => Ok(chat_id),
            Err(error) => {
                tracing::warn!(chat_id, %error, "a secret chat was created but could not be opened");
                Err(SecretChatFailure {
                    error,
                    created: Some(chat_id),
                })
            }
        }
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
            TdError::InvalidArgument(format!(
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
        // Refused here, as the caller's mistake rather than TDLib's answer.
        assert!(matches!(
            auto_delete_seconds(-1),
            Err(TdError::InvalidArgument(_))
        ));
        assert!(matches!(
            auto_delete_seconds(i64::from(i32::MAX) + 1),
            Err(TdError::InvalidArgument(_))
        ));
    }
}
