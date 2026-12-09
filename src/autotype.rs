//! Aktif pencereye Unicode klavye girdisi gönderme ve aktif pencere bilgisi.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, IsWindow, SetForegroundWindow,
};

pub fn foreground() -> (isize, String) {
    unsafe {
        let h = GetForegroundWindow();
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(h, &mut buf).max(0) as usize;
        (h.0 as isize, String::from_utf16_lossy(&buf[..n]))
    }
}

pub fn title_of(hwnd: isize) -> String {
    unsafe {
        let mut buf = [0u16; 512];
        let n = GetWindowTextW(HWND(hwnd as *mut _), &mut buf).max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

pub fn focus(hwnd: isize) -> bool {
    unsafe {
        let h = HWND(hwnd as *mut _);
        IsWindow(h).as_bool() && SetForegroundWindow(h).as_bool()
    }
}

fn modifiers_down() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|k: &VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000 != 0)
}

/// Kısayol tuşları hâlâ basılıyken yazmak Ctrl+Alt+rakam gibi komutlara dönüşür;
/// bu yüzden en fazla ~1.5 sn tuşların bırakılmasını bekler.
fn wait_modifiers_released() {
    for _ in 0..150 {
        if !modifiers_down() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn key(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    }
}

pub fn type_text(text: &str) -> anyhow::Result<()> {
    wait_modifiers_released();
    let mut inputs = Vec::with_capacity(text.len() * 2);
    for u in text.encode_utf16() {
        inputs.push(key(u, false));
        inputs.push(key(u, true));
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    anyhow::ensure!(
        sent as usize == inputs.len(),
        "SendInput {}/{} olay gönderdi (yükseltilmiş yetkili bir pencere olabilir)",
        sent,
        inputs.len()
    );
    Ok(())
}
