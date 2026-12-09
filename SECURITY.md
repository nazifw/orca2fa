# Güvenlik notları

orca2fa tek kullanıcılı, yerel bir araçtır. Aşağıda neyi koruduğu **ve neyi korumadığı** açıkça yazılıdır.

## Sırlar nerede duruyor

- Hesaplar (`vault.bin`) JSON olarak **XChaCha20-Poly1305** ile şifrelenir; 32 baytlık anahtar rastgele üretilir.
- **Varsayılan mod:** anahtar **Windows DPAPI** ile korunur (`vault.key`). Kasa yalnızca bu Windows kullanıcısı ve
  bu bilgisayarda açılır. Başka bir PC'ye kopyalanan kasa açılmaz; bu yüzden `orca2fa export` ile yedek al.
- **Ana parola modu** (`orca2fa passphrase set`): anahtar **Argon2id** (64 MiB, t=3) ile türetilen bir anahtarla
  sarılır (`vault.lock`), DPAPI anahtarı silinir. Kilit açılınca 15 dakikalık, kullandıkça uzayan bir oturum
  (`session.key`, DPAPI korumalı) tutulur; `orca2fa lock` veya tray menüsü ile hemen kilitlenir.
- **Yedek** (`.o2fb`): Argon2id + XChaCha20-Poly1305, DPAPI'den bağımsız.
- Konum: `%APPDATA%\orca2fa`. Ağ bağlantısı yoktur; telemetri yoktur.

## Neyi KORUMAZ

- **Aynı Windows oturumunda çalışan kötü amaçlı yazılım.** DPAPI, aynı kullanıcı olarak çalışan her programın
  anahtarı çözebilmesi demektir. Ana parola modunda da, kilit açıkken `session.key` aynı düzeyde korunur.
  Ana parola; diske/yedeğe erişen birine, başka kullanıcıya ve uzun süre açık bırakılan oturuma karşı değer katar.
- **Bellekteki kodlar.** Gösterilen/yazılan 6 haneli kod ve popup süreci bellekte kısa süre bulunur.
- **Yönetici (yükseltilmiş) pencereler.** Windows, normal süreçten bu pencerelere girdi göndermeyi engeller;
  orada kod yazılmaz (güvenlik özelliği, hata değil).
- **Parolanı veya DPAPI anahtarını kaybedersen** kasa kurtarılamaz. Yedek al ve yedeği kasadan ayrı sakla.

## Tarayıcı eklentisi

- Chrome/Edge **native messaging** kullanır; ana bilgisayar yalnızca manifestteki `allowed_origins`
  (eklenti kimliği) ile konuşur.
- Eklenti, alan adını sayfanın söylediği değerden değil tarayıcının verdiği `sender.url`'den alır, yalnızca
  `https` kabul eder ve alan adı **tam eşleşme veya alt alan adı** olmalıdır (`evilgithub.com`,
  `github.com.evil.io` eşleşmez).
- Bir alan adına birden fazla hesap bağlıysa yanlış kodu girmemek için **doldurmaz**.
- Eklenti kimliği, repodaki açık anahtardan türer; fork'lar kendi anahtarını üretmelidir (README).

## Pano

Kopyalanan kod pano geçmişine (Win+V), bulut panosuna ve pano izleyicilere "hariç tut" bayraklarıyla verilir ve
30 sn sonra (hâlâ aynıysa) silinir.

## Açık bir sorun bildirmek

Bir güvenlik açığı bulursan lütfen herkese açık bir issue açmadan önce depo sahibine özel olarak bildir
(GitHub "Report a vulnerability" / özel güvenlik danışmanlığı). Sırlarını, kasa dosyalarını veya yedeklerini
rapora ekleme.
