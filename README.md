# CGTypeVN

[English](#english) | [Tiếng Việt](#tiếng-việt) | [Donate / Ủng hộ](#donate)

## English

CGTypeVN is a Vietnamese input method editor (IME) for Windows, written in Rust.

The background daemon (`cgtypevn.exe`) calls Win32 APIs directly (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`, `Shell_NotifyIconW`, `IUIAutomation`) without loading a GUI runtime, keeping its idle Private Working Set around 1.4 MB. The settings window (`cgtypevn-settings.exe`) runs as a separate Slint process that starts on demand and exits when closed.

### Features

- Telex and VNI input methods, supporting both old (`òa`, `úy`) and new (`oà`, `uý`) tone placement rules.
- Unicode (NFC), TCVN3, and VNI Windows output encodings.
- Automatic English word restoration (`password`, `window`, `keyboard`, and similar words), plus custom overrides in `whitelist.txt`.
- Raw keystroke restore with `Esc`, repeat-key tone undo, and hold-to-bypass with `Right Alt`.
- Text expansion from `macros.json` or `[macros]` in `config.toml`, with `{{date}}`, `{{time}}`, and `{{clipboard}}` variables.
- UI Automation context tracking that turns off Vietnamese input in password fields, prevents duplicated characters in browser address bars, and matches per-app or window-title rules.
- Game Mode (`[[game_profiles]]`): turns off Vietnamese while playing and switches it back on when you press your in-game chat key, then restores the previous state on Alt-Tab.
- Per-app clipboard paste fallback (`clipboard_fallback_enabled`, `clipboard_fallback_apps`) with multi-format backup and restore for legacy ANSI or Unity games, toggleable from both the tray menu and Settings.
- Clipboard encoding converter (`Ctrl + Shift + F6`) for TCVN3 and VNI-Windows to Unicode that preserves rich-text formatting.
- Custom toggle hotkey, optional Administrator elevation, silent Windows autostart (`--silent` via Registry Run or Task Scheduler), and `crash.log` diagnostics on unexpected panics.

### Configuration

Config files sit next to `cgtypevn.exe` so the app stays portable:

- `config.toml`: engine options, hotkey, `hold_bypass_vk`, `paced_apps`, `clipboard_fallback_enabled`, `clipboard_fallback_apps`, `clipboard_restore_delay_ms`, `[[game_profiles]]`, `[[exclusions]]`, and `[macros]`.
- `whitelist.txt`: one lowercase word per line that the engine leaves untouched.
- `macros.json`: optional JSON object mapping shortcut triggers to replacement text.

Default hotkeys:

- `Ctrl + Shift` (customizable in Settings): toggle Vietnamese and English.
- `Ctrl + Shift + F6`: convert clipboard text from TCVN3 or VNI-Windows to Unicode.
- Hold `Right Alt`: temporarily pass raw English input while held.

### Install and build

Download `CGTypeVN-0.1.0-Setup.exe` from the Releases page to install on 64-bit Windows. Existing `config.toml` and `whitelist.txt` files are kept during upgrades.

Building from source requires the Windows MSVC Rust toolchain:

```powershell
cargo test --workspace
cargo build --release --workspace
```

Release binaries are written to `target\release\cgtypevn.exe` and `target\release\cgtypevn-settings.exe`. To build the Inno Setup installer into `dist\`, install Inno Setup 6 (`winget install JRSoftware.InnoSetup`) and run:

```powershell
.\scripts\build-installer.ps1
```

## Tiếng Việt

CGTypeVN là bộ gõ tiếng Việt viết bằng Rust cho Windows.

Tiến trình chạy nền (`cgtypevn.exe`) gọi trực tiếp Win32 API (`WH_KEYBOARD_LL`, `WH_MOUSE_LL`, `Shell_NotifyIconW`, `IUIAutomation`) và không nạp giao diện vào bộ nhớ, giữ Private Working Set lúc nghỉ khoảng 1.4 MB. Cửa sổ cài đặt (`cgtypevn-settings.exe`) chạy thành tiến trình Slint riêng, chỉ khởi tạo khi mở và thoát hẳn khi đóng.

### Tính năng

- Hỗ trợ kiểu gõ Telex và VNI, cùng quy tắc đặt dấu mới (`oà`, `uý`) hoặc cũ (`òa`, `úy`).
- Xuất bảng mã Unicode (NFC), TCVN3 và VNI Windows.
- Tự động giữ nguyên các từ tiếng Anh phổ biến (`password`, `window`, `keyboard`, ...) và cho phép bổ sung từ ngoại lệ trong `whitelist.txt`.
- Khôi phục chuỗi phím gốc bằng `Esc`, gõ lặp phím để hoàn tác dấu và giữ `Right Alt` để tạm bỏ qua gõ tiếng Việt.
- Gõ tắt qua `macros.json` hoặc mục `[macros]` trong `config.toml`, hỗ trợ biến `{{date}}`, `{{time}}` và `{{clipboard}}`.
- Nhận diện ngữ cảnh bằng UI Automation để tự tắt tiếng Việt ở ô mật khẩu, tránh lặp chữ trên thanh địa chỉ trình duyệt và áp dụng quy tắc theo ứng dụng hoặc tiêu đề cửa sổ.
- Game Mode (`[[game_profiles]]`): tự tắt tiếng Việt khi vào game, tự bật lại khi nhấn phím mở khung chat và khôi phục trạng thái cũ khi chuyển cửa sổ.
- Chế độ dán qua clipboard theo ứng dụng (`clipboard_fallback_enabled`, `clipboard_fallback_apps`) có sao lưu và khôi phục clipboard gốc cho các game Unity hoặc ANSI cũ, bật tắt nhanh từ khay hệ thống hoặc bảng cài đặt.
- Chuyển mã clipboard từ TCVN3 hoặc VNI-Windows sang Unicode (`Ctrl + Shift + F6`) mà vẫn giữ nguyên định dạng Rich Text.
- Tùy chỉnh phím chuyển Anh/Việt, hỗ trợ chạy quyền Administrator, khởi động ẩn cùng Windows (`--silent` qua Registry Run hoặc Task Scheduler) và ghi `crash.log` nếu có lỗi ngoài dự kiến.

### Cấu hình

Các tệp cấu hình nằm ngay cạnh `cgtypevn.exe`:

- `config.toml`: tùy chọn bộ gõ, phím chuyển, `hold_bypass_vk`, `paced_apps`, `clipboard_fallback_enabled`, `clipboard_fallback_apps`, `clipboard_restore_delay_ms`, `[[game_profiles]]`, `[[exclusions]]` và `[macros]`.
- `whitelist.txt`: mỗi dòng một từ viết thường không biến đổi dấu.
- `macros.json`: tệp JSON tùy chọn ánh xạ từ gõ tắt sang nội dung thay thế.

Phím tắt mặc định:

- `Ctrl + Shift` (đổi được trong Cài đặt): chuyển Tiếng Việt và Tiếng Anh.
- `Ctrl + Shift + F6`: chuyển mã văn bản trong clipboard từ TCVN3 hoặc VNI-Windows sang Unicode.
- Giữ `Right Alt`: tạm gõ tiếng Anh trong lúc giữ phím.

### Cài đặt và biên dịch

Tải `CGTypeVN-0.1.0-Setup.exe` ở mục Releases để cài trên Windows 64-bit. Khi cài đè phiên bản mới, bộ cài giữ nguyên `config.toml` và `whitelist.txt` hiện có.

Để biên dịch từ mã nguồn, máy cần bộ công cụ Rust bản Windows MSVC:

```powershell
cargo test --workspace
cargo build --release --workspace
```

Hai tệp xuất ra nằm tại `target\release\cgtypevn.exe` và `target\release\cgtypevn-settings.exe`. Để đóng gói bộ cài vào `dist\`, cài Inno Setup 6 (`winget install JRSoftware.InnoSetup`) rồi chạy:

```powershell
.\scripts\build-installer.ps1
```

<a name="donate"></a>

<div align="center">

### ☕ Support This Project - Ủng hộ dự án 💌 - Donate:

[![Donate MoMo](https://img.shields.io/badge/Donate-MoMo-pink?style=for-the-badge&logo=momo&logoColor=white)](https://me.momo.vn/chimchimkl28)

<img src="https://api.qrserver.com/v1/create-qr-code/?size=250x250&data=https://me.momo.vn/chimchimkl28" alt="MoMo QR Code" width="180"/>

</div>
