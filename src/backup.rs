//! Parola korumalı taşınabilir yedek. DPAPI'den bağımsızdır: başka bir PC'de
//! `restore` ile açılabilir.
//! Biçim: "O2FB1" | salt(16) | nonce(24) | XChaCha20-Poly1305(JSON). Anahtar: Argon2id(64 MiB, t=3, p=1).

use crate::vault::Account;
use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use rand::RngCore;
use zeroize::Zeroize;

const MAGIC: &[u8] = b"O2FB1";

fn derive(pass: &str, salt: &[u8]) -> anyhow::Result<[u8; 32]> {
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut key = [0u8; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(pass.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow::anyhow!("anahtar türetilemedi: {e}"))?;
    Ok(key)
}

pub fn encrypt(accounts: &[Account], pass: &str) -> anyhow::Result<Vec<u8>> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let mut key = derive(pass, &salt)?;
    let c = XChaCha20Poly1305::new((&key).into());
    key.zeroize();
    let mut plain = serde_json::to_vec(accounts)?;
    let ct = c
        .encrypt(XNonce::from_slice(&nonce), plain.as_slice())
        .map_err(|_| anyhow::anyhow!("şifreleme hatası"))?;
    plain.zeroize();
    let mut out = MAGIC.to_vec();
    out.extend(salt);
    out.extend(nonce);
    out.extend(ct);
    Ok(out)
}

pub fn decrypt(blob: &[u8], pass: &str) -> anyhow::Result<Vec<Account>> {
    anyhow::ensure!(blob.len() > MAGIC.len() + 40 && blob.starts_with(MAGIC), "geçerli bir O2FB1 yedeği değil");
    let b = &blob[MAGIC.len()..];
    let (salt, rest) = b.split_at(16);
    let (nonce, ct) = rest.split_at(24);
    let mut key = derive(pass, salt)?;
    let c = XChaCha20Poly1305::new((&key).into());
    key.zeroize();
    let mut plain = c
        .decrypt(XNonce::from_slice(nonce), ct)
        .map_err(|_| anyhow::anyhow!("yanlış parola veya bozuk yedek"))?;
    let r = serde_json::from_slice(&plain);
    plain.zeroize();
    Ok(r?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::totp::Algo;

    fn acct() -> Account {
        Account {
            issuer: "X".into(),
            name: "y".into(),
            secret: "GEZDGNBVGY3TQOJQ".into(),
            algo: Algo::Sha1,
            digits: 6,
            period: 30,
            title_match: None,
            domains: vec![],
        }
    }

    #[test]
    fn roundtrip_and_wrong_pass() {
        let blob = encrypt(&[acct()], "doğru parola").unwrap();
        assert_eq!(decrypt(&blob, "doğru parola").unwrap().len(), 1);
        assert!(decrypt(&blob, "yanlış").is_err());
    }
}
