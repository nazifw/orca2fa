//! Diğer uygulamalardan içe aktarma. Biçim otomatik algılanır:
//!  - metin: satır başına `otpauth://totp/...` ve/veya `otpauth-migration://offline?data=...`
//!  - Google Authenticator "hesapları dışa aktar" QR'ı (otpauth-migration)
//!  - Aegis düz (şifresiz) JSON dışa aktarımı
//!  - 2FAS düz (şifresiz) yedeği
//!  - QR içeren PNG/JPEG görsel
//! HOTP ve desteklenmeyen türler atlanır ve rapora yazılır.

use crate::otpauth;
use crate::totp::{decode_secret, Algo};
use crate::vault::Account;
use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use data_encoding::{BASE32_NOPAD, BASE64, BASE64_NOPAD, HEXLOWER_PERMISSIVE};
use percent_encoding::percent_decode_str;
use serde_json::Value;

/// Yedek şifreli; çağıran parolayı sorup `*_pw` fonksiyonlarıyla yeniden denemeli.
#[derive(Debug)]
pub struct NeedsPassword(pub &'static str);
impl std::fmt::Display for NeedsPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} yedeği şifreli, parola gerekli", self.0)
    }
}
impl std::error::Error for NeedsPassword {}

pub fn needs_password(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NeedsPassword>().is_some()
}

#[derive(Default)]
pub struct Report {
    pub accounts: Vec<Account>,
    pub skipped: Vec<String>,
}

fn acct(issuer: &str, name: &str, secret: &str, algo: Algo, digits: u32, period: u64) -> anyhow::Result<Account> {
    decode_secret(secret)?;
    Ok(Account {
        issuer: issuer.trim().to_string(),
        name: name.trim().to_string(),
        secret: secret.split_whitespace().collect::<String>().to_uppercase(),
        algo,
        digits: digits.clamp(6, 8),
        period: period.max(1),
        title_match: None,
        domains: vec![],
    })
}

fn algo_from(s: &str) -> Algo {
    match s.to_ascii_uppercase().as_str() {
        "SHA256" => Algo::Sha256,
        "SHA512" => Algo::Sha512,
        _ => Algo::Sha1,
    }
}

// ---------- Google Authenticator (protobuf) ----------

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let byte = *b.get(*i)?;
        *i += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

/// Alan listesi: (alan_no, tel_tipi, varint_değeri, bayt_dilimi)
fn fields(b: &[u8]) -> Option<Vec<(u64, u64, u64, &[u8])>> {
    let (mut i, mut out) = (0, vec![]);
    while i < b.len() {
        let tag = varint(b, &mut i)?;
        match tag & 7 {
            0 => out.push((tag >> 3, 0, varint(b, &mut i)?, &b[0..0])),
            2 => {
                let len = varint(b, &mut i)? as usize;
                let s = b.get(i..i.checked_add(len)?)?;
                i += len;
                out.push((tag >> 3, 2, 0, s));
            }
            _ => return None,
        }
    }
    Some(out)
}

