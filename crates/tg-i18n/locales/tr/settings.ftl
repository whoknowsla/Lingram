# Ayarlar sekmesi: kategori listesi, her kategorinin sayfası ve bu
# sayfaların açtığı düzenleyiciler. Dil kategorisi language.ftl dosyasındadır.

## Sekme ve kategori listesi.
##
## Bu dosyadaki liste açıklamalarında adı geçen tuşlar (Yukarı ve Aşağı oklar,
## Enter, Esc, Tab) listelerin kendi tuşlarıdır ve hiçbir klavye kısayoluna
## verilemez (Ayarlar > Klavye kısayolları bunları reddeder); bu yüzden
## metnin parçasıdırlar. Kullanıcının değiştirebileceği bir tuş hiçbir
## zaman cümleye yazılmaz, $chord olarak gelir (shortcuts.ftl).

settings-title = Ayarlar
settings-categories-label = Ayar kategorileri
settings-categories-description = Yukarı ve Aşağı oklar kategoriler arasında gezinir, Enter birini açar, Esc geri döner
# Kategori listesinin bir satırı, ekran okuyucunun okuduğu biçimiyle:
# kategorinin adı, ardından altındaki satır.
settings-category-row = { $title }. { $subtitle }
settings-category-row-description = Enter bu kategoriyi açar
# Cihaz seçicinin ilk seçeneği: masaüstü hangi cihazı kullanıyorsa o.
settings-device-system-default = Sistem varsayılanı
# Gösterilecek adı olmayan bir kişi ya da sohbet; $id onun numarasıdır.
settings-user-fallback-name = Kullanıcı { $id }
settings-chat-fallback-name = Sohbet { $id }
# Hatırlanan ama şu anda takılı olmayan bir cihaz: mikrofon, hoparlör, kamera.
settings-device-not-connected = { $device }, bağlı değil
# Telegram'dan okunamayan bir değerin ya da listenin altındaki satır;
# $error TDLib'in bildirdiği nedendir.
settings-read-failed = Okunamadı: { $error }
settings-read-back-failed = Sunucudaki güncel değer de okunamadı, bu yüzden gösterilen değer geçerli olmayabilir: { $error }

## Hesap.

settings-account-title = Hesap
settings-account-subtitle = Adınız, kullanıcı adınız, biyografiniz ve telefon numaranız
settings-account-first-name = Ad
settings-account-last-name = Soyad
settings-account-username = Kullanıcı adı
settings-account-bio = Biyografi
settings-account-phone = Telefon numarası
settings-account-name-updated = Ad güncellendi
settings-account-username-updated = Kullanıcı adı güncellendi
settings-account-bio-updated = Biyografi güncellendi
# Bu ziyaretteki profil okuması tamamlanmadan ad uygulanmak istendiğinde
# söylenir: henüz okunmamış yarısı boş gönderilmiş olurdu.
settings-account-name-not-read = Ad değiştirilmedi: profiliniz henüz Telegram'dan okunmadı
settings-account-username-not-read = Kullanıcı adı değiştirilmedi: profiliniz henüz Telegram'dan okunmadı
settings-account-bio-not-read = Biyografi değiştirilmedi: profiliniz henüz Telegram'dan okunmadı
# $error TDLib'in bildirdiği nedendir.
settings-account-profile-unreadable = Profiliniz okunamadı: { $error }
# Satırın başlığı, düğmesi ve onu onaylayan düğme.
settings-account-log-out = Çıkış yap
settings-account-log-out-subtitle = Bu oturumu sonlandırır ve yerel veritabanını siler
settings-account-log-out-heading = Çıkış yapılsın mı?
settings-account-log-out-body = Yeniden giriş yaparken giriş kodu tekrar istenecek.

## Bildirimler ve sesler.

settings-notifications-title = Bildirimler ve sesler
settings-notifications-subtitle = Sohbet türüne göre bildirimler, gönderme ve alma sesleri
# $scope bir sohbet türüdür: "Özel sohbetler", "Gruplar", "Kanallar".
settings-notifications-enabled = { $scope }, bildirimler
settings-notifications-preview = { $scope }, mesaj önizlemesi
settings-notifications-preview-subtitle = Kimin yazdığını ve ne yazdığını göster
settings-notifications-pinned = { $scope }, sabitlenmiş mesajlar
settings-notifications-updated = Bildirimler güncellendi
settings-notifications-sound-cues = Uyarı sesleri
settings-notifications-sound-cues-subtitle = Bir mesaj gönderildiğinde ya da alındığında ses çal

