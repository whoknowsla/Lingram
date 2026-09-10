//! Server-owned account settings. Every value here is read back from TDLib
//! on each visit and written straight through — another device can change
//! it (`crate::account` holds the types).

use super::*;

impl Session {
    //
    // Every getter reads back from TDLib rather than trusting a local copy:
    // these are account settings that another device can change at any time
    // (`design-lessons.md`, "read the flags, never assume them").

    pub async fn get_me(&self) -> TdResult<User> {
        let v = self.handle.send_raw(json!({"@type": "getMe"})).await?;
        Ok(User::parse(&v))
    }

    /// Bio and username live on `userFullInfo`/`usernames`, not on `user`.
    pub async fn get_my_profile(&self) -> TdResult<(User, String, String)> {
        let me = self.get_me().await?;
        let full = self
            .handle
            .send_raw(json!({"@type": "getUserFullInfo", "user_id": me.id}))
            .await?;
        let bio = full["bio"]["text"].as_str().unwrap_or("").to_owned();
        let raw_user = self
            .handle
            .send_raw(json!({"@type": "getUser", "user_id": me.id}))
            .await?;
        let username = raw_user["usernames"]["editable_username"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        Ok((me, bio, username))
    }

    pub async fn set_name(&self, first_name: &str, last_name: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setName",
                "first_name": first_name,
                "last_name": last_name,
            }))
            .await
            .map(drop)
    }

    pub async fn set_bio(&self, bio: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "setBio", "bio": bio}))
            .await
            .map(drop)
    }

    pub async fn set_username(&self, username: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "setUsername", "username": username}))
            .await
            .map(drop)
    }

    pub async fn scope_notification_settings(
        &self,
        scope: NotificationScope,
    ) -> TdResult<ScopeSettings> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getScopeNotificationSettings",
                "scope": scope.to_json(),
            }))
            .await?;
        Ok(ScopeSettings::parse(&v))
    }

    pub async fn set_scope_notification_settings(
        &self,
        scope: NotificationScope,
        settings: &ScopeSettings,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setScopeNotificationSettings",
                "scope": scope.to_json(),
                "notification_settings": settings.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn privacy_rules(&self, setting: PrivacySetting) -> TdResult<PrivacyRules> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getUserPrivacySettingRules",
                "setting": setting.to_json(),
            }))
            .await?;
        Ok(PrivacyRules::parse(&v))
    }

    pub async fn set_privacy_rules(
        &self,
        setting: PrivacySetting,
        rules: &PrivacyRules,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setUserPrivacySettingRules",
                "setting": setting.to_json(),
                "rules": rules.to_json(),
            }))
            .await
            .map(drop)
    }

    /// Contacts, for building privacy exception lists.
    pub async fn contacts(&self) -> TdResult<Vec<User>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getContacts"}))
            .await?;
        let ids: Vec<UserId> = v["user_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let mut users = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(user) = self.store.user(id) {
                users.push(user);
            } else if let Ok(v) = self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": id}))
                .await
            {
                users.push(User::parse(&v));
            }
        }
        Ok(users)
    }

    // -- Two-step verification -------------------------------------------

    pub async fn password_state(&self) -> TdResult<PasswordState> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getPasswordState"}))
            .await?;
        Ok(PasswordState::parse(&v))
    }

    /// Sets, changes or removes the two-step verification password. An empty
    /// `new_password` removes it. Passwords are `Zeroizing` all the way to
    /// the request and never appear in a log line.
    pub async fn set_password(
        &self,
        old_password: Zeroizing<String>,
        new_password: Zeroizing<String>,
        hint: &str,
        recovery_email: Option<&str>,
    ) -> TdResult<PasswordState> {
        let mut request = json!({
            "@type": "setPassword",
            "old_password": &*old_password,
            "new_password": &*new_password,
            "new_hint": hint,
            "set_recovery_email_address": recovery_email.is_some(),
            "new_recovery_email_address": recovery_email.unwrap_or(""),
        });
        let v = self.handle.send_secret(request.take()).await?;
        Ok(PasswordState::parse(&v))
    }

    // -- Proxies ---------------------------------------------------------

    pub async fn proxies(&self) -> TdResult<Vec<ProxyEntry>> {
        let v = self.handle.send_raw(json!({"@type": "getProxies"})).await?;
        Ok(v["proxies"]
            .as_array()
            .map(|list| list.iter().map(ProxyEntry::parse).collect())
            .unwrap_or_default())
    }

    pub async fn add_proxy(
        &self,
        server: &str,
        port: i64,
        kind: &ProxyKind,
        enable: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "addProxy",
                "server": server,
                "port": port,
                "type": kind.to_json(),
                "enable": enable,
            }))
            .await
            .map(drop)
    }

    pub async fn enable_proxy(&self, proxy_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "enableProxy", "proxy_id": proxy_id}))
            .await
            .map(drop)
    }

    pub async fn disable_proxy(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "disableProxy"}))
            .await
            .map(drop)
    }

    pub async fn remove_proxy(&self, proxy_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "removeProxy", "proxy_id": proxy_id}))
            .await
            .map(drop)
    }

    // -- Chat folders ----------------------------------------------------

    pub async fn chat_folders(&self) -> TdResult<Vec<ChatFolder>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getChatFolders"}))
            .await?;
        // TDLib answers with the folder list on `chat_folders`; older builds
        // put it straight in the array.
        let list = if v["chat_folders"].is_array() {
            &v["chat_folders"]
        } else {
            &v
        };
        Ok(list
            .as_array()
            .map(|items| items.iter().map(ChatFolder::parse).collect())
            .unwrap_or_default())
    }

    pub async fn create_chat_folder(&self, title: &str, chat_ids: Vec<ChatId>) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "createChatFolder",
                "folder": {
                    "@type": "chatFolder",
                    "name": {
                        "@type": "chatFolderName",
                        "text": {"@type": "formattedText", "text": title, "entities": []},
                        "animate_custom_emoji": false,
                    },
                    "icon": null,
                    "color_id": -1,
                    "is_shareable": false,
                    "pinned_chat_ids": [],
                    "included_chat_ids": chat_ids,
                    "excluded_chat_ids": [],
                    "exclude_muted": false,
                    "exclude_read": false,
                    "exclude_archived": false,
                    "include_contacts": false,
                    "include_non_contacts": false,
                    "include_bots": false,
                    "include_groups": false,
                    "include_channels": false,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn delete_chat_folder(&self, folder_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteChatFolder",
                "chat_folder_id": folder_id,
                "leave_chat_ids": [],
            }))
            .await
            .map(drop)
    }

    // -- Auto-download ---------------------------------------------------

    /// TDLib exposes presets rather than the current per-network settings, so
    /// the "medium" preset is the honest starting point for the rows.
    pub async fn auto_download_preset(&self) -> TdResult<AutoDownload> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getAutoDownloadSettingsPresets"}))
            .await?;
        Ok(AutoDownload::parse(&v["medium"]))
    }

    pub async fn set_auto_download(
        &self,
        network: NetworkKind,
        settings: &AutoDownload,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setAutoDownloadSettings",
                "settings": settings.to_json(),
                "type": network.to_json(),
            }))
            .await
            .map(drop)
    }

    // -- Stickers, languages, auto-delete, web sessions -------------------

    pub async fn installed_sticker_sets(&self) -> TdResult<Vec<StickerSet>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getInstalledStickerSets",
                "sticker_type": {"@type": "stickerTypeRegular"},
            }))
            .await?;
        Ok(v["sets"]
            .as_array()
            .map(|list| list.iter().map(StickerSet::parse).collect())
            .unwrap_or_default())
    }

    pub async fn remove_sticker_set(&self, set_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "changeStickerSet",
                "set_id": set_id.to_string(),
                "is_installed": false,
                "is_archived": false,
            }))
            .await
            .map(drop)
    }

    pub async fn languages(&self) -> TdResult<Vec<Language>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getLocalizationTargetInfo", "only_local": false}))
            .await?;
        Ok(v["language_packs"]
            .as_array()
            .map(|list| list.iter().map(Language::parse).collect())
            .unwrap_or_default())
    }

    /// Language affects the strings TDLib itself produces and what the server
    /// sends; this client's own wording is English either way.
    pub async fn set_language(&self, language_id: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setOption",
                "name": "language_pack_id",
                "value": {"@type": "optionValueString", "value": language_id},
            }))
            .await
            .map(drop)
    }

    pub async fn default_auto_delete_time(&self) -> TdResult<i64> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getOption", "name": "message_auto_delete_time"}))
            .await?;
        Ok(v["value"].as_i64().unwrap_or(0))
    }

    pub async fn set_default_auto_delete_time(&self, seconds: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setDefaultMessageAutoDeleteTime",
                "message_auto_delete_time": {
                    "@type": "messageAutoDeleteTime",
                    "time": seconds,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn set_inactive_session_ttl(&self, days: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setInactiveSessionTtl",
                "inactive_session_ttl_days": days,
            }))
            .await
            .map(drop)
    }

    pub async fn web_sessions(&self) -> TdResult<Vec<WebSession>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getConnectedWebsites"}))
            .await?;
        Ok(v["websites"]
            .as_array()
            .map(|list| list.iter().map(WebSession::parse).collect())
            .unwrap_or_default())
    }

    pub async fn disconnect_website(&self, website_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "disconnectWebsite", "website_id": website_id}))
            .await
            .map(drop)
    }

    pub async fn disconnect_all_websites(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "disconnectAllWebsites"}))
            .await
            .map(drop)
    }

    pub async fn active_sessions(&self) -> TdResult<Vec<ActiveSession>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getActiveSessions"}))
            .await?;
        Ok(v["sessions"]
            .as_array()
            .map(|list| list.iter().map(ActiveSession::parse).collect())
            .unwrap_or_default())
    }

    pub async fn terminate_session(&self, session_id: i64) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "terminateSession", "session_id": session_id}))
            .await
            .map(drop)
    }

    pub async fn terminate_other_sessions(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "terminateAllOtherSessions"}))
            .await
            .map(drop)
    }

    pub async fn blocked_senders(&self) -> TdResult<Vec<BlockedSender>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getBlockedMessageSenders",
                "block_list": {"@type": "blockListMain"},
                "offset": 0,
                "limit": 100,
            }))
            .await?;
        Ok(v["senders"]
            .as_array()
            .map(|list| list.iter().filter_map(BlockedSender::parse).collect())
            .unwrap_or_default())
    }

    /// Puts a sender on the main block list, or takes them off it —
    /// `block_list: null` unblocks, which is TDLib's own convention.
    ///
    /// The main list is the only one this client writes: `blockListStories`
    /// hides someone's stories without stopping their messages, and nothing
    /// here offers that choice.
    pub async fn set_sender_blocked(&self, sender: &BlockedSender, blocked: bool) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setMessageSenderBlockList",
                "sender_id": sender.to_json(),
                "block_list": if blocked {
                    json!({"@type": "blockListMain"})
                } else {
                    Value::Null
                },
            }))
            .await
            .map(drop)
    }

    pub async fn unblock_sender(&self, sender: &BlockedSender) -> TdResult<()> {
        self.set_sender_blocked(sender, false).await
    }

    pub async fn storage_statistics(&self) -> TdResult<StorageStats> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getStorageStatisticsFast"}))
            .await?;
        Ok(StorageStats::parse(&v))
    }

    /// Clears the media cache. Negative values mean "TDLib's default", which
    /// is what every Telegram client's "Clear cache" button does.
    pub async fn clear_cache(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "optimizeStorage",
                "size": -1,
                "ttl": -1,
                "count": -1,
                "immunity_delay": -1,
                "file_types": [],
                "chat_ids": [],
                "exclude_chat_ids": [],
                "return_deleted_file_statistics": false,
                "chat_limit": 0,
            }))
            .await
            .map(drop)
    }

    pub async fn network_statistics(&self) -> TdResult<NetworkStats> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getNetworkStatistics", "only_current": false}))
            .await?;
        Ok(NetworkStats::parse(&v))
    }

    pub async fn reset_network_statistics(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "resetNetworkStatistics"}))
            .await
            .map(drop)
    }
}