pub fn parse_migration(uri: &str, rep: &mut Report) -> anyhow::Result<()> {
    let data = uri
        .split_once("data=")
        .map(|(_, d)| d.split('&').next().unwrap_or(""))
        .ok_or_else(|| anyhow::anyhow!("data parametresi yok"))?;
    let data = percent_decode_str(&data.replace(' ', "+")).decode_utf8_lossy().into_owned();
    let cleaned = data.trim_end_matches('=').replace('-', "+").replace('_', "/");
    let raw = BASE64_NOPAD
        .decode(cleaned.as_bytes())
        .map_err(|e| anyhow::anyhow!("base64 çözülemedi: {e}"))?;
    let top = fields(&raw).ok_or_else(|| anyhow::anyhow!("bozuk protobuf"))?;
    for (no, wt, _, body) in top {
        if no != 1 || wt != 2 {
            continue; // version, batch_size vb.
        }
        let (mut secret, mut name, mut issuer) = (vec![], String::new(), String::new());
        let (mut algo, mut digits, mut kind) = (Algo::Sha1, 6u32, 2u64);
        for (f, w, v, b) in fields(body).ok_or_else(|| anyhow::anyhow!("bozuk kayıt"))? {
            match (f, w) {
                (1, 2) => secret = b.to_vec(),
                (2, 2) => name = String::from_utf8_lossy(b).into_owned(),
                (3, 2) => issuer = String::from_utf8_lossy(b).into_owned(),
                (4, 0) => {
                    algo = match v {
                        2 => Algo::Sha256,
                        3 => Algo::Sha512,
                        _ => Algo::Sha1,
                    }
                }
                (5, 0) => digits = if v == 2 { 8 } else { 6 },
                (6, 0) => kind = v,
                _ => {}
            }
        }
        // Google, issuer'ı bazen "Issuer:hesap" biçiminde name içinde tutar.
        if issuer.is_empty() {
            if let Some((i, n)) = name.split_once(':') {
                issuer = i.trim().to_string();
                name = n.trim().to_string();
            }
        }
        if kind != 2 {
            rep.skipped.push(format!("{issuer} {name}: yalnızca TOTP destekleniyor"));
            continue;
        }
        rep.accounts.push(acct(&issuer, &name, &BASE32_NOPAD.encode(&secret), algo, digits, 30)?);
    }
    Ok(())
}

// ---------- JSON biçimleri ----------

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}
fn n(v: &Value, k: &str, d: u64) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(d)
}

fn parse_json(v: &Value, rep: &mut Report, pass: Option<&str>) -> anyhow::Result<bool> {
    // Aegis: {"version":1,"header":{...},"db":{"entries":[...]}}
    if let Some(entries) = v.pointer("/db/entries").and_then(Value::as_array) {
        for e in entries {
            let info = &e["info"];
            if s(e, "type") != "totp" {
                rep.skipped.push(format!("{} {}: yalnızca TOTP destekleniyor", s(e, "issuer"), s(e, "name")));
                continue;
            }
            rep.accounts.push(acct(s(e, "issuer"), s(e, "name"), s(info, "secret"), algo_from(s(info, "algo")), n(info, "digits", 6) as u32, n(info, "period", 30))?);
        }
        return Ok(true);
    }
    // Aegis şifreli: db bir string (base64 AES-GCM)
    if v.get("header").is_some() && v.get("db").map(Value::is_string).unwrap_or(false) {
        let pass = pass.ok_or(NeedsPassword("Aegis"))?;
        let db = aegis_decrypt(v, pass)?;
        return parse_json(&serde_json::json!({ "db": db }), rep, None);
    }
    // 2FAS: {"services":[{"name","secret","otp":{"issuer","account","digits","period","algorithm","tokenType"}}]}
    if let Some(services) = v.get("services").and_then(Value::as_array) {
        for e in services {
            let otp = &e["otp"];
            let issuer = if s(otp, "issuer").is_empty() { s(e, "name") } else { s(otp, "issuer") };
            if !s(otp, "tokenType").is_empty() && !s(otp, "tokenType").eq_ignore_ascii_case("TOTP") {
                rep.skipped.push(format!("{issuer}: yalnızca TOTP destekleniyor"));
                continue;
            }
            rep.accounts.push(acct(issuer, s(otp, "account"), s(e, "secret"), algo_from(s(otp, "algorithm")), n(otp, "digits", 6) as u32, n(otp, "period", 30))?);
        }
        return Ok(true);
    }
    // Düz "accounts" dizisi (ör. authenticator-backup-*.json): {"accounts":[{"issuer","name","secret","algorithm","digits","period"}]}
    if let Some(list) = v.get("accounts").and_then(Value::as_array) {
        if list.iter().any(|e| e.get("secret").is_some()) {
            for e in list {
                if s(e, "secret").is_empty() {
                    rep.skipped.push(format!("{}: sır yok", s(e, "issuer")));
                    continue;
                }
                let issuer = if s(e, "issuer").is_empty() { s(e, "name") } else { s(e, "issuer") };
                let name = if s(e, "name") == issuer { "" } else { s(e, "name") };
                rep.accounts.push(acct(issuer, name, s(e, "secret"), algo_from(s(e, "algorithm")), n(e, "digits", 6) as u32, n(e, "period", 30))?);
            }
            return Ok(true);
        }
    }
    if let Some(enc) = v.get("servicesEncrypted").and_then(Value::as_str) {
        let pass = pass.ok_or(NeedsPassword("2FAS"))?;
        let services = twofas_decrypt(enc, pass)?;
        let services = if services.is_array() { services } else { services.get("services").cloned().unwrap_or(Value::Null) };
        return parse_json(&serde_json::json!({ "services": services }), rep, None);
    }
    Ok(false)
}

