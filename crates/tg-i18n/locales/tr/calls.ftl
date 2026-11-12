# Bire bir aramalar ve görüntülü sohbetler: arama pencereleri, düğmeleri ve
# durum satırları, cihaz menüleri, hatalar ve yerel medya motorunun kendi
# cümleleri. Lingram'ın başka yerlerinde de kullanılan arama cümleleri (kimin
# konuştuğu, karşı tarafın mikrofonu ve kamerası, ekran paylaşımı)
# summary-chats.ftl dosyasındadır.

## Bire bir arama: durum satırı ve söylenenler.

calls-starting-video = Görüntülü arama başlatılıyor
calls-starting-voice = Sesli arama başlatılıyor
calls-no-call-identifier = Telegram bir arama kimliği döndürmedi
# $error Telegram'ın hataya dair kendi açıklamasıdır.
calls-start-failed = Arama başlatılamadı: { $error }
calls-accepting = Arama cevaplanıyor
calls-declined = Arama reddedildi
# Karşı tarafın telefonu çalıyor.
calls-ringing = Çalıyor
calls-waiting = Karşı taraf bekleniyor
calls-requesting = Arama isteği gönderiliyor
calls-incoming-video = Gelen görüntülü arama
calls-incoming-voice = Gelen sesli arama
calls-exchanging-keys = Şifreleme anahtarları değiş tokuş ediliyor
calls-connecting = Bağlanıyor
calls-ending = Arama bitiriliyor
calls-canceling = Arama iptal ediliyor
# $error Telegram'ın hataya dair kendi açıklamasıdır.
calls-abandon-failed = Arama iptal edilemedi, karşı tarafta hâlâ çalıyor olabilir: { $error }
calls-failed = Arama başarısız oldu
# $error Telegram'ın hataya dair kendi açıklamasıdır.
calls-failed-detail = Arama başarısız oldu: { $error }
calls-state-unsupported = Bu arama durumu desteklenmiyor
# $error medya motorunun hataya dair açıklamasıdır.
calls-media-start-failed = Aramanın ses ve görüntüsü başlatılamadı: { $error }
# $error medya motorunun hataya dair açıklamasıdır.
calls-media-failed = Aramanın ses ve görüntüsünde hata oluştu: { $error }
calls-connected = Arama bağlandı
calls-connection-failed = Arama bağlantısı başarısız oldu
calls-ended = Arama sona erdi
calls-missed = Cevapsız arama
# $error Telegram'ın hataya dair kendi açıklamasıdır.
calls-accept-failed = Arama cevaplanamadı: { $error }
# Adı bilinmeyen bir kişi için kullanılan ad.
calls-telegram-user = Telegram kullanıcısı

## Arama penceresi.

# Pencere başlığı. $name karşıdaki kişinin adıdır.
calls-window-title = { $name } ile arama
calls-type-video = Görüntülü arama
calls-type-voice = Sesli arama
calls-preparing = Arama hazırlanıyor
calls-remote-video = Karşı tarafın görüntüsü
calls-remote-video-description = Aramadaki diğer kişiden gelen görüntü
calls-camera-preview = Kamera önizlemesi
calls-camera-preview-description = Gönderdiğiniz kamera görüntüsü
# Cevapla düğmesinde görünen sözcük.
calls-accept = Cevapla
# Cevapla düğmesinin ekran okuyucunun okuduğu tam adı.
calls-accept-call = Aramayı cevapla
# Reddet düğmesinde görünen sözcük.
calls-decline = Reddet
# Reddet düğmesinin ekran okuyucunun okuduğu tam adı.
calls-decline-call = Aramayı reddet
calls-end = Aramayı bitir
# Mikrofon açıkken mikrofon düğmesinde görünen kısa yazı.
calls-mute = Sessize al
# Mikrofon kapalıyken mikrofon düğmesinde görünen kısa yazı.
calls-unmute = Sesi aç
# Mikrofon açıkken mikrofon düğmesinin ekran okuyucunun okuduğu tam adı.
calls-mute-microphone = Mikrofonu kapat
# Mikrofon kapalıyken aynı ad.
calls-unmute-microphone = Mikrofonu aç
# Mikrofon gerçekten kapatıldığında söylenir.
calls-microphone-muted = Mikrofon kapatıldı
# Mikrofon gerçekten açıldığında söylenir.
calls-microphone-unmuted = Mikrofon açıldı
# Kamera açıkken kamera düğmesinin hem görünen yazısı hem adı.
calls-camera-turn-off = Kamerayı kapat
# Kamera kapalıyken kamera düğmesinin hem görünen yazısı hem adı.
calls-camera-turn-on = Kamerayı aç
# Kamera gerçekten açıldığında söylenir.
calls-camera-on = Kamera açıldı
# Kamera gerçekten kapatıldığında söylenir.
calls-camera-off = Kamera kapatıldı

