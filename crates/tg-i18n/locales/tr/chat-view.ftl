# Açık sohbet: başlığı, mesaj geçmişi, tepkiler, bot düğmeleri, yanıt ve
# düzenleme başlığıyla mesaj kutusu, sesli mesajlar, seçim, silme ve
# yönetim, mesajın açtığı bağlantılar ve bunların yaptığı duyurular. Ayrıca
# salt okunur mesaj metni penceresi, emoji seçici ve iki arama (sohbetlerde
# ve tek bir sohbetin mesajlarında).
#
# $error her zaman Telegram'ın verdiği gerekçedir, olduğu gibi.

## Başlık

chat-view-profile-picture = Profil fotoğrafı
chat-view-profile-picture-description = Varsa güncel profil fotoğrafını açar
chat-view-profile-picture-named = Profil fotoğrafı, { $title }
chat-view-profile-picture-opens = Güncel profil fotoğrafını açar
chat-view-profile-picture-none = Profil fotoğrafı yok
chat-view-profile-picture-closed = Açık sohbet yok
chat-view-profile-picture-discussion-description = Tartışma grubunun profilini açar
chat-view-no-profile-picture = Profil fotoğrafı yok
chat-view-no-conversation = Açık sohbet yok
chat-view-title-description = Sohbet bilgilerini açar
chat-view-title-label = { $title }, { $status }
chat-view-search-button = Mesajlarda ara
chat-view-search-button-description = Yalnızca bu sohbetin içinde arar
chat-view-voice-call-tooltip = Sesli arama
chat-view-video-call-tooltip = Görüntülü arama
chat-view-voice-call-button = Sesli arama başlat
chat-view-video-call-button = Görüntülü arama başlat
chat-view-video-chat-button = Görüntülü sohbet

## Sohbeti açmak ve kapatmak

chat-view-closed = Sohbet kapatıldı
chat-view-unnamed-chat = Adsız sohbet
chat-view-topic-title = { $topic }, { $forum }

## Kanal gönderisinin yorumları

chat-view-discussion-in = Tartışma grubu: { $group }
chat-view-discussion-description = Kanal gönderisinin yorumları: { $post }. Esc o gönderiye döner
chat-view-discussion-source = Kanal gönderisi: { $post }
chat-view-comments-unavailable = Bu mesaj için yorumlar kullanılamıyor
chat-view-comments-not-allowed = Bu gönderiye yorum yapılamaz
chat-view-comments-failed = Yorumlar açılamadı: { $error }
chat-view-comments-opening = Açılıyor: { $comments }
chat-view-comments-closed = Kapatıldı: { $title }
chat-view-no-comments = Henüz yorum yok
chat-view-no-comments-start = Henüz yorum yok. Tartışmayı başlatmak için bir mesaj yazın
chat-view-topic-deleted = Bu konu silindi
chat-view-topic-reopened = Bu konu yeniden açıldı
chat-view-discussion-source-deleted = Bu yorumların ait olduğu kanal gönderisi silindi
chat-view-join-discussion = Tartışmaya katıl
chat-view-request-discussion = Tartışmaya katılma isteği gönder
chat-view-join-discussion-description = Yorum yazabilmeniz için bağlı tartışma grubuna katılır
chat-view-join-discussion-to-comment = Yorum yazmak için tartışma grubuna katılın
chat-view-discussion-joined = Tartışma grubuna katıldınız
chat-view-discussion-request-button = Katılma isteği gönderildi
chat-view-discussion-request-sent = Tartışmaya katılma isteği gönderildi
chat-view-discussion-needs-bot = Bu tartışmaya katılmak için bir botun onayı gerekiyor
chat-view-discussion-declined = Tartışmaya katılma isteği reddedildi
chat-view-discussion-join-failed = Tartışmaya katılınamadı
chat-view-discussion-join-failed-error = Tartışmaya katılınamadı: { $error }

## Mesaj geçmişi

