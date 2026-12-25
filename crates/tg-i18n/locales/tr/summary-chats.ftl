# Sohbet listesi satırları, mesaj satırları, tarih ve saatler, bot menüleri,
# hesaplar, dosya ve bağlantı açma, aramalar ve görüntülü sohbetler, grup ve
# kanal oluşturma ve düzenleme.
#
# Satırlar tek cümle olarak okunur: kod bu parçaları sabit bir sırayla ", "
# ile birleştirir; her parça virgüller arasında tek başına anlamlı olmalı.
#
# Büyük harf tek bir kurala uyar: her parça bir liste öğesi gibi büyük
# harfle başlar ("Sabitlendi", "Görüldü", "Çevrimiçi"); yalnızca zaman
# parçası ("gönderildi, saat 14:05", "bugün saat 14:05") önceki parçanın ne
# zaman olduğunu söylediği için küçük harfle başlar.

## Sohbet listesi satırları

chats-row-secret = Gizli sohbet
chats-row-bot = Bot, { $title }
chats-row-group = Grup, { $title }
chats-row-channel = Kanal, { $title }
chats-row-online = Çevrimiçi
chats-row-unread = { $count } yeni mesaj
chats-row-marked-unread = Okunmadı olarak işaretlendi
chats-row-mentions = sizden bahseden { $count } mesaj
chats-row-new-reactions = Yeni tepkiler
chats-row-muted = Bildirimler sessize alındı
chats-row-draft = Taslak: { $text }
chats-row-from-you = Siz: { $text }
chats-row-from = { $name }: { $text }

chats-preview-prefix-draft = Taslak:
chats-preview-prefix-you = Siz:
chats-preview-prefix-sender = { $name }:

## Mesaj satırları

chats-message-reply = Bir mesaja yanıt
chats-message-reply-preview = Bir mesaja yanıt: { $preview }
chats-message-reply-to = Yanıtlanan: { $name }
chats-message-reply-to-preview = Yanıtlanan { $name }: { $preview }
chats-message-forwarded = İletildi
chats-message-forwarded-from = Şuradan iletildi: { $name }
chats-message-forwarded-from-by = Şuradan iletildi: { $name }, yazan: { $author }
chats-message-pinned = Sabitlendi
chats-message-edited = Düzenlendi
chats-message-sending = Gönderiliyor…
chats-message-failed = Gönderilemedi, yeniden denenebilir
chats-message-failed-error = Gönderilemedi: { $error }, yeniden denenebilir
chats-message-failed-no-retry = Gönderilemedi
chats-message-failed-error-no-retry = Gönderilemedi: { $error }
chats-message-sent = { $when ->
    [today] gönderildi, saat { $time }
    [yesterday] gönderildi, dün saat { $time }
   *[date] gönderildi, { $date }
}
chats-message-received = { $when ->
    [today] alındı, saat { $time }
    [yesterday] alındı, dün saat { $time }
   *[date] alındı, { $date }
}
chats-message-seen = Görüldü
chats-message-not-seen = Görülmedi

## Tarih ve saatler

chats-day-today = Bugün
chats-day-yesterday = Dün
chats-clock-twelve-hour = { $period ->
    [am] ÖÖ { $hour }:{ $minute }
   *[pm] ÖS { $hour }:{ $minute }
}
chats-clock-twelve-hour-seconds = { $period ->
    [am] ÖÖ { $hour }:{ $minute }:{ $second }
   *[pm] ÖS { $hour }:{ $minute }:{ $second }
}
chats-time-today = bugün saat { $time }
chats-time-yesterday = dün saat { $time }
chats-date = { $day } { $month } { $year }
chats-row-time-day-month = { $day } { $month }
chats-row-time-full-date = { $day } { $month } { $year }
chats-bubble-time-edited = düzenlendi { $time }

chats-month-january = Ocak
chats-month-february = Şubat
chats-month-march = Mart
chats-month-april = Nisan
chats-month-may = Mayıs
chats-month-june = Haziran
chats-month-july = Temmuz
chats-month-august = Ağustos
chats-month-september = Eylül
chats-month-october = Ekim
chats-month-november = Kasım
chats-month-december = Aralık

