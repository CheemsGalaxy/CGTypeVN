# CGTypeVN

A lightweight Vietnamese input method editor (IME) for Windows, written in Rust.

The background daemon (`cgtypevn.exe`) uses Win32 APIs directly (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`, `Shell_NotifyIconW`, `IUIAutomation`) with no GUI runtime loaded in memory, keeping idle Private Working Set around 1.4 MB. The settings window (`cgtypevn-settings.exe`) runs as a separate Slint process that launches on demand and exits on close.

## Features

- Telex and VNI input methods with old (`òa`, `úy`) and new (`oà`, `uý`) tone placement rules.
- Unicode (NFC), TCVN3, and VNI Windows output encodings.
- Automatic English word restoration (`password`, `window`, `keyboard`, etc.) plus custom `whitelist.txt` overrides.
- Raw keystroke restore via `Esc`, repeat-key tone undo, and `Right Alt` hold-to-bypass.
- Text expansion (`macros.json` or `[macros]` in `config.toml`) with `{{date}}`, `{{time}}`, and `{{clipboard}}` variables.
- UI Automation context tracking: auto-disables in password fields, handles browser omnibox autocomplete cleanly, and supports per-app/title rules.
- Per-app clipboard paste fallback (`clipboard_fallback_enabled`, `clipboard_fallback_apps`) with multi-format backup/restore for legacy ANSI or Unity games.
- Rich-text preserving clipboard converter (`Ctrl + Shift + F6`) for TCVN3/VNI-Windows to Unicode.
- Customizable toggle hotkey and optional Administrator elevation (with Task Scheduler autostart support).

## Configuration

All config files live next to `cgtypevn.exe` for portable use:

- `config.toml` — engine options, hotkey, `hold_bypass_vk`, `paced_apps`, `clipboard_fallback_enabled`, `clipboard_fallback_apps`, `clipboard_restore_delay_ms`, `[[exclusions]]` rules, and `[macros]`.
- `whitelist.txt` — one lowercase word per line that should never be transformed.
- `macros.json` — optional JSON map of shortcut triggers to expansions.

Default hotkeys:

- `Ctrl + Shift` (customizable in Settings) — toggle Vietnamese / English.
- `Ctrl + Shift + F6` — convert clipboard text from TCVN3 / VNI-Windows to Unicode.
- Hold `Right Alt` — temporarily bypass Vietnamese input while held.

## Building

Requires a Windows Rust toolchain (`MSVC` target):

```powershell
cargo test --workspace
cargo build --release --workspace
```

The release binaries are written to `target\release\cgtypevn.exe` and `target\release\cgtypevn-settings.exe`.
