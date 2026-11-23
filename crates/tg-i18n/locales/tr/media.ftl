# Mesaj medyasını görüntüleme ve dinleme: fotoğraf, video ve ses pencereleri,
# profil fotoğrafı görüntüleyicisi, dosyaları Lingram dışında açma ve
# kaydetme, sesli mesaj oynatıcısı ve kaydedicisi, ses cihazları.

## Bir mesajın medyasını açma. $kind şunlardan biridir: photo, video, gif,
## music, voice (sesli mesaj), round (görüntülü mesaj), document.

media-nothing-to-open = Bu mesajda açılacak bir şey yok
media-download-in-progress = { $kind ->
    [photo] Fotoğraf zaten indiriliyor
    [video] Video zaten indiriliyor
    [gif] GIF zaten indiriliyor
    [music] Müzik zaten indiriliyor
    [voice] Sesli mesaj zaten indiriliyor
    [round] Görüntülü mesaj zaten indiriliyor
   *[document] Belge zaten indiriliyor
}
media-download-progress = { $state }. { $progress }
media-download-pending-open = İndirme bitince açılır
media-download-pending-save = İndirme bitince kaydetme penceresi açılır
media-download-pending-play = İndirme bitince oynatılır
media-downloading = { $kind ->
    [photo] Fotoğraf indiriliyor
    [video] Video indiriliyor
    [gif] GIF indiriliyor
    [music] Müzik indiriliyor
    [voice] Sesli mesaj indiriliyor
    [round] Görüntülü mesaj indiriliyor
   *[document] Belge indiriliyor
}
media-download-failed = { $kind ->
    [photo] Fotoğraf indirilemedi
    [video] Video indirilemedi
    [gif] GIF indirilemedi
    [music] Müzik indirilemedi
    [voice] Sesli mesaj indirilemedi
    [round] Görüntülü mesaj indirilemedi
   *[document] Belge indirilemedi
}
media-unavailable = { $kind ->
    [photo] Fotoğraf kullanılamıyor
    [video] Video kullanılamıyor
    [gif] GIF kullanılamıyor
    [music] Müzik kullanılamıyor
    [voice] Sesli mesaj kullanılamıyor
    [round] Görüntülü mesaj kullanılamıyor
   *[document] Belge kullanılamıyor
}
media-ready = { $kind ->
    [photo] Fotoğraf hazır
    [video] Video hazır
    [gif] GIF hazır
    [music] Müzik hazır
    [voice] Sesli mesaj hazır
    [round] Görüntülü mesaj hazır
   *[document] Belge hazır
}

## Profil fotoğrafı görüntüleyicisi: önce küçük bir önizleme, indirildikçe
## tam boyutlu fotoğraf.

# Görüntüleyici penceresinin başlığı. $title sohbetin ya da kişinin adıdır.
media-profile-picture-title = Profil fotoğrafı, { $title }
media-profile-picture-description = Tam boyutlu fotoğraf indirilirken önizleme hemen gösterilir
# İndirme ilerleme çubuğunun adı.
media-profile-picture-progress = Tam boyutlu profil fotoğrafının indirilmesi
media-profile-picture-cancel = Profil fotoğrafının indirilmesini iptal et
media-profile-picture-cancel-description = Tam çözünürlüklü indirmeyi iptal eder; önizleme açık kalır
media-profile-picture-opened = Profil fotoğrafının önizlemesi açıldı; tam boyutlu fotoğraf indiriliyor
media-profile-picture-low-resolution = Düşük çözünürlüklü önizleme gösteriliyor; tam boyutlu fotoğraf indiriliyor
media-profile-picture-downloading = Profil fotoğrafı indiriliyor…
media-profile-picture-downloading-full = Tam boyutlu profil fotoğrafı indiriliyor
# $percent inen kısımdır: 0 ile 100 arasında, rakamla yazılmış bir tam
# sayı. Yüzde işareti cümlenin parçasıdır ve Türkçede sayıdan önce gelir
# ("%57").
media-profile-picture-downloading-percent = Tam boyutlu profil fotoğrafı indiriliyor, %{ $percent }
media-profile-picture-downloading-full-resolution = Tam çözünürlüklü profil fotoğrafı indiriliyor…
media-profile-picture-unavailable = Tam boyutlu profil fotoğrafı kullanılamıyor
media-profile-picture-download-failed = Tam boyutlu profil fotoğrafı indirilemedi
media-profile-picture-ready = Tam boyutlu profil fotoğrafı hazır
media-profile-picture-download = Tam boyutlu profil fotoğrafını indir
media-profile-picture-cancelled-status = Tam boyutlu fotoğrafın indirilmesi iptal edildi; önizleme açık kalıyor
media-profile-picture-cancelled = Profil fotoğrafının indirilmesi iptal edildi
media-profile-picture-too-large = Bu profil fotoğrafı güvenle gösterilemeyecek kadar büyük
media-profile-picture-full = Tam çözünürlüklü profil fotoğrafı
media-profile-picture-small-description = Küçük profil fotoğrafı önizlemesi; tam çözünürlüklüsü indiriliyor
media-profile-picture-small-status = Küçük profil fotoğrafı gösteriliyor; tam boyutlu fotoğraf indiriliyor

## Dosyaları Lingram dışında açma ve kaydetme.

