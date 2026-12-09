//! Şifreli kasa. Hesaplar JSON -> XChaCha20-Poly1305. Anahtar rastgele 32 bayt ve
//! Windows DPAPI ile (yalnızca bu kullanıcı + bu bilgisayar) korunur; düz diske yazılmaz.

use crate::totp::{self, Algo};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use zeroize::Zeroize;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub issuer: String,
    pub name: String,
    pub secret: String, // base32
    pub algo: Algo,
    pub digits: u32,
    pub period: u64,
    /// Aktif pencere başlığında geçmesi gereken ifade (yoksa issuer kullanılır).
    #[serde(default)]
    pub title_match: Option<String>,
    /// Tarayıcı eklentisi için alan adları (ör. github.com).
    #[serde(default)]
    pub domains: Vec<String>,
}

impl Account {
    pub fn display(&self) -> String {
        if self.issuer.is_empty() {
            self.name.clone()
        } else if self.name.is_empty() {
            self.issuer.clone()
        } else {
            format!("{} ({})", self.issuer, self.name)
        }
    }
    pub fn code_at(&self, unix: u64) -> anyhow::Result<String> {
        let s = totp::decode_secret(&self.secret)?;
        Ok(totp::totp_at(&s, unix, self.period, self.algo, self.digits))
    }
    /// Simge için alan adı: bağlı ilk alan adı, yoksa bilinen hizmet adından tahmin (yalnızca görsel; otomatik doldurmayı etkilemez).
    pub fn icon_domain(&self) -> Option<String> {
        if let Some(d) = self.domains.first() {
            return Some(d.clone());
        }
        let hay = format!("{} {}", self.issuer, self.name).to_lowercase();
        const KNOWN: &[(&str, &str)] = &[
            ("github", "github.com"), ("gitlab", "gitlab.com"), ("bitbucket", "bitbucket.org"), ("cloudflare", "cloudflare.com"),
            ("spacemail", "spaceship.com"), ("spaceship", "spaceship.com"), ("oracle", "oracle.com"), ("google", "google.com"),
            ("microsoft", "microsoft.com"), ("outlook", "outlook.com"), ("amazon", "amazon.com"), ("aws", "aws.amazon.com"),
            ("discord", "discord.com"), ("dropbox", "dropbox.com"), ("facebook", "facebook.com"), ("instagram", "instagram.com"),
            ("twitter", "x.com"), ("linkedin", "linkedin.com"), ("reddit", "reddit.com"), ("binance", "binance.com"),
            ("coinbase", "coinbase.com"), ("kraken", "kraken.com"), ("namecheap", "namecheap.com"), ("godaddy", "godaddy.com"),
            ("digitalocean", "digitalocean.com"), ("hetzner", "hetzner.com"), ("proton", "proton.me"), ("steam", "steampowered.com"),
            ("epic games", "epicgames.com"), ("paypal", "paypal.com"), ("stripe", "stripe.com"), ("slack", "slack.com"),
            ("notion", "notion.so"), ("npm", "npmjs.com"), ("docker", "docker.com"), ("heroku", "heroku.com"), ("vercel", "vercel.com"),
            ("netlify", "netlify.com"), ("openai", "openai.com"), ("anthropic", "anthropic.com"), ("telegram", "telegram.org"),
            ("twitch", "twitch.tv"), ("apple", "apple.com"), ("yahoo", "yahoo.com"), ("bitwarden", "bitwarden.com"),
        ];
        KNOWN.iter().find(|(k, _)| hay.contains(k)).map(|(_, d)| d.to_string())
    }
    pub fn code(&self) -> anyhow::Result<String> {
        self.code_at(totp::now())
    }
}

/// Veri klasörü: `%APPDATA%\orca2fa`. `ORCA2FA_DATA_DIR` ile değiştirilebilir (testler gerçek kasaya dokunmasın).
pub fn data_dir() -> PathBuf {
    let d = match std::env::var_os("ORCA2FA_DATA_DIR") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("orca2fa"),
    };
    let _ = std::fs::create_dir_all(&d);
    d
}

fn vault_path() -> PathBuf {
    data_dir().join("vault.bin")
}
fn key_path() -> PathBuf {
    data_dir().join("vault.key")
}

// ---------- Anahtar yönetimi: DPAPI (varsayılan) veya ana parola ----------

/// Kasa ana parolayla kilitli ve açık bir oturum yok.
#[derive(Debug)]
pub struct Locked;
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "kasa kilitli (ana parola gerekli)")
    }
}
impl std::error::Error for Locked {}

pub fn is_locked_err(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Locked>().is_some()
}

