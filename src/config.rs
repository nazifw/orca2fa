//! Kısayol yapılandırması: veri klasöründeki `hotkey.txt` (ör. `ctrl+alt+o`).

use crate::vault;

pub const DEFAULT_HOTKEY: &str = "ctrl+alt+o";

// Windows RegisterHotKey değiştirici bayrakları (MOD_*).
const MOD_ALT: u32 = 0x1;
const MOD_CONTROL: u32 = 0x2;
const MOD_SHIFT: u32 = 0x4;
const MOD_WIN: u32 = 0x8;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Hotkey {
    pub mods: u32,
    pub vk: u32,
    /// Görüntü için normalize edilmiş biçim, ör. "Ctrl+Alt+O".
    pub label: String,
}

pub fn parse_hotkey(s: &str) -> anyhow::Result<Hotkey> {
    let (mut mods, mut vk, mut label_mods, mut key_label) = (0u32, None, vec![], String::new());
    for tok in s.split('+').map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()) {
        match tok.as_str() {
            "ctrl" | "control" => {
                mods |= MOD_CONTROL;
                label_mods.push("Ctrl");
            }
            "alt" => {
                mods |= MOD_ALT;
                label_mods.push("Alt");
            }
            "shift" => {
                mods |= MOD_SHIFT;
                label_mods.push("Shift");
            }
            "win" | "windows" | "super" => {
                mods |= MOD_WIN;
                label_mods.push("Win");
            }
            k => {
                anyhow::ensure!(vk.is_none(), "yalnızca bir ana tuş olabilir: {s}");
                if k == "space" {
                    vk = Some(0x20);
                    key_label = "Space".into();
                } else if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=12).contains(n)) {
                    vk = Some(0x70 + n - 1);
                    key_label = format!("F{n}");
                } else if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() {
                    vk = Some(k.to_ascii_uppercase().as_bytes()[0] as u32);
                    key_label = k.to_ascii_uppercase();
                } else {
                    anyhow::bail!("tanınmayan tuş: {k} (harf, rakam, F1–F12 veya space)");
                }
            }
        }
    }
    let vk = vk.ok_or_else(|| anyhow::anyhow!("ana tuş yok (ör. ctrl+alt+o)"))?;
    anyhow::ensure!(
        mods & (MOD_CONTROL | MOD_ALT | MOD_WIN) != 0,
        "en az bir Ctrl, Alt veya Win gerekli (yoksa normal yazmayı engellerdi)"
    );
    label_mods.push(&key_label);
    Ok(Hotkey { mods, vk, label: label_mods.join("+") })
}

fn path() -> std::path::PathBuf {
    vault::data_dir().join("hotkey.txt")
}

pub fn load_hotkey() -> Hotkey {
    let saved = std::fs::read_to_string(path()).unwrap_or_default();
    parse_hotkey(saved.trim()).or_else(|_| parse_hotkey(DEFAULT_HOTKEY)).expect("varsayılan kısayol geçerli")
}

pub fn save_hotkey(s: &str) -> anyhow::Result<Hotkey> {
    let hk = parse_hotkey(s)?;
    std::fs::write(path(), s.trim().to_lowercase())?;
    Ok(hk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default() {
        let h = parse_hotkey("ctrl+alt+o").unwrap();
        assert_eq!((h.mods, h.vk, h.label.as_str()), (MOD_CONTROL | MOD_ALT, 'O' as u32, "Ctrl+Alt+O"));
    }
    #[test]
    fn parses_variants() {
        assert_eq!(parse_hotkey("Win + Shift + F9").unwrap().vk, 0x78);
        assert_eq!(parse_hotkey("alt+space").unwrap().vk, 0x20);
        assert_eq!(parse_hotkey("CTRL+7").unwrap().label, "Ctrl+7");
    }
    #[test]
    fn rejects_bad() {
        assert!(parse_hotkey("o").is_err(), "değiştiricisiz olmaz");
        assert!(parse_hotkey("shift+o").is_err(), "yalnızca shift olmaz");
        assert!(parse_hotkey("ctrl+alt").is_err(), "ana tuş şart");
        assert!(parse_hotkey("ctrl+a+b").is_err());
        assert!(parse_hotkey("ctrl+f13").is_err());
        assert!(parse_hotkey("ctrl+ö").is_err());
    }
}