## Aramanın şifreleme anahtarı: iki kişinin karşılaştırdığı dört emoji.

calls-encryption-key = Şifreleme anahtarı
# $emoji dört emojinin kendisidir.
calls-encryption-key-value = Şifreleme anahtarı: { $emoji }
calls-encryption-heading = Bu aramanın şifreleme anahtarı
calls-copy-key = Anahtarı kopyala
calls-encryption-copied = Şifreleme anahtarı kopyalandı

## Arama penceresindeki cihaz menüleri. Her düğme kullanılan cihazı okur.

# $name cihazın kendi adı ya da calls-device-system-default'tur.
calls-device-microphone = Mikrofon: { $name }
# $name cihazın kendi adı ya da calls-device-system-default'tur.
calls-device-speaker = Hoparlör: { $name }
# $name cihazın kendi adı ya da calls-device-system-default'tur.
calls-device-camera = Kamera: { $name }
calls-device-microphone-description = Bu aramada kullanılacak mikrofonu seçer
calls-device-speaker-description = Bu aramada kullanılacak hoparlörü seçer
calls-device-camera-description = Bu aramada kullanılacak kamerayı seçer
# Her cihaz menüsünün ilk öğesi: sistem hangisini kullanıyorsa o.
calls-device-system-default = Sistem varsayılanı
# Kendi adını bildirmeyen bir cihaza verilen ad.
calls-device-unnamed = Adsız cihaz
calls-device-changed = Arama cihazı değiştirildi

## Görüntülü sohbetler (grup aramaları).

group-call-create-failed = Görüntülü sohbet oluşturulamadı
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-create-failed-detail = Görüntülü sohbet oluşturulamadı: { $error }
group-call-starting = Görüntülü sohbet başlatılıyor
# $error Telegram'ın ya da medya motorunun hataya dair açıklamasıdır.
group-call-start-failed = Görüntülü sohbet başlatılamadı: { $error }
group-call-notify-on = Görüntülü sohbet başladığında size haber verilecek
group-call-notify-off = Görüntülü sohbet başladığında size haber verilmeyecek
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-change-failed = Değişiklik yapılamadı: { $error }
group-call-leave-first = Başka bir görüntülü sohbete katılmadan önce şu anki görüntülü sohbetten ayrılın
group-call-no-connection-details = Görüntülü sohbet bağlantı bilgisi göndermedi
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-join-refused = Görüntülü sohbete katılım reddedildi: { $error }
group-call-joined = Görüntülü sohbete katıldınız
# Sunucu bu istemciyi aramadan düşürdü; istemci kendiliğinden yeniden katılıyor.
group-call-rejoining = Görüntülü sohbetle bağlantı koptu. Yeniden katılınıyor
group-call-connection-failed = Görüntülü sohbet bağlantısı başarısız oldu
# $error medya motorunun hataya dair açıklamasıdır.
group-call-media-failed = Görüntülü sohbetin ses ve görüntüsünde hata oluştu: { $error }
# Bir yönetici kullanıcının sesini kapattı ama mikrofon hâlâ açık; Lingram yeniden kapatıyor.
group-call-forced-mute-retrying = Bir yönetici sesinizi kapattı ama mikrofonunuz hâlâ açık. Şimdi kapatılıyor
group-call-forced-mute-failed = Bir yönetici sesinizi kapattı ama mikrofonunuz kapatılamadı. Sesinizin iletilmesini durdurmak için aramadan ayrılın
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-mute-refused = Sunucu, mikrofon durumunuzdaki değişikliği reddetti: { $error }
group-call-hand-raised = El kaldırıldı
group-call-hand-lowered = El indirildi
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-hand-failed = El kaldırma durumu değiştirilemedi: { $error }
group-call-no-participant = Hiçbir katılımcı seçili değil
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-end-failed = Görüntülü sohbet sonlandırılamadı: { $error }
group-call-invite-copied = Davet bağlantısı kopyalandı
group-call-no-invite-link = Bu görüntülü sohbetin davet bağlantısı yok
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-invite-unavailable = Davet bağlantısı alınamadı: { $error }
group-call-screen-unavailable = Ekran paylaşımı burada kullanılamıyor
group-call-screen-starting = Ekran paylaşımı başlatılıyor
group-call-screen-already-starting = Ekran paylaşımı zaten başlatılıyor
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-screen-stop-refused = Sunucu ekran paylaşımını sonlandırmayı reddetti: { $error }
# $error Telegram'ın hataya dair kendi açıklamasıdır.
group-call-screen-refused = Sunucu ekranın paylaşılmasını reddetti: { $error }
# Başlığı bilinmeyen bir sohbet için kullanılan başlık.
group-call-untitled = Görüntülü sohbet
# Katılan ve başlığı bilinmeyen bir kanal ya da grup için kullanılan ad.
group-call-unnamed-chat = Sohbet
# Bir katılımcının menüsünün başlığı. $name katılımcının adıdır.
group-call-participant-actions = { $name } için işlemler
# Pencere başlığı. $title grubun ya da kanalın başlığıdır.
group-call-window-title = Görüntülü sohbet: { $title }
group-call-joining = Görüntülü sohbete katılınıyor
# Katılımcı listesinin adı.
group-call-participants = Katılımcılar
group-call-copy-invite = Davet bağlantısını kopyala
# Görüntülü sohbetten ayrıl; diğerleri için sürer.
group-call-leave = Ayrıl
group-call-end-for-everyone = Herkes için sonlandır

