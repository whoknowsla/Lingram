# Grup ya da kanal yönetimi: oluşturma, düzenleme, üyeler ve yetkileri,
# son işlemler kaydı (tg-gtk).

## Grup ya da kanal oluşturma.

chat-create-status-group-name = Bir grup adı girin.
chat-create-status-channel-name = Bir kanal adı girin.
chat-create-status-name-too-long = Ad en fazla { $max } karakter olabilir.
chat-create-status-group-ready = Grup oluşturulmaya hazır.
chat-create-status-channel-ready = Kanal oluşturulmaya hazır.
chat-create-description = Açıklama
chat-create-description-help = İsteğe bağlı. Sohbetin bilgilerini açan herkese gösterilir.
chat-create-auto-delete = Mesajları otomatik sil
chat-create-auto-delete-help = Mesajlar, gönderildikten bu kadar süre sonra herkes için silinir.
chat-create-choose-members = Üye seç…
chat-create-members-chosen = { $count ->
    [0] Üyeler: kimse seçilmedi
   *[other] Üyeler: { $count } kişi seçildi
}
chat-create-members-help = Kişilerinizin ve konuştuğunuz diğer kişilerin listesini açar. Grup, içinde kimse olmadan da oluşturulabilir.
chat-create-with-topics = Konularla
chat-create-with-topics-help = Grubun mesajlarını bir forum gibi konulara ayırır. Seçtiğiniz üyeler grup oluşturulduktan sonra eklenir.
chat-create-creating = Oluşturuluyor…
chat-create-user-fallback = Kullanıcı { $id }
chat-create-description-failed = Açıklama ayarlanamadı: { $error }
chat-create-failed = Sohbet oluşturulamadı: { $error }
chat-create-contacts-failed = Kişileriniz yüklenemedi: { $error }. Konuştuğunuz kişiler yine de listeleniyor.
chat-create-choose-members-title = Üye seç
chat-create-people = Kişiler
chat-create-people-help = Boşluk bir kişiyi ekler ya da çıkarır.
chat-create-nobody = Henüz eklenecek kimse yok. Grup boş olarak oluşturulabilir; kişileri onlarla konuştuktan sonra ekleyebilirsiniz.

## Grup ya da kanal düzenleme.

