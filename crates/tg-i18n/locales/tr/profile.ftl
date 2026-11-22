# Sohbet bilgileri penceresi, forum konuları, anketler, gizli sohbetler ve
# şikâyet penceresi (tg-gtk).

## Sohbet bilgileri penceresi.

profile-window-title = { $title } hakkında bilgi
profile-loading = Sohbet bilgileri yükleniyor…
profile-loaded = Sohbet bilgileri yüklendi
profile-load-failed = Sohbet bilgileri yüklenemedi
profile-load-failed-detail = Sohbet bilgileri yüklenemedi: { $error }
profile-information-list = Sohbet bilgileri
profile-information-help = Her ayrıntıyı Yukarı ve Aşağı oklarla okuyun. Enter bir kullanıcı adını, telefon numarasını, kimliği ya da davet bağlantısını kopyalar, biyografideki bir bağlantıyı ise açar.
profile-row = { $name }: { $value }
profile-self-destruct-button = Yok etme zamanlayıcısı…
profile-self-destruct-help = Gönderilen bir mesajın ne kadar süre sonra iki cihazdan da kaybolacağını seçer
profile-auto-delete-button = Mesajları otomatik sil…
profile-auto-delete-help = Gönderilen bir mesajın ne kadar süre sonra herkes için silineceğini seçer ya da var olan zamanlayıcıyı kapatır
profile-encryption-key-button = Şifreleme anahtarı…
profile-encryption-key-help = Karşı tarafın cihazındakiyle karşılaştırmak için anahtarın parmak izini gösterir
profile-edit-button = Düzenle…
profile-edit-help = Bu sohbetin ad, açıklama, tür, izin ve geçmiş ayarlarını açar
profile-recent-actions-button = Son işlemler…
profile-recent-actions-help = Yöneticilerin son 48 saatte burada yaptığı işlemler
profile-report-help = Telegram moderatörlerinden bu sohbeti incelemelerini ister
profile-open-discussion = Tartışma grubunu aç
profile-open-discussion-help = Bu kanalın gönderilerinin tartışıldığı grubu açar
profile-open-linked-channel = Bağlı kanalı aç
profile-open-linked-channel-help = Bu grubun gönderilerini tartıştığı kanalı açar
profile-linked-chat-failed = Bağlı sohbet açılamadı: { $error }
profile-link-message-chat = Bağlantıdaki mesajın bulunduğu sohbet açıldı
profile-join-requests = Katılma istekleri, { $count } bekliyor…
profile-join-requests-help = Katılmak isteyen kişileri onaylamak ya da reddetmek için listeler
profile-block-person-help = Bu kişinin size mesaj göndermesini ve sizi aramasını engeller
profile-block-bot-help = Bu botun mesaj göndermesini engeller
profile-unblock-person-help = Bu kişinin size yeniden mesaj gönderebilmesini ve sizi arayabilmesini sağlar
profile-unblock-bot-help = Bu botun yeniden mesaj gönderebilmesini sağlar
profile-block-failed = Engelleme durumu değiştirilemedi: { $error }
profile-media-show = Göster
profile-media-filter-help = Paylaşılan medyadan hangi türün listeleneceğini seçer
profile-media-list = Paylaşılan medya
profile-media-help = Her öğeyi Yukarı ve Aşağı oklarla okuyun, sohbette açmak için Enter'a basın. Sondaki Daha fazla yükle satırı daha eski öğeleri getirir.
profile-load-more = Daha fazla yükle
profile-media-truncated = { $summary }. Liste daha fazlasını gösteremiyor
profile-media-load-failed = Paylaşılan medya yüklenemedi
profile-media-load-failed-detail = Paylaşılan medya yüklenemedi: { $error }

## Bir forumun konu listesi.