chat-view-history = Mesaj geçmişi
chat-view-history-named = Mesaj geçmişi, { $title }
chat-view-reactions-region = Odaktaki mesajın tepkileri
chat-view-reactions-region-description = Yukarı ve Aşağı oklar tepkiler arasında gezinir. Shift Tab mesaja döner.
chat-view-history-load-failed = Mesajlar yüklenemedi: { $error }. Yeniden denemek için sohbeti tekrar açın.
chat-view-linked-message-failed = Bağlantıdaki mesaj yüklenemedi
chat-view-linked-message-gone = Bağlantıdaki mesaj artık yok
chat-view-send-failed = Mesaj gönderilemedi
chat-view-send-failed-error = Mesaj gönderilemedi: { $error }
chat-view-send-failed-partly = Mesajın { $parts } bölümünden yalnızca { $sent } tanesi gönderildi: { $error }
chat-view-send-failed-kept = { $refusal }. { $kept }.
chat-view-send-unsent-box = Gönderilemeyen kısım mesaj kutusuna geri kondu
chat-view-send-unsent-draft = Gönderilemeyen kısım o sohbetin taslağı olarak kaydedildi
chat-view-send-unsent-clipboard = Gönderilemeyen kısım panoya kopyalandı
chat-view-new-below = Aşağıda { $count } yeni mesaj
chat-view-incoming = { $sender }: { $summary }
chat-view-message-deleted = Mesaj silindi
chat-view-unread-divider = Okunmamış mesajlar
# Bu üçü yalnızca balonda çizilir, hiç seslendirilmez: neye yanıt verildiğini
# satırın anlatımı söyler. Oku koruyun.
chat-view-bubble-reply = ↳ yanıt
chat-view-bubble-reply-to = ↳ { $name }
chat-view-bubble-reply-to-preview = ↳ { $name }: { $preview }
chat-view-bubble-sending = gönderiliyor…
chat-view-original-unavailable = Asıl mesaj kullanılamıyor
chat-view-original-deleted = Asıl mesaj silinmiş

## Mesaj kutusu

chat-view-composer = Mesaj
chat-view-composer-comment = Yorum
chat-view-composer-keys-enter = Enter gönderir, Shift Enter yeni satıra geçer, { $attach ->
    [yes] Shift Tab önce Emoji düğmesine, sonra Ekle düğmesine gider
   *[no] Shift Tab Emoji düğmesine gider
}, Page Up mesajlara gider. Bot komutları için eğik çizgi, bahsedebileceğiniz kişiler için et işareti yazın; Yukarı ve Aşağı oklar seçer, Tab tamamlar. Esc sohbeti kapatır
chat-view-composer-keys-ctrl-enter = Kontrol Enter gönderir, Enter yeni satıra geçer, { $attach ->
    [yes] Shift Tab önce Emoji düğmesine, sonra Ekle düğmesine gider
   *[no] Shift Tab Emoji düğmesine gider
}, Page Up mesajlara gider. Bot komutları için eğik çizgi, bahsedebileceğiniz kişiler için et işareti yazın; Yukarı ve Aşağı oklar seçer, Tab tamamlar. Esc sohbeti kapatır
chat-view-composer-keys-comment-enter = Enter yorumu gönderir, Shift Enter yeni satıra geçer, { $attach ->
    [yes] Shift Tab önce Emoji düğmesine, sonra Ekle düğmesine gider
   *[no] Shift Tab Emoji düğmesine gider
}, Page Up yorumlara gider. Bot komutları için eğik çizgi, bahsedebileceğiniz kişiler için et işareti yazın; Yukarı ve Aşağı oklar seçer, Tab tamamlar. Esc kanal gönderisine döner
chat-view-composer-keys-comment-ctrl-enter = Kontrol Enter yorumu gönderir, Enter yeni satıra geçer, { $attach ->
    [yes] Shift Tab önce Emoji düğmesine, sonra Ekle düğmesine gider
   *[no] Shift Tab Emoji düğmesine gider
}, Page Up yorumlara gider. Bot komutları için eğik çizgi, bahsedebileceğiniz kişiler için et işareti yazın; Yukarı ve Aşağı oklar seçer, Tab tamamlar. Esc kanal gönderisine döner
chat-view-record-button = Sesli mesaj kaydet
chat-view-record-button-stop = Kaydı durdur ve sesli mesajı gönder
chat-view-attach-button = Ekle
chat-view-emoji-tooltip = Emoji
chat-view-emoji-button = Emoji seçici
chat-view-suggestions = Mesaj kutusu önerileri
chat-view-suggestions-commands = Bot komutları
chat-view-suggestions-people = Bahsedebileceğiniz kişiler
chat-view-suggestions-closed = Öneriler kapandı
chat-view-mentions-failed = Bahsetme önerileri yüklenemedi
chat-view-completed = Tamamlandı: { $item }
chat-view-unblock-user-description = Bu kişinin size yeniden mesaj göndermesine ve sizi aramasına izin verir
chat-view-unblock-bot-description = Bu botun buraya yeniden mesaj göndermesine izin verir
chat-view-unblock-failed = Engel kaldırılamadı: { $error }
chat-view-block-failed = Engellenemedi: { $error }
chat-view-could-not-send = Gönderilemedi: { $error }