chat-edit-window-title = Sohbeti düzenle
chat-edit-loading = Sohbet ayarları yükleniyor…
chat-edit-load-failed = Sohbet ayarları yüklenemedi: { $error }
chat-edit-loaded = Sohbet ayarları yüklendi
chat-edit-description = Açıklama
chat-edit-description-help = Sohbetin bilgilerini açan herkese gösterilir.
chat-edit-no-description = Açıklama yok
chat-edit-history = Yeni üyeler için sohbet geçmişi
chat-edit-history-help = Sonradan katılanların daha önce yazılanları okuyup okuyamayacağı.
chat-edit-topics = Konular
chat-edit-topics-help = Mesajlar tek bir sohbet yerine konulara ayrılır. Grup açıldığında konu listesi gösterilir.
chat-edit-slow-mode = Yavaş mod
chat-edit-slow-mode-help = Bir üyenin iki mesaj arasında ne kadar beklemesi gerektiği. Yöneticiler bundan etkilenmez.
chat-edit-anti-spam = Agresif spam koruması
chat-edit-anti-spam-help = Telegram'ın spam olduğundan şüphelenilen daha fazla mesajı kendiliğinden silmesini sağlar. Bazen sıradan mesajları da siler; bunları Son işlemler bölümünden Telegram'a bildirebilirsiniz.
chat-edit-sign-messages = Mesajları imzala
chat-edit-sign-messages-help = Her mesaja, onu paylaşan yöneticinin adını ekler.
chat-edit-show-author = Yazarın profilini göster
chat-edit-show-author-help = Her imzayı yöneticinin profiline bağlar.
chat-edit-copy-invite = Davet bağlantısını kopyala
chat-edit-copy-invite-help = Birinin bu sohbete katılmasını sağlayan bağlantıyı kopyalar. Bağlantı yoksa bir tane oluşturulur.
chat-edit-channel-type = Kanal türü
chat-edit-group-type = Grup türü
chat-edit-public = Herkese açık
chat-edit-private = Özel
chat-edit-public-link = Herkese açık bağlantı
chat-edit-public-link-help = Harf, rakam ve alt çizgi; en az 5 karakter. Sohbete, t.me adresinin ardından bu bağlantı yazılarak ulaşılır.
chat-edit-protect = İçerik kaydetmeyi kısıtla
chat-edit-protect-help = Üyelerin burada paylaşılanları iletmesini, kaydetmesini ya da kopyalamasını engeller.
chat-edit-permissions = İzinler
chat-edit-permissions-help = Bu sohbetteki herkesin neler yapabileceğini açar.
chat-edit-member-permissions = Üye izinleri
chat-edit-member-permissions-help = Bu sohbetteki herkesin neler yapabileceği. Boşluk bir izni verir ya da kaldırır.
chat-edit-back-help = Sohbet ayarlarına döner. Esc de aynı işi yapar.
chat-edit-checking-link = Bağlantı kontrol ediliyor…
chat-edit-link-check-failed = Bağlantı kontrol edilemedi: { $error }
chat-edit-link-not-checked = Bağlantı henüz kontrol edilmedi.
chat-edit-name-empty = Bu sohbet için bir ad girin.
chat-edit-name-too-long = Ad en fazla { $max } karakter olabilir.
chat-edit-saving = Kaydediliyor…
chat-edit-saving-close-again = Kaydediliyor… Hemen çıkmak için yeniden kapatın; sonuç yine de duyurulacak
chat-edit-partial = { $count ->
    [0] Hiçbir değişiklik kaydedilemedi: { $error }
   *[other] { $count } değişiklik kaydedildi, ancak geri kalanı kaydedilemedi: { $error }
}
chat-edit-partial-stale = { chat-edit-partial }. Sohbetin güncel ayarları da yeniden okunamadı; Kaydet, yeniden denemeden önce onları tekrar okur
chat-edit-reread-failed = Sohbetin güncel ayarları okunamadı, bu yüzden hiçbir şey kaydedilmedi: { $error }
chat-edit-invite-failed = Davet bağlantısı oluşturulamadı: { $error }
chat-edit-no-invite = Bu sohbetin davet bağlantısı yok
chat-edit-invite-copied = Davet bağlantısı kopyalandı
chat-edit-channel-deleted = Kanal silindi
chat-edit-group-deleted = Grup silindi
chat-edit-delete-failed = Sohbet silinemedi: { $error }
chat-edit-upgrade = Süper gruba dönüştür…
chat-edit-upgrade-help = Bu temel grubu, herkese açık bağlantısı, konuları ve çok daha fazla üyesi olabilen bir süper gruba dönüştürür. Geri alınamaz.
chat-edit-upgrade-heading = Süper gruba dönüştürülsün mü?
chat-edit-upgrade-body = { $title } bir süper gruba dönüşür. Üyeleri ve mesajları kalır. Bir süper grubun herkese açık bağlantısı, yeni üyeler için geçmişi, yavaş modu, konuları ve çok daha fazla üyesi olabilir; tekrar temel gruba dönüştürülemez.
chat-edit-upgrade-confirm = Dönüştür
chat-edit-upgrade-done = Bu grup zaten bir süper grup
chat-edit-upgrade-unsaved = Grubu dönüştürmeden önce değişikliklerinizi kaydedin ya da iptal edin.
chat-edit-upgrading = Dönüştürülüyor…
chat-edit-upgraded = { $title } artık bir süper grup
chat-edit-upgrade-failed = Grup dönüştürülemedi: { $error }

## Son işlemler kaydı.