topics-title = Konular
topics-search = Konularda ara
topics-new-button = Yeni konu…
topics-list-help = Yukarı ve Aşağı oklar konular arasında gezinir, Enter odaktaki konuyu açar, Menü tuşu ya da Shift F10 konu işlemlerini açar, Esc sohbet listesine döner, Tab listeden çıkar
topics-turned-off = Bu grup artık konuları kullanmıyor
topics-load-failed = Konular yüklenemedi
topics-load-failed-detail = Konular yüklenemedi: { $error }
topics-load-more = Daha fazla konu yükle
topics-menu-title = { $name } için işlemler
# { $name } konunun adıdır.
topics-change-failed = { $name } konusu değiştirilemedi: { $error }
topics-delete-heading = { $name } konusu silinsin mi?
topics-delete = Konuyu sil
topics-delete-failed = { $name } konusu silinemedi: { $error }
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
poll-answers-help-vote = Yukarı ve Aşağı oklarla gezinin, Enter ya da Boşluk ile seçin, sonra Tab ile Oy ver düğmesine geçin
poll-answers-help-results = Sonuçları Yukarı ve Aşağı oklarla okuyun, sonra Tab ile Kapat düğmesine geçin
poll-vote = Oy ver
poll-answer-fallback = Seçenek
poll-selected = Seçildi: { $answer }
poll-unselected = Seçim kaldırıldı: { $answer }
poll-vote-submitted = Oyunuz gönderildi
poll-vote-failed = Oy gönderilemedi: { $error }
poll-retract-vote = Oyu geri çek
poll-vote-retracted = Oyunuz geri çekildi
poll-retract-failed = Oy geri çekilemedi: { $error }
poll-kind-quiz = Test
poll-kind-anonymous = Anonim anket
poll-kind-public = Herkese açık anket
poll-votes = { $count } oy
poll-final-results = Kesin sonuçlar
poll-already-voted = Zaten oy verdiniz
poll-option-percent = %{ $percent }
poll-your-choice = seçiminiz
poll-correct-answer = doğru seçenek

## Gizli sohbetler: şifreleme anahtarı ve yok etme zamanlayıcısı.

secret-key-title = Şifreleme anahtarı
secret-key-pending = Bu gizli sohbetin henüz bir şifreleme anahtarı yok. Anahtar, karşı tarafın cihazı sohbeti kabul edince görünür.
secret-copy-key = Anahtarı kopyala
secret-key-copied = Şifreleme anahtarı kopyalandı
secret-self-destruct-title = Yok etme zamanlayıcısı
secret-auto-delete-title = Mesajları otomatik sil
secret-self-destruct-explain = Bundan sonra gönderilen mesajlar, seçtiğiniz süre dolunca iki cihazdan da kaybolur. Daha önce gönderilen mesajlar etkilenmez.
secret-auto-delete-explain = Bundan sonra gönderilen mesajlar, seçtiğiniz süre dolunca herkes için silinir. Daha önce gönderilen mesajlar etkilenmez.
secret-timer = Zamanlayıcı
secret-set-timer = Zamanlayıcıyı ayarla
secret-setting-timer = Zamanlayıcı ayarlanıyor…
secret-timer-set = Zamanlayıcı ayarlandı: { $duration }
secret-timer-failed = Zamanlayıcı ayarlanamadı: { $error }

## Şikâyet penceresi. Soruları ve seçenekleri Telegram'dan gelir.

report-contacting = Telegram ile iletişim kuruluyor…
report-failed = Şikâyet gönderilemedi: { $error }
# Sesli okunur; tuş, ekranda göründüğü gibi değil söylendiği gibi yazılır ("Alt Sol ok").
report-back-help = Önceki soruya döner, Alt Sol ok
report-send = Şikâyeti gönder
report-no-options = Telegram seçilecek bir neden sunmadı. Daha sonra yeniden deneyin.
report-reasons = Nedenler
report-reasons-help = Yukarı ve Aşağı oklarla gezinin, Enter ile bir neden seçin
report-reasons-page = { $name }, { $count } neden
report-comment-too-long = Yorum, izin verilen { $max } karakteri { $over } karakter aşıyor.
report-page = { $heading }: { $page }
profile-add-contact-help = Bu kişiyi kişilerinize kaydeder
profile-edit-contact-help = Bu kişinin kaydedildiği adı ve onun hakkındaki notunuzu değiştirir
profile-share-contact-help = Bu kişiyi bir sohbete gönderir
profile-delete-contact-help = Bu kişiyi kişilerinizden çıkarır. Sohbet kalır.