chats-month-short-january = Oca
chats-month-short-february = Şub
chats-month-short-march = Mar
chats-month-short-april = Nis
chats-month-short-may = May
chats-month-short-june = Haz
chats-month-short-july = Tem
chats-month-short-august = Ağu
chats-month-short-september = Eyl
chats-month-short-october = Eki
chats-month-short-november = Kas
chats-month-short-december = Ara

chats-weekday-short-monday = Pzt
chats-weekday-short-tuesday = Sal
chats-weekday-short-wednesday = Çar
chats-weekday-short-thursday = Per
chats-weekday-short-friday = Cum
chats-weekday-short-saturday = Cmt
chats-weekday-short-sunday = Paz

## Mesajdaki bağlantılar ve bot düğmeleri

chats-link-open-chat = { $name }, sohbeti aç
chats-link-email = { $address }, e-posta yaz
chats-link-phone = { $number }, ara
chats-link-command = { $command }, komutu gönder
chats-button-opens-host = { $text }, { $host } sitesini açar
chats-button-copies = { $text }, metni kopyalar
chats-button-opens-chat = { $text }, bir sohbet açar
chats-button-checkout = { $text }, güvenli ödeme sayfasını açar
chats-button-mini-app = { $text }, mini uygulama açar
chats-button-unsupported = { $text }, henüz desteklenmiyor
chats-bot-items-region = Odaktaki mesajın düğmeleri ve bağlantıları
chats-bot-items-region-description = Yukarı ok ve Aşağı ok aralarında gezinir, Enter etkinleştirir. Shift Tab mesaja döner.
chats-mention-popup = { $count ->
    [0] Eşleşen kişi yok
    [one] { $count } kişi, Tab ile bahsetmeyi tamamlayın
   *[other] { $count } kişi, Yukarı ok ve Aşağı ok ile seçin, Tab ile bahsetmeyi tamamlayın
}
chats-command-popup = { $count ->
    [0] Eşleşen komut yok
    [one] { $count } komut, Tab ile tamamlayın
   *[other] { $count } komut, Yukarı ok ve Aşağı ok ile seçin, Tab ile tamamlayın
}
chats-menu-updated = Menü güncellendi, { $count } düğme. { $focused }
chats-callback-sent = Bota gönderildi

## Ekleme

chats-poll-no-question = Anketi oluşturmadan önce bir soru girin
chats-poll-question-too-long = Soru çok uzun
chats-poll-too-few-options = En az iki seçenek girin
chats-poll-too-many-options = Seçenek sayısı Telegram'ın izin verdiğinden fazla
chats-poll-option-too-long = Seçeneklerden biri çok uzun
chats-poll-duplicate-option = İki seçenek aynı; birbirinden farklı yazın
chats-sending-photo = Fotoğraf gönderiliyor
chats-sending-photo-named = Fotoğraf gönderiliyor, { $name }
chats-sending-file = Dosya gönderiliyor
chats-sending-file-named = Dosya gönderiliyor, { $name }

## Hesaplar

