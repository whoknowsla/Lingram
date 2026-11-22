# Yönetim: yetkiler, kısıtlamalar, üye listeleri, sahiplik devri, son
# işlemler kaydı, silme penceresindeki yönetici işlemleri ve forum konuları.

## Yönetici yetkileri.

admin-right-change-channel-info = Kanal bilgilerini değiştir
admin-right-change-group-info = Grup bilgilerini değiştir
admin-right-post-messages = Mesaj gönder
admin-right-edit-messages = Başkalarının mesajlarını düzenle
admin-right-delete-messages = Başkalarının mesajlarını sil
admin-right-manage-direct-messages = Doğrudan mesajları yönet
admin-right-add-users-via-link = Bağlantıyla kullanıcı ekle
admin-right-add-users = Kullanıcı ekle
admin-right-pin-messages = Mesajları sabitle
admin-right-manage-tags = Etiketleri yönet
admin-right-manage-topics = Konuları yönet
admin-right-ban-users = Kullanıcıları yasakla
admin-right-add-administrators = Yeni yönetici ekle
admin-right-manage-video-chats = Görüntülü sohbetleri yönet
admin-right-post-stories = Hikâye paylaş
admin-right-edit-stories = Başkalarının hikâyelerini düzenle
admin-right-delete-stories = Başkalarının hikâyelerini sil
admin-right-remain-anonymous = Anonim kal

admin-rights-footer-editable = Bir yöneticiye yalnızca bu hesabın kendisinde olan yetkiler verilebilir.
admin-rights-footer-locked = Bu yöneticiyi başka biri atadığı için yetkileri buradan değiştirilemez.

## Kısıtlamanın ya da çıkarmanın süresi ("Bitiş" listesindeki seçenekler).

admin-duration-unchanged = Olduğu gibi bırak
admin-duration-hour = 1 saat
admin-duration-day = 1 gün
admin-duration-week = 1 hafta
admin-duration-month = 1 ay
admin-duration-forever = Süresiz

## Üye listeleri.

admin-filter-subscribers = Aboneler
admin-filter-members = Üyeler
admin-filter-administrators = Yöneticiler
admin-filter-restricted = Kısıtlananlar
admin-filter-removed = Çıkarılanlar

## Birini çıkarmak.

admin-remove-from-channel-heading = { $name } kanaldan çıkarılsın mı?
admin-remove-from-group-heading = { $name } gruptan çıkarılsın mı?
admin-remove-from-channel-body = { $name } kanaldan çıkarılacak ve kendi başına yeniden katılamayacak. Çıkarılanlar listesinden yeniden ekleyebilirsiniz.
admin-remove-from-group-body = { $name } gruptan çıkarılacak ve kendi başına yeniden katılamayacak. Çıkarılanlar listesinden yeniden ekleyebilirsiniz.

## Sunucu birinin durumunu değiştirdikten sonra söylenir.

admin-status-owner = { $name } artık sohbetin sahibi
admin-status-administrator = { $name } artık yönetici
admin-status-member = { $name } artık sıradan bir üye
admin-status-restricted = { $name } kısıtlandı
admin-status-removed = { $name } çıkarıldı

## Yavaş mod.

admin-slow-mode-seconds = { $count } saniye
admin-slow-mode-minutes = { $count } dakika
admin-slow-mode-hours = { $count } saat

## Sahiplik devri.

admin-transfer-needs-password = Bir sohbeti devretmek için bu hesapta iki adımlı doğrulamanın açık olması gerekir. Ayarlar'daki Gizlilik ve güvenlik bölümünden açıp yeniden deneyin.
admin-transfer-password-too-fresh = İki adımlı doğrulama çok kısa süre önce değiştirildi. Yeniden denemek için { $wait } bekleyin.
admin-transfer-session-too-fresh = Bu oturumda çok kısa süre önce giriş yapıldı. Yeniden denemek için { $wait } bekleyin.
admin-transfer-channel-body = { $name }, { $chat_title } kanalının sahibi olacak. Kanalın yöneticisi olarak kalacaksınız, ancak sahipliği geri alamayacaksınız ve kanalı yalnızca { $name } silebilecek. Bu işlem geri alınamaz.
admin-transfer-group-body = { $name }, { $chat_title } grubunun sahibi olacak. Grubun yöneticisi olarak kalacaksınız, ancak sahipliği geri alamayacaksınız ve grubu yalnızca { $name } silebilecek. Bu işlem geri alınamaz.

# "Yeniden denemek için … bekleyin" cümlesine girer.
admin-wait-moment = biraz
admin-wait-seconds = { $count } saniye
admin-wait-minutes = { $count } dakika
admin-wait-hours = { $count } saat
admin-wait-days = { $count } gün

