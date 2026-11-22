# Telegram'a giriş ve bir botun faturasını ödemek.

## Giriş: telefon numarası

auth-phone-placeholder = +90 555 123 45 67
auth-phone-label = Telefon numarası
auth-phone-heading = Telefon numaranızı girin
auth-qr-choice = QR koduyla giriş yap
auth-qr-choice-description = Alternatif giriş yöntemi. Varsayılan yöntem telefon numarasıdır
auth-change-phone = Telefon numarasını değiştir
auth-keep-phone = Numarayı değiştirmeden geri dön

## Giriş: QR kodu

auth-qr-image = Telegram giriş QR kodu
auth-qr-image-description = Bu kodu telefonunuzdaki Telegram'da Ayarlar, Cihazlar, Masaüstü Cihazı Bağla bölümünden tarayın
auth-qr-link = QR giriş bağlantısı, salt okunur
auth-qr-heading = Bu QR kodunu telefonunuzdaki Telegram ile tarayın
auth-qr-copy = Giriş bağlantısını kopyala
auth-qr-copy-description = QR kodunu telefonunuzdaki Telegram'da Ayarlar, Cihazlar, Masaüstü Cihazı Bağla bölümünden tarayın
auth-qr-copied = Giriş bağlantısı kopyalandı
auth-qr-not-drawn = QR kodu çizilemedi. Bunun yerine giriş bağlantısını kopyalayın.
auth-qr-use-phone = Bunun yerine telefon numarası kullan
auth-qr-use-phone-description = Bu QR kodu artık çalışmaz ve giriş telefon numarasından yeniden başlar
auth-restarting = Giriş yeniden başlatılıyor…
auth-restart-failed = Telefon numarasına dönülemedi: { $reason }

## Giriş: kod

auth-code-heading = Kodu girin
auth-code-heading-length = { $via } ile gönderilen { $length } haneli kodu girin
auth-code-heading-via = { $via } ile gönderilen kodu girin
auth-sign-in = Giriş yap
auth-code-resend = Kodu yeniden gönder
auth-code-resent = Yeni bir kod istendi

## Giriş: e-posta adresi

auth-email-placeholder = ad@ornek.com
auth-email-label = E-posta adresi
auth-email-heading = E-posta adresinizi girin
auth-email-code-heading = E-posta kodunu girin
auth-email-code-heading-length-pattern = { $pattern } adresine gönderilen { $length } haneli kodu girin
auth-email-code-heading-length = { $length } haneli e-posta kodunu girin
auth-email-code-heading-pattern = { $pattern } adresine gönderilen kodu girin
auth-email-code-resend = E-posta kodunu yeniden gönder
auth-email-code-resent = Yeni bir e-posta kodu istendi

## Giriş: iki adımlı doğrulama şifresi

auth-password-label = İki adımlı doğrulama şifresi
auth-password-heading = İki adımlı doğrulama şifrenizi girin
auth-password-heading-hint = Şifrenizi girin (ipucu: { $hint })
auth-password-forgot = Şifremi unuttum
auth-recovery-code-label = Şifre kurtarma kodu
auth-recovery-code-heading = Kurtarma kodunu girin
auth-recovery-code-heading-pattern = { $pattern } adresine gönderilen kurtarma kodunu girin
auth-back-to-password = Şifre girişine dön
auth-new-password-group = Yeni şifre bilgileri
auth-new-password-label = Yeni iki adımlı doğrulama şifresi; şifreyi kaldırmak için boş bırakın
auth-new-password-hint = Yeni şifre ipucu
auth-new-password-heading = Yeni bir şifre belirleyin
auth-recover-account = Hesabı kurtar
auth-remove-password-question = İki adımlı doğrulama kaldırılsın mı?
auth-remove-password-body = Yeni bir şifre yazılmadı. Hesabı şifresiz kurtarmak iki adımlı doğrulamayı kapatır; bundan sonra oturum açmak için Telegram'ın gönderdiği kod yeterli olur.
auth-remove-password = Şifreyi kaldır

## Giriş: yeni hesap

auth-register-group = Adınız
auth-first-name = Ad
auth-last-name = Soyad
auth-register-heading = Hesabınızı oluşturun
auth-register = Kaydol

## Giriş: bekleme ve çıkış yolu

