# orca2fa

Hafif, yerel ve açık kaynaklı bir **TOTP 2FA doğrulayıcısı** (Windows). Bulut yok, hesap yok, telemetri yok:
sırlar yalnızca bu bilgisayarda, şifreli bir kasada durur.

- **Arka planda ~2 MB özel bellek, ~0 CPU.** Tray süreci GUI kütüphanesi taşımaz; popup ayrı bir süreç olarak açılır ve kapanır.
- **Genel kısayol** (varsayılan `Ctrl+Alt+O`): aktif pencerenin başlığına göre doğru hesabı bulup kodu oraya yazar.
- **Popup:** sağ altta (tepsinin üstünde) açılır; arama, akıcı halka zamanlayıcı, koyu/açık tema, hesap düzenleme, site simgeleri.
- **Chrome/Edge eklentisi:** 2FA alanını algılar ve yalnızca hesaba bağladığın alan adında doldurur (taklit alan adlarında doldurmaz).
- **İçe aktarma:** `otpauth://` bağlantıları, Google Authenticator toplu QR'ı, Aegis, 2FAS (düz veya şifreli), QR görselleri.
- **Parola korumalı yedek** ve isteğe bağlı **ana parola**.

> Durum: kişisel kullanım için yazıldı. Sınırlar için [SECURITY.md](SECURITY.md)'ye bak.

## Kurulum

Gereken: Windows 10/11, [Rust](https://rustup.rs) (MSVC araç zinciri).

```powershell
cargo build --release
.\target\release\orca2fa.exe install
```

`install` şunları yapar: exe'yi (ve pencere açmayan başlatıcı `orca2fa-gui.exe`'yi) `%LOCALAPPDATA%\orca2fa` içine kopyalar, masaüstüne simgeli kısayol koyar, eklenti dosyalarını açar, Chrome/Edge için
native messaging kaydını yazar, Windows ile başlatmayı açar ve arka planı başlatır. Kasan (`%APPDATA%\orca2fa`)
kurulumdan ve `uninstall`'dan etkilenmez.

**Tarayıcı eklentisi (bir kez):** `chrome://extensions` → Geliştirici modu → "Paketlenmemiş öğe yükle" →
`%LOCALAPPDATA%\orca2fa\extension`.

## Kullanım

```text
orca2fa import <dosya>                   Hesapları içe aktar (QR görseli, JSON, metin; şifreliyse parola sorar)
orca2fa list                             Hesaplar ve güncel kodlar
orca2fa domain <arama> github.com        Hesabı alan adına bağla (eklenti yalnızca burada doldurur)
orca2fa export yedek.o2fb                Parola korumalı yedek
orca2fa restore yedek.o2fb               Yedekten geri yükle
orca2fa passphrase set                   İsteğe bağlı ana parola
orca2fa hotkey ctrl+alt+k                Kısayolu değiştir
orca2fa theme auto|dark|light            Popup teması
orca2fa uninstall                        Kurulumu kaldır (kasa silinmez)
```

Popup'ta: `↑↓` seç, `Enter` yaz (kısayolla açıldıysa) veya kopyala, `Shift+Enter` kopyala, `F2` düzenle, `Esc` kapat.
Kopyalanan kod Windows pano geçmişine/bulut panosuna alınmaz ve 30 sn sonra panodan silinir.

### Masaüstü programlarında otomatik doldurma

Otomatik algılama yok, bilerek: Ctrl+Alt+O'ya basarsın. Pencere başlığı hesabın hizmet adıyla (veya düzenleme
ekranındaki "Pencere başlığı" alanıyla) eşleşirse kod hemen yazılır, aksi halde popup açılır. Yönetici olarak
çalışan pencerelere Windows normal süreçten yazmaya izin vermez.

## Nasıl çalışır

| Parça | Ne yapar |
|---|---|
| `src/totp.rs`, `otpauth.rs` | RFC 6238 (SHA1/256/512) ve `otpauth://` ayrıştırma |
| `src/vault.rs` | XChaCha20-Poly1305 kasa; anahtar DPAPI ile veya Argon2id ana parolasıyla sarılı |
| `src/daemon.rs`, `autotype.rs` | Tray, genel kısayol, `SendInput` ile yazma |
| `src/popup.rs` | egui/glow popup (ayrı süreç) |
| `src/native_host.rs`, `extension/` | Chrome/Edge native messaging köprüsü ve içerik betiği |
| `src/importers.rs`, `backup.rs` | İçe aktarma ve şifreli yedek |

## Geliştirme

```powershell
cargo test
```

Testler gerçek kasana dokunmaz; manuel denemeler için `ORCA2FA_DATA_DIR` (kasa) ve `ORCA2FA_INSTALL_DIR` (kurulum)
ortam değişkenleriyle ayrı klasör kullan.

**Fork'layanlar için:** eklentinin kimliği `extension/manifest.json` içindeki `key` alanından türer ve
`src/native_host.rs` içindeki `EXT_ID` ile eşleşmelidir. Kendi kopyanı yayınlıyorsan yeni bir anahtar üret
ve ikisini birlikte güncelle; aksi halde tarayıcı köprüsü senin eklentini reddeder.

## Lisans

[MIT](LICENSE)

## Site simgeleri ve gizlilik

Hesabın alan adı varsa (veya hizmet adı yaygın bir siteyse) simge, o sitenin kendi `favicon.ico` / `<link rel="icon">` dosyasından
indirilir ve `%APPDATA%\orca2fa\icons` içinde önbelleklenir. Üçüncü taraf servis kullanılmaz; istek yalnızca zaten hesabın olduğu
siteye gider. İndirilemezse harf rozeti gösterilir. Simge tahmini yalnızca görseldir, otomatik doldurmayı etkilemez.
