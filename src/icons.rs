//! Alan adı simgeleri: hesabın sitesinden `favicon.ico` indirir, `data_dir\icons` altında 64x64 PNG olarak önbellekler.
//! Üçüncü taraf servis kullanılmaz; istek yalnızca zaten hesabın olduğu siteye gider. Başarısız olursa harf rozeti kalır.

use crate::vault;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

const RETRY_AFTER: Duration = Duration::from_secs(3 * 24 * 3600);

fn dir() -> PathBuf {
    vault::data_dir().join("icons")
}

/// Dosya adı olarak güvenli alan adı (yol enjeksiyonunu engeller).
fn clean(domain: &str) -> Option<String> {
    let d = domain.trim().trim_start_matches("www.").to_ascii_lowercase();
    let ok = !d.is_empty() && d.len() <= 100 && d.contains('.') && d.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    ok.then_some(d)
}

pub fn png_path(domain: &str) -> Option<PathBuf> {
    clean(domain).map(|d| dir().join(format!("{d}.png")))
}

fn recently_failed(domain: &str) -> bool {
    let p = dir().join(format!("{domain}.none"));
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|age| age < RETRY_AFTER)
}

/// Eksik simgeleri arka planda indirir (çağıranı bekletmez).
pub fn request(domains: Vec<String>) {
    let todo: Vec<String> = domains
        .iter()
        .filter_map(|d| clean(d))
        .filter(|d| !dir().join(format!("{d}.png")).exists() && !recently_failed(d))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if todo.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(dir());
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        for d in todo {
            if !fetch(&d) {
                let _ = std::fs::write(dir().join(format!("{d}.none")), b"");
            }
        }
    });
}

fn download(url: &str, to: &std::path::Path) -> bool {
    use windows::core::HSTRING;
    use windows::Win32::System::Com::{IBindStatusCallback, Urlmon::URLDownloadToFileW};
    unsafe { URLDownloadToFileW(None::<&windows::core::IUnknown>, &HSTRING::from(url), &HSTRING::from(to.as_os_str()), 0, None::<&IBindStatusCallback>).is_ok() }
}

/// Ana sayfadaki `<link rel="...icon..." href="...">` adaylarını (SVG hariç) mutlak adrese çevirir.
fn link_icons(html: &str, base_host: &str) -> Vec<String> {
    let low = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(i) = low[pos..].find("<link") {
        let start = pos + i;
        let end = low[start..].find('>').map(|e| start + e).unwrap_or(low.len());
        let (tag, tag_l) = (&html[start..end], &low[start..end]);
        pos = end.max(start + 5);
        if !tag_l.contains("icon") {
            continue;
        }
        let Some(h) = tag_l.find("href=") else { continue };
        let rest = &tag[h + 5..];
        let q = rest.chars().next().filter(|c| *c == '"' || *c == '\'');
        let val = match q {
            Some(q) => rest[1..].split(q).next().unwrap_or(""),
            None => rest.split_whitespace().next().unwrap_or(""),
        };
        let val = val.trim();
        if val.is_empty() || val.to_ascii_lowercase().contains(".svg") || val.starts_with("data:") {
            continue;
        }
        let url = if val.starts_with("http://") || val.starts_with("https://") {
            val.to_string()
        } else if let Some(r) = val.strip_prefix("//") {
            format!("https://{r}")
        } else if let Some(r) = val.strip_prefix('/') {
            format!("https://{base_host}/{r}")
        } else {
            format!("https://{base_host}/{val}")
        };
        if url.starts_with("https://") && !out.contains(&url) {
            out.push(url);
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

fn save_icon(bytes: &[u8], domain: &str) -> bool {
    if bytes.len() > 2_000_000 {
        return false;
    }
    image::load_from_memory(bytes)
        .ok()
        .map(|img| img.resize(64, 64, image::imageops::FilterType::Lanczos3))
        .and_then(|img| img.save_with_format(dir().join(format!("{domain}.png")), image::ImageFormat::Png).ok())
        .is_some()
}

fn try_url(url: &str, domain: &str, tmp: &std::path::Path) -> bool {
    let _ = std::fs::remove_file(tmp);
    let ok = download(url, tmp) && std::fs::read(tmp).map(|b| save_icon(&b, domain)).unwrap_or(false);
    let _ = std::fs::remove_file(tmp);
    ok
}

fn fetch(domain: &str) -> bool {
    let tmp = dir().join(format!("{domain}.dl"));
    let hosts = [domain.to_string(), format!("www.{domain}")];
    for host in &hosts {
        if try_url(&format!("https://{host}/favicon.ico"), domain, &tmp) {
            return true;
        }
    }
    // favicon.ico yoksa ana sayfadaki <link rel="icon"> etiketlerine bak.
    for host in &hosts {
        let page = dir().join(format!("{domain}.html"));
        let _ = std::fs::remove_file(&page);
        let html = if download(&format!("https://{host}/"), &page) { std::fs::read(&page).ok() } else { None };
        let _ = std::fs::remove_file(&page);
        let Some(html) = html else { continue };
        let html = String::from_utf8_lossy(&html[..html.len().min(300_000)]).into_owned();
        for url in link_icons(&html, host) {
            if try_url(&url, domain, &tmp) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_link_icons() {
        let h = r#"<head><link rel="stylesheet" href="/a.css"><link rel="icon" type="image/svg+xml" href="/x.svg"><LINK REL='shortcut icon' HREF='/static/f.png'><link rel="apple-touch-icon" href="//cdn.example.com/t.png"></head>"#;
        let v = link_icons(h, "ex.com");
        assert_eq!(v, vec!["https://ex.com/static/f.png".to_string(), "https://cdn.example.com/t.png".to_string()]);
    }
    #[test]
    fn rejects_unsafe_domains() {
        assert!(clean("../evil").is_none());
        assert!(clean("a b.com").is_none());
        assert_eq!(clean("www.GitHub.com").as_deref(), Some("github.com"));
    }
}