chats-account-not-signed-in = Hesap { $number }, giriş yapılmadı
chats-account-numbered = Hesap { $number }
chats-account-numbered-phone = Hesap { $number }, { $phone }
chats-account-switched = { $account }, sohbet listesi
chats-account-signed-out = Hesaptan çıkış yapıldı: { $account }. Bu hesabın bu cihazdaki mesajları silindi.
chats-account-signed-out-unnamed = Bu hesaptan çıkış yapıldı. Hesabın bu cihazdaki mesajları silindi.
chats-account-files-kept = Şu hesabın mesajları ve dosyaları bu cihazdan kaldırılamadı, hâlâ burada duruyor: { $account }.
chats-account-files-kept-unnamed = Bu hesabın mesajları ve dosyaları bu cihazdan kaldırılamadı, hâlâ burada duruyor.
chats-storage-checking = Kontrol ediliyor…
chats-storage-encrypted = Parola deponuzda saklanan bir anahtarla şifreli
chats-storage-unencrypted = Şifreli değil: { $reason }
chats-storage-unprotected = Mesajlarınız bu cihazda şifrelenmeden saklanıyor, çünkü { $reason }. Dosyaları okuyabilen herkes bu hesabı kullanabilir. Ayarlar'daki Gizlilik ve güvenlik bölümü de bunu belirtiyor.
chats-change-phone-description = Farklı bir numarayla giriş yapmak için telefon numarası adımına döner
chats-change-phone-description-number = { $number } ile giriş yapılıyor. Değiştirmek için telefon numarası adımına döner
chats-database-key-missing = Bu hesabın mesaj veritabanı açılamıyor: veritabanı şifreli ve anahtarı artık parola deponuzda değil
chats-database-key-wrong = Bu hesabın mesaj veritabanı açılamıyor: parola deponuzdaki anahtar veritabanının kilidini açmıyor
chats-database-no-store = Bu hesabın mesaj veritabanı açılamıyor: anahtarı bir parola deposunda tutuluyor, ancak bu sistemde çalışan bir parola deposu yok. GNOME Keyring ya da KWallet gibi birini başlatıp yeniden deneyin
chats-database-store-locked = Bu hesabın mesaj veritabanı açılamıyor: anahtarı parola deponuzda, ancak depo kilitli. Kilidini açıp yeniden deneyin
chats-database-key-unreadable = Bu hesabın mesaj veritabanı açılamıyor: anahtarı parola deponuzdan okunamadı. Yeniden deneyin
chats-database-failed = Bu hesabın mesaj veritabanı açılamıyor: { $error }
chats-database-set-aside-description = Eski veritabanı klasörünü yeni bir adla saklar ve bu hesabı baştan başlatır. Giriş yaptıktan sonra sohbetleriniz Telegram'dan geri gelir; gizli sohbetler ve indirilen dosyalar eski klasörde kalır
chats-database-set-aside-done = Eski veritabanı şurada saklanıyor: { $path }. Bu hesabı yeniden başlatmak için giriş yapın
chats-database-set-aside-failed = Veritabanı kenara alınamadı: { $reason }. Hiçbir şey değişmedi
chats-accounts-full = Hesap sınırına ulaşıldı: en fazla { $count } hesap kullanılabilir. Başka bir hesap eklemeden önce, hesaplardan birinin Ayarlar sekmesinden o hesaptan çıkış yapın.
chats-cancel-new-account = İptal et ve şuraya dön: { $account }

## Dosya ve bağlantı açma

chats-risky-file-question = { $name } açılsın mı?
chats-risky-page-question = { $name } tarayıcınızda açılsın mı?
chats-risky-file-detail = Bu tür dosyalar okunmaz, sistem tarafından çalıştırılır. Yalnızca kimin gönderdiğini ve ne yaptığını biliyorsanız açın.
chats-risky-page-detail = Bu cihazdan açılan bir web sayfası cihazdaki dosyaları okuyabilir ve sayfayı açtığınızı gönderene bildirebilir.
chats-risky-file-refusal = { $name } açılmadı: bu tür dosyalar sistem tarafından çalıştırılır. Önce Kaydet ile seçtiğiniz bir yere kaydedin.
chats-uri-question = { $uri } açılsın mı?
chats-uri-detail = Bu bir web adresi değil. Bu sistemde { $scheme } bağlantılarını hangi uygulama açıyorsa onunla açılır.

## Görüntülü sohbetler ve aramalar