## Son işlemler: kayıttaki her satır bir cümle.
##
## { $subject_known } "yes" ise { $subject } bir addır; "no" ise yalnızca
## "biri" sözcüğüdür ve cümle onun yerine kendi sözcüğünü kullanır.

admin-event-unknown-actor = Biri
admin-event-unknown-subject = biri

admin-event-message-edited = { $actor } bir mesajı düzenledi
admin-event-message-edited-preview = { $actor } bir mesajı düzenledi: { $preview }
admin-event-message-deleted = { $actor } bir mesajı sildi
admin-event-message-deleted-preview = { $actor } bir mesajı sildi: { $preview }
admin-event-message-pinned = { $actor } bir mesajı sabitledi
admin-event-message-pinned-preview = { $actor } bir mesajı sabitledi: { $preview }
admin-event-message-unpinned = { $actor } bir mesajın sabitlemesini kaldırdı
admin-event-message-unpinned-preview = { $actor } bir mesajın sabitlemesini kaldırdı: { $preview }
admin-event-poll-stopped = { $actor } bir anketi durdurdu
admin-event-poll-stopped-preview = { $actor } bir anketi durdurdu: { $preview }

admin-event-member-joined = { $actor } katıldı
admin-event-member-joined-by-link = { $actor } şu davet bağlantısıyla katıldı: { $link }
admin-event-member-joined-by-request = { $actor }, katılma isteğini { $subject } onaylayınca katıldı
admin-event-member-invited = { $subject_known ->
    [no] { $actor } birini ekledi
   *[yes] { $actor }, { $subject } adlı kişiyi ekledi
}
admin-event-member-left = { $actor } ayrıldı
admin-event-member-removed = { $subject_known ->
    [no] { $actor } bir üyeyi çıkardı
   *[yes] { $actor }, { $subject } adlı üyeyi çıkardı
}
admin-event-member-added-back = { $subject_known ->
    [no] { $actor } birini yeniden ekledi
   *[yes] { $actor }, { $subject } adlı kişiyi yeniden ekledi
}
admin-event-member-unbanned = { $subject_known ->
    [no] { $actor } birinin yasağını kaldırdı
   *[yes] { $actor }, { $subject } adlı kişinin yasağını kaldırdı
}
admin-event-member-restricted = { $subject_known ->
    [no] { $actor } bir üyeyi kısıtladı
   *[yes] { $actor }, { $subject } adlı üyeyi kısıtladı
}
admin-event-member-unrestricted = { $subject_known ->
    [no] { $actor } bir üyenin kısıtlamalarını kaldırdı
   *[yes] { $actor }, { $subject } adlı üyenin kısıtlamalarını kaldırdı
}
admin-event-member-promoted = { $subject_known ->
    [no] { $actor } birini yönetici yaptı
   *[yes] { $actor }, { $subject } adlı kişiyi yönetici yaptı
}
admin-event-admin-rights-changed = { $subject_known ->
    [no] { $actor } bir yöneticinin yetkilerini değiştirdi
   *[yes] { $actor }, { $subject } adlı yöneticinin yetkilerini değiştirdi
}
admin-event-admin-dismissed = { $subject_known ->
    [no] { $actor } birini yöneticilikten aldı
   *[yes] { $actor }, { $subject } adlı kişiyi yöneticilikten aldı
}
admin-event-member-rights-changed = { $subject_known ->
    [no] { $actor } bir üyenin yetkilerini değiştirdi
   *[yes] { $actor }, { $subject } adlı üyenin yetkilerini değiştirdi
}
admin-event-member-tag-removed = { $subject_known ->
    [no] { $actor } bir üyenin etiketini kaldırdı
   *[yes] { $actor }, { $subject } adlı üyenin etiketini kaldırdı
}
admin-event-member-tag-changed = { $subject_known ->
    [no] { $actor } bir üyenin etiketini { $tag } olarak değiştirdi
   *[yes] { $actor }, { $subject } adlı üyenin etiketini { $tag } olarak değiştirdi
}
admin-event-member-subscription-extended-own = { $actor } aboneliğini uzattı
admin-event-member-subscription-extended = { $subject_known ->
    [no] { $actor } bir üyenin aboneliğini uzattı
   *[yes] { $actor }, { $subject } adlı üyenin aboneliğini uzattı
}

