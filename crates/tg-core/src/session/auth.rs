//! Authentication: the TDLib authorization state machine's write side.

use super::*;

impl Session {
    pub async fn submit_phone(&self, phone: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setAuthenticationPhoneNumber",
                "phone_number": phone,
            }))
            .await
            .map(drop)
    }

    /// A login code finishes signing in on its own wherever there is no
    /// two-step password, so it is handled like one: `Zeroizing` from the
    /// field to the request, and sent through the wiped buffer.
    pub async fn submit_code(&self, code: Zeroizing<String>) -> TdResult<()> {
        self.handle
            .send_secret(json!({"@type": "checkAuthenticationCode", "code": &*code}))
            .await
            .map(drop)
    }

    pub async fn request_qr_authentication(&self, other_user_ids: &[UserId]) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "requestQrCodeAuthentication",
                "other_user_ids": other_user_ids,
            }))
            .await
            .map(drop)
    }

    pub async fn submit_email_address(&self, email_address: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setAuthenticationEmailAddress",
                "email_address": email_address,
            }))
            .await
            .map(drop)
    }

    /// The same as [`Session::submit_code`], for a code sent by email.
    pub async fn submit_email_code(&self, code: Zeroizing<String>) -> TdResult<()> {
        self.handle
            .send_secret(json!({
                "@type": "checkAuthenticationEmailCode",
                "code": {
                    "@type": "emailAddressAuthenticationCode",
                    "code": &*code,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn resend_authentication_code(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "resendAuthenticationCode", "reason": null}))
            .await
            .map(drop)
    }

    pub async fn submit_password(&self, password: Zeroizing<String>) -> TdResult<()> {
        self.handle
            .send_secret(json!({
                "@type": "checkAuthenticationPassword",
                "password": &*password,
            }))
            .await
            .map(drop)
    }

    pub async fn request_password_recovery(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "requestAuthenticationPasswordRecovery"}))
            .await
            .map(drop)
    }

    pub async fn check_password_recovery_code(
        &self,
        recovery_code: Zeroizing<String>,
    ) -> TdResult<()> {
        self.handle
            .send_secret(json!({
                "@type": "checkAuthenticationPasswordRecoveryCode",
                "recovery_code": &*recovery_code,
            }))
            .await
            .map(drop)
    }

    pub async fn recover_password(
        &self,
        recovery_code: Zeroizing<String>,
        new_password: Zeroizing<String>,
        new_hint: &str,
    ) -> TdResult<()> {
        self.handle
            .send_secret(json!({
                "@type": "recoverAuthenticationPassword",
                "recovery_code": &*recovery_code,
                "new_password": &*new_password,
                "new_hint": new_hint,
            }))
            .await
            .map(drop)
    }

    pub async fn register(&self, first_name: &str, last_name: &str) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "registerUser",
                "first_name": first_name,
                "last_name": last_name,
                "disable_notification": false,
            }))
            .await
            .map(drop)
    }

    /// Signs this account out. TDLib answers once the server has confirmed
    /// (`AuthManager::on_log_out_result`), so a refusal — no connection to
    /// confirm it over, a sign-out already under way — reaches the caller,
    /// which has to say so: the session is still live on the server.
    pub async fn logout(&self) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "logOut"}))
            .await
            .map(drop)
    }

    /// Shuts the TDLib client down and waits for it to let go of the
    /// database, then drops its update route — only then.
    ///
    /// A client that did not confirm keeps its route. It is still alive, and
    /// the route is what puts it in the set `TdRuntime::shutdown_global` sends
    /// a last `close` to and waits on before joining the receive thread:
    /// dropped here, a client that merely ran out of time was left out of
    /// that wait, and the thread was joined under a live TDLib — the
    /// destructor race the shutdown order exists to prevent. The receive
    /// thread drops the route itself when `Closed` does arrive.
    ///
    /// **Resolves to whether `authorizationStateClosed` was actually
    /// observed**, and that answer is load-bearing rather than
    /// informational. Deleting an account directory while TDLib still holds
    /// the database open corrupts what it is writing, and the timeout below
    /// means "gave up waiting", not "finished": a network stall or a large
    /// binlog flush is enough to exceed it while the client is very much
    /// alive. Account removal deletes a database on the strength of this, so
    /// it has to be able to tell the two apart — [`crate::accounts::Registry::retire_directory`]
    /// is only safe after a `true`.
    ///
    /// The wait stays bounded: a client that never reports `Closed` must not
    /// wedge the account switch. The cost of giving up early is now a
    /// database left on disk, which the next launch reconciles, rather than a
    /// half-deleted one.
    ///
    /// **The request itself is inside that bound**, not before it. TDLib parks
    /// everything sent ahead of `setTdlibParameters` until the parameters
    /// arrive (invariant 91), and a client that is retired in that window —
    /// cancelling an account that was added seconds ago is the way to reach
    /// it — never answers the `close` at all. Awaiting the send on its own
    /// therefore had no bound, and the timeout below never got a chance to
    /// run: account removal hung for the life of the process, which is what
    /// left "cancel adding this account" doing nothing.
    ///
    /// The returned future is runtime-agnostic — the work runs on the tg-core
    /// runtime, so the GTK main loop can await it directly.
    pub fn close(&self) -> impl std::future::Future<Output = bool> + 'static {
        let handle = self.handle.clone();
        let mut auth = self.auth_rx.clone();
        let task = runtime().spawn(async move {
            let confirmed = close_confirmed(&handle, &mut auth, CLOSE_TIMEOUT).await;
            if confirmed {
                // Usually gone already: the receive thread forgets a client
                // straight after delivering its `Closed`.
                TdRuntime::global().unregister_client(handle.client_id());
            }
            confirmed
        });
        async move {
            match task.await {
                Ok(confirmed) => confirmed,
                Err(e) => {
                    tracing::warn!(error = %e, "close task failed");
                    false
                }
            }
        }
    }

    /// Window-activation mirror: TDLib "online" follows window focus.
    pub fn set_online(&self, online: bool) {
        self.spawn_send(json!({
            "@type": "setOption",
            "name": "online",
            "value": {"@type": "optionValueBoolean", "value": online},
        }));
    }

    /// Removes one TDLib notification after it has become too old to present.
    /// Normal desktop dismissal is handled by the shell and does not clear
    /// Telegram's notification state.
    pub fn remove_notification(&self, key: NotificationKey) {
        self.spawn_send(json!({
            "@type": "removeNotification",
            "notification_group_id": key.group_id,
            "notification_id": key.id,
        }));
    }
}

