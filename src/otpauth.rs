//! `otpauth://totp/Issuer:label?secret=...&issuer=...` URI ayrıştırma.

use crate::totp::{decode_secret, Algo};
use crate::vault::Account;
use percent_encoding::percent_decode_str;

fn dec(s: &str) -> String {
    percent_decode_str(&s.replace('+', " ")).decode_utf8_lossy().into_owned()
}

pub fn parse(uri: &str) -> anyhow::Result<Account> {
    let rest = uri
        .trim()
        .strip_prefix("otpauth://")
        .ok_or_else(|| anyhow::anyhow!("otpauth:// ile başlamıyor"))?;
    let (kind, rest) = rest.split_once('/').ok_or_else(|| anyhow::anyhow!("eksik etiket"))?;
    if !kind.eq_ignore_ascii_case("totp") {
        anyhow::bail!("yalnızca totp destekleniyor (gelen: {kind})");
    }
    let (label, query) = rest.split_once('?').unwrap_or((rest, ""));
    let label = dec(label);
    let (mut issuer, name) = match label.split_once(':') {
        Some((i, n)) => (i.trim().to_string(), n.trim().to_string()),
        None => (String::new(), label.trim().to_string()),
    };

    let mut secret = None;
    let (mut algo, mut digits, mut period) = (Algo::Sha1, 6u32, 30u64);
    for kv in query.split('&') {
        let Some((k, v)) = kv.split_once('=') else { continue };
        let v = dec(v);
        match k.to_ascii_lowercase().as_str() {
            "secret" => secret = Some(v),
            "issuer" => issuer = v,
            "algorithm" => {
                algo = match v.to_ascii_uppercase().as_str() {
                    "SHA256" => Algo::Sha256,
                    "SHA512" => Algo::Sha512,
                    _ => Algo::Sha1,
                }
            }
            "digits" => digits = v.parse().unwrap_or(6).clamp(6, 8),
            "period" => period = v.parse().unwrap_or(30).max(1),
            _ => {}
        }
    }
    let secret = secret.ok_or_else(|| anyhow::anyhow!("secret parametresi yok"))?;
    decode_secret(&secret)?; // doğrula
    Ok(Account {
        issuer,
        name,
        secret,
        algo,
        digits,
        period,
        title_match: None,
        domains: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_basic() {
        let a = parse("otpauth://totp/GitHub:user%40example.com?secret=GEZDGNBVGY3TQOJQ&issuer=GitHub&digits=8").unwrap();
        assert_eq!(a.issuer, "GitHub");
        assert_eq!(a.name, "user@example.com");
        assert_eq!(a.digits, 8);
    }
    #[test]
    fn rejects_hotp() {
        assert!(parse("otpauth://hotp/x?secret=GEZDGNBV").is_err());
    }
}
