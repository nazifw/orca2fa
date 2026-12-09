//! Tray süreci: gizli pencere + RegisterHotKey + Shell_NotifyIcon. GUI kütüphanesi yok;
//! boşta mesaj döngüsünde bloklanır (CPU ≈ 0). Kasa yalnızca kısayola basılınca açılır
//! ve anahtar bellekte tutulmaz.

use crate::{autotype, config, vault};
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const HOTKEY_ID: i32 = 1;
const ID_OPEN: usize = 100;
const ID_AUTOSTART: usize = 101;
const ID_EXIT: usize = 102;
const ID_LOCK: usize = 103;
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static ICON: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// 32x32 tray ikonu: koyu disk, turkuaz halka (sağ üstte boşluklu — zamanlayıcı) ve merkez nokta.
fn make_icon(hinst: windows::Win32::Foundation::HMODULE) -> Option<HICON> {
    const N: i32 = 32;
    let mut xor = vec![0u8; (N * N * 4) as usize];
    let c = N as f32 / 2.0;
    let (dark, teal) = ([0x14u8, 0x17, 0x1f], [0x3fu8, 0xd0, 0xc9]);
    for y in 0..N {
        for x in 0..N {
            let (dx, dy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            let r = (dx * dx + dy * dy).sqrt();
            let disc = (16.0 - r).clamp(0.0, 1.0);
            let ang = dy.atan2(dx);
            let gap = ang > -std::f32::consts::FRAC_PI_2 && ang < 0.0;
            let ring = if gap { 0.0 } else { (2.1 - (r - 10.5).abs()).clamp(0.0, 1.0) };
            let dot = (3.9 - r).clamp(0.0, 1.0);
            let fg = ring.max(dot);
            let i = ((y * N + x) * 4) as usize;
            for k in 0..3 {
                let v = dark[2 - k] as f32 + (teal[2 - k] as f32 - dark[2 - k] as f32) * fg;
                xor[i + k] = (v * disc) as u8; // BGRA, önceden çarpılmış alfa
            }
            xor[i + 3] = (disc * 255.0) as u8;
        }
    }
    let and = vec![0u8; (N * N / 8) as usize];
    unsafe { CreateIcon(hinst, N, N, 1, 32, and.as_ptr(), xor.as_ptr()).ok() }
}

fn current_icon() -> HICON {
    let h = ICON.load(Ordering::Relaxed);
    if h != 0 {
        HICON(h as *mut _)
    } else {
        unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() }
    }
}