/// Asks TDLib to close the client, and whether it then reported
/// `authorizationStateClosed` within `limit`: the only confirmation that it
/// let go of the database ([`Session::close`]). A client already closed is
/// not asked again.
async fn close_confirmed(
    handle: &TdHandle,
    auth: &mut watch::Receiver<AuthState>,
    limit: std::time::Duration,
) -> bool {
    if *auth.borrow_and_update() == AuthState::Closed {
        return true;
    }
    let closed = async {
        // The wait goes on regardless. A refusal does not mean `Closed`
        // cannot come: during shutdown the runtime refuses this request but
        // sends its own `close`, and a client whose state can never change
        // ends the wait at once below, when its reducer drops the sender.
        if let Err(e) = handle.send_raw(json!({"@type": "close"})).await {
            tracing::warn!(error = %e, "close request failed");
        }
        while *auth.borrow_and_update() != AuthState::Closed {
            if auth.changed().await.is_err() {
                // The sender is gone, so no further state will ever arrive.
                // Nothing confirms the database was released.
                return false;
            }
        }
        true
    };
    match tokio::time::timeout(limit, closed).await {
        Ok(reached) => reached,
        Err(_) => {
            tracing::warn!("TDLib client did not report closed in time");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Far past anything here takes; a wait that reaches it is stuck.
    const PATIENCE: Duration = Duration::from_secs(15);

    /// Only an observed `Closed` lets the account directory be retired
    /// (invariant 84): every other ending is "not confirmed".
    #[tokio::test]
    async fn only_an_observed_close_confirms_it() {
        let refusing = TdHandle::refusing();

        // Already closed: confirmed, without asking again.
        let (_tx, mut auth) = watch::channel(AuthState::Closed);
        assert!(close_confirmed(&refusing, &mut auth, PATIENCE).await);

        // The request refused, and `Closed` arriving all the same: the wait
        // went on past the refusal.
        let (tx, mut auth) = watch::channel(AuthState::Ready);
        let waiting =
            tokio::spawn(async move { close_confirmed(&refusing, &mut auth, PATIENCE).await });
        // The test runtime has one thread: one yield runs the task until it
        // waits for a state, the request already refused.
        tokio::task::yield_now().await;
        assert!(
            !waiting.is_finished(),
            "it stopped waiting before the close"
        );
        tx.send_replace(AuthState::Closing);
        tx.send_replace(AuthState::Closed);
        assert!(tokio::time::timeout(PATIENCE, waiting)
            .await
            .expect("stuck")
            .expect("task"));

        // The reducer gone before any `Closed`: nothing will ever confirm it.
        let (tx, mut auth) = watch::channel(AuthState::Ready);
        drop(tx);
        assert!(!close_confirmed(&TdHandle::refusing(), &mut auth, PATIENCE).await);

        // No `Closed` within the limit.
        let (_tx, mut auth) = watch::channel(AuthState::Ready);
        assert!(
            !close_confirmed(&TdHandle::refusing(), &mut auth, Duration::from_millis(20)).await
        );
    }
}
