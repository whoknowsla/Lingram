//! TDLib file downloads: the request side of the progressive media
//! surfaces.

use std::collections::HashMap;
use std::sync::{Mutex as StdMutex, Weak};

use tokio::sync::Mutex as AsyncMutex;

use super::*;

/// Runtime-agnostic gates for synchronous TDLib downloads.
///
/// Weak entries let callers for one file share a gate while any of them is
/// active or waiting. Dead entries are pruned whenever another file is
/// requested, so the map does not grow with every file a session has opened.
#[derive(Default)]
pub(super) struct DownloadLocks {
    by_file: StdMutex<HashMap<FileId, Weak<AsyncMutex<()>>>>,
}

impl DownloadLocks {
    fn for_file(&self, file_id: FileId) -> Arc<AsyncMutex<()>> {
        // A plain map of weak gates: a panic elsewhere leaves nothing half
        // written in it, so a poisoned lock must not end every download.
        let mut by_file = self.by_file.lock_unpoisoned();
        by_file.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = by_file.get(&file_id).and_then(Weak::upgrade) {
            return lock;
        }
        let lock = Arc::new(AsyncMutex::new(()));
        by_file.insert(file_id, Arc::downgrade(&lock));
        lock
    }
}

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
        // A second UI action can arrive before TDLib's first `updateFile` has
        // reached the store. Serialize from the request boundary itself, then
        // re-check the file after waiting: the follower normally returns the
        // completed cache entry without sending another `downloadFile`.
        let download_lock = self.download_locks.for_file(file_id);
        let _download = download_lock.lock().await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_consumers_share_one_file_download_gate() {
        let locks = DownloadLocks::default();
        let first = locks.for_file(7);
        let first_guard = first.try_lock().expect("first consumer owns the gate");
        let second = locks.for_file(7);

        assert!(Arc::ptr_eq(&first, &second));
        assert!(second.try_lock().is_err());

        drop(first_guard);
        assert!(second.try_lock().is_ok());
    }

    #[test]
    fn different_files_do_not_block_each_other() {
        let locks = DownloadLocks::default();
        let first = locks.for_file(7);
        let first_guard = first.try_lock().expect("first file owns its gate");
        let second = locks.for_file(8);

        assert!(!Arc::ptr_eq(&first, &second));
        assert!(second.try_lock().is_ok());

        drop(first_guard);
    }

    /// A panic while the map was held must not leave the session unable to
    /// download anything for the rest of its life.
    #[test]
    fn a_poisoned_gate_map_still_hands_out_gates() {
        let locks = DownloadLocks::default();
        let poisoned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = locks.by_file.lock_unpoisoned();
            panic!("poison the gate map");
        }));
        assert!(poisoned.is_err());
        assert!(locks.by_file.is_poisoned());

        let gate = locks.for_file(7);
        assert!(gate.try_lock().is_ok());
        assert!(Arc::ptr_eq(&gate, &locks.for_file(7)));
    }
}
