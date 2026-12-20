//! Clients of the real TDLib, from their first request to the runtime's
//! shutdown. One test, the only one in its binary, because the runtime is
//! process-wide and never starts again once it has shut down.
//!
//! Everything here is answered before `setTdlibParameters`, so no database
//! is opened and no network is touched: the `testCall*` requests, `close`,
//! and the refusal of anything else.

mod common;

use std::time::{Duration, Instant};

use common::within;
use serde_json::{json, Value};
use td_client::{TdError, TdHandle, TdRuntime};
use tokio::sync::mpsc::{error::TryRecvError, UnboundedReceiver};

/// How long a local request may take before the test fails instead of
/// hanging: TDLib answers these in milliseconds.
const ANSWER: Duration = Duration::from_secs(10);

/// Shutdown waits up to five seconds for clients to close; one that closes
/// at once leaves it nothing to wait for.
const SHUTDOWN_WITHOUT_WAITING: Duration = Duration::from_secs(4);

#[test]
fn clients_are_answered_in_order_and_closed_at_shutdown() {
    let _ = td_client::execute(&json!({
        "@type": "setLogVerbosityLevel",
        "new_verbosity_level": 0,
    }));
    let runtime = TdRuntime::global();
    // A failed assertion must still stop TDLib, or the process hangs at exit
    // with clients open instead of reporting the failure.
    let _stop = ShutdownOnDrop;
    let executor = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test runtime");
    let ask = |handle: &TdHandle, request: Value| {
        executor
            .block_on(async { tokio::time::timeout(ANSWER, handle.send_raw(request)).await })
            .expect("TDLib never answered: the request was not sent, or its answer not delivered")
    };

    let (first, mut first_updates) = runtime.create_client();
    let (second, mut second_updates) = runtime.create_client();
    assert_ne!(first.client_id(), second.client_id());

    // Each answer reaches the request that asked for it.
    let echo = ask(&first, json!({"@type": "testCallString", "x": "first"})).expect("an echo");
    assert_eq!(
        (&echo["@type"], &echo["value"]),
        (&json!("testString"), &json!("first"))
    );
    let echo = ask(&second, json!({"@type": "testCallString", "x": "second"})).expect("an echo");
    assert_eq!(
        (&echo["@type"], &echo["value"]),
        (&json!("testString"), &json!("second"))
    );

    // A refusal comes back as an error carrying TDLib's code.
    let refused = ask(&first, json!({"@type": "getChats", "limit": 1}));
    assert!(
        matches!(refused, Err(TdError::Api { code: 400, .. })),
        "expected TDLib's 400 before initialization, got {refused:?}"
    );

    // Each client's updates reach its own stream.
    for updates in [&mut first_updates, &mut second_updates] {
        let update = executor
            .block_on(async { tokio::time::timeout(ANSWER, updates.recv()).await })
            .expect("no update reached the client's stream")
            .expect("the client's stream ended");
        assert!(update["@type"]
            .as_str()
            .is_some_and(|kind| kind.starts_with("update")));
    }

    // A detached request reaches TDLib before anything sent after it: the
    // first client closes, and the request that follows the close is not
    // answered as if the client were still open.
    first.send_detached(json!({"@type": "close"}));
    let after_close = ask(&first, json!({"@type": "testCallString", "x": "late"}));
    assert!(
        after_close.is_err(),
        "a request sent after a detached close was answered: {after_close:?}"
    );
    wait_until_closed(&executor, &mut first_updates);

    // Shutdown closes the client still open, and returns only once it has
    // closed: the closed state is already in its stream, which then ends.
    let started = Instant::now();
    within("shutdown_global closes the open client and returns", || {
        TdRuntime::shutdown_global()
    });
    let took = started.elapsed();
    let mut rest = Vec::new();
    loop {
        match second_updates.try_recv() {
            Ok(update) => rest.push(update),
            Err(TryRecvError::Disconnected) => break,
            Err(TryRecvError::Empty) => {
                panic!("the open client's stream did not end at shutdown: {rest:?}")
            }
        }
    }
    assert!(
        rest.iter().any(is_closed),
        "shutdown returned before the open client had closed: {rest:?}"
    );
    assert!(
        took < SHUTDOWN_WITHOUT_WAITING,
        "shutdown went on waiting after the client had closed ({took:?})"
    );
}

struct ShutdownOnDrop;

impl Drop for ShutdownOnDrop {
    fn drop(&mut self) {
        // Returns at once when the test already shut the runtime down.
        TdRuntime::shutdown_global();
    }
}

fn is_closed(update: &Value) -> bool {
    update["@type"] == "updateAuthorizationState"
        && update["authorization_state"]["@type"] == "authorizationStateClosed"
}

/// Reads a client's stream until it closes and the stream ends.
fn wait_until_closed(executor: &tokio::runtime::Runtime, updates: &mut UnboundedReceiver<Value>) {
    let mut closed = false;
    while let Some(update) = executor
        .block_on(async { tokio::time::timeout(ANSWER, updates.recv()).await })
        .expect("the closing client went silent")
    {
        closed |= is_closed(&update);
    }
    assert!(closed, "the stream ended without the closed state");
}