event-log-title = Son işlemler
event-log-heading = { $chat } sohbetindeki son işlemler
event-log-intro = Yöneticilerin son 48 saatte burada yaptıkları. Bunu yalnızca yöneticiler görebilir ve kayıt düzenlenemez.
event-log-search-placeholder = Kayıtta ara
event-log-filters-button = Filtreler…
event-log-list-help = Yukarı ve Aşağı oklar işlemleri en yeniden başlayarak okur. Menü tuşu ya da Shift F10, bir işlemle ilgili yapılabilecekleri sunar. Sondaki Daha eski işlemleri yükle satırı, daha önceki işlemleri getirir.
event-log-load-failed = Son işlemler yüklenemedi
event-log-load-failed-detail = Son işlemler yüklenemedi: { $error }
event-log-load-older = Daha eski işlemleri yükle
event-log-no-match = Bu filtreyle eşleşen işlem yok
event-log-empty = Son 48 saatte hiç işlem yok
event-log-count = { $count } işlem
event-log-count-filtered = { $count } işlem, filtrelenmiş
event-log-truncated = { $summary }. Liste daha fazlasını gösteremiyor
event-log-no-actions = Bu kayıt okunabilir, ancak üzerinde yapılabilecek bir şey yok
event-log-not-spam = Bu spam değildi
event-log-entry-actions = Bu kayıt için işlemler
event-log-member-failed = Üye okunamadı: { $error }
event-log-reported = Telegram'a bildirildi. Telegram bu mesajın neden silindiğini inceleyecek.
event-log-report-failed = Telegram'a bildirilemedi: { $error }
event-log-filter-title = Son işlemleri filtrele
event-log-filter-intro = Hiçbiri işaretli değilse her türden işlem gösterilir.
event-log-filter-kinds = İşlem türleri
event-log-filter-kinds-help = Boşluk bir türü listeye katar ya da listeden çıkarır
event-log-filter-admins = Yöneticiler
event-log-filter-admins-help = Boşluk bir yöneticiyi listeye katar ya da listeden çıkarır. Kimse işaretli değilse herkes gösterilir.
event-log-filter-clear = Tümünü göster
event-log-filter-apply = Uygula
event-log-user-fallback = Kullanıcı { $id }
event-log-filter-owner = { $name }, sahip

## Kaydın süzülebildiği işlem türleri.

event-log-kind-edits = Düzenlenen mesajlar
event-log-kind-deletions = Silinen mesajlar
event-log-kind-pins = Sabitlenen mesajlar
event-log-kind-joins = Yeni üyeler
event-log-kind-leaves = Ayrılan üyeler
event-log-kind-invites = Eklenen üyeler
event-log-kind-promotions = Yönetici değişiklikleri
event-log-kind-restrictions = Kısıtlamalar ve çıkarmalar
event-log-kind-tags = Etiket değişiklikleri
event-log-kind-info = Ad, açıklama ve fotoğraf
event-log-kind-settings = Ayarlar
event-log-kind-invite-links = Davet bağlantıları
event-log-kind-video-chats = Görüntülü sohbetler
event-log-kind-topics = Konular
event-log-kind-subscriptions = Abonelikler

## Bir üyenin yönetici yetkileri ve kısıtlamaları.

member-edit-rights-read-failed = { $name } adlı kişinin yetkileri okunamadı: { $error }
member-edit-admin-title = Yönetici yetkileri
member-edit-promote-title = Yöneticiliğe yükselt
member-edit-basic-group-note = Süper grup olmayan bir grupta yöneticiler tüm yetkilere zaten sahiptir; bu yüzden burada seçilecek bir şey yok.
member-edit-right-moot = Bu sohbetteki her üye bunu zaten yapabiliyor
member-edit-right-not-held = Bu hesapta bu yetki olmadığı için başkasına verilemez
member-edit-right-locked = Bu yöneticiyi başka biri atadı
member-edit-custom-title = Özel unvan
member-edit-custom-title-help = Mesajlarının yanında “yönetici” yerine gösterilir, en fazla { $max } karakter
member-edit-transfer-button = Sahipliği devret…
member-edit-dismiss = Yöneticilikten al
member-edit-promote = Yönetici yap
member-edit-saving = Kaydediliyor…
member-edit-rights-failed = { $name } adlı kişinin yetkileri değiştirilemedi: { $error }
member-edit-title-failed = { $name } adlı kişinin yetkileri değiştirildi, ancak özel unvanı değiştirilemedi: { $error }
member-edit-transfer-check-failed = Sahiplik devredilemedi: { $error }
member-edit-transfer-not-yet = Sahiplik henüz devredilemez
member-edit-transfer-heading = Sahiplik { $name } adlı kişiye devredilsin mi?
member-edit-transfer = Sahipliği devret
member-edit-password-title = Şifrenizle onaylayın
member-edit-password-explain = { $chat } sohbetinin sahipliğini { $name } adlı kişiye devretmek için iki adımlı doğrulama şifrenizi girin.
member-edit-password = Şifre
member-edit-transferring = Devrediliyor…
member-edit-now-owner = { $name } artık sohbetin sahibi
member-edit-transfer-failed = Sahiplik devredilemedi: { $error }
member-edit-restrictions-read-failed = { $name } adlı kişinin kısıtlamaları okunamadı: { $error }
member-edit-restrictions-title = Kısıtlamalar
member-edit-restrictions-intro = İşaretli bir kutu, bu üyenin hâlâ yapabileceği bir şeydir. İşareti kaldırmak o izni sohbetten değil, yalnızca bu üyeden alır.
member-edit-until = Bitiş
member-edit-restrict-failed = { $name } kısıtlanamadı: { $error }
member-edit-remove-failed = { $name } çıkarılamadı: { $error }
member-edit-reinstated = { $name } yeniden katılabilir
member-edit-reinstate-failed = { $name } geri eklenemedi: { $error }
member-edit-changed-meanwhile = Liste güncel değildi, bu yüzden hiçbir şey değiştirilmedi. { $status }