## Gizlilik ve güvenlik.

settings-privacy-title = Gizlilik ve güvenlik
settings-privacy-subtitle = Sizi kimlerin görebileceği ve ulaşabileceği, engellenen kullanıcılar, iki adımlı doğrulama, kişiler
settings-privacy-updated = Gizlilik güncellendi
settings-privacy-section-privacy = Gizlilik
settings-privacy-section-privacy-description = Hakkınızda neyi kimlerin görebileceği ve size kimlerin ulaşabileceği. Enter bir ayarı açar.
settings-privacy-section-security = Güvenlik
settings-privacy-section-contacts = Kişiler
settings-privacy-opens-page = Enter bu ayarı açar
settings-privacy-exceptions = İstisnalar
settings-privacy-exceptions-description = Yukarıdaki seçim ne olursa olsun onun geçerli olmadığı kişiler
settings-privacy-always-allow = Her zaman izin ver
settings-privacy-never-allow = Hiçbir zaman izin verme
settings-privacy-people = { $count ->
    [0] Hiç kimse
   *[other] { $count } kişi
}
settings-privacy-people-and-other = { $people }, artı başka bir Telegram uygulamasında ayarlanmış kurallar
settings-privacy-always-allow-title = { $setting }, her zaman izin ver
settings-privacy-never-allow-title = { $setting }, hiçbir zaman izin verme
settings-privacy-choose = Seç…
settings-privacy-setting-unreadable = Bu ayar okunamadı, bu yüzden istisnalar olduğu gibi bırakıldı
settings-privacy-contacts-unreadable = Kişileriniz okunamadı, bu yüzden istisnalar olduğu gibi bırakıldı
settings-privacy-exceptions-updated = İstisnalar güncellendi
settings-privacy-exceptions-updated-off-never = İstisnalar güncellendi. { $count } kişi Hiçbir zaman izin verme listesinden çıkarıldı
settings-privacy-exceptions-updated-off-always = İstisnalar güncellendi. { $count } kişi Her zaman izin ver listesinden çıkarıldı
settings-privacy-storage = Bu cihazda saklanan mesajlar
settings-privacy-checking = Kontrol ediliyor…
settings-privacy-change = Değiştir…
settings-privacy-blocked = Engellenen kullanıcılar
settings-privacy-blocked-count = { $count ->
    [0] Engellenen kimse yok
   *[other] { $count } kullanıcı
}
settings-privacy-blocked-row = Engellendi
settings-privacy-unblock = Engeli kaldır
settings-privacy-unblocked = Engel kaldırıldı
settings-privacy-suggest = Sık yazışılan kişileri öner
settings-privacy-suggest-subtitle = Ararken en çok yazıştığınız kişileri en üste koyar
settings-privacy-suggest-question = Sık yazışılan kişiler önerilmesin mi?
settings-privacy-suggest-body = Telegram en çok yazıştığınız kişiler hakkında öğrendiklerini siler.
settings-privacy-suggest-turn-off = Kapat
settings-privacy-suggest-on = Sık yazışılan kişiler önerilecek
settings-privacy-suggest-off = Sık yazışılan kişiler artık önerilmeyecek
settings-privacy-synced = Eşitlenen kişiler
settings-privacy-synced-count = { $count ->
    [0] Rehberlerden aktarılan numara yok
   *[other] Rehberlerden aktarılan { $count } numara
}
settings-privacy-synced-delete = Sil…
settings-privacy-synced-question = Eşitlenen kişiler silinsin mi?
settings-privacy-synced-body = Telegram, cihazlarınızın rehberlerden aktardığı numaraları unutur. Kişileriniz olduğu gibi kalır.
settings-privacy-synced-confirm = Sil
settings-privacy-synced-deleted = Eşitlenen kişiler silindi

## İki adımlı doğrulama.