admin-event-title-changed = { $actor } sohbetin adını { $title } olarak değiştirdi
admin-event-description-changed = { $actor } açıklamayı değiştirdi
admin-event-description-set = { $actor } bir açıklama ekledi: { $value }
admin-event-description-removed = { $actor } açıklamayı kaldırdı
admin-event-description-changed-to = { $actor } açıklamayı değiştirdi: { $value }
admin-event-link-changed = { $actor } herkese açık bağlantıyı değiştirdi
admin-event-link-set = { $actor } herkese açık bir bağlantı ekledi: { $value }
admin-event-link-removed = { $actor } herkese açık bağlantıyı kaldırdı
admin-event-link-changed-to = { $actor } herkese açık bağlantıyı değiştirdi: { $value }
admin-event-public-links-removed = { $actor } herkese açık bağlantıları kaldırdı
admin-event-public-links-changed = { $actor } herkese açık bağlantıları değiştirdi: { $links }
admin-event-photo-removed = { $actor } sohbet fotoğrafını kaldırdı
admin-event-photo-changed = { $actor } sohbet fotoğrafını değiştirdi
admin-event-permissions-changed = { $actor } varsayılan izinleri değiştirdi
admin-event-auto-delete-off = { $actor } otomatik silmeyi kapattı
admin-event-auto-delete-set = { $actor } otomatik silmeyi { $duration } olarak ayarladı
admin-event-slow-mode-off = { $actor } yavaş modu kapattı
admin-event-slow-mode-set = { $actor } yavaş modu { $duration } olarak ayarladı
admin-event-linked-chat-removed = { $actor } bağlı sohbeti kaldırdı
admin-event-linked-chat-changed = { $actor } bağlı sohbeti değiştirdi
admin-event-sticker-set-removed = { $actor } çıkartma paketini kaldırdı
admin-event-sticker-set-changed = { $actor } çıkartma paketini değiştirdi
admin-event-emoji-set-removed = { $actor } özel emoji paketini kaldırdı
admin-event-emoji-set-changed = { $actor } özel emoji paketini değiştirdi
admin-event-reactions-changed = { $actor } kullanılabilir tepkileri değiştirdi
admin-event-background-changed = { $actor } arka planı değiştirdi
admin-event-emoji-status-changed = { $actor } emoji durumunu değiştirdi
admin-event-location-changed = { $actor } konumu değiştirdi
admin-event-accent-colour-changed = { $actor } vurgu rengini değiştirdi
admin-event-profile-colour-changed = { $actor } profil rengini değiştirdi
admin-event-protected-content-on = { $actor } içerik kaydetme kısıtlamasını açtı
admin-event-protected-content-off = { $actor } içerik kaydetme kısıtlamasını kapattı
admin-event-invites-on = { $actor } üyelerin başkalarını eklemesine izin verdi
admin-event-invites-off = { $actor } üyelerin başkalarını ekleme iznini kaldırdı
admin-event-history-visible = { $actor } sohbet geçmişini yeni üyelere görünür yaptı
admin-event-history-hidden = { $actor } sohbet geçmişini yeni üyelerden gizledi
admin-event-anti-spam-on = { $actor } agresif spam korumasını açtı
admin-event-anti-spam-off = { $actor } agresif spam korumasını kapattı
admin-event-signatures-on = { $actor } mesaj imzalarını açtı
admin-event-signatures-off = { $actor } mesaj imzalarını kapattı
admin-event-show-sender-on = { $actor } her mesajın yazarını göstermeye başladı
admin-event-show-sender-off = { $actor } her mesajın yazarını göstermeyi bıraktı
admin-event-translation-on = { $actor } otomatik çeviriyi açtı
admin-event-translation-off = { $actor } otomatik çeviriyi kapattı
admin-event-invite-link-edited = { $actor } şu davet bağlantısını düzenledi: { $link }
admin-event-invite-link-revoked = { $actor } şu davet bağlantısını iptal etti: { $link }
admin-event-invite-link-deleted = { $actor } şu davet bağlantısını sildi: { $link }
admin-event-video-chat-started = { $actor } bir görüntülü sohbet başlattı
admin-event-video-chat-ended = { $actor } görüntülü sohbeti sonlandırdı
admin-event-video-chat-mute-new-on = { $actor } görüntülü sohbete yeni katılanları varsayılan olarak sessize aldı
admin-event-video-chat-mute-new-off = { $actor } görüntülü sohbete yeni katılanların sesini varsayılan olarak açtı
admin-event-participant-muted = { $subject_known ->
    [no] { $actor } görüntülü sohbette bir katılımcıyı sessize aldı
   *[yes] { $actor }, görüntülü sohbette { $subject } adlı katılımcıyı sessize aldı
}
admin-event-participant-unmuted = { $subject_known ->
    [no] { $actor } görüntülü sohbette bir katılımcının sesini açtı
   *[yes] { $actor }, görüntülü sohbette { $subject } adlı katılımcının sesini açtı
}
admin-event-participant-volume = { $subject_known ->
    [no] { $actor } görüntülü sohbette bir katılımcının ses düzeyini %{ $percent } olarak ayarladı
   *[yes] { $actor }, görüntülü sohbette { $subject } adlı katılımcının ses düzeyini %{ $percent } olarak ayarladı
}
admin-event-topics-on = { $actor } konuları açtı
admin-event-topics-off = { $actor } konuları kapattı
admin-event-topic-created = { $actor }, { $name } adlı konuyu oluşturdu
admin-event-topic-edited = { $actor }, { $name } adlı konuyu düzenledi
admin-event-topic-closed = { $actor }, { $name } adlı konuyu kapattı
admin-event-topic-reopened = { $actor }, { $name } adlı konuyu yeniden açtı
admin-event-topic-hidden = { $actor }, { $name } adlı konuyu gizledi
admin-event-topic-shown = { $actor }, { $name } adlı konuyu görünür yaptı
admin-event-topic-deleted = { $actor }, { $name } adlı konuyu sildi
admin-event-topic-pinned = { $actor }, { $name } adlı konuyu sabitledi
admin-event-topic-unpinned = { $actor }, { $name } adlı konunun sabitlemesini kaldırdı
admin-event-unsupported = { $actor } bu sohbette bir şeyi değiştirdi