auth-connecting = Telegram'a bağlanılıyor…
auth-unsupported-step = Desteklenmeyen giriş adımı: { $name }
auth-set-aside = Kenara al ve yeniden giriş yap
auth-cancel-description = Esc tuşu da aynı işi yapar

## Ödeme: yükleme ve ilk adım

payment-loading = Güvenli ödeme sayfası yükleniyor
payment-form-failed = Ödeme formu yüklenemedi: { $error }
payment-form-unsupported = Telegram, bu sürümün işleyemediği bir ödeme formu döndürdü
payment-stars-cost = Tutar: { $count } Telegram Yıldızı.
payment-stars-pay = { $count } Yıldız öde
payment-test-invoice = Bu bir test faturasıdır; gerçek bir ödeme alınmayacak.
payment-continue-amount = Devam, { $amount }
payment-provider-web-form = Bu ödeme sağlayıcısı ödeme yapılacak bir form vermiyor, bu yüzden fatura burada ödenemiyor
payment-provider-unknown = Bu fatura bilinmeyen bir ödeme sağlayıcısı kullanıyor
payment-checking-card = Kart bilgileri ödeme sağlayıcısıyla doğrulanıyor
payment-provider-task-stopped = Ödeme sağlayıcısıyla yapılan işlem beklenmedik biçimde durdu
payment-price-part = { $label }: { $amount }
payment-total = Toplam: { $amount }

## Ödeme: koşullar

payment-terms-not-web = Satıcının ödeme koşulları bir web adresi değil, bu yüzden ödemeye devam edilemiyor
payment-terms-heading = Ödeme koşulları
payment-terms-body = Devam etmeden önce satıcının ödeme koşullarını okuyup kabul edin.
payment-terms-body-recurring = Bu, düzenli olarak tekrarlanan bir ödeme. Devam etmeden önce tekrarlanan ödeme koşullarını okuyup kabul edin.
payment-terms-read = Ödeme koşullarını tarayıcıda oku
payment-terms-accept = Ödeme koşullarını kabul ediyorum
payment-terms-group = Ödeme koşullarının kabulü

## Ödeme: sipariş bilgileri

payment-order-heading = Sipariş bilgileri
payment-order-body = Satıcının faturayı işleyebilmesi için bu bilgiler gerekiyor.
payment-order-name = Ad soyad
payment-order-phone = Telefon numarası
payment-order-email = E-posta adresi
payment-order-country = Teslimat ülke kodu
payment-order-state = Teslimat ili veya bölgesi (varsa)
payment-order-city = Teslimat şehri
payment-order-street1 = Teslimat adresi, 1. satır
payment-order-street2 = Teslimat adresi, 2. satır (isteğe bağlı)
payment-order-postal = Teslimat posta kodu
payment-order-save = Sipariş bilgilerini kaydet
payment-order-save-subtitle = Telegram sonraki bir ödemede bunları sizin için doldurabilir
payment-order-group = Sipariş bilgisi alanları
payment-order-need-name = Adınızı girin
payment-order-need-phone = Telefon numaranızı girin
payment-order-need-email = Geçerli bir e-posta adresi girin
payment-order-need-country = İki harfli teslimat ülke kodunu girin
payment-order-need-city = Teslimat şehrini girin
payment-order-need-street = Teslimat adresinin ilk satırını girin
payment-order-need-postal = Teslimat posta kodunu girin
payment-order-refused = Satıcı sipariş bilgilerini kabul etmedi: { $error }

## Ödeme: teslimat

payment-shipping-method = Teslimat yöntemi
payment-shipping-body = Bir teslimat yöntemi seçin. Seçimi değiştirmek için Yukarı ve Aşağı okları kullanın.
payment-shipping-none = Bir teslimat yöntemi seçin
payment-shipping-option = { $title }, { $amount }

## Ödeme: kart

payment-card-heading = Kart bilgileri
payment-card-body = Kart bilgileri doğrudan Telegram'ın seçtiği ödeme sağlayıcısına gider; Lingram bunları saklamaz.
payment-card-number = Kart numarası
payment-card-expiry = Son kullanma tarihi, ay eğik çizgi yıl
payment-card-security-code = Güvenlik kodu
payment-card-holder = Kart sahibinin adı
payment-card-country = Fatura ülke kodu
payment-card-postal = Fatura posta kodu
payment-card-save = Kartı Telegram'a kaydet
payment-card-save-subtitle = Lingram kart bilgilerini hiçbir zaman saklamaz
payment-card-group = Kart bilgisi alanları

