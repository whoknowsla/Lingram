use td_client::TdRuntime;

#[test]
fn process_global_receive_thread_can_be_joined() {
    TdRuntime::global();
    TdRuntime::shutdown_global();
}