settings-two-step-title = İki adımlı doğrulama
settings-two-step-explain-change = Şifrenizi değiştirmek ya da kaldırmak için mevcut şifrenizi girin. İki adımlı doğrulamayı kapatmak için yeni şifreyi boş bırakın.
settings-two-step-explain-new = Yeni bir cihazda giriş yaparken giriş kodunun yanı sıra bir şifre de sorulur.
settings-two-step-current = Mevcut şifre
settings-two-step-new = Yeni şifre
settings-two-step-repeat = Yeni şifreyi tekrarlayın
settings-two-step-hint = İpucu
settings-two-step-email-optional = Kurtarma e-posta adresi, isteğe bağlı
settings-two-step-mismatch = Girdiğiniz iki yeni şifre aynı değil
settings-two-step-turned-off = İki adımlı doğrulama kapatıldı
settings-two-step-updated = İki adımlı doğrulama güncellendi
settings-two-step-email-needs-password = Kurtarma e-postası için bir şifre gerekir. İki adımlı doğrulamayı kapatmak için e-postayı boş bırakın
settings-two-step-code-explain = Telegram { $pattern } adresine bir kod gönderdi. Henüz hiçbir şey değişmedi: yeni ayarlar kodu buraya girdiğinizde uygulanır. Bu pencereyi kapatırsanız değişiklik beklemeye devam eder ve kodu daha sonra buradan girebilirsiniz.
settings-two-step-code = E-postadaki kod
settings-two-step-code-empty = E-postadaki kodu girin
settings-two-step-code-wrong = Bu kod kabul edilmedi. E-postayı kontrol edin ya da kodu yeniden gönderin
settings-two-step-confirm = Onayla
settings-two-step-code-resend = Kodu yeniden gönder
settings-two-step-code-resent = { $pattern } adresine yeni bir kod gönderildi
settings-two-step-discard = Değişikliği iptal et
settings-two-step-discarded = Değişiklik iptal edildi. Önceki iki adımlı doğrulama ayarlarınız geçerli
settings-two-step-discard-failed = Değişiklik hâlâ kodunu bekliyor; iptal etme işlemi gerçekleşmedi
settings-two-step-not-applied = Hiçbir şey değişmedi: onay süresi doldu ya da başka bir cihazda iptal edildi
# Hangi formun açılacağı bir şifrenin ayarlı olup olmadığına bağlıdır;
# $error TDLib'in bildirdiği nedendir.
settings-two-step-unreadable = Şifre ayarlı olup olmadığı okunamadı, bu yüzden hiçbir şey açılmadı: { $error }

## Kişi ya da sohbet seçmek.

settings-pick-nothing = Seçilecek bir şey yok
# Uzun bir sohbet ya da kişi listesinin son satırı; $count henüz
# gösterilmeyenlerin sayısıdır.
settings-pick-more = { $count } tane daha göster

## Veri ve depolama.

settings-data-title = Veri ve depolama
settings-data-subtitle = Önbellek, ağ kullanımı, otomatik indirme, klasörler, çıkartmalar
settings-data-storage = Kullanılan depolama alanı
settings-data-clear-cache = Önbelleği temizle
settings-data-cache-cleared = Önbellek temizlendi
# $files_size ve $database_size boyutlardır ("12,5 MB"); $count dosya sayısıdır.
settings-data-storage-summary = { $count } dosyada toplam { $files_size }, veritabanı { $database_size }
settings-data-network = Kullanılan ağ verisi
settings-data-reset-statistics = İstatistikleri sıfırla
settings-data-statistics-reset = İstatistikler sıfırlandı
# $received ve $sent boyutlardır ("12,5 MB").
settings-data-network-summary = { $received } alındı, { $sent } gönderildi
settings-data-auto-download-wifi = Otomatik indirme: Wi-Fi
settings-data-auto-download-mobile = Otomatik indirme: mobil veri
settings-data-auto-download-other = Otomatik indirme: diğer bağlantılar
settings-data-auto-download-subtitle = Fotoğrafları ve küçük dosyaları sormadan indir
settings-data-auto-download-updated = Otomatik indirme güncellendi
# $error TDLib'in bildirdiği nedendir.
settings-data-auto-download-failed = Otomatik indirme değiştirilmedi: { $error }
settings-data-auto-delete = Yeni mesajlar için otomatik silme
settings-data-auto-delete-subtitle = Bundan sonra başlattığınız sohbetlere uygulanır
settings-data-auto-delete-updated = Otomatik silme güncellendi
settings-data-folders = Sohbet klasörleri
settings-data-new-folder = Yeni klasör…
settings-data-folder-count = { $count } klasör
settings-data-no-folders = Klasör yok
# Bir klasörün adının altındaki satır.
settings-data-folder = Klasör
# $title klasörün adıdır.
settings-data-delete-folder-heading = “{ $title }” klasörü silinsin mi?
settings-data-delete-folder-body = İçindeki sohbetler silinmez.
settings-data-folder-deleted = Klasör silindi
settings-data-sticker-sets = Çıkartma paketleri
settings-data-sticker-set-count = { $count } paket yüklü
settings-data-sticker-count = { $count } çıkartma
settings-data-sticker-set-removed = Çıkartma paketi kaldırıldı
settings-data-no-sticker-sets = Yüklü çıkartma paketi yok