## Ödeme: gözden geçirme ve sonuç
## Gözden geçirme penceresi bu cümleleri art arda okur.

payment-review-heading = Ödemeyi gözden geçirin
payment-review-pay = { $product } için { $amount } ödenecek. Satıcı: { $seller }. Kart: { $card }.
payment-review-pay-unknown-seller = { $product } için satıcıya { $amount } ödenecek. Kart: { $card }.
payment-review-provider = Ödemeyi işleyen: { $provider }.
payment-review-provider-unknown = Ödemeyi ödeme sağlayıcısı işliyor.
payment-review-trust = Yalnızca satıcıya güveniyorsanız devam edin.
payment-pay-amount = { $amount } öde
payment-submitting = Ödeme gönderiliyor
payment-failed = Ödeme başarısız oldu: { $error }
payment-successful = Ödeme başarılı
payment-not-completed = Ödeme tamamlanmadı
payment-total-invalid = Bu faturanın toplam tutarı hesaplanamıyor, bu yüzden ödenemez
payment-verification-not-web = Ödeme sağlayıcısı web sayfası olmayan bir şeyi açmak istedi; bu açılmadı ve ödeme tamamlanmadı
payment-verification-failed = Ödeme doğrulaması açılamadı: { $error }
payment-verification-opened = Ödeme doğrulaması web tarayıcınızda açıldı

payment-method-heading = Nasıl ödemek istersiniz?
payment-method-body = Kayıtlı bir kart, yeni bir kart veya satıcının sunduğu başka bir yolu seçin.
payment-method-new-card = Yeni kart
payment-method-saved = Kayıtlı kart { $card }
payment-web-form-heading = Kart bilgileri
payment-web-unavailable = Ödeme sağlayıcısının kart formu açılamadı: { $error }
payment-web-card = Ödeme sağlayıcısının formundaki kart
payment-web-form-close-heading = Kart formu kapatılsın mı?
payment-web-form-close-body = Forma yazdıklarınız silinir ve hiçbir ödeme yapılmaz.
payment-web-form-close-confirm = Formu kapat
payment-save-card-heading = Bu kart kaydedilsin mi?
payment-save-card-body = Telegram { $card } kartını sonraki ödemeler için saklayabilir. Kullanmak için iki adımlı doğrulama şifreniz gerekir.
payment-save-card-no = Kaydetme
payment-save-card-yes = Kartı kaydet
payment-password-heading = İki adımlı doğrulama şifresi
payment-password-body = { $card } ile ödemek için iki adımlı doğrulama şifrenizi girin. Bundan sonra yarım saat boyunca kayıtlı kartlarla ödeme yapılabilir.
payment-password-field = İki adımlı doğrulama şifresi
payment-password-empty = Şifrenizi girin
payment-password-wrong = Şifre doğru değil
payment-password-failed = Kayıtlı kartla ödeme reddedildi: { $error }
payment-tip-heading = Bahşiş eklensin mi?
payment-tip-body = Satıcı en fazla { $maximum } bahşiş kabul ediyor.
payment-tip-none = Bahşiş yok
payment-tip-other = Başka tutar…
payment-tip-other-heading = Bahşiş tutarı
payment-tip-amount = { $currency } cinsinden bahşiş
payment-tip-not-a-number = Bir tutar girin, örneğin 2,50
payment-tip-too-high = Bu, satıcının kabul ettiğinden fazla
payment-review-tip = Buna { $tip } bahşiş dahildir.
payment-verification-heading = Ödeme doğrulaması
payment-verification-in-app = Bankanız ödemeyi onaylamanızı istiyor. Doğrulama bir Lingram penceresinde açılıyor.
payment-verification-returned = Bankanın doğrulaması bitti. Ödeme gerçekleşince satıcının botu bunu sohbette onaylar.
payment-verification-closed = Bankanın doğrulaması kapatıldı. Tamamladıysanız satıcının botu ödemeyi sohbette onaylar.