chats-video-chat-start-stream = Canlı yayın başlat
chats-video-chat-start = Görüntülü sohbet başlat
chats-video-chat-join = Görüntülü sohbete katıl
chats-video-chat-join-count = Görüntülü sohbete katıl, { $count } katılımcı
chats-video-chat-scheduled-start = { $when ->
    [today] Görüntülü sohbet bugün saat { $time } için planlandı, şimdi başlatın
    [yesterday] Görüntülü sohbet dün saat { $time } için planlandı, şimdi başlatın
    [unknown] Görüntülü sohbet planlandı, şimdi başlatın
   *[date] Görüntülü sohbet { $date } saat { $time } için planlandı, şimdi başlatın
}
chats-video-chat-scheduled-notified = { $when ->
    [today] Görüntülü sohbet bugün saat { $time } için planlandı, size haber verilecek
    [yesterday] Görüntülü sohbet dün saat { $time } için planlandı, size haber verilecek
    [unknown] Görüntülü sohbet planlandı, size haber verilecek
   *[date] Görüntülü sohbet { $date } saat { $time } için planlandı, size haber verilecek
}
chats-video-chat-scheduled-notify = { $when ->
    [today] Görüntülü sohbet bugün saat { $time } için planlandı, başlayınca haber alın
    [yesterday] Görüntülü sohbet dün saat { $time } için planlandı, başlayınca haber alın
    [unknown] Görüntülü sohbet planlandı, başlayınca haber alın
   *[date] Görüntülü sohbet { $date } saat { $time } için planlandı, başlayınca haber alın
}
chats-video-chat-return = Görüntülü sohbete dön
chats-participants = { $count } katılımcı
chats-call-connecting = Bağlanıyor
chats-call-speaking-one = { $name } konuşuyor
chats-call-speaking-many = { $names } konuşuyor
chats-participant-you = { $name }, siz
chats-participant-speaking = konuşuyor
chats-participant-muted-by-admin = sesi yönetici tarafından kapatıldı
chats-participant-muted = sesi kapalı
chats-participant-listening = dinliyor
chats-participant-hand-raised = el kaldırdı
chats-self-mute = Mikrofonu kapat
chats-self-unmute = Mikrofonu aç
chats-self-muted-ask = Yönetici sesinizi kapattı, söz isteyin
chats-self-muted-hand-raised = Yönetici sesinizi kapattı, el kaldırdınız
chats-microphone-on = Mikrofon açık
chats-microphone-off = Mikrofon kapalı
chats-muted-by-administrator = Bir yönetici sesinizi kapattı
chats-hand-raised = El kaldırdınız
chats-call-control-mute-failed = Mikrofon değiştirilemedi. Arama hâlâ bağlı
chats-call-control-devices-failed = Ses cihazı değiştirilemedi. Arama hâlâ bağlı
chats-call-control-signaling-failed = Bir arama bağlantı mesajı iletilemedi
chats-call-control-share-failed = Ekran paylaşılamadı. Arama hâlâ bağlı
chats-call-control-stop-share-failed = Ekran paylaşımı durmamış olabilir. Ekranınız hâlâ paylaşılıyor olabilir; emin olmak için aramadan ayrılın
chats-screen-share-stop = Ekran paylaşımını durdur
chats-screen-share-start = Ekranı paylaş
chats-screen-share-started = Ekranınız aramada paylaşılıyor
chats-screen-share-stopped = Ekran paylaşımı durdu. Ekranınız artık paylaşılmıyor
# Ekranı yakalayan program kapandığı için ekran paylaşımı kullanıcı istemeden
# durduğunda söylenir.
chats-screen-share-capture-ended = Ekran yakalama sona erdiği için ekran paylaşımı durdu. Ekranınız artık paylaşılmıyor
# Ekran paylaşımının görüntülü sohbete kendi bağlantısı koptuğu için paylaşım
# kullanıcı istemeden durduğunda söylenir.
chats-screen-share-connection-lost = Bağlantısı koptuğu için ekran paylaşımı durdu. Ekranınız artık paylaşılmıyor
chats-participant-action-mute = { $name } adlı katılımcının sesini herkes için kapat
chats-participant-action-allow = { $name } adlı katılımcıya konuşma izni ver
chats-participant-action-lower-hand = { $name } adlı katılımcının elini indir
chats-participant-action-raise-hand = Konuşmak için el kaldır
chats-participant-mute-refused = { $name } adlı katılımcının mikrofonunu değiştiremezsiniz
chats-participant-mute-refused-unnamed = Bu katılımcının mikrofonunu değiştiremezsiniz
chats-participant-muted-for-all = { $name } adlı katılımcının sesi herkes için kapatıldı
chats-participant-muted-for-all-unnamed = Sesi herkes için kapatıldı
chats-participant-allowed = { $name } adlı katılımcıya konuşma izni verildi
chats-participant-allowed-unnamed = Konuşma izni verildi
chats-participant-now-muted = { $name }: mikrofon kapandı
chats-participant-now-muted-unnamed = Bir katılımcının mikrofonu kapandı
chats-participant-now-unmuted = { $name }: mikrofon açıldı
chats-participant-now-unmuted-unnamed = Bir katılımcının mikrofonu açıldı
chats-video-chat-left = Görüntülü sohbetten ayrıldınız
chats-video-chat-ended = Görüntülü sohbet sona erdi
chats-video-chat-disconnected = Görüntülü sohbet bağlantısı kesildi
chats-call-encryption-description = Bu arama uçtan uca şifreli. Bu emojiler { $name } adlı kişinin ekranında da aynıysa arama güvenlidir.
chats-call-encryption-description-unnamed = Bu arama uçtan uca şifreli. Bu emojiler karşı tarafın ekranında da aynıysa arama güvenlidir.
chats-call-encryption-key = Şifreleme anahtarı: { $emoji }
chats-remote-microphone-on = { $name } mikrofonunu açtı
chats-remote-microphone-on-unnamed = Karşı taraf mikrofonunu açtı
chats-remote-microphone-off = { $name } mikrofonunu kapattı
chats-remote-microphone-off-unnamed = Karşı taraf mikrofonunu kapattı
chats-remote-camera-on = { $name } kamerasını açtı
chats-remote-camera-on-unnamed = Karşı taraf kamerasını açtı
chats-remote-camera-paused = { $name } kamerasını duraklattı
chats-remote-camera-paused-unnamed = Karşı taraf kamerasını duraklattı
chats-remote-camera-off = { $name } kamerasını kapattı
chats-remote-camera-off-unnamed = Karşı taraf kamerasını kapattı
chats-remote-status-microphone-off = Karşı tarafın mikrofonu kapalı
chats-remote-status-microphone-on = Karşı tarafın mikrofonu açık
chats-remote-status-camera-on = kamera açık
chats-remote-status-camera-off = kamera kapalı