## Yanıtlamak ve düzenlemek

chat-view-reply-not-allowed = Burada mesaj gönderemediğiniz için yanıt da veremezsiniz
chat-view-reply-while-editing = Bir mesajı düzenliyorsunuz. Yanıtlamak için düzenlemeyi bitirin ya da iptal edin
chat-view-reply-refused = Bu mesaja yanıt verilemez
chat-view-replying-to-message = Mesaj yanıtlanıyor
chat-view-replying-to = { $name } yanıtlanıyor
chat-view-replying-to-preview = { $name } yanıtlanıyor: { $preview }
chat-view-composer-replying = { $header }, mesaj metni
chat-view-editing = Mesaj düzenleniyor
chat-view-composer-editing = Mesajı düzenle
chat-view-header-cancelled = İptal edildi
chat-view-edit-refused = Bu mesaj düzenlenemez
chat-view-edit-too-late = Bu mesaj artık düzenlenemez
chat-view-edit-failed = Düzenlenemedi: { $error }
chat-view-edit-saved = Düzenleme kaydedildi
chat-view-edit-saving = Düzenleme hâlâ kaydediliyor
chat-view-edit-target-deleted = Düzenlediğiniz mesaj silindi, düzenleme iptal edildi
chat-view-resending = Mesaj yeniden gönderiliyor
chat-view-resend-failed = Yeniden gönderilemedi: { $error }

## Sesli mesajlar

chat-view-voice-playing = Oynatılıyor
chat-view-voice-paused = Duraklatıldı
chat-view-voice-stopped = Durduruldu
chat-view-voice-already-downloading = Sesli mesaj zaten indiriliyor
chat-view-voice-downloading = Sesli mesaj indiriliyor
chat-view-voice-download-failed = Sesli mesaj indirilemedi
chat-view-voice-unavailable = Sesli mesaj kullanılamıyor
chat-view-voice-playing-message = Sesli mesaj oynatılıyor. { $speed }
chat-view-voice-playing-length = Sesli mesaj oynatılıyor, { $length }. { $speed }
chat-view-voice-none-playing = Oynatılan sesli mesaj yok
chat-view-voice-fastest = { $speed }, en hızlısı
chat-view-voice-slowest = { $speed }, en yavaşı
chat-view-voice-not-allowed = Bu sohbette sesli mesaj gönderilemez
chat-view-voice-sending = Sesli mesaj gönderiliyor, { $length }
chat-view-voice-send-failed = Sesli mesaj gönderilemedi: { $error }
chat-view-recording-cancelled = Kayıt iptal edildi

## Seçim ve mesaj menüsü

chat-view-selected = Seçildi, { $count } mesaj seçili
chat-view-deselected = Seçim kaldırıldı, { $count } mesaj seçili
chat-view-selection-cleared = Seçim temizlendi
chat-view-copied-messages = { $count } mesaj kopyalandı
chat-view-forward-refused = { $count ->
    [one] Bu mesaj iletilemez
   *[other] Bu mesajlar iletilemez
}
chat-view-selection-menu = Seçili { $count } mesaj için işlemler
chat-view-message-menu = Mesaj işlemleri
chat-view-link-copied = Bağlantı kopyalandı
chat-view-no-public-link = Bu mesajın herkese açık bağlantısı yok
chat-view-message-pinned = Mesaj sabitlendi
chat-view-message-unpinned = Mesajın sabitlemesi kaldırıldı
chat-view-pin-failed = Sabitleme değiştirilemedi: { $error }
chat-view-pin-heading = Bu mesaj sabitlensin mi?
chat-view-pin-notify = Tüm üyelere bildir
chat-view-pin-only-for-me = Yalnızca benim için sabitle

## Silmek