## Yeni sohbet klasörü.

settings-folder-new-title = Yeni klasör
settings-folder-name = Klasör adı
settings-folder-choose-chats = Sohbetleri seç
settings-folder-name-required = Klasör adı gerekli
settings-folder-chats-title = Bu klasördeki sohbetler
settings-folder-needs-chat = Bir klasörde en az bir sohbet olmalı
settings-folder-created = Klasör oluşturuldu

## Ses.

settings-audio-title = Ses
settings-audio-subtitle = Her yerde kullanılan mikrofon ve hoparlör: aramalar, sesli mesajlar, medya oynatma ve sesler
settings-audio-microphone = Mikrofon
settings-audio-microphone-subtitle = Sesli mesajlarda ve aramalarda sesinizi alır
settings-audio-microphone-follows-system = Mikrofon sistem varsayılanını kullanıyor
# $device cihazın ses sisteminin verdiği adıdır.
settings-audio-microphone-set = Mikrofon { $device } olarak ayarlandı
settings-audio-speaker = Hoparlör
settings-audio-speaker-subtitle = Sesli mesajları, medyayı, uyarı seslerini ve aramaları çalar
settings-audio-speaker-follows-system = Hoparlör sistem varsayılanını kullanıyor
settings-audio-speaker-set = Hoparlör { $device } olarak ayarlandı

## Aramalar.

settings-calls-title = Aramalar
settings-calls-subtitle = Görüntülü aramalarda kullanılan kamera ve arama medya motoru
settings-calls-camera-description = Yeni görüntülü aramalarda kullanılan kamera
settings-calls-unavailable = Arama medyası kullanılamıyor
# $script motoru kuran betiğin yoludur; kullanıcı onu çalıştırmak için bu
# yolu yazar, bu yüzden hiç çevrilmez.
settings-calls-unavailable-subtitle = { $script } betiğini çalıştırın, ardından Lingram'ı yeniden başlatın
settings-calls-join-unmuted = Görüntülü sohbetlere mikrofon açık katıl
settings-calls-join-unmuted-subtitle = Kapalıyken sessiz katılırsınız ve sesinizi kendiniz açarsınız. Yöneticilerin yeni katılımcıları sessize aldığı bir sohbette her durumda sessiz kalırsınız.
settings-calls-engine = Arama medya motoru
settings-calls-engine-no-version = NTgCalls, sürüm bildirilmedi
settings-calls-camera = Kamera
settings-calls-camera-follows-system = Kamera sistem varsayılanını kullanıyor
# $device kameranın sistemin verdiği adıdır.
settings-calls-camera-set = Kamera { $device } olarak ayarlandı

## Cihazlar ve bağlantılar.

