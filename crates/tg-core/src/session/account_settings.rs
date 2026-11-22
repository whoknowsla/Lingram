//! Server-owned account settings. Every value here is read back from TDLib
//! on each visit and written straight through — another device can change
//! it (`crate::account` holds the types).

use super::*;

impl Session {
    //
    // Every getter reads back from TDLib rather than trusting a local copy:
    // these are account settings that another device can change at any time.

    pub async fn get_me(&self) -> TdResult<User> {
        let v = self.handle.send_raw(json!({"@type": "getMe"})).await?;
        Ok(User::parse(&v))
    }

    /// The bio lives on `userFullInfo`; the username this account edits is
    /// `usernames.editable_username` on the `user` that `getMe` returns.
    pub async fn get_my_profile(&self) -> TdResult<crate::account::MyProfile> {
        let raw_me = self.handle.send_raw(json!({"@type": "getMe"})).await?;
        let user = User::parse(&raw_me);
        let full = self
            .handle
            .send_raw(json!({"@type": "getUserFullInfo", "user_id": user.id}))
            .await?;
        let bio = full["bio"]["text"].as_str().unwrap_or("").to_owned();
        let username = raw_me["usernames"]["editable_username"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        Ok(crate::account::MyProfile {
            user,
            bio,
            username,
        })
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
        let notification_settings = settings.to_json().ok_or_else(|| {
            TdError::Decode("these notification settings were never read from TDLib".into())
        })?;
        self.handle
            .send_raw(json!({
                "@type": "setScopeNotificationSettings",
                "scope": scope.to_json(),
                "notification_settings": notification_settings,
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
    ///
    /// Fetched together, from the store first. A contact that cannot be read
    /// is left out of the list, and that is logged: an exception list built
    /// from a short contact set must not be short without a trace.
    pub async fn contacts(&self) -> TdResult<Vec<User>> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getContacts"}))
            .await?;
        let ids: Vec<UserId> = v["user_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        Ok(self.fetch_users(ids, "contact").await)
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
        // Moved into `send_secret`, which wipes every string in it.
        let request = json!({
            "@type": "setPassword",
            "old_password": &*old_password,
            "new_password": &*new_password,
            "new_hint": hint,
            "set_recovery_email_address": recovery_email.is_some(),
            "new_recovery_email_address": recovery_email.unwrap_or(""),
        });
        let v = self.handle.send_secret(request).await?;
        Ok(PasswordState::parse(&v))
    }

    /// Sends the code e-mailed to a new recovery address, which is what
    /// applies a `set_password` that named one. TDLib answers a wrong or
    /// expired code with the state as it is, not an error, so the caller
    /// reads the outcome from the state (`PasswordState::change_outcome`).
    pub async fn check_recovery_email_code(
        &self,
        code: Zeroizing<String>,
    ) -> TdResult<PasswordState> {
        // Moved into `send_secret`, which wipes every string in it.
        let request = json!({
            "@type": "checkRecoveryEmailAddressCode",
            "code": &*code,
        });
        let v = self.handle.send_secret(request).await?;
        Ok(PasswordState::parse(&v))
    }

    /// Asks Telegram to e-mail the recovery address's confirmation code again.
    pub async fn resend_recovery_email_code(&self) -> TdResult<PasswordState> {
        let v = self
            .handle
            .send_raw(json!({"@type": "resendRecoveryEmailAddressCode"}))
            .await?;
        Ok(PasswordState::parse(&v))
    }

    /// Drops a change that is waiting for its e-mailed code; what was in
    /// force before it stays.
    pub async fn cancel_recovery_email_verification(&self) -> TdResult<PasswordState> {
        let v = self
            .handle
            .send_raw(json!({"@type": "cancelRecoveryEmailAddressVerification"}))
            .await?;
        Ok(PasswordState::parse(&v))
    }

    // -- Proxies ---------------------------------------------------------

    pub async fn proxies(&self) -> TdResult<Vec<ProxyEntry>> {
        let v = self.handle.send_raw(json!({"@type": "getProxies"})).await?;
        Ok(parse_list(&v["proxies"], ProxyEntry::parse))
    }

    pub async fn add_proxy(
        &self,
        server: &str,
        port: u16,
        kind: &ProxyKind,
        enable: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(add_proxy_request(server, port, kind, enable))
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

    /// Removes every proxy. TDLib has no request for that, so the list is
    /// read again — not taken from what the page showed, which another
    /// device or an earlier press may have changed — and each proxy is
    /// removed in turn, every outcome kept. Removing the one in use makes
    /// TDLib connect directly (`ConnectionCreator::remove_proxy`).
    pub async fn remove_all_proxies(&self) -> TdResult<crate::account::ProxyRemoval> {
        let mut removal = crate::account::ProxyRemoval::default();
        for proxy in self.proxies().await? {
            match self.remove_proxy(proxy.id).await {
                Ok(()) => removal.removed += 1,
                Err(error) => removal.failed.push((proxy.address(), error.to_string())),
            }
        }
        Ok(removal)
    }

    // -- Chat folders ----------------------------------------------------

    /// The account's folders, as TDLib last reported them.
    ///
    /// TDLib has no request that lists them — `getChatFolder` reads one by
    /// id — and pushes the whole list as `updateChatFolders` instead, at
    /// start-up and after every change from any device. The reducer mirrors
    /// that, so this is a store read; before the first update it is an
    /// error, not an empty list that would claim there are no folders.
    pub async fn chat_folders(&self) -> TdResult<Vec<ChatFolder>> {
        self.store
            .chat_folders()
            .ok_or_else(|| TdError::Decode("TDLib has not sent the chat folders yet".into()))
    }

    /// Creates a folder, returning once the store lists it, so a settings
    /// page that reloads straight after shows it.
    pub async fn create_chat_folder(&self, title: &str, chat_ids: Vec<ChatId>) -> TdResult<()> {
        let events = self.subscribe(EventFilter::ChatFolders);
        let created = self
            .handle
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
            .await?;
        let folder_id = ChatFolder::parse(&created).id;
        if folder_id == 0 {
            return Err(TdError::Decode("createChatFolder returned no id".into()));
        }
        self.wait_for_store(events, "the new chat folder", move |store| {
            store
                .chat_folders()
                .is_some_and(|folders| folders.iter().any(|folder| folder.id == folder_id))
        })
        .await
    }

    /// Deletes a folder, returning once the store no longer lists it.
    pub async fn delete_chat_folder(&self, folder_id: i64) -> TdResult<()> {
        let events = self.subscribe(EventFilter::ChatFolders);
        self.handle
            .send_raw(json!({
                "@type": "deleteChatFolder",
                "chat_folder_id": folder_id,
                "leave_chat_ids": [],
            }))
            .await?;
        self.wait_for_store(events, "the chat folder removal", move |store| {
            store
                .chat_folders()
                .is_some_and(|folders| folders.iter().all(|folder| folder.id != folder_id))
        })
        .await
    }

    // -- Auto-download ---------------------------------------------------

    /// TDLib exposes presets rather than the current per-network settings, so
    /// the "medium" preset is the honest starting point for the rows.
    pub async fn auto_download_preset(&self) -> TdResult<AutoDownload> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getAutoDownloadSettingsPresets"}))
            .await?;
        parse_medium_preset(&v)
    }

    pub async fn set_auto_download(
        &self,
        network: NetworkKind,
        settings: &AutoDownload,
    ) -> TdResult<()> {
        let auto_download = settings.to_json().ok_or_else(|| {
            TdError::Decode("this auto-download preset was never read from TDLib".into())
        })?;
        self.handle
            .send_raw(json!({
                "@type": "setAutoDownloadSettings",
                "settings": auto_download,
                "type": network.to_json(),
            }))
            .await
            .map(drop)
    }

    // -- Stickers, auto-delete, web sessions -------------------

    pub async fn installed_sticker_sets(&self) -> TdResult<Vec<StickerSet>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getInstalledStickerSets",
                "sticker_type": {"@type": "stickerTypeRegular"},
            }))
            .await?;
        Ok(parse_list(&v["sets"], StickerSet::parse))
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

    /// The auto-delete time new chats start with, in seconds; 0 is off.
    ///
    /// TDLib's own request for it, `getDefaultMessageAutoDeleteTime`. There
    /// is no option of that name: asking `getOption` for one answers
    /// `optionValueEmpty`, which used to read as "off" whatever was set.
    pub async fn default_auto_delete_time(&self) -> TdResult<i64> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getDefaultMessageAutoDeleteTime"}))
            .await?;
        parse_auto_delete_time(&v)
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
        Ok(parse_list(&v["websites"], WebSession::parse))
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

    /// The logged-in devices, with the idle limit that comes only with them.
    pub async fn active_sessions(&self) -> TdResult<ActiveSessions> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getActiveSessions"}))
            .await?;
        Ok(ActiveSessions::parse(&v))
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

    /// Everyone on the main block list. TDLib hands it over at most 100 at a
    /// time, so this keeps asking until it has `total_count` of them — the
    /// people past the first hundred have to be listed to be unblocked.
    pub async fn blocked_senders(&self) -> TdResult<Vec<BlockedSender>> {
        let mut senders = Vec::new();
        let mut offset = 0;
        loop {
            let v = self
                .handle
                .send_raw(json!({
                    "@type": "getBlockedMessageSenders",
                    "block_list": {"@type": "blockListMain"},
                    "offset": offset,
                    "limit": BLOCKED_PAGE,
                }))
                .await?;
            let page = BlockedPage::parse(&v);
            if page.unreadable > 0 {
                // Someone left off this list cannot be unblocked from it, so
                // a short list is not left without a trace.
                tracing::warn!(
                    count = page.unreadable,
                    "blocked senders that could not be read are not listed"
                );
            }
            offset += page.received;
            let more = page.more_after(offset);
            senders.extend(page.senders);
            if !more {
                return Ok(senders);
            }
        }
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

    /// Clears the media cache; see [`clear_cache_request`].
    pub async fn clear_cache(&self) -> TdResult<()> {
        self.handle.send_raw(clear_cache_request()).await.map(drop)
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

/// `messageAutoDeleteTime.time`. A missing value is an error rather than
/// "off": showing "off" while chats are being created with a timer is the
/// one wrong answer this screen can give.
fn parse_auto_delete_time(v: &Value) -> TdResult<i64> {
    v["time"]
        .as_i64()
        .filter(|seconds| *seconds >= 0)
        .ok_or_else(|| TdError::Decode("getDefaultMessageAutoDeleteTime returned no time".into()))
}

/// `autoDownloadSettingsPresets.medium`. An answer without it is an error
/// rather than [`AutoDownload::default`] drawn as if the server had sent it:
/// the rows would show a preset nobody chose, and the next write would send
/// it back.
fn parse_medium_preset(v: &Value) -> TdResult<AutoDownload> {
    let medium = &v["medium"];
    if !medium.is_object() {
        return Err(TdError::Decode(
            "getAutoDownloadSettingsPresets returned no medium preset".into(),
        ));
    }
    Ok(AutoDownload::parse(medium))
}

/// `getBlockedMessageSenders`' largest page.
const BLOCKED_PAGE: i64 = 100;

/// One page of the block list.
struct BlockedPage {
    senders: Vec<BlockedSender>,
    /// Entries TDLib returned, recognised or not: the next offset counts
    /// them all.
    received: i64,
    /// Entries [`BlockedSender::parse`] could not read, left out of
    /// `senders`.
    unreadable: usize,
    total_count: i64,
}

impl BlockedPage {
    fn parse(v: &Value) -> BlockedPage {
        let raw = v["senders"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        let senders: Vec<BlockedSender> = raw.iter().filter_map(BlockedSender::parse).collect();
        BlockedPage {
            unreadable: raw.len() - senders.len(),
            senders,
            received: raw.len() as i64,
            total_count: v["total_count"].as_i64().unwrap_or(0),
        }
    }

    /// Whether another page is worth asking for once `offset` entries are in.
    /// An empty page ends it whatever the count says, so a total that drifts
    /// while the list is read cannot keep this asking forever.
    fn more_after(&self, offset: i64) -> bool {
        self.received > 0 && offset < self.total_count
    }
}

/// `addProxy`: the address and type travel inside one `proxy` object
/// (`addProxy proxy:proxy enable:Bool comment:string`). Sent as loose
/// fields, TDLib reads no `proxy` at all and refuses every proxy with
/// "Proxy must be non-empty".
fn add_proxy_request(server: &str, port: u16, kind: &ProxyKind, enable: bool) -> Value {
    json!({
        "@type": "addProxy",
        "proxy": {
            "@type": "proxy",
            "server": server,
            "port": port,
            "type": kind.to_json(),
        },
        "enable": enable,
        "comment": "",
    })
}

/// `optimizeStorage` for the "Clear cache" button. Every limit is zero: -1
/// would select TDLib's background collector limits (keep up to 100 MiB,
/// anything opened in the last 23 hours, anything made in the last hour),
/// so a fresh download would survive a button that says "Cache cleared".
/// TDLib still keeps files in use and secret thumbnails.
fn clear_cache_request() -> Value {
    json!({
        "@type": "optimizeStorage",
        "size": 0,
        "ttl": 0,
        "count": 0,
        "immunity_delay": 0,
        "file_types": [],
        "chat_ids": [],
        "exclude_chat_ids": [],
        "return_deleted_file_statistics": false,
        "chat_limit": 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_cache_asks_for_every_file_not_the_periodic_limits() {
        let request = clear_cache_request();
        assert_eq!(request["@type"], "optimizeStorage");
        for limit in ["size", "ttl", "count", "immunity_delay"] {
            assert_eq!(request[limit], 0, "{limit}");
        }
        assert_eq!(request["file_types"], json!([]));
        assert_eq!(request["chat_ids"], json!([]));
    }

    #[test]
    fn the_default_auto_delete_time_is_read_from_its_own_answer() {
        let week = json!({"@type": "messageAutoDeleteTime", "time": 604_800});
        assert_eq!(parse_auto_delete_time(&week).ok(), Some(604_800));
        let off = json!({"@type": "messageAutoDeleteTime", "time": 0});
        assert_eq!(parse_auto_delete_time(&off).ok(), Some(0));
        // The shape `getOption` answers for an option that does not exist:
        // never mistaken for "off".
        assert!(parse_auto_delete_time(&json!({"@type": "optionValueEmpty"})).is_err());
    }

    #[test]
    fn an_answer_without_the_medium_preset_is_not_drawn_as_one() {
        let answer = json!({
            "@type": "autoDownloadSettingsPresets",
            "low": {"@type": "autoDownloadSettings", "max_photo_file_size": 1},
            "medium": {
                "@type": "autoDownloadSettings",
                "is_auto_download_enabled": true,
                "max_photo_file_size": 2000,
                "video_upload_bitrate": 42,
            },
        });
        let medium = parse_medium_preset(&answer).expect("medium preset");
        assert_eq!(medium.max_photo_size, 2000);
        assert!(medium.to_json().is_some());
        assert!(parse_medium_preset(&json!({"@type": "autoDownloadSettingsPresets"})).is_err());
        assert!(parse_medium_preset(&json!({"medium": null})).is_err());
    }

    #[test]
    fn the_block_list_is_read_past_its_first_page() {
        let sender = |id: i64| json!({"@type": "messageSenderUser", "user_id": id});
        let first = BlockedPage::parse(&json!({
            "@type": "messageSenders",
            "total_count": 102,
            "senders": (1..=100).map(sender).collect::<Vec<_>>(),
        }));
        assert_eq!(first.senders.len(), 100);
        assert!(first.more_after(100));

        let last = BlockedPage::parse(&json!({
            "@type": "messageSenders",
            "total_count": 102,
            "senders": [sender(101), sender(102)],
        }));
        assert!(!last.more_after(102));

        // A count that promises more than ever arrives cannot loop.
        let empty = BlockedPage::parse(&json!({
            "@type": "messageSenders", "total_count": 500, "senders": [],
        }));
        assert!(!empty.more_after(102));
    }

    /// An entry that cannot be read is counted, both towards the next offset
    /// and as missing from the list, rather than vanishing.
    #[test]
    fn an_unreadable_blocked_sender_is_counted_not_dropped_silently() {
        let page = BlockedPage::parse(&json!({
            "@type": "messageSenders",
            "total_count": 3,
            "senders": [
                {"@type": "messageSenderUser", "user_id": 4},
                {"@type": "messageSenderUser"},
                {"@type": "messageSenderSomethingNew", "id": 9},
            ],
        }));
        assert_eq!(page.senders.len(), 1);
        assert_eq!(page.unreadable, 2);
        assert_eq!(page.received, 3);
        assert!(!page.more_after(3));
    }

    #[test]
    fn a_new_proxy_is_sent_as_one_proxy_object() {
        let kind = ProxyKind::Mtproto {
            secret: "dd00".to_owned(),
        };
        let request = add_proxy_request("proxy.example", 443, &kind, true);
        assert_eq!(request["@type"], "addProxy");
        assert_eq!(request["enable"], true);
        assert_eq!(
            request["proxy"],
            json!({
                "@type": "proxy",
                "server": "proxy.example",
                "port": 443,
                "type": {"@type": "proxyTypeMtproto", "secret": "dd00"},
            })
        );
        assert!(request.get("server").is_none());
    }
}
