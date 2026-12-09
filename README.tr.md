<div align="center">

<img src="extension/icons/icon128.png" width="84" alt="orca2fa logosu">

# orca2fa

**Windows için küçük, yalnızca yerelde çalışan TOTP doğrulayıcı.**<br>
Genel kısayolla otomatik yazma · tray popup'ı · Chrome/Edge eklentisi · şifreli kasa

[English](README.md) · [Türkçe](README.tr.md)

</div>

<p align="center">
  <img src="docs/img/popup-dark.png" width="330" alt="Masaüstü popup, koyu tema">
  &nbsp;&nbsp;
  <img src="docs/img/popup-light.png" width="330" alt="Masaüstü popup, açık tema">
</p>

Bulut yok, hesap yok, telemetri yok. Sırların bilgisayarından çıkmaz. Ağ trafiği yalnızca isteğe bağlı site simgesi
indirmesinden ibarettir ([Gizlilik](#gizlilik)).

## Özellikler

- **Hafif.** Boştayken yaklaşık 2 MB özel bellek ve ~%0 işlemci. Tray süreci GUI kütüphanesi taşımaz, popup gerektiğinde açılıp
  kapanan ayrı bir süreçtir. Hepsi tek bir ~4 MB çalıştırılabilir dosyadır.
- **Genel kısayol** (varsayılan `Ctrl+Alt+O`). Bulunduğun pencerenin başlığına bakar, uygun hesabı bulur ve kodu senin yerine
  **yazar**. Karar veremezse popup'ı açar.
- **Popup** sistem tepsisinin hemen üstünde açılır: anında arama, akıcı geri sayım halkaları (süre bitiminde sarı ve kırmızı),
  site simgeleri, koyu/açık tema, hesap düzenleme.
- **Chrome / Edge eklentisi:** araç çubuğu simgesi ve açılır pencere, ayrıca 2FA alanlarını (altı kutulu rakam alanları
  dahil) otomatik doldurma. Yalnızca **senin** bir hesaba bağladığın alan adlarında doldurur.
- **İçe aktarma:** `otpauth://` bağlantıları, Google Authenticator dışa aktarma QR'ı, Aegis ve 2FAS (düz *ve* şifreli), QR
  görselleri. Parola korumalı yedek alma.
- **Şifreli kasa.** XChaCha20-Poly1305; anahtar Windows DPAPI ile ya da isteğe bağlı olarak ana parola (Argon2id) ile korunur.
- **Pano güvenliği.** Kopyalanan kodlar Windows pano geçmişine ve bulut panosuna alınmaz, 30 sn sonra silinir.

<p align="center">
  <img src="docs/img/extension-dark.png" width="300" alt="Tarayıcı eklentisi, koyu tema">
  &nbsp;&nbsp;
  <img src="docs/img/extension-light.png" width="300" alt="Tarayıcı eklentisi, açık tema">
</p>

## Kurulum

Gerekenler: Windows 10/11 ve [Rust](https://rustup.rs) (MSVC araç zinciri).

```powershell
cargo build --release
.\target\release\orca2fa.exe install
```

`install` uygulamayı `%LOCALAPPDATA%\orca2fa` içine kopyalar, eklentiyi açar, Chrome/Edge native messaging kaydını yazar,
Windows ile başlatmayı açar, masaüstüne simgeli bir kısayol koyar ve tray sürecini başlatır. `%APPDATA%\orca2fa` içindeki
kasana kurulum ve kaldırma dokunmaz.

**Tarayıcı eklentisi (bir kez):** `chrome://extensions` → *Geliştirici modu* → *Paketlenmemiş öğe yükle* →
`%LOCALAPPDATA%\orca2fa\extension` klasörünü seç.

> Windows 11 yeni tray simgelerini gizli simgeler paneline (`^`) koyar. Görünür kalması için orca2fa simgesini görev çubuğuna sürükle.

## Kullanım

```text
orca2fa import <dosya>               Hesapları içe aktar (QR görseli, JSON, metin; şifreliyse parola sorar)
orca2fa list                         Hesaplar ve güncel kodlar
orca2fa domain <arama> github.com    Hesabı alan adına bağla (eklenti yalnızca burada doldurur)
orca2fa export yedek.o2fb            Parola korumalı yedek
orca2fa restore yedek.o2fb           Yedekten geri yükle
orca2fa passphrase set               İsteğe bağlı ana parola
orca2fa hotkey ctrl+alt+k            Genel kısayolu değiştir
orca2fa theme auto|dark|light        Popup teması
orca2fa uninstall                    Kurulumu kaldır (kasa silinmez)
```

Popup'ta: `↑` `↓` seç, `Enter` yaz (kısayolla açıldıysa) veya kopyala, `Shift+Enter` kopyala, `F2` düzenle, `Esc` kapat.
Tray simgesine sol tık popup'ı açar, sağ tık menüyü açar.

**Masaüstü programları.** Otomatik algılama yok, bilerek: kısayola basarsın. Pencere başlığı hesabın hizmet adıyla (veya
düzenleme ekranındaki *pencere başlığı* alanıyla) eşleşirse kod hemen yazılır, aksi halde popup açılır. Windows, normal
bir süreçten yönetici olarak çalışan pencerelere yazmaya izin vermez.

## Nasıl çalışır

| Parça | Ne yapar |
|---|---|
| `src/totp.rs`, `otpauth.rs` | RFC 6238 (SHA-1/256/512) ve `otpauth://` ayrıştırma |
| `src/vault.rs` | XChaCha20-Poly1305 kasa; anahtar DPAPI veya Argon2id ana parolasıyla sarılı |
| `src/daemon.rs`, `autotype.rs` | Tray, genel kısayol, `SendInput` ile yazma |
| `src/popup.rs`, `icons.rs` | egui/glow popup (ayrı süreç), site simgesi önbelleği |
| `src/native_host.rs`, `extension/` | Chrome/Edge native messaging köprüsü, içerik betiği, araç çubuğu penceresi |
| `src/importers.rs`, `backup.rs` | İçe aktarma ve şifreli yedek |
| `src/bin/orca2fa-gui.rs` | Kısayol ve otomatik başlatmanın kullandığı pencere açmayan başlatıcı |

## Gizlilik

Bir hesabın bağlı alan adı varsa (ya da hizmet adı bilinen bir siteyse) simgesi **o sitenin kendi** `favicon.ico` /
`<link rel="icon">` dosyasından indirilir ve `%APPDATA%\orca2fa\icons` içinde önbelleklenir. Üçüncü taraf simge servisi
kullanılmaz, hesap bilgisi gönderilmez. İndirme başarısız olursa harf rozeti gösterilir. `icons` klasörünü istediğin zaman
silebilirsin. Simge tahmini yalnızca görseldir, otomatik doldurmayı hiçbir zaman etkilemez.

## Güvenlik

Tehdit modelinin tamamı için [SECURITY.md](SECURITY.md)'ye bak. Kısaca: kasa, dosyaların çalınmasına ve diğer Windows
kullanıcılarına karşı korur; **senin adına çalışan zararlı yazılıma karşı korumaz**. Şifreli bir `export` yedeğini başka bir
yerde sakla.

## Geliştirme

```powershell
cargo test
```

Testler gerçek kasana dokunmaz. Elle denemeler için `ORCA2FA_DATA_DIR` (kasa) ve `ORCA2FA_INSTALL_DIR` (kurulum) ortam
değişkenlerini atılabilir klasörlere yönlendir.

**Fork'layanlar için:** eklentinin kimliği `extension/manifest.json` içindeki `key` alanından türer ve `src/native_host.rs`
içindeki `EXT_ID` ile eşleşmelidir. Kendi kopyanı yayınlıyorsan yeni bir anahtar üret ve ikisini birlikte güncelle; aksi
halde köprü senin eklentini reddeder.

## Lisans

[MIT](LICENSE)