## Grup ve kanal oluşturma ve düzenleme

chats-new-group = Yeni grup
chats-new-channel = Yeni kanal
chats-group-name = Grup adı
chats-channel-name = Kanal adı
chats-group-created = Grup oluşturuldu: { $title }
chats-channel-created = Kanal oluşturuldu: { $title }
chats-forum-created = Konulu grup oluşturuldu: { $title }
chats-members-added = { $count ->
    [0] Kimse eklenmedi
   *[other] { $count } üye eklendi
}
chats-subscribers-added = { $count ->
    [0] Kimse eklenmedi
   *[other] { $count } abone eklendi
}
chats-add-refused-privacy = { $names } gizlilik ayarları nedeniyle eklenemedi
chats-add-refused-left-group = { $names } bu gruptan ayrıldı; yeniden eklemek için karşılıklı kişi olmanız gerekir
chats-add-refused-left-channel = { $names } bu kanaldan ayrıldı; yeniden eklemek için karşılıklı kişi olmanız gerekir
chats-add-refused-blocked = { $names } engellediğiniz için eklenemedi
chats-add-refused-removed-group = { $names } bu gruptan çıkarılmış olduğu için eklenemedi; önce çıkarılanlar listesinden kaldırın
chats-add-refused-removed-channel = { $names } bu kanaldan çıkarılmış olduğu için eklenemedi; önce çıkarılanlar listesinden kaldırın
chats-add-refused-full-group = { $names } bu grup dolu olduğu için eklenemedi
chats-add-refused-full-channel = { $names } bu kanal dolu olduğu için eklenemedi
chats-add-refused-limited = { $names } eklenemedi: Telegram bu hesabın davetlerini şimdilik sınırlıyor
chats-add-refused-not-allowed-group = { $names } bu gruba eklenemez
chats-add-refused-not-allowed-channel = { $names } bu kanala eklenemez
chats-add-refused-other = { $names } eklenemedi: { $detail }
chats-edit-channel = Kanalı düzenle
chats-edit-group = Grubu düzenle
chats-type-row-channel-public = Kanal türü: Herkese açık
chats-type-row-channel-private = Kanal türü: Özel
chats-type-row-group-public = Grup türü: Herkese açık
chats-type-row-group-private = Grup türü: Özel
chats-type-channel-public-description = Herkese açık kanallar aramada bulunabilir ve herkes katılabilir.
chats-type-channel-private-description = Özel kanallara yalnızca davet bağlantısıyla katılınabilir.
chats-type-group-public-description = Herkese açık gruplar aramada bulunabilir, geçmişleri herkese açıktır ve herkes katılabilir.
chats-type-group-private-description = Özel gruplara yalnızca davetle ya da davet bağlantısıyla katılınabilir.
chats-history-visible = Görünür
chats-history-hidden = Gizli
chats-history-visible-description = Yeni üyeler, katılmadan önce gönderilen mesajları görür.
chats-history-hidden-description = Yeni üyeler önceki mesajları görmez.
chats-permissions-row = İzinler: { $total } izinden { $granted } tanesi açık
chats-permission-send-messages = Mesaj gönderme
chats-permission-send-photos = Fotoğraf gönderme
chats-permission-send-videos = Video gönderme
chats-permission-send-stickers = Çıkartma ve GIF gönderme
chats-permission-send-music = Müzik gönderme
chats-permission-send-files = Dosya gönderme
chats-permission-send-voice = Sesli mesaj gönderme
chats-permission-send-video-messages = Görüntülü mesaj gönderme
chats-permission-send-polls = Anket gönderme
chats-permission-embed-links = Bağlantı önizlemesi ekleme
chats-permission-send-reactions = Tepki gönderme
chats-permission-edit-tag = Kendi etiketini değiştirme
chats-permission-add-users = Kullanıcı ekleme
chats-permission-pin-messages = Mesaj sabitleme
chats-permission-change-info = Sohbet bilgilerini değiştirme
chats-permission-create-topics = Konu oluşturma
chats-username-empty = Bir bağlantı girin.
chats-username-too-short = Bağlantı en az 5 karakter olmalıdır.
chats-username-too-long = Bağlantı 32 karakterden uzun olamaz.
chats-username-invalid-character = Bağlantıda yalnızca harf, rakam ve alt çizgi kullanılabilir.
chats-username-starts-with-letter = Bağlantı bir harfle başlamalıdır.
chats-username-ends-with-underscore = Bağlantı alt çizgiyle bitemez.
chats-username-double-underscore = Bağlantıda iki alt çizgi yan yana olamaz.
chats-username-available = { $username } kullanılabilir.
chats-username-occupied = Bu bağlantı zaten alınmış.
chats-username-invalid = Bu bağlantı geçersiz.
chats-username-too-many-public = Bu hesabın izin verdiği sayıda herkese açık grubunuz ve kanalınız zaten var.
chats-username-purchasable = Bu bağlantı boşta değil; yalnızca satın alınabilir ve Lingram satın alma yapmaz.
chats-username-public-groups-unavailable = Bu hesap herkese açık gruplara üye olamadığı için bu sohbete herkese açık bağlantı veremez. Bağlantının kendisinde sorun yok.
chats-username-unrecognised = Telegram, Lingram'ın anlamadığı bir yanıt verdi; bu yüzden bu bağlantının kullanılıp kullanılamayacağı söylenemiyor.
chats-other-usernames-warning = Bu sohbete { $names } üzerinden de ulaşılabilecek; Lingram bunları kaldıramadığı için sohbet özel olmayacak.
chats-delete-channel = Kanalı sil
chats-delete-group = Grubu sil
chats-delete-channel-confirmation = { $title } kanalı silinsin mi? Tüm aboneler çıkarılır ve tüm mesajlar silinir. Bu işlem geri alınamaz.
chats-delete-group-confirmation = { $title } grubu silinsin mi? Tüm üyeler çıkarılır ve tüm mesajlar silinir. Bu işlem geri alınamaz.
chats-edit-saved = { $count ->
    [0] Hiçbir şey değiştirilmedi
   *[other] { $count } değişiklik kaydedildi
}

details-message-id = Mesaj kimliği
details-chat-id = Sohbet kimliği
details-sent = Gönderilme
details-edited = Düzenlenme
details-sender = Gönderen
details-sender-id = Gönderen kimliği
details-forwarded-from = İletildiği yer
details-forward-author = İmzalayan
details-replies = Yanıtlar