/// Başka bir tray süreci çalışıyor mu? (tek örnek mutex'i açılabiliyorsa evet)
pub fn running() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\orca2fa-daemon")) {
            Ok(h) => {
                // Tutamacı bırak; yoksa nesne bu süreç yaşadıkça kalır ve yeni tray süreci "zaten çalışıyor" der.
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

pub fn log(msg: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(vault::data_dir().join("daemon.log")) {
        let _ = writeln!(f, "[{}] {msg}", crate::totp::now());
    }
}

fn exe() -> std::path::PathBuf {
    std::env::current_exe().unwrap_or_default()
}

pub fn spawn_popup(target: isize) {
    let _ = std::process::Command::new(exe())
        .args(["popup", "--target", &target.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

pub fn spawn_clip_clear() {
    let _ = std::process::Command::new(exe())
        .arg("clip-clear")
        .creation_flags(0x0000_0008 | CREATE_NO_WINDOW)
        .spawn();
}

fn reg(args: &[&str]) -> bool {
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn autostart_enabled() -> bool {
    reg(&["query", RUN_KEY, "/v", "orca2fa"])
}

pub fn set_autostart(on: bool) -> bool {
    if on {
        // Pencere açmayan başlatıcı varsa onu kullan (oturum açılışında siyah konsol penceresi çıkmasın).
        let me = exe();
        let gui = me.with_file_name("orca2fa-gui.exe");
        let val = format!("\"{}\" daemon", if gui.exists() { gui } else { me }.display());
        reg(&["add", RUN_KEY, "/v", "orca2fa", "/t", "REG_SZ", "/d", &val, "/f"])
    } else {
        reg(&["delete", RUN_KEY, "/v", "orca2fa", "/f"])
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: current_icon(),
        ..Default::default()
    };
    for (i, c) in format!("orca2fa — {}", config::load_hotkey().label).encode_utf16().enumerate().take(127) {
        nid.szTip[i] = c;
    }
    nid
}

/// Kısayol: aktif pencere başlığıyla tek hesap eşleşirse doğrudan yazar, aksi halde popup açar.
fn on_hotkey() {
    let (hwnd, title) = autotype::foreground();
    let title_l = title.to_lowercase();
    if std::env::var_os("ORCA2FA_DEBUG").is_some() {
        log(&format!("hotkey: hwnd={hwnd} başlık={title:?}"));
    }
    let accounts = match vault::load() {
        Ok(a) => a,
        Err(e) if vault::is_locked_err(&e) => return spawn_popup(hwnd), // popup kilit açma ekranını gösterir
        Err(e) => return log(&format!("kasa okunamadı: {e}")),
    };
    let hits: Vec<_> = accounts
        .iter()
        .filter(|a| {
            let needle = a.title_match.as_deref().filter(|s| !s.is_empty()).unwrap_or(&a.issuer).to_lowercase();
            !needle.is_empty() && title_l.contains(&needle)
        })
        .collect();
    match hits.as_slice() {
        [a] => match a.code().and_then(|c| autotype::type_text(&c)) {
            Ok(()) => {}
            Err(e) => log(&format!("yazma hatası: {e}")),
        },
        _ => spawn_popup(hwnd),
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let open_label: Vec<u16> = format!("Aç ({})\0", config::load_hotkey().label).encode_utf16().collect();
        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, PCWSTR(open_label.as_ptr()));
        if vault::passphrase_mode() {
            let _ = AppendMenuW(menu, MF_STRING, ID_LOCK, w!("Kasayı kilitle"));
        }
        let flag = if autostart_enabled() { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, flag, ID_AUTOSTART, w!("Windows ile başlat"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("Çıkış"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd); // menünün dışına tıklayınca kapanması için şart
        let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, None);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            on_hotkey();
            LRESULT(0)
        }
        WM_TRAY => {
            match (lp.0 & 0xffff) as u32 {
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                WM_LBUTTONUP => spawn_popup(0),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            match wp.0 & 0xffff {
                ID_OPEN => spawn_popup(0),
                ID_AUTOSTART => {
                    set_autostart(!autostart_enabled());
                }
                ID_LOCK => vault::lock(),
                ID_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            PostQuitMessage(0);
            LRESULT(0)
        }
        m if m != 0 && m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            // Explorer yeniden başlayınca ikon kaybolur; tekrar ekle.
            let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd));
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

pub fn run() -> anyhow::Result<()> {
    unsafe {
        // Tek örnek
        let _m = CreateMutexW(None, true, w!("Local\\orca2fa-daemon"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            anyhow::bail!("orca2fa zaten çalışıyor");
        }

        let hinst = GetModuleHandleW(None)?;
        let class = w!("orca2fa_daemon");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        anyhow::ensure!(RegisterClassW(&wc) != 0, "pencere sınıfı kaydedilemedi");
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), class, w!("orca2fa"), WINDOW_STYLE(0),
            0, 0, 0, 0, None, None, hinst, None,
        )?;

        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        let hk = config::load_hotkey();
        if let Err(e) = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods) | MOD_NOREPEAT, hk.vk) {
            log(&format!("{} kaydedilemedi (başka program kullanıyor olabilir): {e}", hk.label));
        }
        if let Some(icon) = make_icon(hinst) {
            ICON.store(icon.0 as isize, Ordering::Relaxed);
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Konsoldan çağrılınca kendini ayrık bir arka plan süreci olarak başlatır.
pub fn start_detached() -> anyhow::Result<()> {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const BREAKAWAY: u32 = 0x0100_0000; // üst sürecin iş nesnesi kapanınca tray süreci ölmesin
    use std::process::Stdio;
    // Boruları miras alma: aksi halde başlatan komutun çıktısı (ör. `install | ...`) süreç yaşadıkça kapanmaz.
    let spawn = |flags: u32| {
        std::process::Command::new(exe())
            .arg("daemon")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    if spawn(DETACHED_PROCESS | CREATE_NO_WINDOW | BREAKAWAY).is_err() {
        spawn(DETACHED_PROCESS | CREATE_NO_WINDOW)?; // iş nesnesi ayrılmaya izin vermiyorsa
    }
    Ok(())
}
