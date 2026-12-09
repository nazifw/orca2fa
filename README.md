<div align="center">

<img src="extension/icons/icon128.png" width="84" alt="orca2fa logo">

# orca2fa

**A tiny, local-only TOTP authenticator for Windows.**<br>
Global hotkey auto-typing · tray popup · Chrome/Edge extension · encrypted vault

[English](README.md) · [Türkçe](README.tr.md)

</div>

<p align="center">
  <img src="docs/img/popup-dark.png" width="330" alt="Desktop popup, dark theme">
  &nbsp;&nbsp;
  <img src="docs/img/popup-light.png" width="330" alt="Desktop popup, light theme">
</p>

No cloud, no account, no telemetry. Your secrets never leave the machine, and the only network traffic is optional
site-icon downloads (see [Privacy](#privacy)).

> **Note:** the interface text is currently Turkish only. Contributions for localisation are welcome.

## Features

- **Lightweight.** About 2 MB of private memory and ~0% CPU while idle. The tray process links no GUI toolkit; the popup is a
  separate short-lived process that appears when you need it. The whole thing is a single ~4 MB executable.
- **Global hotkey** (default `Ctrl+Alt+O`). It looks at the title of the window you are in, finds the matching account and
  **types the code for you**. If it cannot decide, it opens the popup.
- **Popup** anchored above the system tray: instant search, smooth countdown rings (amber and red as the code expires),
  site icons, dark/light theme, account editing.
- **Chrome / Edge extension** with a toolbar icon and popup, plus automatic filling of 2FA inputs (including six-box digit
  inputs). It fills only on the domains **you** bound to an account.
- **Import** from `otpauth://` links, Google Authenticator export QR codes, Aegis and 2FAS (plain *and* encrypted), and QR
  images. Export to a password-protected backup.
- **Encrypted vault.** XChaCha20-Poly1305, key protected by Windows DPAPI, or optionally by a master passphrase (Argon2id).
- **Clipboard-safe.** Copied codes are kept out of Windows clipboard history and cloud clipboard, and cleared after 30 s.

<p align="center">
  <img src="docs/img/extension-dark.png" width="300" alt="Browser extension popup, dark theme">
  &nbsp;&nbsp;
  <img src="docs/img/extension-light.png" width="300" alt="Browser extension popup, light theme">
</p>

## Install

Requirements: Windows 10/11 and the [Rust](https://rustup.rs) toolchain (MSVC).

```powershell
cargo build --release
.\target\release\orca2fa.exe install
```

`install` copies the app to `%LOCALAPPDATA%\orca2fa`, unpacks the extension, registers the Chrome/Edge native messaging host,
enables start-with-Windows, puts a shortcut with an icon on your desktop and starts the tray process. Your vault in
`%APPDATA%\orca2fa` is never touched by install or uninstall.

**Browser extension (once):** open `chrome://extensions` → enable *Developer mode* → *Load unpacked* →
choose `%LOCALAPPDATA%\orca2fa\extension`.

> Windows 11 places new tray icons in the hidden-icons panel (`^`). Drag the orca2fa icon onto the taskbar to keep it visible.

## Usage

```text
orca2fa import <file>                Import accounts (QR image, JSON, text; prompts for a password if encrypted)
orca2fa list                         Accounts and current codes
orca2fa domain <search> github.com   Bind an account to a domain (the extension fills only there)
orca2fa export backup.o2fb           Password-protected backup
orca2fa restore backup.o2fb          Restore from a backup
orca2fa passphrase set               Optional master passphrase
orca2fa hotkey ctrl+alt+k            Change the global hotkey
orca2fa theme auto|dark|light        Popup theme
orca2fa uninstall                    Remove the installation (the vault is kept)
```

In the popup: `↑` `↓` select, `Enter` types (when opened by the hotkey) or copies, `Shift+Enter` copies, `F2` edits,
`Esc` closes. Left-click the tray icon to open the popup, right-click for the menu.

**Desktop apps.** There is no automatic detection, on purpose: you press the hotkey. If the window title matches the
account's service name (or the *window title* field of its edit screen) the code is typed immediately, otherwise the popup
opens. Windows does not let a normal process type into elevated (administrator) windows.

## How it works

| Part | What it does |
|---|---|
| `src/totp.rs`, `otpauth.rs` | RFC 6238 (SHA-1/256/512) and `otpauth://` parsing |
| `src/vault.rs` | XChaCha20-Poly1305 vault; key wrapped by DPAPI or an Argon2id master passphrase |
| `src/daemon.rs`, `autotype.rs` | Tray, global hotkey, typing via `SendInput` |
| `src/popup.rs`, `icons.rs` | egui/glow popup (separate process), site-icon cache |
| `src/native_host.rs`, `extension/` | Chrome/Edge native messaging bridge, content script, toolbar popup |
| `src/importers.rs`, `backup.rs` | Importers and encrypted backups |
| `src/bin/orca2fa-gui.rs` | Window-less launcher used by the shortcut and autostart |

## Privacy

If an account has a bound domain (or its service name is a well-known site), its icon is downloaded from **that site's own**
`favicon.ico` / `<link rel="icon">` and cached in `%APPDATA%\orca2fa\icons`. No third-party icon service is used and no
account data is sent. If a download fails, a letter badge is shown. Delete the `icons` folder any time. Icon guessing
is purely visual and never affects auto-fill.

## Security

See [SECURITY.md](SECURITY.md) (Turkish) for the full threat model. In short: the vault protects against theft of the files
and other Windows users, **not** against malware running as you. Keep an encrypted `export` backup somewhere else.

## Development

```powershell
cargo test
```

Tests never touch your real vault. For manual experiments set `ORCA2FA_DATA_DIR` (vault) and `ORCA2FA_INSTALL_DIR`
(install location) to throw-away folders.

**Forks:** the extension ID derives from the `key` in `extension/manifest.json` and must match `EXT_ID` in
`src/native_host.rs`. If you publish your own copy, generate a new key and update both, otherwise the native bridge will
reject your extension.

## License

[MIT](LICENSE)
