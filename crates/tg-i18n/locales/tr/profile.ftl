# Sohbet bilgileri penceresi, forum konuları, anketler, gizli sohbetler ve
# şikâyet penceresi (tg-gtk).

## Sohbet bilgileri penceresi.

profile-window-title = { $title } hakkında bilgi
profile-loading = Sohbet bilgileri yükleniyor…
profile-loaded = Sohbet bilgileri yüklendi
profile-load-failed = Sohbet bilgileri yüklenemedi
profile-load-failed-detail = Sohbet bilgileri yüklenemedi: { $error }
profile-information-list = Sohbet bilgileri
profile-information-help = Her ayrıntıyı Yukarı ok ve Aşağı ok ile okuyun. Enter bir kullanıcı adını, telefon numarasını ya da bağlantıyı kopyalar.
profile-row = { $name }: { $value }
profile-self-destruct-button = Kendini imha zamanlayıcısı…
profile-self-destruct-help = Gönderilen bir mesajın ne kadar süre sonra iki cihazdan da kaybolacağını seçer
profile-auto-delete-button = Mesajları otomatik sil…
profile-auto-delete-help = Gönderilen bir mesajın ne kadar süre sonra herkes için silineceğini seçer ya da var olan zamanlayıcıyı kapatır
profile-encryption-key-button = Şifreleme anahtarı…
profile-encryption-key-help = Karşı tarafın cihazındakiyle karşılaştırmak için anahtarın parmak izini gösterir
profile-edit-button = Düzenle…
profile-edit-help = Bu sohbetin ad, açıklama, tür, izin ve geçmiş ayarlarını açar
profile-recent-actions-button = Son işlemler…
profile-recent-actions-help = Yöneticilerin son 48 saatte burada yaptıkları
profile-report-help = Telegram moderatörlerinden bu sohbeti incelemelerini ister
profile-block-person-help = Bu kişinin size mesaj göndermesini ve sizi aramasını engeller
profile-block-bot-help = Bu botun mesaj göndermesini engeller
profile-unblock-person-help = Bu kişinin size yeniden mesaj gönderebilmesini ve sizi arayabilmesini sağlar
profile-unblock-bot-help = Bu botun yeniden mesaj gönderebilmesini sağlar
profile-block-failed = Engelleme durumu değiştirilemedi: { $error }
profile-media-show = Göster
profile-media-filter-help = Hangi tür paylaşılan medyanın listeleneceğini seçer
profile-media-list = Paylaşılan medya
profile-media-help = Her öğeyi Yukarı ok ve Aşağı ok ile okuyun, sohbette açmak için Enter'a basın. Sondaki Daha fazla yükle satırı daha eski öğeleri getirir.
profile-load-more = Daha fazla yükle
profile-media-truncated = { $summary }. Liste daha fazlasını gösteremiyor
profile-media-load-failed = Paylaşılan medya yüklenemedi
profile-media-load-failed-detail = Paylaşılan medya yüklenemedi: { $error }

## Bir forumun konu listesi.

topics-title = Konular
topics-search = Konularda ara
topics-new-button = Yeni konu…
topics-list-help = Yukarı ok ve Aşağı ok konular arasında gezinir, Enter odaktaki konuyu açar, Menü tuşu ya da Shift F10 konu işlemlerini açar, Esc sohbet listesine döner, Tab listeden çıkar
topics-turned-off = Bu grup artık konuları kullanmıyor
topics-load-failed = Konular yüklenemedi
topics-load-failed-detail = Konular yüklenemedi: { $error }
topics-load-more = Daha fazla konu yükle
topics-menu-title = { $name } için işlemler
topics-change-failed = { $topic } değiştirilemedi: { $error }
topics-delete-heading = { $name } silinsin mi?
topics-delete = Konuyu sil
topics-delete-failed = { $name } silinemedi: { $error }
topics-new-title = Yeni konu
topics-edit-title = Konuyu düzenle
topics-name = Ad
topics-colour = Renk
topics-saving = Kaydediliyor…
topics-created = { $name } konusu oluşturuldu
topics-renamed = Konunun yeni adı: { $name }
topics-save-failed = Konu kaydedilemedi: { $error }

## Anket penceresi.

poll-title = Anket
poll-answers = Anket seçenekleri
poll-answers-help-vote = Yukarı ok ve Aşağı ok ile gezinin, Enter ya da Boşluk ile seçin, sonra Tab ile Oy ver'e geçin
poll-answers-help-results = Yukarı ok ve Aşağı ok ile sonuçları okuyun, sonra Tab ile Kapat'a geçin
poll-vote = Oy ver
poll-answer-fallback = Seçenek
poll-selected = Seçildi: { $answer }
poll-unselected = Seçim kaldırıldı: { $answer }
poll-vote-submitted = Oyunuz gönderildi
poll-vote-failed = Oy gönderilemedi: { $error }
poll-kind-quiz = Test
poll-kind-anonymous = Anonim anket
poll-kind-public = Herkese açık anket
poll-votes = { $count } oy
poll-final-results = Kesin sonuçlar
poll-already-voted = Zaten oy verdiniz
poll-option-percent = %{ $percent }
poll-your-choice = sizin seçiminiz
poll-correct-answer = doğru cevap

## Gizli sohbetler: şifreleme anahtarı ve kendini imha zamanlayıcısı.

secret-key-title = Şifreleme anahtarı
secret-key-pending = Bu gizli sohbetin henüz bir şifreleme anahtarı yok. Anahtar, karşı tarafın cihazı sohbeti kabul edince görünür.
secret-copy-key = Anahtarı kopyala
secret-key-copied = Şifreleme anahtarı kopyalandı
secret-self-destruct-title = Kendini imha zamanlayıcısı
secret-auto-delete-title = Mesajları otomatik sil
secret-self-destruct-explain = Bundan sonra gönderilen mesajlar, seçtiğiniz süre dolunca iki cihazdan da kaybolur. Daha önce gönderilen mesajlar etkilenmez.
secret-auto-delete-explain = Bundan sonra gönderilen mesajlar, seçtiğiniz süre dolunca herkes için silinir. Daha önce gönderilen mesajlar etkilenmez.
secret-timer = Zamanlayıcı
secret-set-timer = Zamanlayıcıyı ayarla
secret-setting-timer = Zamanlayıcı ayarlanıyor…
secret-timer-set = Zamanlayıcı ayarlandı: { $duration }
secret-timer-failed = Zamanlayıcı ayarlanamadı: { $error }

## Şikâyet penceresi. Soruları ve seçenekleri Telegram'dan gelir.

report-contacting = Telegram'a bağlanılıyor…
report-failed = Şikâyet gönderilemedi: { $error }
report-back-help = Önceki soruya döner, Alt+Sol ok
report-send = Şikâyeti gönder
report-no-options = Telegram seçilecek bir neden sunmadı. Daha sonra yeniden deneyin.
report-reasons = Nedenler
report-reasons-help = Yukarı ok ve Aşağı ok ile gezinin, Enter ile bir neden seçin
report-reasons-page = { $name }, { $count } neden
report-comment-too-long = Yorum, izin verilen { $max } karakteri { $over } karakter aşıyor.
report-page = { $heading }: { $page }