settings-devices-title = Cihazlar ve bağlantılar
settings-devices-subtitle = Giriş yapılmış cihazlar, bağlı web siteleri, proxy'ler
settings-devices-other = Diğer cihazlar
settings-devices-log-out-others = Diğer tüm cihazlardan çıkış yap
settings-devices-log-out-others-heading = Diğer tüm cihazlardan çıkış yapılsın mı?
settings-devices-log-out-others-body = Bu hesapla giriş yapılmış diğer tüm cihazlardan çıkış yapılacak.
# Onu onaylayan düğme ve tek bir cihazın yanındaki düğme.
settings-devices-log-out = Çıkış yap
settings-devices-others-logged-out = Diğer cihazlardan çıkış yapıldı
settings-devices-other-count = { $count ->
    [0] Başka hiçbir cihazda giriş yapılmamış
   *[other] { $count } başka cihaz
}
settings-devices-ttl = Kullanılmayan cihazlardan otomatik çıkış
settings-devices-ttl-subtitle = Bu süre boyunca kullanmadığınız cihazlardan çıkış yapılır
settings-devices-ttl-week = 1 hafta sonra
settings-devices-ttl-month = 1 ay sonra
settings-devices-ttl-three-months = 3 ay sonra
settings-devices-ttl-six-months = 6 ay sonra
# Başka bir cihazda ayarlanmış, yukarıdaki dördünden hiçbiri olmayan bir süre.
settings-devices-ttl-days = { $count } gün sonra
# Yeni süre kaydedildiğinde söylenir.
settings-devices-ttl-updated = Otomatik çıkış süresi güncellendi
settings-devices-ttl-unknown = Sunucu sürenin ne olduğunu bildirmedi, bu yüzden gösterilen süre geçerli olmayabilir
settings-devices-unknown-application = Bilinmeyen uygulama
settings-devices-device-logged-out = Cihazdan çıkış yapıldı
settings-devices-websites = Bağlı web siteleri
settings-devices-disconnect-all = Tümünün bağlantısını kes
settings-devices-disconnect-all-heading = Tüm web sitelerinin bağlantısı kesilsin mi?
settings-devices-disconnect-all-body = Telegram ile giriş yaptığınız tüm web sitelerinden çıkış yapılacak ve her birine yeniden giriş yapmanız gerekecek.
settings-devices-websites-disconnected = Tüm web sitelerinin bağlantısı kesildi
settings-devices-website-count = { $count } web sitesi
settings-devices-no-websites = Bağlı web sitesi yok
settings-devices-disconnect = Bağlantıyı kes
settings-devices-website-disconnected = Web sitesinin bağlantısı kesildi
settings-devices-proxies = Proxy'ler
settings-devices-add-proxy = Proxy ekle…
# $server ve $port proxy'nin adresidir.
settings-devices-proxy-using = Kullanılan: { $server }:{ $port }
# $count proxy ayarlı ve hiçbiri kullanılmıyor.
settings-devices-proxy-none-in-use = { $count } proxy ayarlı, hiçbiri kullanılmıyor
settings-devices-no-proxies = Ayarlı proxy yok
settings-devices-proxy-in-use-button = Kullanımda
settings-devices-proxy-use = Kullan
settings-devices-proxy-in-use = Proxy kullanımda
settings-devices-proxy-removed = Proxy kaldırıldı
settings-devices-remove-proxy-heading = { $server } proxy'si kaldırılsın mı?
settings-devices-remove-proxy-body = Adresi, portu ve giriş bilgileri silinir ve buradan geri getirilemez.
settings-devices-direct = Doğrudan bağlan
settings-devices-direct-subtitle = Hiçbir proxy kullanma
settings-devices-direct-button = Proxy kullanma
settings-devices-remove-all-proxies = Tüm proxy'leri kaldır
settings-devices-remove-all-proxies-subtitle = Kayıtlı her proxy'yi kaldırır ve Lingram doğrudan bağlanır
settings-devices-remove-all-proxies-button = Tümünü kaldır…
settings-devices-remove-all-proxies-heading = Tüm proxy'ler kaldırılsın mı?
settings-devices-remove-all-proxies-body = Kayıtlı her proxy, adresi ve oturum açma bilgileriyle birlikte kaldırılır ve Lingram Telegram'a doğrudan bağlanır. Bu geri alınamaz.
settings-devices-connecting-directly = Doğrudan bağlanılıyor

## Proxy eklemek.

settings-proxy-title = Proxy ekle
settings-proxy-server = Sunucu
settings-proxy-port = Port
settings-proxy-type = Tür
settings-proxy-username-optional = Kullanıcı adı, isteğe bağlı
settings-proxy-password-optional = Şifre, isteğe bağlı
settings-proxy-secret = MTProto gizli anahtarı
settings-proxy-add-and-use = Ekle ve kullan
settings-proxy-port-invalid = Port 1 ile 65535 arasında bir sayı olmalı
settings-proxy-server-required = Sunucu adresi gerekli
settings-proxy-secret-required = MTProto proxy'si için gizli anahtar gerekli
settings-proxy-added = Proxy eklendi ve kullanımda

## Görünüm.

