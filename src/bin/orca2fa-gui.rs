//! Pencere açmayan başlatıcı: kısayol ve Windows başlangıcı bunu çalıştırır, o da `orca2fa.exe`'yi
//! konsol penceresi OLMADAN başlatıp hemen çıkar. (Ana exe konsol uygulamasıdır; terminalde doğru çalışsın diye.)
#![windows_subsystem = "windows"]

use std::os::windows::process::CommandExt;

fn main() {
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) else { return };
    let _ = std::process::Command::new(dir.join("orca2fa.exe"))
        .args(std::env::args().skip(1))
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn();
}
