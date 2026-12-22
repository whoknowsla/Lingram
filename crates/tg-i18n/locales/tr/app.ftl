# Ana pencere: gezinme menüsü, sekmeler ve bağlantı durumu, sohbet listesi ve
# işlemleri, iletme, Ekle menüsü ve masaüstü bildirimleri.

## Gezinme menüsü

app-menu-chats = Sohbetler
app-menu-archived-chats = Arşivlenmiş sohbetler
app-menu-saved-messages = Kayıtlı Mesajlar
app-menu-new-group = Yeni grup
app-menu-new-channel = Yeni kanal
app-menu-read-all = Tümünü okundu say
app-read-all-heading = Tüm sohbetler okundu sayılsın mı?
app-read-all-archive-heading = Arşivlenmiş tüm sohbetler okundu sayılsın mı?
app-read-all-body = Ekrandaki listedeki sohbetlerin tüm okunmamış mesajları ve okunmadı olarak işaretlenmiş tüm sohbetler okundu sayılır. Bu işlem geri alınamaz.
app-read-all-confirm = Okundu say
app-read-all-done = Tüm sohbetler okundu sayıldı
app-read-all-failed = Sohbetler okundu sayılamadı: { $error }
app-menu-premium = Telegram Premium
app-menu-accounts = Hesaplar
app-menu-add-account = Hesap ekle
app-navigation-menu = Gezinme menüsü
app-navigation-menu-tooltip = Menü
app-navigation-menu-description = Kayıtlı Mesajlar, grup ya da kanal oluşturma, hesap değiştirme ve hesap ekleme gibi gezinme seçeneklerini açar

## Sekmeler, sayfalar ve pencereler

app-tab-chats = Sohbetler
app-tab-contacts = Kişiler
app-tab-settings = Ayarlar
app-sidebar = Sohbetler
app-conversation = Sohbet
app-topics = Konular
app-cancel-new-account = Bu hesabı eklemekten vazgeç

## Duyurular

app-opening-saved-messages = Kayıtlı Mesajlar açılıyor
app-saved-messages-failed = Kayıtlı Mesajlar açılamadı: { $error }
app-chat-list = Sohbet listesi
app-search-cleared = Arama temizlendi
app-split-view-on = Bölünmüş görünüm açık: sohbetler kendi pencerelerinde açılır
app-split-view-off = Bölünmüş görünüm kapalı: sohbetler sohbet listesinin yanında açılır
app-signed-in = Giriş yapıldı, sohbet listesi

## Bağlantı durumu satırı

app-connection-waiting = Ağ bekleniyor…
app-connection-connecting = Bağlanıyor…
app-connection-updating = Güncelleniyor…
app-connection-ready = Bağlandı

## Hesaplar

# Bu ve accounts-not-closed, "Veritabanı kenara alınamadı: …" cümlesini
# (chats-database-set-aside-failed) tamamlar.
accounts-gone = hesap artık yok
accounts-not-closed = TDLib kapandığını doğrulamadı
# Bu ve accounts-gone, sonraki ikisi gibi "Telefon numarasına dönülemedi: …"
# cümlesini (auth-restart-failed) de tamamlar.
accounts-busy = bu hesap zaten kapatılıyor
accounts-sign-in-moved-on = giriş QR kodu adımını zaten geçti
accounts-list-not-saved = hesap listesi kaydedilemedi ({ $error })
# Aşağıdaki "Hesap eklenemedi: …" cümlesini tamamlar.
accounts-numbers-used-up = tüm hesap numaraları kullanıldı
# Hesap eklenemedi; $reason nedenini söyler. Hiçbir şey eklenmedi.
accounts-not-added = Hesap eklenemedi: { $reason }. Hiçbir şey değiştirilmedi

## Sohbet listesi

