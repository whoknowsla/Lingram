# Klavye kısayolları: onları değiştiren Ayarlar sayfası, yeni kısayolu
# yakalayan düzenleyici, tuş adları ve hangi tuşun ne yaptığını söyleyen
# bütün açıklamalar.
#
# $chord, sesli okunduğu biçimiyle bir tuş birleşimidir: "Kontrol Shift A".
# Ekranda gösterilen tuşlar yazıldığı gibi kalır ("Ctrl+Shift+A"); sesli
# okunan metinde Control, "Kontrol" diye yazılır.
# $command bir kısayolun komut adıdır; $commands bu adların listesidir.
# Komut adları emir kipinde olduğundan ("Yanıtla") cümlede ek almadan,
# iki noktadan sonra durur.
#
# Cümlelerde yazılı tuşlar (Yukarı ve Aşağı oklar, Enter, Esc, Boşluk,
# Shift ile Sol veya Sağ ok, Menü tuşu, Shift F10, Alt Tab, emoji
# seçicideki Kontrol Sol ok ve Kontrol Sağ ok) listelerin, seçicinin ve
# masaüstünün kendi tuşlarıdır ve Ayarlar'da değiştirilemez; bu yüzden
# metnin parçasıdırlar. Kullanıcının değiştirebileceği bir tuş hiçbir zaman
# cümleye yazılmaz, $chord olarak gelir.

## Ayarlar sayfasındaki gruplar.

shortcuts-category-general = Genel
shortcuts-category-conversation = Sohbet
shortcuts-category-history = Mesaj geçmişi
shortcuts-category-calls = Aramalar

## Komutların kısayol listesindeki ve onları anan cümlelerdeki adları.

shortcuts-command-next-tab = Sonraki sekme
shortcuts-command-previous-tab = Önceki sekme
shortcuts-command-search-chats = Sohbetlerde ara
shortcuts-command-search-conversation = Bu sohbette ara
shortcuts-command-attach = Ekle
shortcuts-command-emoji-picker = Emoji seçici
shortcuts-command-record-voice = Sesli mesaj kaydet
shortcuts-command-pinned-messages = Sabitlenmiş mesajlar
shortcuts-command-recent-actions = Son işlemler
shortcuts-command-reply = Yanıtla
shortcuts-command-edit = Düzenle
shortcuts-command-forward = İlet
shortcuts-command-open-comments = Yorumları aç
shortcuts-command-select-messages = Seçim modunu başlat veya bitir
shortcuts-command-delete = Sil
shortcuts-command-copy-text = Metni kopyala
shortcuts-command-save-file = Dosyayı kaydet
shortcuts-command-retry-send = Yeniden göndermeyi dene
shortcuts-command-read-text = Seçilebilir metni aç
shortcuts-command-jump-to-newest = En yeni mesaja git
shortcuts-command-voice-call = Sesli arama ya da grubun görüntülü sohbeti
shortcuts-command-video-call = Görüntülü arama
shortcuts-command-answer-call = Aramayı cevapla
shortcuts-command-decline-call = Aramayı reddet
shortcuts-command-mute-microphone = Mikrofonu kapat veya aç
shortcuts-command-return-to-call = Arama penceresine dön
shortcuts-command-share-screen = Görüntülü sohbette ekranı paylaş
shortcuts-command-mute-participant = Görüntülü sohbette bir katılımcıyı sessize al

## Değiştirici tuşlar. Bir tuş birleşimi söylenirken sözcükleri boşlukla
## ("Kontrol Shift A"), ekranda artı işaretiyle ("Ctrl+Shift+A") birleşir.

# Sesli okunan Control, tam bir sözcük olarak: birden fazla ses
# sentezleyici "Ctrl" kısaltmasını harf harf okur.
shortcuts-modifier-control-spoken = Kontrol
# Ekranda gösterilen Control.
shortcuts-modifier-control = Ctrl
shortcuts-modifier-alt = Alt
shortcuts-modifier-shift = Shift

## Tuş adları. Harfler, rakamlar ve F1–F24 tuşun üzerinde yazdığı gibi
## gösterilir ve mesaja ihtiyaç duymaz.