media-picture-too-large = Bu resim burada gösterilemeyecek kadar büyük ya da alışılmadık. Bunun yerine resim görüntüleyicinizde açılıyor.
# Kullanıcı riskli bir dosyayı açmaktan vazgeçtiğinde söylenir.
media-not-opened = Açılmadı
media-opened-externally = Varsayılan uygulamanızda açıldı
media-no-application = Bu sistemde o dosyayı açabilecek bir uygulama yok
media-file-unavailable = Dosya kullanılamıyor
# Mesajın medyasını kaydeden dosya seçicinin başlığı.
media-save-as = Farklı kaydet
media-save-choose = Nereye kaydedileceğini seçin
media-location-not-writable = O konuma yazılamıyor
# $path kaydedilen dosyanın tam yoludur.
media-saved-as = Kaydedildi: { $path }
# Korumalı alan klasörün gerçek yolunu öğrenemediğinde bunun yerine söylenir;
# $name kaydedilen dosyanın adıdır.
media-saved-in-chosen-folder = Seçtiğiniz klasöre { $name } adıyla kaydedildi
# $error sistemin hataya dair kendi açıklamasıdır.
media-save-failed = Dosya kaydedilemedi: { $error }

## Video ve ses oynatıcıları.

# Oynatma sona erdiğinde söylenir ve oynat düğmesinde gösterilir.
media-finished = Bitti
# Bir şey oynarken oynat düğmesinde yazan sözcük.
media-pause = Duraklat
# Oynatma duraklatılmışken oynat düğmesinde yazan sözcük.
media-play = Oynat
media-pause-video = Videoyu duraklat
media-play-video = Videoyu oynat
media-finished-video = Video bitti
media-pause-audio = Ses dosyasını duraklat
media-play-audio = Ses dosyasını oynat
media-finished-audio = Ses dosyası bitti
media-loading-video = Video yükleniyor
media-loading-audio = Ses dosyası yükleniyor
# Konum kaydırıcılarının adları.
media-video-position = Videoda konum
media-audio-position = Ses dosyasında konum
# Kaydırıcının altında gösterilir. $position ve $duration 1:05 gibi sürelerdir.
media-elapsed = { $position } / { $duration }
# Süre öğrenilince söylenir. $duration 1:05 gibi bir süredir.
media-playing-duration = Oynatılıyor, { $duration }
media-playback-speed = Oynatma hızı
media-open-externally = Medya oynatıcınızda aç
media-mpv-video-failed = libmpv bu videoyu oynatamadı; GStreamer deneniyor
media-mpv-audio-failed = libmpv bu ses dosyasını oynatamadı; GStreamer deneniyor
media-mpv-unavailable = libmpv kullanılamıyor; medya GStreamer ile oynatılacak

## GStreamer bir dosyayı çözemediğinde.

# GStreamer'ın eksik bildirdiği kod çözücü sayısı; media-missing-plugins içinde okunur.
media-missing-decoders = { $count ->
    [one] gerekli bir kod çözücü
   *[other] { $count } gerekli kod çözücü
}
# GStreamer neyin eksik olduğunu söylemediğinde media-missing-plugins içinde kullanılır.
media-missing-decoder-unknown = bir ses ya da video kod çözücüsü
# $detail eksik olandır: media-missing-decoders, media-missing-decoder-unknown
# ya da GStreamer'ın eksik parçalara verdiği, virgülle ayrılmış adlar.
# $arch_package ve $debian_package kodek paketinin bu sistemlerdeki adlarıdır;
# kullanıcı paketi kurmak için bunları yazar, bu yüzden hiç çevrilmezler.
media-missing-plugins = GStreamer bu dosyayı oynatamıyor; eksik olan: { $detail }. GStreamer libav kodek paketini kurun: Arch'ta { $arch_package }, Debian ve Ubuntu'da { $debian_package }. Dosya bunun yerine medya oynatıcınızda açılıyor.
media-cannot-play = Bu uygulama o dosyayı oynatamıyor. Dosya bunun yerine medya oynatıcınızda açılıyor.

## Sesli mesaj oynatıcısı ve kaydedicisi.

voice-playback-unavailable = Bu sistemde ses oynatılamıyor
voice-invalid-path = Ses dosyasının yerel yolu geçersiz
voice-could-not-play = Bu ses dosyası oynatılamadı
voice-recording-unavailable = Bu sistemde kayıt yapılamıyor
# $error sistemin hataya dair kendi açıklamasıdır.
voice-recording-folder-failed = Kayıt klasörü hazırlanamadı: { $error }
voice-no-recorder = Bu sistemde çalışan bir ses kaydedici yok
voice-microphone-failed = Mikrofon başlatılamadı
voice-nothing-recorded = Hiçbir şey kaydedilmedi
# Kaydedici dosyanın sonunu hiç doğrulamadı, bu yüzden dosya oynatılamazdı.
voice-recording-incomplete = Kayıt tamamlanamadı, bu yüzden gönderilmedi
voice-recording-interrupted = Kayıt durdu: mikrofon çalışmayı bıraktı. Hiçbir şey gönderilmedi

## Ses cihazları.

# Kendi adını bildirmeyen bir ses kartına ya da kulaklığa verilen ad.
audio-device-unnamed = Ses cihazı

attach-location-heading = Konum gönder
attach-location-body = Yerin enlem ve boylamını ondalık derece olarak yazın, örneğin 41,0082 ve 28,9784.
attach-location-latitude = Enlem
attach-location-longitude = Boylam
attach-location-send = Konumu gönder
attach-location-sent = Konum gönderildi
attach-location-failed = Konum gönderilemedi: { $error }
attach-location-latitude-missing = Enlemi yazın
attach-location-latitude-invalid = Enlem bir derece değeri değil
attach-location-latitude-range = Enlem -90 ile 90 arasında olmalı
attach-location-longitude-missing = Boylamı yazın
attach-location-longitude-invalid = Boylam bir derece değeri değil
attach-location-longitude-range = Boylam -180 ile 180 arasında olmalı