chat-view-delete-refused = { $count ->
    [one] Bu mesaj silinemez
   *[other] Bu mesajlar silinemez
}
chat-view-delete-question = { $count ->
    [one] Mesaj silinsin mi?
   *[other] { $count } mesaj silinsin mi?
}
chat-view-delete-cannot-undo = Bu işlem geri alınamaz.
chat-view-delete-for-me = Benim için sil
chat-view-delete-for-everyone = Herkes için sil
chat-view-delete-failed = Silinemedi: { $error }
chat-view-deleted-count = { $count } mesaj silindi
# Yöneticinin onay kutularında, adı bilinmeyen bir gönderenin adı yerine geçer
# ("Şu kişiyi gruptan çıkar: adı bilinmeyen gönderen").
chat-view-this-sender = adı bilinmeyen gönderen
chat-view-delete-extra-sweep-description = Yalnızca seçilenleri değil, bu sohbetteki tüm mesajlarını kaldırır
chat-view-delete-extra-ban-description = Kendi başlarına yeniden katılamazlar
chat-view-delete-extra-report-description = Seçilen mesajları Telegram moderatörlerine gönderir
chat-view-delete-extra-sweep-failed = diğer mesajları silinmedi: { $error }
chat-view-delete-extra-ban-failed = gruptan çıkarılmadı: { $error }
chat-view-delete-extra-report-failed = spam şikâyeti gönderilmedi: { $error }
chat-view-delete-extras-none = Ek işlemlerin hiçbiri yapılamadı: { $failures }
chat-view-delete-extras-partial = { $done }. Ancak { $failures }

## Tepkiler

chat-view-reactions-unavailable = Bu mesaja tepki verilemiyor
chat-view-react-title = Tepki ver
chat-view-react-list = Kullanılabilir tepkiler
chat-view-react-list-description = Yukarı ve Aşağı okları kullanın, ardından tepki eklemek ya da kaldırmak için Enter'a basın. Esc kapatır.
chat-view-react-chosen = { $reaction }, seçili; kaldırmak için Enter'a basın
chat-view-react-available = { $reaction }; tepki vermek için Enter'a basın
chat-view-reaction-removed = { $reaction } tepkisi kaldırıldı
chat-view-reaction-added = Tepki verildi: { $reaction }
chat-view-reaction-failed = Tepki değiştirilemedi: { $error }

## Bot düğmeleri

chat-view-button-gone = O düğme artık yok
chat-view-button-message-gone = O mesaj artık açık değil
chat-view-bot-no-answer = Bot yanıt vermedi: { $error }
chat-view-button-unsupported = Bu düğme henüz desteklenmiyor
chat-view-bot-menu-closed = Menü kapandı, mesaj listesi

## Mesajlardaki bağlantılar

chat-view-link-unsupported = Bu tür Telegram bağlantısı henüz desteklenmiyor
chat-view-link-failed = Bu Telegram bağlantısı açılamadı: { $error }
chat-view-username-failed = Telegram kullanıcı adı açılamadı: { $error }
chat-view-link-draft-unsupported = Bu bağlantıdaki taslak metin henüz desteklenmiyor; sohbet taslak olmadan açıldı
chat-view-cannot-join = Bu sohbete katılamazsınız
chat-view-person-failed = Bu kişi açılamadı: { $error }
chat-view-invite-failed = Bu sohbet daveti açılamadı: { $error }
chat-view-join-failed = Sohbete katılınamadı: { $error }
chat-view-message-link-failed = Telegram mesaj bağlantısı açılamadı: { $error }
chat-view-join-question = { $title } sohbetine katılmak istiyor musunuz?
chat-view-join = Katıl
chat-view-request-to-join = Katılma isteği gönder
chat-view-join-request-sent-channel = Kanala katılma isteği gönderildi
chat-view-join-request-sent-group = Gruba katılma isteği gönderildi
chat-view-join-needs-bot = Bu sohbete katılmak için bot onayı gerekiyor; Lingram bunu henüz desteklemiyor
chat-view-join-declined-channel = Kanal katılma isteğini reddetti
chat-view-join-declined-group = Grup katılma isteğini reddetti
chat-view-join-unsupported-channel = Kanala katılınamadı
chat-view-join-unsupported-group = Gruba katılınamadı
chat-view-link-not-opened = Açılmadı
chat-view-recent-actions-unavailable = Son işlemler yalnızca grup ve kanal yöneticilerine açıktır
chat-view-recent-actions-failed = Son işlemler açılamadı: { $error }
chat-view-delete-extra-sweep-count = { $label }, yaklaşık { $count } mesaj
link-open-bot-start-not-sent = Botun sohbeti, bağlantıdaki başlatma komutu olmadan açılıyor; göndermek için sohbette Başlat'a basın
link-open-mini-app-from-chat = Mini uygulamalar bir sohbetten açılır; bu bağlantıyı bir sohbetten açın
chat-view-saved-to-saved = Kayıtlı Mesajlara kaydedildi
chat-view-sent-again = Yeniden gönderildi
chat-view-send-again-refused = Bu mesaj burada yeniden gönderilemez
chat-view-details-title = Mesaj ayrıntıları
chat-view-details-keys = Yukarı ve Aşağı ayrıntılar arasında gezinir, Enter değeri kopyalar, Escape kapatır
chat-view-details-line = { $label }: { $value }
chat-view-link-not-a-bot = Bağlantı bot olmayan bir hesabı gösteriyor
chat-view-bot-start-heading = { $bot } başlatılsın mı?
chat-view-bot-start-body = Bağlantı, Başlat'a basmışsınız gibi bota kendi parametresiyle bir başlatma komutu gönderir.
chat-view-bot-start-confirm = Başlat
chat-view-bot-started = Bot başlatıldı
chat-view-link-opened = Açıldı: { $host }
chat-view-link-open-failed = Bağlantı açılamadı: { $error }