shortcuts-key-enter = Enter
shortcuts-key-page-up = Page Up
shortcuts-key-page-down = Page Down
shortcuts-key-home = Home
shortcuts-key-end = End
shortcuts-key-delete = Delete
shortcuts-key-left = Sol ok
shortcuts-key-right = Sağ ok
shortcuts-key-up = Yukarı ok
shortcuts-key-down = Aşağı ok
shortcuts-key-print = Print Screen
shortcuts-key-space = Boşluk
shortcuts-key-tab = Tab
shortcuts-key-insert = Insert
shortcuts-key-backspace = Backspace
shortcuts-key-escape = Esc
shortcuts-key-menu = Menü
shortcuts-key-pause = Pause
shortcuts-key-comma = Virgül
shortcuts-key-period = Nokta
shortcuts-key-slash = Eğik çizgi
shortcuts-key-backslash = Ters eğik çizgi
shortcuts-key-minus = Eksi
shortcuts-key-equal = Eşittir
shortcuts-key-plus = Artı
shortcuts-key-semicolon = Noktalı virgül
shortcuts-key-colon = İki nokta
shortcuts-key-apostrophe = Kesme işareti
shortcuts-key-quote = Tırnak işareti
shortcuts-key-grave = Ters tırnak
shortcuts-key-tilde = Tilde
shortcuts-key-left-bracket = Sol köşeli parantez
shortcuts-key-right-bracket = Sağ köşeli parantez
shortcuts-key-left-brace = Sol süslü parantez
shortcuts-key-right-brace = Sağ süslü parantez
shortcuts-key-left-parenthesis = Sol parantez
shortcuts-key-right-parenthesis = Sağ parantez
shortcuts-key-less = Küçüktür işareti
shortcuts-key-greater = Büyüktür işareti
shortcuts-key-question = Soru işareti
shortcuts-key-exclamation = Ünlem işareti
shortcuts-key-at = Et işareti
shortcuts-key-number-sign = Diyez
shortcuts-key-dollar = Dolar işareti
shortcuts-key-percent = Yüzde işareti
shortcuts-key-caret = Şapka işareti
shortcuts-key-ampersand = Ve işareti
shortcuts-key-asterisk = Yıldız işareti
shortcuts-key-underscore = Alt çizgi
shortcuts-key-bar = Dikey çizgi
# I harfi tuşu (noktalı i yazan tuş), büyük harf olarak: Türkçede bu İ'dir,
# asla I değil; I, noktasız ı tuşunun adıdır.
shortcuts-key-i = İ

## Ayarlar > Klavye kısayolları.

# Bir kategori listesinin bir satırı: komut ve tuşu.
shortcuts-row = { $command }: { $chord }
# Kullanıcı tuşu değiştirdiğinde aynı satır; $default özgün tuştur.
shortcuts-row-changed = { $command }: { $chord }. Varsayılan: { $default }
# Kullanıcı komutu tuşsuz bıraktığında aynı satır.
shortcuts-row-none = { $command }: kısayol yok. Varsayılan: { $default }
# Bir komutun tuşu olmadığında tuşun yerinde gösterilir.
shortcuts-no-shortcut = Kısayol yok
# Kategori listesinin bir satırı. $category bir kategorinin adıdır
# (shortcuts-category-…), $count içindeki kısayol sayısıdır.
shortcuts-category-row = { $category }, { $count } kısayol
# Kullanıcı bunlardan $changed tanesini değiştirdiğinde aynı satır.
shortcuts-category-row-changed = { $category }, { $count } kısayol, { $changed } tanesi değiştirildi
# "Yanıtla, Düzenle ve İlet". $items sonuncusu dışındaki bütün adlardır,
# virgülle birleştirilmiş olarak; $last sonuncusudur.
shortcuts-list = { $items } ve { $last }

## Yeni kısayolu yakalayan düzenleyici. Buradaki her şey sesli okunur.

# Düzenleyici açıldığında, bir mesaj geçmişi komutu için söylenir: her tuşa
# izin verilir. $default komutun özgün tuşudur.
shortcuts-capture-prompt = Yeni kısayol bekleniyor: { $command }. Şimdi Enter'a basarsanız varsayılan kısayol geri yüklenir: { $default }. Esc iptal eder.
# Aynısı, bir metin alanının odakta olabileceği yerde duyulan bir komut için.
shortcuts-capture-prompt-modified = Yeni kısayol bekleniyor: { $command }. Kısayolda Kontrol ya da Alt veya bir işlev tuşu olmalı. Şimdi Enter'a basarsanız varsayılan kısayol geri yüklenir: { $default }. Esc iptal eder.
# Düzenleyicide bir tuş birleşimine basıldığında bir kez söylenir: ilk cümle.
# Aşağıdaki cümleler geçerli olduklarında onu izler, en sonda
# shortcuts-held-confirm gelir.
shortcuts-held = { $chord }.
# $commands şu anda bu tuşu kullanıyor ve onu kaybedecek; $count kaç tane
# olduğudur.
shortcuts-held-takes = { $count ->
        [one] Şu anda bu kısayolu şu komut kullanıyor: { $commands }. Onaylarsanız o komut kısayolsuz kalacak.
       *[other] Şu anda bu kısayolu şu komutlar kullanıyor: { $commands }. Onaylarsanız bu komutlar kısayolsuz kalacak.
    }
