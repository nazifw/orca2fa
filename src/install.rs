//! Kalıcı kurulum: exe'yi `%LOCALAPPDATA%\orca2fa` içine koyar, eklenti dosyalarını açar,
//! tarayıcı kaydını + Windows ile başlatmayı ayarlar ve arka planı başlatır.
//! Kasa (`%APPDATA%\orca2fa`) kurulum/kaldırmadan etkilenmez.

use crate::vault;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;

const NO_WINDOW: u32 = 0x0800_0000;

const EXT_FILES: [(&str, &str); 3] = [
    ("manifest.json", include_str!("../extension/manifest.json")),
    ("background.js", include_str!("../extension/background.js")),
    ("content.js", include_str!("../extension/content.js")),
];

pub fn install_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("ORCA2FA_INSTALL_DIR") {
        return PathBuf::from(p);
    }
    dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("orca2fa")
}

/// Çalışan diğer orca2fa süreçlerini (tray, popup, yardımcılar) kapatır; kendimizi değil.
pub fn stop_running() {
    let me = std::process::id().to_string();
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "orca2fa.exe", "/FI", &format!("PID ne {me}")])
        .creation_flags(NO_WINDOW)
        .output();
    std::thread::sleep(std::time::Duration::from_millis(400));
}

fn run_installed(exe: &PathBuf, args: &[&str]) -> anyhow::Result<()> {
    let st = std::process::Command::new(exe).args(args).creation_flags(NO_WINDOW).status()?;
    anyhow::ensure!(st.success(), "`{}` başarısız oldu", args.join(" "));
    Ok(())
}

pub fn install() -> anyhow::Result<()> {
    let src = std::env::current_exe()?;
    let dir = install_dir();
    let dst = dir.join("orca2fa.exe");
    std::fs::create_dir_all(dir.join("extension"))?;

    stop_running();
    if src.canonicalize().ok() != dst.canonicalize().ok() {
        let mut last = None;
        for _ in 0..5 {
            match std::fs::copy(&src, &dst) {
                Ok(_) => {
                    last = None;
                    break;
                }
                Err(e) => {
                    last = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(400));
                }
            }
        }
        if let Some(e) = last {
            anyhow::bail!("exe kopyalanamadı ({}): {e}", dst.display());
        }
    }
    for (name, body) in EXT_FILES {
        std::fs::write(dir.join("extension").join(name), body)?;
    }

    run_installed(&dst, &["install-extension-host"])?;
    run_installed(&dst, &["autostart", "on"])?;
    run_installed(&dst, &["start"])?;

    println!("Kuruldu: {}", dst.display());
    println!("Kasa konumu (değişmedi): {}", vault::data_dir().display());
    println!("\nTarayıcı eklentisi için (bir kez):");
    println!("  1. chrome://extensions (veya edge://extensions) → Geliştirici modu AÇIK");
    println!("  2. \"Paketlenmemiş öğe yükle\" → {}", dir.join("extension").display());
    println!("  3. Hesabı alan adına bağla: popup'ta hesabı düzenle (kalem simgesi) → Alan adları");
    Ok(())
}

pub fn uninstall() -> anyhow::Result<()> {
    stop_running();
    let _ = std::process::Command::new(std::env::current_exe()?)
        .args(["autostart", "off"])
        .creation_flags(NO_WINDOW)
        .output();
    for base in [r"HKCU\Software\Google\Chrome\NativeMessagingHosts", r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts"] {
        let _ = std::process::Command::new("reg")
            .args(["delete", &format!(r"{base}\com.orca2fa.host"), "/f"])
            .creation_flags(NO_WINDOW)
            .output();
    }
    let dir = install_dir();
    let _ = std::fs::remove_dir_all(dir.join("extension"));
    let _ = std::fs::remove_file(vault::data_dir().join("native-host.json"));
    let here = std::env::current_exe()?;
    if here.parent() != Some(dir.as_path()) {
        let _ = std::fs::remove_file(dir.join("orca2fa.exe"));
    }
    println!("Kaldırıldı (Windows ile başlatma, tarayıcı kaydı, eklenti dosyaları).");
    println!("Kasan silinmedi: {}", vault::data_dir().display());
    if here.parent() == Some(dir.as_path()) {
        println!("Bu exe kurulum klasöründen çalıştığı için silinemedi; klasörü elle silebilirsin: {}", dir.display());
    }
    Ok(())
}