settings-appearance-title = Görünüm
settings-appearance-subtitle = Tema, saat biçimi, mesaj yazı boyutu ve sohbetlerin nerede açılacağı
settings-appearance-theme = Tema
settings-appearance-theme-subtitle = Açık, koyu ya da masaüstü ne kullanıyorsa o
settings-appearance-time-format = Saat biçimi
settings-appearance-time-format-subtitle = Mesaj saatlerinin ve diğer saatlerin yazılış biçimi
settings-appearance-text-size = Mesaj yazı boyutu
settings-appearance-text-size-subtitle = Sohbete uygulanan bir çarpan
settings-appearance-split-view = Bölünmüş görünüm: sohbetler kendi pencerelerinde
settings-appearance-split-view-subtitle = Bir sohbet açıldığında yalnızca o sohbeti içeren ayrı bir pencere açılır; Tab bu pencerenin içinde kalır, Esc pencereyi kapatıp sohbet listesine döner

## Erişilebilirlik ve davranış.

settings-accessibility-title = Erişilebilirlik ve davranış
settings-accessibility-subtitle = Ne kadar seslendirileceği, hangi tuşun gönderdiği, sesli mesaj hızı, okundu bilgisi
settings-accessibility-announcements = Sesli duyurular
settings-accessibility-announcements-subtitle = Uygulamanın kendiliğinden ne kadar konuşacağı
# Düzey değiştiğinde söylenir; $level seçilen düzeydir.
settings-accessibility-announcements-changed = Duyurular: { $level }
settings-accessibility-enter-sends = Enter mesajı gönderir
settings-accessibility-enter-sends-subtitle = Kapalıyken Enter yeni satıra geçer, Ctrl+Enter gönderir
settings-accessibility-voice-speed = Sesli mesaj hızı
settings-accessibility-voice-speed-subtitle = Sesli mesajların oynatılmaya başladığı hız; Shift ile Sol ve Sağ oklar çalan mesajın hızını değiştirir
settings-accessibility-mark-read = Okurken mesajları okundu olarak işaretle
settings-accessibility-mark-read-subtitle = Kapalıyken mesajlar siz bir şey gönderene kadar okunmamış kalır

## Hakkında.

settings-about-title = Hakkında
# $version Lingram'ın sürüm numarasıdır.
settings-about-version = sürüm { $version }, Linux için klavye öncelikli Telegram
settings-about-settings-file = Ayarlar dosyası
settings-about-settings-file-none = Yok: bu tercihler kaydedilmiyor, yalnızca Lingram kapanana kadar geçerli

## Klavye kısayolları.

settings-shortcuts-title = Klavye kısayolları
settings-shortcuts-subtitle = Sohbetlerde arama, ekleme, mesaj işlemleri ve sesli ya da görüntülü aramalar için tuşları değiştirin
settings-shortcuts-categories-label = Kısayol kategorileri
settings-shortcuts-categories-description = Yukarı ve Aşağı oklar kategoriler arasında gezinir, Enter birini açar, Tab ile Tüm kısayolları sıfırla düğmesine geçilir
settings-shortcuts-reset-all = Tüm kısayolları sıfırla
settings-shortcuts-reset-all-description = Tüm klavye kısayollarını varsayılanlarına döndürür
# Tüm kısayolları sıfırla işlemini onaylayan düğme.
settings-shortcuts-reset = Sıfırla
# Bir kategorinin sayfası; $category onun adıdır: "Genel", "Aramalar".
settings-shortcuts-category-title = Kısayollar: { $category }
settings-shortcuts-list-description = Yukarı ve Aşağı oklar kısayollar arasında gezinir, Enter odaktaki kısayolu değiştirir, Esc geri döner
settings-shortcuts-row-description = Enter bu kısayolu değiştirir
# Bir komutun ekranda gösterilen satırı; $command komutun adı, $chord
# tuşları ya da "Kısayol yok".
settings-shortcuts-row = { $command }: { $chord }
# Düzenleyici penceresinin başlığı; $command komutun adıdır.
settings-shortcuts-editor-title = Kısayolu değiştir: { $command }
settings-shortcuts-current = Mevcut kısayol: { $chord }
settings-shortcuts-press = Yeni kısayola basın
settings-shortcuts-held = Yeni kısayol: { $chord }. Enter kaydeder.
settings-shortcuts-restore-default = Varsayılana döndür