# Bir arama komutuna, gündelik bir komutun aramalar dışında kullandığı bir tuş
# veriliyor.
shortcuts-held-shared-outside-calls = { $count ->
        [one] Arama yokken bu kısayolu yine şu komut kullanır: { $commands }.
       *[other] Arama yokken bu kısayolu yine şu komutlar kullanır: { $commands }.
    }
# Gündelik bir komuta, bir arama komutunun arama sırasında kullandığı bir tuş
# veriliyor.
shortcuts-held-shared-during-calls = { $count ->
        [one] Arama sırasında ise bu kısayolu şu komut kullanır: { $commands }.
       *[other] Arama sırasında ise bu kısayolu şu komutlar kullanır: { $commands }.
    }
shortcuts-held-confirm = Enter onaylar, Esc iptal eder.
# Bir değişiklik tuşu $commands komutlarından aldıktan sonra söylenir; $count
# kaç tane olduğudur.
shortcuts-taken-from = { $count ->
        [one] Artık kısayolu yok: { $commands }
       *[other] Artık kısayolları yok: { $commands }
    }
# Enter bir komutun özgün tuşunu, $chord, geri yükledikten sonra söylenir.
shortcuts-restored = { $command } kısayolu varsayılana döndü: { $chord }
# Aynısı, bu tuş başka komutlardan alındığında; $taken, kendi noktası
# olmayan shortcuts-taken-from cümlesidir.
shortcuts-restored-taking = { $command } kısayolu varsayılana döndü: { $chord }. { $taken }.
# Düzenleyicinin sonunda reddettiği, onaylanmış bir tuş; hiçbir şey değişmedi
# ve düzenleyici hâlâ bekliyor.
shortcuts-refused = { $chord }, { $command } için kısayol olamaz. Hiçbir şey değişmedi; başka bir kısayola basın ya da iptal etmek için Esc'e basın.
shortcuts-reset-all-heading = Tüm kısayollar sıfırlansın mı?
shortcuts-reset-all-body = Tüm klavye kısayolları varsayılanlarına döner.
shortcuts-reset-all-done = Tüm kısayollar varsayılanlarına döndü
shortcuts-reset-all-nothing = Tüm kısayollar zaten varsayılan durumunda

## Tuşları adlandıran açıklamalar.