## Sohbet bilgilerinin Üyeler sekmesi.

members-show = Göster
members-list-members = Üyeler
members-list-subscribers = Aboneler
members-list-help = Yukarı ve Aşağı oklar kişiler arasında gezinir, Enter kullanıcı adını kopyalar, Menü tuşu ya da Shift F10 o kişiyle ilgili yapılabilecekleri açar, sondaki Daha fazla yükle satırı sonraki sayfayı getirir
members-add-members = Üye ekle…
members-add-subscribers = Abone ekle…
members-add-members-not-allowed = Bu gruba artık üye ekleyemezsiniz
members-add-subscribers-not-allowed = Bu kanala artık abone ekleyemezsiniz
members-username-copied = Kullanıcı adı kopyalandı
members-load-failed = Bu liste yüklenemedi
members-load-failed-detail = Bu liste yüklenemedi: { $error }
members-load-more = Daha fazla yükle
members-summary-administrators = { $count ->
    [0] Yönetici yok
   *[other] { $count } yönetici
}
members-summary-restricted = { $count ->
    [0] Kısıtlanan kimse yok
   *[other] Kısıtlanan { $count } kişi
}
members-summary-removed = { $count ->
    [0] Çıkarılan kimse yok
   *[other] Çıkarılan { $count } kişi
}
members-list-truncated = { $summary }. Liste daha fazlasını gösteremiyor
members-row-titled = unvan: { $tag }
members-row-copy-hint = kullanıcı adını kopyalamak için Enter'a basın
members-nothing-to-do = Buradan { $name } için yapılabilecek bir şey yok
members-menu-title = { $name } için işlemler
members-open-chat-failed = { $name } ile sohbet açılamadı: { $error }
members-user-fallback = Kullanıcı { $id }

## Katılma istekleri

join-requests-title = Katılma istekleri
join-requests-heading = { $chat } için katılma isteyen kişiler
join-requests-list = Katılma istekleri
join-requests-list-help = Yukarı ve Aşağı istekleri okur. Enter ya da Menü tuşu Onayla, Reddet ve kişileri yasaklayabiliyorsanız Reddet ve yasakla seçeneklerini sunar.
join-requests-load-failed = Katılma istekleri yüklenemedi: { $error }
join-requests-load-more = Daha fazla istek yükle
join-requests-approve-all = Tümünü onayla…
join-requests-decline-all = Tümünü reddet…
join-requests-busy = Son isteğe hâlâ yanıt veriliyor
join-requests-menu-title = { $name } kişisinin isteği
join-requests-approve = Onayla
join-requests-decline = Reddet
join-requests-decline-ban = Reddet ve yasakla
join-requests-approved = { $name } içeri alındı
join-requests-declined = { $name } kişisinin isteği reddedildi
join-requests-declined-banned = { $name } kişisinin isteği reddedildi ve kişi yasaklandı
join-requests-declined-not-banned = { $name } kişisinin isteği reddedildi, ancak kişi yasaklanamadı ve yeniden isteyebilir: { $error }
join-requests-answer-failed = { $name } kişisinin isteği yanıtlanamadı: { $error }
join-requests-approve-all-heading = { $count ->
    [one] İstek onaylansın mı?
   *[other] { $count } isteğin tümü onaylansın mı?
}
join-requests-approve-all-body = Katılmayı bekleyen herkes içeri alınır.
join-requests-approve-all-confirm = Tümünü onayla
join-requests-decline-all-heading = { $count ->
    [one] İstek reddedilsin mi?
   *[other] { $count } isteğin tümü reddedilsin mi?
}
join-requests-decline-all-body = Katılmayı bekleyen herkes geri çevrilir. Yeniden isteyebilirler.
join-requests-decline-all-confirm = Tümünü reddet
join-requests-all-approved = Tüm istekler onaylandı
join-requests-all-declined = Tüm istekler reddedildi
join-requests-all-failed = İstekler yanıtlanamadı: { $error }