/// Kilit açıldıktan sonra oturum bu kadar saniye boşta kalırsa yeniden kilitlenir (her kullanımda uzar).
const SESSION_TTL: u64 = 15 * 60;
const KDF_MEM_KIB: u32 = 64 * 1024;

fn lock_path() -> PathBuf {
    data_dir().join("vault.lock")
}
fn session_path() -> PathBuf {
    data_dir().join("session.key")
}

pub fn passphrase_mode() -> bool {
    lock_path().exists()
}

fn read_session() -> Option<[u8; 32]> {
    let mut raw = dpapi::unprotect(&std::fs::read(session_path()).ok()?).ok()?;
    let ok = raw.len() == 40;
    let exp = if ok { u64::from_le_bytes(raw[..8].try_into().ok()?) } else { 0 };
    if !ok || totp::now() > exp {
        raw.zeroize();
        let _ = std::fs::remove_file(session_path());
        return None;
    }
    let mut k = [0u8; 32];
    k.copy_from_slice(&raw[8..]);
    raw.zeroize();
    Some(k)
}

fn write_session(k: &[u8; 32]) {
    let mut raw = (totp::now() + SESSION_TTL).to_le_bytes().to_vec();
    raw.extend_from_slice(k);
    if let Ok(b) = dpapi::protect(&raw) {
        let _ = std::fs::write(session_path(), b);
    }
    raw.zeroize();
}

fn kek(pass: &str, salt: &[u8]) -> anyhow::Result<[u8; 32]> {
    use argon2::{Algorithm, Argon2, Params, Version};
    let params = Params::new(KDF_MEM_KIB, 3, 1, Some(32)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut out = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pass.as_bytes(), salt, &mut out)
        .map_err(|e| anyhow::anyhow!("anahtar türetilemedi: {e}"))?;
    Ok(out)
}

fn load_key() -> anyhow::Result<[u8; 32]> {
    if passphrase_mode() {
        let k = read_session().ok_or(Locked)?;
        write_session(&k); // boşta kalma süresini yenile
        return Ok(k);
    }
    let kp = key_path();
    if kp.exists() {
        let mut raw = dpapi::unprotect(&std::fs::read(&kp)?)?;
        let mut k = [0u8; 32];
        anyhow::ensure!(raw.len() == 32, "bozuk anahtar dosyası");
        k.copy_from_slice(&raw);
        raw.zeroize();
        Ok(k)
    } else {
        anyhow::ensure!(!vault_path().exists(), "kasa var ama anahtar dosyası (vault.key) yok; yedekten geri yükle");
        let mut k = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut k);
        std::fs::write(&kp, dpapi::protect(&k)?)?;
        Ok(k)
    }
}

/// Ana parola modunda kasa şu an kilitli mi?
pub fn is_locked() -> bool {
    passphrase_mode() && read_session().is_none()
}

/// Parolayla kilidi açar ve boşta kalma süreli bir oturum başlatır.
pub fn unlock(pass: &str) -> anyhow::Result<()> {
    let b = std::fs::read(lock_path())?;
    anyhow::ensure!(b.len() == 16 + 24 + 32 + 16, "bozuk kilit dosyası");
    let (salt, rest) = b.split_at(16);
    let (nonce, ct) = rest.split_at(24);
    let mut kk = kek(pass, salt)?;
    let c = XChaCha20Poly1305::new((&kk).into());
    kk.zeroize();
    let mut key_raw = c.decrypt(XNonce::from_slice(nonce), ct).map_err(|_| anyhow::anyhow!("yanlış parola"))?;
    let mut k = [0u8; 32];
    k.copy_from_slice(&key_raw);
    key_raw.zeroize();
    write_session(&k);
    k.zeroize();
    Ok(())
}

/// Oturumu hemen sonlandırır.
pub fn lock() {
    let _ = std::fs::remove_file(session_path());
}