## Yerel medya motoru (NTgCalls). Bunlar kullanıcıya calls-media-start-failed,
## calls-media-failed ve görüntülü sohbetteki karşılıklarının içinde ulaşır.

call-native-not-ready = Arama henüz ses ve görüntü için hazır değil
# $error sistemin hataya dair açıklamasıdır.
call-native-thread-failed = Aramanın medya iş parçacığı başlatılamadı: { $error }
# $error sistemin hataya dair açıklamasıdır.
call-native-group-thread-failed = Grup aramasının medya iş parçacığı başlatılamadı: { $error }
call-native-init-failed = Yerel arama motoru başlatılamadı
call-native-join-without-source = Yerel arama motoru ses kaynağı içermeyen bir katılım verisi üretti
call-native-no-join-payload = Yerel arama motoru katılım verisi üretmedi
call-native-nul-byte = Bir medya cihazının ya da sunucunun adında NUL baytı var
# $code motorun hata numarasıdır.
call-native-engine-error = Yerel arama motoru hatası { $code }
# $code motorun hata numarası, $message motorun kendi metnidir.
call-native-engine-error-detail = Yerel arama motoru hatası { $code }: { $message }
# Bir arama ya da görüntülü sohbet kapatıldığında medya motoru birkaç saniye
# içinde durmazsa ve arka planda çalışır bırakılırsa acil olarak söylenir.
call-native-not-answering = Arama motoru on saniyedir yanıt vermiyor. Mikrofonunuz ya da paylaştığınız ekran istediğiniz durumda olmayabilir.
call-native-unresponsive = Arama motoru yanıt vermeyi bıraktı ve hâlâ çalışıyor. Lingram'dan çıkana kadar mikrofonunuz ya da paylaştığınız ekran kullanılmaya devam edebilir
# Motor kitaplığı yüklenemedi, bu yüzden aramalar kullanılamıyor. $library
# kitaplığın dosya adı, $script onu kuran betiğin yolu, $variable ise başka bir
# yerdeki kitaplığı gösteren ortam değişkenidir: kullanıcı üçünü de aynen yazar,
# bu yüzden hiçbiri çevrilmez. $errors dinamik yükleyicinin baktığı her yer için
# kendi raporudur.
call-native-library-missing = Arama yapmak için { $library } gerekiyor. { $script } betiğini çalıştırın ya da { $variable } değişkenini ayarlayın. { $errors }
# Yükleyici bir neden bildirmediğinde call-native-library-missing içinde kullanılır.
call-native-no-loader-detail = bilinmeyen dinamik yükleyici hatası
# Bulunan kitaplık bu Lingram'ın kullanamadığı bir NTgCalls sürümü olduğunda
# call-native-library-missing içinde kullanılır. $version kitaplığın kendi
# sürüm numarasıdır.
call-native-library-version = bu NTgCalls { $version } sürümü, Lingram ise 3. sürümü gerektiriyor
# Aynısı, sürümünü güncel biçimde bildiremeyecek kadar eski bir kitaplık için.
call-native-library-version-2 = bu NTgCalls 2 ya da daha eski bir sürüm, Lingram ise 3. sürümü gerektiriyor