chat-list-label = Sohbet listesi
chat-list-archived-label = Arşivlenmiş sohbetler
chat-list-keys = Yukarı ve Aşağı oklar sohbetler arasında gezinir, Enter odaktaki sohbeti açar, Menü tuşu veya Shift F10 sohbet işlemlerini açar, Tab listeden çıkar
chat-list-empty = Sohbet yok
chat-list-archived-empty = Arşivlenmiş sohbet yok
chat-list-actions = { $title } için işlemler
chat-list-archived = Sohbet arşivlendi
chat-list-unarchived = Sohbet arşivden çıkarıldı
chat-list-move-failed = Sohbet taşınamadı: { $error }
chat-list-pinned = Sohbet sabitlendi
chat-list-unpinned = Sohbetin sabitlemesi kaldırıldı
chat-list-pin-failed = Sohbet sabitlenemedi: { $error }
chat-list-unpin-failed = Sohbetin sabitlemesi kaldırılamadı: { $error }
chat-list-muted = Sohbet sessize alındı
chat-list-unmuted = Sohbetin sesi açıldı
chat-list-mute-failed = Bildirimler değiştirilemedi: { $error }
chat-list-marked-read = Sohbet okundu olarak işaretlendi
chat-list-marked-unread = Sohbet okunmadı olarak işaretlendi
chat-list-read-failed = Okunma durumu değiştirilemedi: { $error }
chat-list-block-failed = Engellenemedi: { $error }
chat-list-unblock-failed = Engel kaldırılamadı: { $error }

## Sohbet listesinden gizli sohbet başlatmak

chat-list-secret-heading = { $title } ile gizli sohbet başlatılsın mı?
chat-list-secret-body = Gizli sohbetler uçtan uca şifrelidir ve yalnızca katılan iki cihazda bulunur. Bu, mevcut sohbetten ayrı yeni bir sohbet açar; sohbet, karşı tarafın cihazı çevrimiçi olana kadar boş kalır.
chat-list-secret-start = Başlat
chat-list-secret-created = { $title } ile gizli sohbet oluşturuldu, karşı tarafın cihazı bekleniyor
chat-list-secret-created-unopened = { $title } ile gizli sohbet oluşturuldu ancak açılamadı: { $error }
chat-list-secret-failed = Gizli sohbet başlatılamadı: { $error }

## Sohbeti silmek

chat-list-delete-heading = { $title } sohbeti silinsin mi?
chat-list-delete-leaves = Böylece gruptan ya da kanaldan da ayrılırsınız. Bu işlem geri alınamaz.
chat-list-delete-history = Sohbet geçmişi sohbet listenizden kaldırılır. Bu işlem geri alınamaz.
chat-list-delete-revoke = { $title } için de sil
chat-list-delete-revoke-description = Sohbeti yalnızca sizin cihazınızdan değil, karşı tarafın cihazından da kaldırır
chat-list-delete-confirm = Sohbeti sil
chat-list-deleted-both = Sohbet ikiniz için de silindi
chat-list-deleted = Sohbet silindi
chat-list-delete-failed = Sohbet silinemedi: { $error }

## Sohbet listesinde birden fazla sohbet seçmek

chat-list-selected = Seçildi, { $count } sohbet seçili
chat-list-deselected = Seçim kaldırıldı, { $count } sohbet seçili
chat-list-selection-cleared = Seçim temizlendi
chat-list-chat-gone = sohbet artık listede değil
chat-list-selection-actions = Seçili { $count } sohbet için işlemler
chat-list-selection-empty = Seçili sohbet yok. Boşluk tuşu odaktaki sohbeti işaretler.
chat-list-delete-many-heading = { $count } sohbet silinsin mi?
chat-list-delete-many-body = Tek kişiyle olan sohbetler yalnızca sizin için, gizli sohbetler ise iki cihazda da silinir. Aralarındaki gruplardan ve kanallardan çıkılır. Bu işlem geri alınamaz.
chat-list-clear-many-heading = { $count } sohbetin geçmişi temizlensin mi?
chat-list-clear-many-body = Mesajları yalnızca sizin için, gizli sohbetlerde ise iki cihazda da silinir; sohbetler listenizde kalır. Bu işlem geri alınamaz.
chat-list-clear-many-confirm = Geçmişi temizle

## Mesaj iletmek

