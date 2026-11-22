//! Sentences whose words depend on a number they are given. The catalog
//! tests prove each one formats; these prove the form agrees with the
//! number, which is what a listener hears first when it does not.

use tg_i18n::{t, with_language};

#[test]
fn one_result_is_singular() {
    assert_eq!(
        t!("search-messages-shown-of-total", shown = 1, total = 1),
        "1 of 1 result"
    );
    assert_eq!(
        t!("search-messages-shown-of-total", shown = 20, total = 135),
        "20 of 135 results"
    );
    // A search that found nothing, which is what is heard most often.
    assert_eq!(
        t!("search-messages-shown-of-total", shown = 0, total = 0),
        "0 of 0 results"
    );
    with_language("tr", || {
        assert_eq!(
            t!("search-messages-shown-of-total", shown = 1, total = 1),
            "1 sonuçtan 1 tanesi"
        );
    });
}

#[test]
fn one_character_over_is_singular() {
    assert_eq!(
        t!("report-comment-too-long", over = 1, max = 512),
        "The comment is 1 character over the 512 allowed."
    );
    assert_eq!(
        t!("report-comment-too-long", over = 30, max = 512),
        "The comment is 30 characters over the 512 allowed."
    );
    with_language("tr", || {
        assert_eq!(
            t!("report-comment-too-long", over = 1, max = 512),
            "Yorum, izin verilen 512 karakteri 1 karakter aşıyor."
        );
        assert_eq!(
            t!("report-comment-too-long", over = 30, max = 512),
            "Yorum, izin verilen 512 karakteri 30 karakter aşıyor."
        );
    });
}

/// A save that failed at its first write saved nothing, and says so rather
/// than "Nothing was changed. The rest could not be saved".
#[test]
fn a_partial_save_counts_what_was_saved() {
    assert_eq!(
        t!("chat-edit-partial", count = 0, error = "USERNAME_OCCUPIED"),
        "Nothing was saved: USERNAME_OCCUPIED"
    );
    assert_eq!(
        t!("chat-edit-partial", count = 1, error = "FLOOD_WAIT"),
        "1 change was saved, but the rest could not be: FLOOD_WAIT"
    );
    assert_eq!(
        t!("chat-edit-partial", count = 3, error = "FLOOD_WAIT"),
        "3 changes were saved, but the rest could not be: FLOOD_WAIT"
    );
    // The stale form adds what to do next, which is the part a listener
    // acts on, so it is checked whole and in each of its forms.
    assert_eq!(
        t!("chat-edit-partial-stale", count = 0, error = "TIMEOUT"),
        "Nothing was saved: TIMEOUT. The chat's current settings could not be re-read \
         either; Save reads them again before retrying"
    );
    assert_eq!(
        t!("chat-edit-partial-stale", count = 1, error = "TIMEOUT"),
        "1 change was saved, but the rest could not be: TIMEOUT. The chat's current \
         settings could not be re-read either; Save reads them again before retrying"
    );
    assert_eq!(
        t!("chat-edit-partial-stale", count = 3, error = "TIMEOUT"),
        "3 changes were saved, but the rest could not be: TIMEOUT. The chat's current \
         settings could not be re-read either; Save reads them again before retrying"
    );
    with_language("tr", || {
        assert!(t!("chat-edit-partial-stale", count = 2, error = "TIMEOUT").starts_with(
            "2 değişiklik kaydedildi, ancak geri kalanı kaydedilemedi: TIMEOUT. Sohbetin güncel"
        ));
        assert_eq!(
            t!("chat-edit-partial", count = 0, error = "TIMEOUT"),
            "Hiçbir değişiklik kaydedilemedi: TIMEOUT"
        );
        assert_eq!(
            t!("chat-edit-partial", count = 2, error = "TIMEOUT"),
            "2 değişiklik kaydedildi, ancak geri kalanı kaydedilemedi: TIMEOUT"
        );
        assert_eq!(
            t!("chat-edit-partial-stale", count = 0, error = "TIMEOUT"),
            "Hiçbir değişiklik kaydedilemedi: TIMEOUT. Sohbetin güncel ayarları da yeniden \
             okunamadı; Kaydet, yeniden denemeden önce onları tekrar okur"
        );
    });
}

/// Ticking a message says how many are selected now, naming what is
/// counted and agreeing with the number.
#[test]
fn one_selected_message_is_singular() {
    assert_eq!(
        t!("chat-view-selected", count = 1),
        "Selected, 1 message selected"
    );
    assert_eq!(
        t!("chat-view-deselected", count = 3),
        "Deselected, 3 messages selected"
    );
    with_language("tr", || {
        assert_eq!(
            t!("chat-view-selected", count = 1),
            "Seçildi, 1 mesaj seçili"
        );
    });
}

/// The verb agrees with how many parts went, not with how many there were.
#[test]
fn one_part_sent_is_singular() {
    assert_eq!(
        t!(
            "chat-view-send-failed-partly",
            sent = 1,
            parts = 3,
            error = "FLOOD_WAIT"
        ),
        "Only 1 of 3 parts of the message was sent: FLOOD_WAIT. The rest is back in the message box."
    );
    assert_eq!(
        t!(
            "chat-view-send-failed-partly",
            sent = 2,
            parts = 3,
            error = "FLOOD_WAIT"
        ),
        "Only 2 of 3 parts of the message were sent: FLOOD_WAIT. The rest is back in the message box."
    );
}

/// The verb agrees with how many proxies went, not with how many there were.
#[test]
fn one_proxy_removed_is_singular() {
    assert_eq!(
        t!("core-proxies-partly-removed", removed = 1, total = 3),
        "1 of 3 proxies was removed"
    );
    assert_eq!(
        t!("core-proxies-partly-removed", removed = 2, total = 3),
        "2 of 3 proxies were removed"
    );
}