/// DPAPI modundan ana parola moduna geçer. Kasa içeriği değişmez; yalnızca anahtar parolayla sarılır.
pub fn set_passphrase(pass: &str) -> anyhow::Result<()> {
    anyhow::ensure!(!passphrase_mode(), "ana parola zaten ayarlı (önce `passphrase remove`)");
    anyhow::ensure!(pass.chars().count() >= 8, "parola en az 8 karakter olmalı");
    let mut key = load_key()?;
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let mut kk = kek(pass, &salt)?;
    let c = XChaCha20Poly1305::new((&kk).into());
    kk.zeroize();
    let ct = c.encrypt(XNonce::from_slice(&nonce), key.as_slice()).map_err(|_| anyhow::anyhow!("şifreleme hatası"))?;
    let mut out = salt.to_vec();
    out.extend_from_slice(&nonce);
    out.extend(ct);
    let tmp = lock_path().with_extension("tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, lock_path())?;
    let _ = std::fs::remove_file(key_path()); // artık yalnızca parolayla açılır
    write_session(&key);
    key.zeroize();
    Ok(())
}

/// Ana parolayı kaldırıp DPAPI moduna döner.
pub fn remove_passphrase(pass: &str) -> anyhow::Result<()> {
    anyhow::ensure!(passphrase_mode(), "ana parola ayarlı değil");
    unlock(pass)?;
    let mut key = read_session().ok_or(Locked)?;
    std::fs::write(key_path(), dpapi::protect(&key)?)?;
    key.zeroize();
    let _ = std::fs::remove_file(lock_path());
    lock();
    Ok(())
}

/// Kasayı okur; dosya yoksa boş liste döner.
pub fn load() -> anyhow::Result<Vec<Account>> {
    let p = vault_path();
    if !p.exists() {
        return Ok(vec![]);
    }
    let blob = std::fs::read(&p)?;
    anyhow::ensure!(blob.len() > 24, "bozuk kasa");
    let mut key = load_key()?;
    let c = XChaCha20Poly1305::new((&key).into());
    key.zeroize();
    let (nonce, ct) = blob.split_at(24);
    let mut plain = c
        .decrypt(XNonce::from_slice(nonce), ct)
        .map_err(|_| anyhow::anyhow!("kasa çözülemedi (anahtar farklı kullanıcı/PC'ye ait olabilir)"))?;
    let accounts = serde_json::from_slice(&plain);
    plain.zeroize();
    Ok(accounts?)
}

/// Atomik yazma: geçici dosya + yeniden adlandırma.
pub fn save(accounts: &[Account]) -> anyhow::Result<()> {
    let mut key = load_key()?;
    let c = XChaCha20Poly1305::new((&key).into());
    key.zeroize();
    let mut nonce = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let mut plain = serde_json::to_vec(accounts)?;
    let ct = c
        .encrypt(XNonce::from_slice(&nonce), plain.as_slice())
        .map_err(|_| anyhow::anyhow!("şifreleme hatası"))?;
    plain.zeroize();
    let mut out = nonce.to_vec();
    out.extend(ct);
    let tmp = vault_path().with_extension("tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, vault_path())?;
    Ok(())
}

#[cfg(windows)]
mod dpapi {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB,
    };

    fn run(
        data: &[u8],
        f: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> windows::core::Result<()>,
    ) -> anyhow::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        f(&input, &mut out).map_err(|e| anyhow::anyhow!("DPAPI hatası: {e}"))?;
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
        unsafe {
            let _ = LocalFree(HLOCAL(out.pbData as *mut _));
        }
        Ok(v)
    }

    pub fn protect(data: &[u8]) -> anyhow::Result<Vec<u8>> {
        run(data, |i, o| unsafe { CryptProtectData(i, None, None, None, None, 0, o) })
    }
    pub fn unprotect(data: &[u8]) -> anyhow::Result<Vec<u8>> {
        run(data, |i, o| unsafe { CryptUnprotectData(i, None, None, None, None, 0, o) })
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(_: &[u8]) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("yalnızca Windows destekleniyor")
    }
    pub fn unprotect(_: &[u8]) -> anyhow::Result<Vec<u8>> {
        anyhow::bail!("yalnızca Windows destekleniyor")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passphrase_lifecycle() {
        let dir = std::env::temp_dir().join(format!("orca2fa-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("ORCA2FA_DATA_DIR", &dir);

        let acct = Account {
            issuer: "X".into(),
            name: "y".into(),
            secret: "GEZDGNBVGY3TQOJQ".into(),
            algo: Algo::Sha1,
            digits: 6,
            period: 30,
            title_match: None,
            domains: vec![],
        };
        save(&[acct]).unwrap();
        assert_eq!(load().unwrap().len(), 1);
        assert!(!passphrase_mode());

        assert!(set_passphrase("kısa").is_err());
        set_passphrase("doğru at pil zımba").unwrap();
        assert!(passphrase_mode() && !is_locked(), "ayarladıktan sonra oturum açık olmalı");
        assert!(!key_path().exists(), "DPAPI anahtarı silinmeli");
        assert_eq!(load().unwrap().len(), 1);

        lock();
        assert!(is_locked());
        assert!(is_locked_err(&load().unwrap_err()));
        assert!(is_locked_err(&save(&[]).unwrap_err()));
        assert!(unlock("yanlış parola!").is_err());
        assert!(is_locked());
        unlock("doğru at pil zımba").unwrap();
        assert_eq!(load().unwrap().len(), 1);

        remove_passphrase("doğru at pil zımba").unwrap();
        assert!(!passphrase_mode() && key_path().exists());
        assert_eq!(load().unwrap().len(), 1, "içerik parola modundan sonra da okunabilmeli");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
