# Mesajların, sohbetlerin ve kişilerin gösterilirken ve seslendirilirken
# nasıl adlandırıldığı: sohbet adları, mesaj içerikleri, profiller, çevrimiçi
# durumu, sohbet başlığı, oynatıcılar, şikâyetler ve boyutlar (tg-summary).

## Sohbet adları

content-saved-messages = Kayıtlı Mesajlar
content-deleted-account = Silinmiş hesap
content-unnamed-chat = Adsız sohbet

## Mesaj içerikleri

content-editing = Mesaj düzenleniyor: { $text }
content-not-savable = { $count ->
    [one] Bu mesaj korumalı, kopyalanamaz veya kaydedilemez
   *[other] Bu mesajlar korumalı, kopyalanamaz veya kaydedilemez
}
content-unsupported = Desteklenmeyen ek, uygulamayı güncelleyin
content-photo = Fotoğraf
content-video = Video
content-gif = GIF
content-music = Müzik
content-voice-message = Sesli mesaj
content-not-played = Oynatılmadı
content-round-message = Görüntülü mesaj
content-document = Belge
content-sticker = Çıkartma
content-sticker-emoji = { $emoji } çıkartması
content-quiz = Test
content-anonymous-poll = Anonim anket
content-downloading = İndiriliyor, yüzde { $percent }, { $total }'ın { $done }'ı
content-downloading-unsized = İndiriliyor, şimdiye kadar { $done }
content-download-bar = İndirme ilerlemesi
content-contact = Kişi
content-location = Konum
content-live-location = Canlı konum
content-venue = Mekân
content-place-coordinates = enlem { $latitude }, boylam { $longitude }
content-place-accuracy = { $metres } metre hassasiyetle
content-live-location-ended = artık güncellenmiyor
content-poll = Anket
content-poll-final = Kesin sonuçlar
content-poll-votes = { $count } oy
content-you = Siz

## Tepkiler ve emojiler

content-reaction = { $emoji }: { $count } tepki
content-reaction-chosen = { content-reaction }, sizinki dahil
content-emoji-people = İfadeler ve insanlar
content-emoji-nature = Hayvanlar ve doğa
content-emoji-food = Yiyecek ve içecek
content-emoji-activity = Etkinlik
content-emoji-travel = Seyahat ve yerler
content-emoji-objects = Nesneler
content-emoji-symbols = Semboller
content-emoji-flags = Bayraklar
content-emoji-category = { $name }, { $count } emoji

## Yorumlar

content-leave-comment = Yorum yap
content-comments = Yorumlar
content-comment-count = { $count } yorum

## Sohbet bilgileri

content-profile-row-copyable = { $name }, { $value }, kopyalamak için Enter'a basın
content-profile-row-copied = { $name } kopyalandı
content-profile-type = Tür
content-profile-username = Kullanıcı adı
content-profile-phone = Telefon
content-profile-status = Durum
content-profile-members = Üyeler
content-profile-subscribers = Aboneler
content-profile-account = Hesap
content-profile-about = Hakkında
content-profile-bio-link = Biyografide, { $link }
content-profile-invite-link = Davet bağlantısı
content-profile-encryption = Şifreleme
content-profile-self-destruct = Yok etme zamanlayıcısı
content-profile-auto-delete = Otomatik silme
content-profile-id = Kimlik
content-profile-restriction = Kısıtlama
content-profile-sensitive = İçerik hassas olarak işaretlenmiş
content-profile-group-messages = Grup mesajları
content-profile-bot-reads-all = Gruplarındaki her mesajı okur
content-profile-bot-reads-addressed = Yalnızca komutları ve kendisine yazılan mesajları okur
content-type-bot = Bot
content-type-secret-chat = Gizli sohbet
content-type-person = Kişi
content-type-group = Grup
content-type-channel = Kanal
content-tab-information = Bilgi
content-tab-media = Medya

## Paylaşılan medya

content-media-photos-and-videos = Fotoğraflar ve videolar
content-media-photos = Fotoğraflar
content-media-videos = Videolar
content-media-gifs = GIF'ler
content-media-music = Müzik
content-media-voice-and-video = Sesli ve görüntülü mesajlar
content-media-files = Dosyalar
content-media-links = Bağlantılar
# Aşağıdaki cümlelerde bir sayıdan sonra geldikleri için tekil.
content-media-kind-photos-and-videos = fotoğraf ve video
content-media-kind-photos = fotoğraf
content-media-kind-videos = video
content-media-kind-gifs = GIF
content-media-kind-music = müzik dosyası
content-media-kind-voice-and-video = sesli ve görüntülü mesaj
content-media-kind-files = dosya
content-media-kind-links = bağlantı
content-media-none = Bu sohbette { $kind } yok
content-media-partial = { $total } { $kind } içinden { $shown } tanesi
content-media-all = { $shown } { $kind }

## Üyeler