# Bir düğmenin açıklaması: düğmenin yaptığını yapan tuş.
shortcuts-hint = Kısayol: { $chord }
shortcuts-selection-hint-key = { $chord } seçim modunu başlatır, ardından Boşluk mesajları seçer
shortcuts-selection-hint = Seçim modunu başlatmak için mesaj menüsünden Seç'i seçin, ardından Boşluk mesajları seçer
# The chat list's description while the selection key is assigned.
shortcuts-chat-list-keys-select = Yukarı ve Aşağı oklar sohbetler arasında gezinir, Enter odaktaki sohbeti açar, { $chord } birden fazla sohbet seçmeyi başlatır veya bitirir ve ardından Boşluk sohbetleri işaretler, Menü tuşu veya Shift F10 sohbet işlemlerini açar, Tab listeden çıkar
# Mesaj geçmişinin açıklaması bu cümleciklerin virgülle birleşmesidir
# (shortcuts-history-description). Her $chord, ardından geleni yapar.
shortcuts-history-move = Yukarı ve Aşağı oklar mesajlar arasında gezinir
shortcuts-history-reply = { $chord } yanıtlar
shortcuts-history-edit = { $chord } düzenler
shortcuts-history-forward = { $chord } iletir
shortcuts-history-open-comments = { $chord } kanal gönderisinin yorumlarını açar
shortcuts-history-space = Boşluk sesli mesajı oynatır ve duraklatır, seçim modunda mesajı seçer, Shift ile Sol veya Sağ ok oynatma hızını değiştirir
shortcuts-history-select-messages = { $chord } seçim modunu başlatır veya bitirir
shortcuts-history-delete = { $chord } siler
shortcuts-history-copy-text = { $chord } kopyalar
shortcuts-history-save-file = { $chord } medyayı kaydeder
shortcuts-history-record-voice = { $chord } sesli mesaj kaydeder
shortcuts-history-retry-send = { $chord } gönderilemeyen mesajı yeniden gönderir
shortcuts-history-read-text = { $chord } mesaj metnini seçilebilir biçimde açar
shortcuts-history-enter = Enter medyayı, anketi, yorumları, paylaşılan kişiyi ya da alıntılanan mesajı açar
shortcuts-history-jump-to-newest = { $chord } en yeni mesaja gider
# $keys yukarıdaki cümleciklerin virgülle birleşmiş hâlidir.
shortcuts-history-description = { $keys }. Menü tuşu veya Shift F10, odaktaki mesajın tüm işlemlerini açar.
shortcuts-attach-description = Ekleme menüsünü açar: fotoğraf, dosya, yeni anket veya kişi.
shortcuts-attach-description-key = Ekleme menüsünü açar: fotoğraf, dosya, yeni anket veya kişi. { $chord } ile bu sohbetin her yerinden açılır.
shortcuts-record-description = Kaydı başlatır; yeniden basınca kayıt gönderilir. Esc iptal eder
shortcuts-record-description-key = { $chord } kaydı başlatır, yeniden { $chord } kaydı gönderir, Esc iptal eder
# Sesli mesaj kaydedilirken gösterilen durum satırı.
shortcuts-recording-status = Kaydediliyor. Kayıt düğmesi gönderir, Esc iptal eder
shortcuts-recording-status-key = Kaydediliyor. { $chord } gönderir, Esc iptal eder
shortcuts-emoji-description = Kategorilere ayrılmış emojileri açar. Seçicide Kontrol Sol ok ve Kontrol Sağ ok kategoriler arasında geçiş yapar
shortcuts-emoji-description-key = Kategorilere ayrılmış emojileri açar. { $chord } ile sohbetten açılır. Seçicide Kontrol Sol ok ve Kontrol Sağ ok kategoriler arasında geçiş yapar
# Bir kanal gönderisinin altında. "Yorumları aç", mesaj menüsündeki öğedir
# (core-message-open-comments) ve onunla aynı kalmalıdır.
shortcuts-comments-hint = Menü tuşu veya Shift F10, Yorumları aç komutunu listeler.
shortcuts-comments-hint-key = Bu gönderinin yorumlarını açmak için { $chord } kısayoluna basın. Menü tuşu veya Shift F10 da Yorumları aç komutunu listeler.
# Gönderilemeyen bir mesajın açıklamasının sonu; saati izlediği için küçük
# harfle başlar.
shortcuts-failed-send = gönderilmedi, mesaj menüsünden yeniden gönderebilirsiniz
shortcuts-failed-send-key = gönderilmedi, yeniden denemek için { $chord } kısayoluna basın
shortcuts-failed-send-no-retry = gönderilmedi
# Esc bir aramanın penceresinden ana pencereye dönerken söylenir.
shortcuts-call-still-running = Lingram. Arama kendi penceresinde sürüyor; Alt Tab ile aramaya dönebilirsiniz
shortcuts-call-still-running-key = Lingram. Arama kendi penceresinde sürüyor; Alt Tab veya { $chord } ile aramaya dönebilirsiniz
shortcuts-voice-call-description = Bu kişiyi görüntü olmadan arar
shortcuts-voice-call-description-key = Bu kişiyi görüntü olmadan arar. Kısayol: { $chord }
shortcuts-video-call-description = Bu kişiyi kameranız açık olarak arar
shortcuts-video-call-description-key = Bu kişiyi kameranız açık olarak arar. Kısayol: { $chord }
# Görüntülü sohbetin katılımcı listesi.
shortcuts-participants-description = Yukarı ve Aşağı oklar katılımcıları okur. Menü tuşu işlemleri açar.
shortcuts-participants-description-key = Yukarı ve Aşağı oklar katılımcıları okur. { $chord } üzerinde bulunduğunuz katılımcıyı sessize alır. Menü tuşu işlemleri açar.

## Arama başlatan tuş arama başlatamadığında.

shortcuts-call-already-running = Zaten süren bir arama var
shortcuts-call-refusal-no-chat = Aranacak sohbet yok. Önce listede bir sohbete gidin ya da bir sohbet açın
shortcuts-call-refusal-saved-messages = Kayıtlı Mesajlar aranamaz
shortcuts-call-refusal-bot = Botlar aranamaz
shortcuts-call-refusal-deleted-account = Silinmiş bir hesap aranamaz
shortcuts-call-refusal-person-not-loaded = Bu kişinin bilgileri henüz yüklenmedi. Birazdan yeniden deneyin
shortcuts-call-refusal-secret-chat = Aramalar gizli sohbetten değil, bu kişiyle olan normal sohbetten yapılır
shortcuts-call-refusal-no-video-chat = Burada süren bir görüntülü sohbet yok ve başlatmak için görüntülü sohbetleri yönetme yetkisi gerekir
# Bir grupta görüntülü arama tuşuna basıldığında: görüntülü sohbetlerde burada
# kamera yok. "Ara menüsü", sohbetin aramalar menüsüdür
# (core-chat-call-submenu).
shortcuts-call-refusal-no-camera = Lingram'da görüntülü sohbetlerde kamera kullanılamaz. Görüntülü sohbete, sohbetin Ara menüsünden geçebilirsiniz
shortcuts-call-refusal-no-camera-key = Lingram'da görüntülü sohbetlerde kamera kullanılamaz. { $chord } bu sohbetin görüntülü sohbetine geçer