// ---------- Şifreli yedekler ----------

fn aes_gcm_open(key: &[u8], nonce: &[u8], ct_and_tag: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(key.len() == 32 && nonce.len() == 12, "geçersiz anahtar/nonce uzunluğu");
    Aes256Gcm::new_from_slice(key)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .decrypt(Nonce::from_slice(nonce), ct_and_tag)
        .map_err(|_| anyhow::anyhow!("yanlış parola veya bozuk yedek"))
}

fn hex(v: &Value, k: &str) -> anyhow::Result<Vec<u8>> {
    HEXLOWER_PERMISSIVE.decode(s(v, k).as_bytes()).map_err(|_| anyhow::anyhow!("bozuk yedek: `{k}` alanı hex değil"))
}

/// Aegis (vault v1): parola slotu (type 1) scrypt ile ana anahtarı açar; ana anahtar db'yi AES-256-GCM ile açar.
fn aegis_decrypt(v: &Value, pass: &str) -> anyhow::Result<Value> {
    let slots = v.pointer("/header/slots").and_then(Value::as_array).ok_or_else(|| anyhow::anyhow!("bozuk Aegis yedeği: slot yok"))?;
    let mut master: Option<Vec<u8>> = None;
    for slot in slots.iter().filter(|sl| sl.get("type").and_then(Value::as_u64) == Some(1)) {
        let (n, r, p) = (n(slot, "n", 32768), n(slot, "r", 8) as u32, n(slot, "p", 1) as u32);
        anyhow::ensure!(n.is_power_of_two() && n >= 2, "geçersiz scrypt n");
        let params = scrypt::Params::new(n.trailing_zeros() as u8, r, p, 32).map_err(|e| anyhow::anyhow!("scrypt parametresi: {e}"))?;
        let mut dk = [0u8; 32];
        scrypt::scrypt(pass.as_bytes(), &hex(slot, "salt")?, &params, &mut dk).map_err(|e| anyhow::anyhow!("scrypt: {e}"))?;
        let kp = &slot["key_params"];
        let mut ct = hex(slot, "key")?;
        ct.extend(hex(kp, "tag")?);
        if let Ok(m) = aes_gcm_open(&dk, &hex(kp, "nonce")?, &ct) {
            master = Some(m);
            break;
        }
    }
    let master = master.ok_or_else(|| anyhow::anyhow!("yanlış parola"))?;
    let params = &v["header"]["params"];
    let mut ct = BASE64.decode(s(v, "db").as_bytes()).map_err(|_| anyhow::anyhow!("bozuk Aegis yedeği: db base64 değil"))?;
    ct.extend(hex(params, "tag")?);
    let plain = aes_gcm_open(&master, &hex(params, "nonce")?, &ct)?;
    serde_json::from_slice(&plain).map_err(|e| anyhow::anyhow!("Aegis içeriği okunamadı: {e}"))
}