content-member-bot = bot
content-member-bot-reads-all = her mesajı okuyan bot
content-member-creator = sahip
content-member-administrator = yönetici
content-member-restricted = kısıtlı
content-member-banned = yasaklı
content-member-left = ayrıldı
content-member-count = { $count } üye
content-subscriber-count = { $count } abone
content-members-none = Listelenen üye yok
content-subscribers-none = Listelenen abone yok
content-members-partial = { $total } üye içinden { $shown } tanesi
content-subscribers-partial = { $total } abone içinden { $shown } tanesi

## Davetler

content-invite-paid = Bu davet ücretli abonelik gerektiriyor
content-invite-approval = İsteğinizin bir yönetici tarafından onaylanması gerekiyor

## Gizli sohbetler

content-secret-waiting = Karşı tarafın çevrimiçi olması bekleniyor
content-secret-waiting-for = { $name } adlı kişinin çevrimiçi olması bekleniyor
content-secret-they-joined = Karşı taraf gizli sohbetinize katıldı
content-secret-joined-yours = { $name } gizli sohbetinize katıldı
content-secret-you-joined = Gizli sohbete katıldınız
content-secret-cancelled = Gizli sohbet iptal edildi
content-encryption-key-description = Bu anahtar, bu gizli sohbetin şifreleme anahtarından türetildi. Karşı tarafın cihazında da aynıysa uçtan uca şifreleme garanti altındadır.
content-encryption-key-description-with = Bu anahtar, { $name } ile aranızdaki bu gizli sohbetin şifreleme anahtarından türetildi. { $name } adlı kişinin cihazında da aynıysa uçtan uca şifreleme garanti altındadır.

## Süreler

content-seconds = { $count } saniye
content-minutes = { $count } dakika
content-hours = { $count } saat
content-days = { $count } gün
content-weeks = { $count } hafta
content-renews-months = { $count ->
    [one] Abonelik her ay yenilenir.
   *[other] Abonelik { $count } ayda bir yenilenir.
}
content-renews-weeks = { $count ->
    [one] Abonelik her hafta yenilenir.
   *[other] Abonelik { $count } haftada bir yenilenir.
}
content-renews-days = { $count ->
    [one] Abonelik her gün yenilenir.
   *[other] Abonelik { $count } günde bir yenilenir.
}
content-renews-hours = { $count ->
    [one] Abonelik her saat yenilenir.
   *[other] Abonelik { $count } saatte bir yenilenir.
}
content-renews-minutes = { $count ->
    [one] Abonelik her dakika yenilenir.
   *[other] Abonelik { $count } dakikada bir yenilenir.
}
content-renews-seconds = { $count ->
    [one] Abonelik her saniye yenilenir.
   *[other] Abonelik { $count } saniyede bir yenilenir.
}

## Çevrimiçi durumu ve sohbet başlığı

content-online = Çevrimiçi
content-offline = Çevrimdışı
content-last-seen-just-now = Son görülme az önce
content-last-seen-minutes = Son görülme { $count } dakika önce
content-last-seen-at = Son görülme { $time }
content-last-seen-recently = Son görülme yakın zamanda
content-last-seen-week = Son görülme bir hafta içinde
content-last-seen-month = Son görülme bir ay içinde
content-last-seen-long-ago = Son görülme uzun zaman önce
content-online-count = { $count } çevrimiçi

content-action-typing = yazıyor
content-action-recording-video = video kaydediyor
content-action-sending-video = video gönderiyor
content-action-recording-voice = sesli mesaj kaydediyor
content-action-sending-voice = sesli mesaj gönderiyor
content-action-sending-photo = fotoğraf gönderiyor
content-action-sending-file = dosya gönderiyor
content-action-choosing-sticker = çıkartma seçiyor
content-action-choosing-location = konum seçiyor
content-action-choosing-contact = kişi seçiyor
content-action-playing-game = oyun oynuyor
content-action-recording-video-message = görüntülü mesaj kaydediyor
content-action-sending-video-message = görüntülü mesaj gönderiyor
content-action-watching-emoji = { $emoji } animasyonlarını izliyor
content-action-watching = animasyon izliyor
content-action-typing-by = { $name } yazıyor
content-action-recording-video-by = { $name } video kaydediyor
content-action-sending-video-by = { $name } video gönderiyor
content-action-recording-voice-by = { $name } sesli mesaj kaydediyor
content-action-sending-voice-by = { $name } sesli mesaj gönderiyor
content-action-sending-photo-by = { $name } fotoğraf gönderiyor
content-action-sending-file-by = { $name } dosya gönderiyor
content-action-choosing-sticker-by = { $name } çıkartma seçiyor
content-action-choosing-location-by = { $name } konum seçiyor
content-action-choosing-contact-by = { $name } kişi seçiyor
content-action-playing-game-by = { $name } oyun oynuyor
content-action-recording-video-message-by = { $name } görüntülü mesaj kaydediyor
content-action-sending-video-message-by = { $name } görüntülü mesaj gönderiyor
content-action-watching-emoji-by = { $name } { $emoji } animasyonlarını izliyor
content-action-watching-by = { $name } animasyon izliyor
content-action-two-typing = { $first } ve { $second } yazıyor
content-action-many-typing = { $first }, { $second } ve { $count } kişi daha yazıyor

