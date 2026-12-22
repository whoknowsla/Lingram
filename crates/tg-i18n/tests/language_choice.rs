//! Choosing the language changes it for the whole process, so it is tested
//! in a binary of its own: inside the library's tests it would change the
//! language under every test running beside it.

/// The language chosen at start-up is the one every thread then reads,
/// and one this build does not ship is refused, leaving English in place.
#[test]
fn a_chosen_language_is_the_one_every_thread_reads() {
    assert!(!tg_i18n::set_language("xx"));
    assert_eq!(tg_i18n::current(), "en");

    assert!(tg_i18n::set_language("tr"));
    assert_eq!(tg_i18n::current(), "tr");
    let elsewhere = std::thread::spawn(tg_i18n::current)
        .join()
        .expect("the other thread ran");
    assert_eq!(elsewhere, "tr");
}
