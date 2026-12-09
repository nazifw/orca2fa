//! RFC 6238 TOTP (RFC 4226 HOTP üzerine). SHA1/SHA256/SHA512 destekler.

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algo {
    Sha1,
    Sha256,
    Sha512,
}

/// Base32 sırrını çözer (boşluk, '-' ve '=' toleranslı, büyük/küçük harf duyarsız).
pub fn decode_secret(s: &str) -> anyhow::Result<Vec<u8>> {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .collect::<String>()
        .to_uppercase();
    BASE32_NOPAD
        .decode(cleaned.as_bytes())
        .map_err(|e| anyhow::anyhow!("geçersiz base32 sır: {e}"))
}

fn mac<M: Mac + hmac::digest::KeyInit>(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut m = <M as Mac>::new_from_slice(key).expect("HMAC her anahtar boyunu kabul eder");
    m.update(msg);
    m.finalize().into_bytes().to_vec()
}

pub fn hotp(secret: &[u8], counter: u64, algo: Algo, digits: u32) -> String {
    let msg = counter.to_be_bytes();
    let h = match algo {
        Algo::Sha1 => mac::<Hmac<Sha1>>(secret, &msg),
        Algo::Sha256 => mac::<Hmac<Sha256>>(secret, &msg),
        Algo::Sha512 => mac::<Hmac<Sha512>>(secret, &msg),
    };
    let off = (h[h.len() - 1] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    let code = bin % 10u32.pow(digits);
    format!("{:0width$}", code, width = digits as usize)
}

pub fn totp_at(secret: &[u8], unix: u64, period: u64, algo: Algo, digits: u32) -> String {
    hotp(secret, unix / period, algo, digits)
}

/// Mevcut kodun bitmesine kalan saniye.
pub fn remaining(unix: u64, period: u64) -> u64 {
    period - (unix % period)
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // RFC 6238 Ek-B test vektörleri (8 hane, T = 59).
    #[test]
    fn rfc6238_sha1() {
        assert_eq!(totp_at(b"12345678901234567890", 59, 30, Algo::Sha1, 8), "94287082");
    }
    #[test]
    fn rfc6238_sha256() {
        assert_eq!(
            totp_at(b"12345678901234567890123456789012", 59, 30, Algo::Sha256, 8),
            "46119246"
        );
    }
    #[test]
    fn rfc6238_sha512() {
        let k = b"1234567890123456789012345678901234567890123456789012345678901234";
        assert_eq!(totp_at(k, 59, 30, Algo::Sha512, 8), "90693936");
    }
    #[test]
    fn base32_tolerant() {
        assert_eq!(decode_secret("gezd gnbv-GY3T QOJQ").unwrap(), b"1234567890");
    }
}
