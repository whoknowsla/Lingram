//! TDLib file downloads: the request side of the progressive media
//! surfaces.

use super::*;

impl Session {
    pub async fn get_file(&self, file_id: FileId) -> TdResult<FileRef> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getFile", "file_id": file_id}))
            .await?;
        Ok(FileRef::parse(&v))
    }

    /// Returns a file that exists on disk, downloading it if needed.
    ///
    /// Implements Unigram's verify-then-use rule: a file TDLib still calls
    /// "downloaded" may have been removed behind its back, so the path is
    /// checked and the stale entry dropped before re-downloading
    /// (`ClientService.Files.cs:100-130`). The download itself is
    /// `synchronous`, i.e. the future resolves when the bytes are on disk;
    /// progress meanwhile arrives as `updateFile` and is mirrored in the
    /// store.
    pub async fn ensure_local_file(&self, file_id: FileId) -> TdResult<FileRef> {
        self.ensure_local_file_at_priority(file_id, 32).await
    }

    /// The same verified download path with an explicit TDLib priority.
    /// Unigram uses 1 for gallery thumbnails, 16 for automatically loaded
    /// full photos, and 32 for an explicit retry/download action.
    pub async fn ensure_local_file_at_priority(
        &self,
        file_id: FileId,
        priority: i64,
    ) -> TdResult<FileRef> {
        let current = self.get_file(file_id).await?;
        if let Some(path) = current.ready_path() {
            if std::path::Path::new(path).exists() {
                return Ok(current);
            }
            if let Err(e) = self
                .handle
                .send_raw(json!({"@type": "deleteFile", "file_id": file_id}))
                .await
            {
                tracing::debug!(error = %e, "deleteFile before re-download failed");
            }
        }
        let v = self
            .handle
            .send_raw(download_file_request(file_id, priority, true))
            .await?;
        Ok(FileRef::parse(&v))
    }

    /// Starts a low-cost background download without waiting for the bytes.
    /// The conversation header uses this for only its current small photo,
    /// matching Unigram's priority-1 avatar prefetch.
    pub fn prefetch_file(&self, file_id: FileId, priority: i64) {
        if file_id != 0 {
            self.spawn_send(download_file_request(file_id, priority, false));
        }
    }

    pub fn cancel_file_download(&self, file_id: FileId) {
        if file_id != 0 {
            self.spawn_send(cancel_file_download_request(file_id));
        }
    }

    /// Marks voice/video notes as listened, which is what clears the "Not
    /// played" state in every client.
    pub fn open_message_content(&self, chat_id: ChatId, message_id: MessageId) {
        self.spawn_send(json!({
            "@type": "openMessageContent",
            "chat_id": chat_id,
            "message_id": message_id,
        }));
    }
}