/// 2FAS: "servicesEncrypted" = base64(şifreli) : base64(salt) : base64(iv); PBKDF2-HMAC-SHA256 (10000), AES-256-GCM.
fn twofas_decrypt(enc: &str, pass: &str) -> anyhow::Result<Value> {
    let parts: Vec<&str> = enc.split(':').collect();
    anyhow::ensure!(parts.len() == 3, "bozuk 2FAS yedeği: servicesEncrypted biçimi tanınmadı");
    let d = |x: &str| BASE64.decode(x.trim().as_bytes()).map_err(|_| anyhow::anyhow!("bozuk 2FAS yedeği: base64 hatası"));
    let (ct, salt, iv) = (d(parts[0])?, d(parts[1])?, d(parts[2])?);
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(pass.as_bytes(), &salt, 10_000, &mut key);
    let plain = aes_gcm_open(&key, &iv, &ct)?;
    serde_json::from_slice(&plain).map_err(|e| anyhow::anyhow!("2FAS içeriği okunamadı: {e}"))
}

// ---------- Genel giriş noktaları ----------

pub fn from_text(text: &str, rep: &mut Report) -> anyhow::Result<()> {
    from_text_pw(text, rep, None)
}

pub fn from_text_pw(text: &str, rep: &mut Report, pass: Option<&str>) -> anyhow::Result<()> {
    let t = text.trim();
    if t.starts_with('{') {
        let v: Value = serde_json::from_str(t).map_err(|e| anyhow::anyhow!("JSON okunamadı: {e}"))?;
        if parse_json(&v, rep, pass)? {
            return Ok(());
        }
        anyhow::bail!("tanınmayan JSON biçimi (Aegis ve 2FAS düz dışa aktarımları destekleniyor)");
    }
    let mut found = false;
    for line in t.lines().map(str::trim) {
        if line.starts_with("otpauth-migration://") {
            found = true;
            parse_migration(line, rep)?;
        } else if line.starts_with("otpauth://") {
            found = true;
            match otpauth::parse(line) {
                Ok(a) => rep.accounts.push(a),
                Err(e) => rep.skipped.push(format!("{}: {e}", line.chars().take(40).collect::<String>())),
            }
        }
    }
    anyhow::ensure!(found, "içinde otpauth:// veya otpauth-migration:// bağlantısı bulunamadı");
    Ok(())
}

pub fn from_image(bytes: &[u8], rep: &mut Report) -> anyhow::Result<()> {
    let img = image::load_from_memory(bytes).map_err(|e| anyhow::anyhow!("görsel açılamadı: {e}"))?.to_luma8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut prep = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| img.get_pixel(x as u32, y as u32).0[0]);
    let grids = prep.detect_grids();
    anyhow::ensure!(!grids.is_empty(), "görselde QR kod bulunamadı (daha büyük/net bir görüntü dene)");
    let mut found = false;
    for g in grids {
        if let Ok((_, content)) = g.decode() {
            if from_text(&content, rep).is_ok() {
                found = true;
            }
        }
    }
    anyhow::ensure!(found, "QR okundu ama içinde otpauth bağlantısı yok");
    Ok(())
}

pub fn from_file(path: &str) -> anyhow::Result<Report> {
    from_file_pw(path, None)
}