## Silme penceresindeki yönetici onay kutuları.
## { $name } gönderenin adıdır ya da adı bilinmiyorsa "Bilinmeyen gönderen";
## cümle ikisiyle de doğru okunmalı. Gönderen bir kanal da olabilir.

admin-delete-extra-sweep-one = Şu gönderenin buradaki diğer tüm mesajlarını da sil: { $name }
admin-delete-extra-sweep-many = Bu { $count } gönderenin buradaki diğer tüm mesajlarını da sil
admin-delete-extra-ban-one = Şu göndereni gruptan çıkar: { $name }
admin-delete-extra-ban-many = Bu { $count } göndereni gruptan çıkar
admin-delete-extra-report = Telegram'a spam olarak şikâyet et

admin-delete-extras-swept = Ayrıca diğer mesajları silindi
admin-delete-extras-banned = Ayrıca gruptan çıkarıldı
admin-delete-extras-reported = Ayrıca seçilen mesajlar spam olarak şikâyet edildi
admin-delete-extras-swept-banned = Ayrıca gruptan çıkarıldı ve diğer mesajları silindi
admin-delete-extras-swept-reported = Ayrıca diğer mesajları silindi, seçilen mesajlar da spam olarak şikâyet edildi
admin-delete-extras-banned-reported = Ayrıca gruptan çıkarıldı, seçilen mesajlar da spam olarak şikâyet edildi
admin-delete-extras-all = Ayrıca gruptan çıkarıldı, diğer mesajları silindi, seçilen mesajlar da spam olarak şikâyet edildi

## Forum konuları.

admin-topic-general = Genel
admin-topic-untitled = Adsız konu
admin-topic-closed = kapalı
admin-topic-pinned = sabitlenmiş
admin-topic-muted = sessize alınmış
admin-topic-mentions = sizden bahseden { $count } mesaj
admin-topic-unread-reactions = { $count } okunmamış tepki
admin-topic-unread-poll-votes = { $count } okunmamış anket oyu
admin-topic-unread = { $count } okunmamış

admin-topic-list-no-match = Eşleşen konu yok
admin-topic-list-empty = Henüz konu yok
admin-topic-list-some = Toplam { $total } konudan { $shown } tanesi gösteriliyor
admin-topic-list-all = { $count } konu
admin-topic-list-truncated = { $summary }. Liste daha fazlasını gösteremiyor

admin-topic-opened = { $name } açıldı
admin-topic-saved = { $name } kaydedildi
admin-topic-now-pinned = { $name } sabitlendi
admin-topic-now-unpinned = { $name } konusunun sabitlemesi kaldırıldı
admin-topic-now-closed = { $name } kapatıldı
admin-topic-reopened = { $name } yeniden açıldı
admin-topic-now-hidden = { $name } gizlendi
admin-topic-now-shown = { $name } artık görünür
admin-topic-now-muted = { $name } sessize alındı
admin-topic-now-unmuted = { $name } konusunun sesi açıldı
admin-topic-marked-read = { $name } okundu olarak işaretlendi
admin-topic-deleted = { $name } silindi

admin-topic-delete-body = { $name } konusu ve içindeki tüm mesajlar herkes için silinecek. Bu işlem geri alınamaz.
admin-topic-name-empty = Konunun bir adı olmalı.
admin-topic-name-too-long = Konu adı en fazla { $max } karakter olabilir.

admin-topic-colour-blue = Mavi
admin-topic-colour-yellow = Sarı
admin-topic-colour-purple = Mor
admin-topic-colour-green = Yeşil
admin-topic-colour-pink = Pembe
admin-topic-colour-red = Kırmızı
admin-topic-colour-other = Renk