## Salt okunur mesaj metni penceresi

message-text-title = Mesaj metni
message-text-protected-description = Salt okunur ve korumalı: seçilemez ve kopyalanamaz. Okumak için ok tuşlarını, kapatmak için Esc tuşunu kullanın.
message-text-description = Salt okunur. Okumak için ok tuşlarını, seçmek için Shift ile ok tuşlarını kullanın; Kontrol A tümünü seçer, Kontrol C kopyalar, Esc kapatır.

## Emoji seçici

emoji-category-label = Emoji kategorisi
emoji-category-description = Bir emoji kategorisi seçin. Emoji listesindeyken Kontrol Sol ok ve Kontrol Sağ ok kategoriler arasında geçiş yapar
emoji-list = Emoji
emoji-list-description = Yukarı ve Aşağı oklar emojiler arasında gezinir. Enter ekler. Kontrol Sol ok ve Kontrol Sağ ok kategoriler arasında geçiş yapar. Esc seçiciyi kapatır
emoji-picker = Emoji seçici
emoji-row-description = Bu emojiyi eklemek için Enter'a basın
emoji-inserted = { $emoji } eklendi

## Sohbetlerde arama

search-placeholder = Sohbet veya @kullanıcıadı ara
search-label = Sohbetlerde ara
search-description = Bir ad veya @kullanıcıadı yazın. Aşağı ok sonuçlara gider, Esc aramayı temizler.
search-results = Arama sonuçları
search-no-results = { $query } için sonuç bulunamadı
search-result-count = { $count } sonuç
search-failed = { $query } araması tamamlanamadı
search-result-count-partial = { $count } sonuç; aramanın bir bölümü tamamlanamadı

## Bir sohbetin mesajlarında arama

search-messages-title = Sohbette ara: { $chat }
search-messages-narrowed-title = { $chat } içinde { $what }
search-messages-none-narrowed = Mesaj bulunamadı
search-messages-from = { $name } mesajları
search-messages-pinned = Sabitlenmiş mesajlar
search-messages-placeholder = Mesajlarda ara
search-messages-label = Şu sohbetin mesajlarında ara: { $chat }
search-messages-description = Bir sözcük veya ifade yazın. Aşağı ok sonuçlara gider. Esc aramayı kapatır.
search-messages-prompt = Bu sohbette aramak için bir sözcük veya ifade yazın
search-messages-results = Mesaj arama sonuçları
search-messages-results-description = Yukarı ve Aşağı okları kullanın, mesaja gitmek için Enter'a basın. Sondaki Daha fazla sonuç yükle satırı daha eski sonuçları getirir.
search-messages-searching = Aranıyor…
search-messages-loading-more = Daha fazla sonuç yükleniyor…
search-messages-shown-of-total = { $total } sonuçtan { $shown } tanesi
search-messages-failed = Mesaj araması başarısız oldu
search-messages-failed-error = Mesaj araması başarısız oldu: { $error }
search-messages-more = Daha fazla sonuç yükle
search-messages-more-label = Daha fazla mesaj arama sonucu yükle
chat-view-contact-not-on-telegram = { $name } Telegram'da değil. Karttaki numara { $phone }
chat-view-phone-copied = { $phone } kopyalandı
chat-view-action-bar = Bu sohbet için önerilen eylemler
chat-view-action-bar-shown = Bu sohbet şunları öneriyor: { $actions }
chat-view-action-bar-shown-note = { $note }. Önerilen eylemler: { $actions }
chat-view-unarchived-still-muted = Sohbet arşivden çıkarıldı, ancak hâlâ sessizde: bildirimleri varsayılana döndürülemedi. { $error }
attach-contact-title = Kişi gönder
attach-contact-list = Kişileriniz
attach-contact-list-description = Enter kişiyi bu sohbete gönderir
attach-contact-none-shareable = Kişilerinizin hiçbiri gönderilemez: yalnızca telefon numarasını görebildiğiniz bir kişinin gönderilecek kartı vardır
