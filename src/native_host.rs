//! Chrome/Edge Native Messaging ana bilgisayarı. Tarayıcı bu exe'yi her mesaj için başlatır
//! (ilk argüman `chrome-extension://<id>/`). Protokol: 4 baytlık LE uzunluk + JSON.
//! Kasa her istekte açılır, anahtar bellekte tutulmaz.

use crate::vault::{self, Account};
use serde_json::{json, Value};
use std::io::{Read, Write};

const MAX_MSG: usize = 64 * 1024;
const HOST_NAME: &str = "com.orca2fa.host";
const EXT_ID: &str = "ijlpghnkpddegfndbkmokejfecgfbgop";

/// `host` tam olarak kayıtlı alan adı ya da onun alt alan adı olmalı.
/// ("evilgithub.com", "github.com" ile eşleşmez.)
pub fn host_matches(host: &str, domain: &str) -> bool {
    let (h, d) = (host.to_ascii_lowercase(), domain.trim().trim_start_matches('.').to_ascii_lowercase());
    !d.is_empty() && (h == d || h.ends_with(&format!(".{d}")))
}

fn matching<'a>(accounts: &'a [Account], host: &str) -> Vec<&'a Account> {
    accounts.iter().filter(|a| a.domains.iter().any(|d| host_matches(host, d))).collect()
}

fn handle(req: &Value) -> Value {
    match req.get("op").and_then(Value::as_str) {
        Some("ping") => json!({"ok": true}),
        Some("codes") => {
            let Some(host) = req.get("host").and_then(Value::as_str) else {
                return json!({"ok": false, "error": "host yok"});
            };
            let accounts = match vault::load() {
                Ok(a) => a,
                Err(e) if vault::is_locked_err(&e) => return json!({"ok": false, "error": "locked"}),
                Err(e) => return json!({"ok": false, "error": e.to_string()}),
            };
            let now = crate::totp::now();
            let codes: Vec<Value> = matching(&accounts, host)
                .into_iter()
                .filter_map(|a| {
                    a.code_at(now).ok().map(|c| {
                        json!({"label": a.display(), "code": c, "remaining": crate::totp::remaining(now, a.period)})
                    })
                })
                .collect();
            json!({"ok": true, "codes": codes})
        }
        // Araç çubuğu penceresi için: tüm hesaplar, bu siteyle eşleşenler önde.
        Some("list") => {
            let host = req.get("host").and_then(Value::as_str).unwrap_or("");
            let accounts = match vault::load() {
                Ok(a) => a,
                Err(e) if vault::is_locked_err(&e) => return json!({"ok": false, "error": "locked"}),
                Err(e) => return json!({"ok": false, "error": e.to_string()}),
            };
            let now = crate::totp::now();
            let mut rows: Vec<(bool, Value)> = accounts
                .iter()
                .filter_map(|a| {
                    let m = !host.is_empty() && a.domains.iter().any(|d| host_matches(host, d));
                    a.code_at(now).ok().map(|c| {
                        (m, json!({"issuer": a.issuer, "name": a.name, "label": a.display(), "code": c,
                                   "remaining": crate::totp::remaining(now, a.period), "period": a.period, "match": m,
                                   "domain": a.icon_domain()}))
                    })
                })
                .collect();
            rows.sort_by_key(|(m, _)| !*m); // kararlı sıralama: eşleşenler önce
            json!({"ok": true, "accounts": rows.into_iter().map(|(_, v)| v).collect::<Vec<_>>()})
        }
        Some("open_app") => {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new(std::env::current_exe().unwrap_or_default())
                .arg("popup")
                .creation_flags(0x0800_0000)
                .spawn();
            json!({"ok": true})
        }
        _ => json!({"ok": false, "error": "bilinmeyen işlem"}),
    }
}

pub fn run() -> anyhow::Result<()> {
    let (mut stdin, mut stdout) = (std::io::stdin().lock(), std::io::stdout().lock());
    loop {
        let mut len = [0u8; 4];
        if stdin.read_exact(&mut len).is_err() {
            return Ok(()); // tarayıcı kapattı
        }
        let len = u32::from_le_bytes(len) as usize;
        anyhow::ensure!(len <= MAX_MSG, "mesaj çok büyük");
        let mut buf = vec![0u8; len];
        stdin.read_exact(&mut buf)?;
        let resp = match serde_json::from_slice::<Value>(&buf) {
            Ok(v) => handle(&v),
            Err(_) => json!({"ok": false, "error": "geçersiz json"}),
        };
        let out = serde_json::to_vec(&resp)?;
        stdout.write_all(&(out.len() as u32).to_le_bytes())?;
        stdout.write_all(&out)?;
        stdout.flush()?;
    }
}

/// Native messaging manifestini yazar ve Chrome + Edge için kayıt defterine ekler.
pub fn install() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let manifest = json!({
        "name": HOST_NAME,
        "description": "orca2fa yerel 2FA ana bilgisayarı",
        "path": exe,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXT_ID}/")],
    });
    let path = vault::data_dir().join("native-host.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&manifest)?)?;
    for base in [r"HKCU\Software\Google\Chrome\NativeMessagingHosts", r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts"] {
        let key = format!(r"{base}\{HOST_NAME}");
        let ok = std::process::Command::new("reg")
            .args(["add", &key, "/ve", "/t", "REG_SZ", "/d", &path.display().to_string(), "/f"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        anyhow::ensure!(ok, "kayıt defteri yazılamadı: {key}");
    }
    println!("Native host kuruldu: {}", path.display());
    println!("Eklenti kimliği: {EXT_ID}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_matching_is_strict() {
        assert!(host_matches("github.com", "github.com"));
        assert!(host_matches("login.github.com", "github.com"));
        assert!(host_matches("GitHub.com", "github.com"));
        assert!(!host_matches("evilgithub.com", "github.com"));
        assert!(!host_matches("github.com.evil.io", "github.com"));
        assert!(!host_matches("github.com", ""));
    }
}