## Oynatıcılar

content-speed = { $rate }×
content-speed-normal = Hız: normal
content-speed-times = Hız: { $rate } kat
content-volume-muted = Ses: kapalı
content-volume-full = Ses: en yüksek
content-volume-percent = Ses: yüzde { $percent }
content-player-keys-speed = Sol ok ve Sağ ok beş saniye geri ve ileri sarar; Shift ile bir dakika, Kontrol ile beş dakika. Yukarı ok ve Aşağı ok ses düzeyini değiştirir. Kontrol ve Shift ile Sol ok ve Sağ ok hızı değiştirir. Boşluk oynatır ya da duraklatır. Esc oynatıcıyı kapatır
content-player-keys = Sol ok ve Sağ ok beş saniye geri ve ileri sarar; Shift ile bir dakika, Kontrol ile beş dakika. Yukarı ok ve Aşağı ok ses düzeyini değiştirir. Boşluk oynatır ya da duraklatır. Esc oynatıcıyı kapatır
content-player-button-speed = Boşluk oynatır ya da duraklatır, Sol ok ve Sağ ok geri ve ileri sarar, Kontrol ve Shift ile Sol ok ve Sağ ok hızı değiştirir, Esc oynatıcıyı kapatır
content-player-button = Boşluk oynatır ya da duraklatır, Sol ok ve Sağ ok beş saniye geri ve ileri sarar, Esc oynatıcıyı kapatır

## Bir sohbette mesaj kutusunun neden olmadığı

content-restricted-channel = Bu kanalda yalnızca yöneticiler paylaşım yapabilir
content-restricted-group-muted = Bu grupta mesaj gönderme kapalı
content-restricted = Burada mesaj gönderme izniniz yok
content-restricted-not-member = Mesaj göndermek için bu sohbete katılın
content-restricted-secret-pending = Karşı tarafın cihazının bu gizli sohbeti kabul etmesi bekleniyor
content-restricted-secret-closed = Bu gizli sohbet iptal edildi
content-restricted-topic-closed = Bu konu kapatıldı
content-restricted-blocked-person = Bu kişiyi engellediniz. Mesaj göndermek için engeli kaldırın
content-restricted-blocked-bot = Bu botu engellediniz. Buraya yazmak için engeli kaldırın
content-restricted-deleted-account = Bu hesap silindi, bu yüzden ona mesaj gönderilemez

## Engelleme

content-block-heading = { $name } engellensin mi?
content-unblock-heading = { $name } için engel kaldırılsın mı?
content-block-body-person = { $name } size mesaj gönderemeyecek, sizi arayamayacak ve çevrimiçi olduğunuzu göremeyecek.
content-block-body-bot = { $name } artık size mesaj göndermeyecek. Engeli istediğiniz zaman kaldırabilirsiniz.
content-unblock-body-person = { $name } size yeniden mesaj gönderebilecek ve sizi arayabilecek.
content-unblock-body-bot = { $name } size yeniden mesaj gönderebilecek.
content-blocked = { $name } engellendi
content-unblocked = { $name } için engel kaldırıldı

## Şikâyetler

content-report-chat-title = Sohbeti şikâyet et
content-report-messages-title = { $count ->
    [one] Mesajı şikâyet et
   *[other] { $count } mesajı şikâyet et
}
content-report-chat-subject = { $name }, Telegram moderatörlerine şikâyet ediliyor.
content-report-messages-subject = { $count ->
    [one] { $name } sohbetindeki bir mesaj Telegram moderatörlerine şikâyet ediliyor.
   *[other] { $name } sohbetindeki { $count } mesaj Telegram moderatörlerine şikâyet ediliyor.
}
content-report-comment-optional = Yorum (isteğe bağlı)
content-report-comment = Yorum
content-report-comment-info-person = Lütfen şikâyet ettiğiniz kişiyle ilgili sorunu belirterek moderatörlere yardımcı olun.
content-report-comment-info-group = Lütfen şikâyet ettiğiniz grupla ilgili sorunu belirterek moderatörlere yardımcı olun.
content-report-comment-info-channel = Lütfen şikâyet ettiğiniz kanalla ilgili sorunu belirterek moderatörlere yardımcı olun.
content-report-sent = Şikâyet gönderildi. Telegram moderatörleri inceleyecek.
content-report-choose-messages = Şikâyet edilecek mesajları Boşluk tuşuyla seçin, ardından seçimi mesaj menüsünden şikâyet edin.

## Boyutlar

content-size-gb = { $size } GB
content-size-mb = { $size } MB
content-size-kb = { $size } KB
content-size-bytes = { $count } bayt

## Katılma istekleri

content-join-request-asked = istek zamanı { $when }
content-join-requests-none = Katılmayı bekleyen kimse yok
content-join-requests-count = { $count } katılma isteği
content-join-requests-partial = { $total } katılma isteğinden { $shown } tanesi
