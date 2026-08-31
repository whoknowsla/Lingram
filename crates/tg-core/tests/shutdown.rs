#[test]
fn process_global_async_workers_can_be_joined() {
    let task = tg_core::runtime().spawn(async { 42 });
    assert_eq!(tg_core::runtime().block_on(task).expect("worker task"), 42);
    tg_core::shutdown();
}