pub fn from_file_pw(path: &str, pass: Option<&str>) -> anyhow::Result<Report> {
    let bytes = std::fs::read(path)?;
    let mut rep = Report::default();
    let is_img = bytes.starts_with(&[0x89, b'P', b'N', b'G']) || bytes.starts_with(&[0xff, 0xd8]);
    if is_img {
        from_image(&bytes, &mut rep)?;
    } else {
        from_text_pw(&String::from_utf8_lossy(&bytes), &mut rep, pass)?;
    }
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pb_len(field: u8, body: &[u8]) -> Vec<u8> {
        let mut v = vec![field << 3 | 2, body.len() as u8];
        v.extend(body);
        v
    }

    #[test]
    fn google_migration() {
        let mut p = pb_len(1, b"1234567890");
        p.extend(pb_len(2, b"GitHub:me@x.com"));
        p.extend([4 << 3, 1, 5 << 3, 1, 6 << 3, 2]); // SHA1, 6 hane, TOTP
        let mut payload = pb_len(1, &p);
        payload.extend([2 << 3, 1]); // version
        let uri = format!("otpauth-migration://offline?data={}", BASE64_NOPAD.encode(&payload).replace('+', "%2B").replace('/', "%2F"));
        let mut rep = Report::default();
        from_text(&uri, &mut rep).unwrap();
        assert_eq!(rep.accounts.len(), 1);
        assert_eq!(rep.accounts[0].issuer, "GitHub");
        assert_eq!(rep.accounts[0].name, "me@x.com");
        assert_eq!(rep.accounts[0].secret, "GEZDGNBVGY3TQOJQ");
    }

    #[test]
    fn google_skips_hotp() {
        let mut p = pb_len(1, b"1234567890");
        p.extend(pb_len(2, b"x"));
        p.extend([6 << 3, 1]); // HOTP
        let uri = format!("otpauth-migration://offline?data={}", BASE64_NOPAD.encode(&pb_len(1, &p)));
        let mut rep = Report::default();
        from_text(&uri, &mut rep).unwrap();
        assert!(rep.accounts.is_empty());
        assert_eq!(rep.skipped.len(), 1);
    }

    #[test]
    fn aegis_plain() {
        let j = r#"{"version":1,"header":{},"db":{"version":2,"entries":[
            {"type":"totp","name":"me","issuer":"GitHub","info":{"secret":"GEZDGNBVGY3TQOJQ","algo":"SHA256","digits":8,"period":30}},
            {"type":"hotp","name":"old","issuer":"X","info":{"secret":"GEZDGNBVGY3TQOJQ","counter":1}}]}}"#;
        let mut rep = Report::default();
        from_text(j, &mut rep).unwrap();
        assert_eq!(rep.accounts.len(), 1);
        assert_eq!((rep.accounts[0].algo, rep.accounts[0].digits), (Algo::Sha256, 8));
        assert_eq!(rep.skipped.len(), 1);
    }

    #[test]
    fn twofas_plain() {
        let j = r#"{"services":[{"name":"GitHub","secret":"GEZDGNBVGY3TQOJQ","otp":{"account":"me","digits":6,"period":30,"algorithm":"SHA1","tokenType":"TOTP"}}],"schemaVersion":4}"#;
        let mut rep = Report::default();
        from_text(j, &mut rep).unwrap();
        assert_eq!(rep.accounts[0].issuer, "GitHub");
        assert_eq!(rep.accounts[0].name, "me");
    }


    fn seal(key: &[u8], nonce: &[u8], plain: &[u8]) -> Vec<u8> {
        Aes256Gcm::new_from_slice(key).unwrap().encrypt(Nonce::from_slice(nonce), plain).unwrap()
    }

    /// Aegis'in belgelenmiş biçimine göre şifreli bir yedek üretir (testte düşük scrypt maliyeti).
    fn make_aegis(pass: &str) -> String {
        let (salt, master, n1, n2) = ([7u8; 32], [9u8; 32], [1u8; 12], [2u8; 12]);
        let params = scrypt::Params::new(10, 8, 1, 32).unwrap();
        let mut dk = [0u8; 32];
        scrypt::scrypt(pass.as_bytes(), &salt, &params, &mut dk).unwrap();
        let sealed_master = seal(&dk, &n1, &master); // ct || tag(16)
        let (kct, ktag) = sealed_master.split_at(32);
        let db = serde_json::json!({"version":2,"entries":[
            {"type":"totp","name":"me","issuer":"GitHub","info":{"secret":"GEZDGNBVGY3TQOJQ","algo":"SHA1","digits":6,"period":30}}]});
        let sealed_db = seal(&master, &n2, db.to_string().as_bytes());
        let (dct, dtag) = sealed_db.split_at(sealed_db.len() - 16);
        serde_json::json!({"version":1,
            "header":{"slots":[{"type":1,"key":HEXLOWER_PERMISSIVE.encode(kct),
                "key_params":{"nonce":HEXLOWER_PERMISSIVE.encode(&n1),"tag":HEXLOWER_PERMISSIVE.encode(ktag)},
                "n":1024,"r":8,"p":1,"salt":HEXLOWER_PERMISSIVE.encode(&salt)}],
                "params":{"nonce":HEXLOWER_PERMISSIVE.encode(&n2),"tag":HEXLOWER_PERMISSIVE.encode(dtag)}},
            "db":BASE64.encode(dct)})
        .to_string()
    }

    #[test]
    fn accounts_array_format() {
        let j = r#"{"version":"2.0","accounts":[{"issuer":"GitHub","name":"me","secret":"GEZDGNBVGY3TQOJQ","algorithm":"SHA1","digits":6,"period":30},{"issuer":"X","name":"X","secret":"GEZDGNBVGY3TQOJQ"}]}"#;
        let mut rep = Report::default();
        from_text(j, &mut rep).unwrap();
        assert_eq!(rep.accounts.len(), 2);
        assert_eq!(rep.accounts[1].name, "");
    }

    #[test]
    fn aegis_encrypted_roundtrip() {
        let j = make_aegis("doğru parola");
        let mut rep = Report::default();
        let e = from_text(&j, &mut rep).unwrap_err();
        assert!(needs_password(&e), "parola yokken NeedsPassword dönmeli");
        assert!(from_text_pw(&j, &mut Report::default(), Some("yanlış")).is_err());
        from_text_pw(&j, &mut rep, Some("doğru parola")).unwrap();
        assert_eq!(rep.accounts.len(), 1);
        assert_eq!(rep.accounts[0].issuer, "GitHub");
    }

    #[test]
    fn twofas_encrypted_roundtrip() {
        let (salt, iv) = ([3u8; 20], [5u8; 12]);
        let mut key = [0u8; 32];
        pbkdf2::pbkdf2_hmac::<sha2::Sha256>("gizli parola".as_bytes(), &salt, 10_000, &mut key);
        let services = serde_json::json!([{"name":"GitHub","secret":"GEZDGNBVGY3TQOJQ","otp":{"account":"me","digits":6,"period":30,"algorithm":"SHA1","tokenType":"TOTP"}}]);
        let ct = seal(&key, &iv, services.to_string().as_bytes());
        let j = serde_json::json!({"schemaVersion":4,"servicesEncrypted":format!("{}:{}:{}", BASE64.encode(&ct), BASE64.encode(&salt), BASE64.encode(&iv))}).to_string();
        assert!(needs_password(&from_text(&j, &mut Report::default()).unwrap_err()));
        assert!(from_text_pw(&j, &mut Report::default(), Some("yanlış")).is_err());
        let mut rep = Report::default();
        from_text_pw(&j, &mut rep, Some("gizli parola")).unwrap();
        assert_eq!(rep.accounts[0].name, "me");
    }
}