forward-title = { $count } mesajı ilet
forward-search-placeholder = Sohbet ya da @kullanıcıadı ara
forward-search-label = Şuraya ilet
forward-search-description = Bir ad yazın, ardından Aşağı tuşuna basın. Enter odaktaki sohbete, Boşluk ile sohbetler işaretlendiyse işaretli tüm sohbetlere iletir.
forward-search-description-single = Bir ad yazın, ardından Aşağı tuşuna basıp Enter ile bir sohbet seçin.
forward-results = Sohbetler
forward-without-author = Gönderenin adını göstermeden ilet
forward-remove-captions = Açıklamaları kaldır
forward-to-chosen = { $chats } sohbete ilet
forward-chat-ticked = Seçildi, { $chats } sohbet seçili
forward-chat-unticked = Seçim kaldırıldı, { $chats } sohbet seçili
forward-done-many = { $count } mesaj { $chats } sohbete iletildi
forward-done-some = { $chats } sohbetten { $done } tanesine iletildi.
forward-failed-chats = İletilemeyen sohbetler: { $names }.
forward-unnamed-chat = adsız bir sohbet
forward-done = { $count } mesaj şuraya iletildi: { $title }
forward-done-unnamed = { $count } mesaj sohbete iletildi
forward-failed = İletilemedi: { $error }
forward-partial = { $count } mesajdan yalnızca { $sent } tanesi iletildi; geri kalanı iletilemedi
forward-none = { $count ->
    [one] Mesaj iletilemedi
   *[other] { $count } mesajın hiçbiri iletilemedi
}

## Fotoğraf ya da dosya eklemek

attach-menu = Ekle
attach-choose-photo = Göndermek için bir fotoğraf seçin
attach-choose-file = Göndermek için bir dosya seçin
attach-choose = Seç
attach-images-filter = Görseller
attach-photo-not-chosen = Fotoğraf seçilemedi: { $error }
attach-file-not-chosen = Dosya seçilemedi: { $error }
attach-no-local-file = Bu konumda bu uygulamanın yükleyebileceği yerel bir dosya yok
attach-path-not-unicode = adı ya da bulunduğu klasörün adı geçerli bir Unicode metni değil, Telegram ise bunu gerektiriyor
attach-send-photo = Fotoğraf gönder
attach-send-file = Dosya gönder
attach-send = Gönder
attach-caption = Açıklama (isteğe bağlı)
attach-as-file = Dosya olarak gönder
attach-as-file-subtitle = Sıkıştırmak yerine özgün kaliteyi korur
attach-caption-too-long = Açıklama çok uzun
attach-photo-not-sent = Fotoğraf gönderilemedi: { $error }
attach-file-not-sent = Dosya gönderilemedi: { $error }

## Anket oluşturmak

attach-poll-heading = Anket oluştur
attach-poll-question = Soru
attach-poll-answers = Seçenekler
attach-poll-answer = Seçenek { $number }
attach-poll-anonymous = Anonim
attach-poll-anonymous-subtitle = Kimin neye oy verdiğini kimse görmez
attach-poll-multiple = Çoklu seçim
attach-poll-multiple-subtitle = Herkes birden fazla seçenek seçebilir
attach-poll-sending = Anket gönderiliyor
attach-poll-not-sent = Anket gönderilemedi: { $error }

## Masaüstü bildirimleri

notifications-call-title = Telegram araması
notifications-call-body = Gelen arama
notifications-secret-message = Yeni bir gizli mesajınız var
notifications-new-message = Yeni bir mesajınız var
notifications-sender-body = { $name }: { $text }

## Komut satırı

cli-usage = Kullanım: { $program } [seçenek]
cli-about = Lingram, klavye ve Orca ekran okuyucusu için yapılmış bir Telegram istemcisidir. Penceresini açmak için seçeneksiz başlatın.
cli-option-version = Sürümü yazdırır ve çıkar.
cli-option-help = Bu yardımı yazdırır ve çıkar.
cli-guide = Kullanıcı Kılavuzu: { $url }