#[cfg(test)]
mod qr_tests {
    use super::*;

    fn qr_png(data: &str) -> Vec<u8> {
        let code = qrcode::QrCode::new(data.as_bytes()).unwrap();
        let (n, scale, quiet) = (code.width(), 6usize, 4usize);
        let side = (n + 2 * quiet) * scale;
        let colors = code.to_colors();
        let mut img = image::GrayImage::from_pixel(side as u32, side as u32, image::Luma([255]));
        for y in 0..n {
            for x in 0..n {
                if colors[y * n + x] == qrcode::Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            img.put_pixel(((x + quiet) * scale + dx) as u32, ((y + quiet) * scale + dy) as u32, image::Luma([0]));
                        }
                    }
                }
            }
        }
        let mut out = std::io::Cursor::new(vec![]);
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn qr_image_roundtrip() {
        let png = qr_png("otpauth://totp/GitHub:me?secret=GEZDGNBVGY3TQOJQ&issuer=GitHub");
        let mut rep = Report::default();
        from_image(&png, &mut rep).unwrap();
        assert_eq!(rep.accounts.len(), 1);
        assert_eq!(rep.accounts[0].issuer, "GitHub");
    }

    #[test]
    fn image_without_qr_fails() {
        let mut out = std::io::Cursor::new(vec![]);
        image::GrayImage::from_pixel(100, 100, image::Luma([255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        assert!(from_image(&out.into_inner(), &mut Report::default()).is_err());
    }
}
