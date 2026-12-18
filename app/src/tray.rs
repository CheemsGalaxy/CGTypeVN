use core::mem::{size_of, zeroed};
use core::ptr;

use app_config::{AppConfig, Charset};
use vi_engine::InputMethod;
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::Graphics::Gdi::{
    BI_BITFIELDS, BITMAPINFO, BITMAPV5HEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject, GetDC, HBITMAP, ReleaseDC,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    HICON, ICONINFO, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, PostMessageW,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};

pub const ICON_SIZE: usize = 32;
pub const ICON_BUF_LEN: usize = ICON_SIZE * ICON_SIZE * 4;
const TRAY_UID: u32 = 1;

pub const CMD_TOGGLE_VI: usize = 1001;
pub const CMD_METHOD_TELEX: usize = 1002;
pub const CMD_METHOD_VNI: usize = 1003;
pub const CMD_CHARSET_UNICODE: usize = 1004;
pub const CMD_CHARSET_TCVN3: usize = 1005;
pub const CMD_CHARSET_VNI_WIN: usize = 1006;
pub const CMD_OPEN_SETTINGS: usize = 1007;
pub const CMD_QUIT: usize = 1008;
pub const CMD_CLIPBOARD_CONVERT: usize = 1009;
pub const CMD_CLIPBOARD_CASE: usize = 1010;
pub const CMD_TOGGLE_ADMIN: usize = 1011;
pub const CMD_TOGGLE_CLIPBOARD_FALLBACK: usize = 1012;
pub const CMD_TOGGLE_SMART_SWITCH: usize = 1013;

// giữ bản sao thread-safe bằng usize để luồng nền cập nhật shell_notifyiconw không chặn luồng hook
#[derive(Clone, Copy)]
pub struct TraySyncTarget {
    hwnd: usize,
    icon_vi: usize,
    icon_en: usize,
}

impl TraySyncTarget {
    pub fn sync_state(self, enabled: bool, input_method: InputMethod) {
        let hicon = if enabled {
            self.icon_vi as HICON
        } else {
            self.icon_en as HICON
        };
        let mut nid = build_nid(self.hwnd as HWND, hicon, enabled, input_method);
        nid.uFlags = NIF_ICON | NIF_TIP;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

#[derive(Clone, Copy)]
pub struct TrayHandles {
    hwnd: HWND,
    callback_msg: u32,
    icon_vi: HICON,
    icon_en: HICON,
}

impl TrayHandles {
    pub fn sync_target(self) -> TraySyncTarget {
        TraySyncTarget {
            hwnd: self.hwnd as usize,
            icon_vi: self.icon_vi as usize,
            icon_en: self.icon_en as usize,
        }
    }

    pub fn add_to_shell(self, cfg: &AppConfig) {
        let mut nid = self.base_nid(cfg);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = self.callback_msg;
        unsafe {
            Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    // dựng menu ngữ cảnh ngoài phạm vi mượn refcell để trackpopupmenu gửi message lồng nhau an toàn
    pub fn show_context_menu(self, cfg: &AppConfig) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }

            let method_menu = CreatePopupMenu();
            let charset_menu = CreatePopupMenu();

            append_item(menu, CMD_TOGGLE_VI, "Bật gõ Tiếng Việt", cfg.engine.enabled);
            append_item(
                menu,
                CMD_TOGGLE_SMART_SWITCH,
                "Lưu chế độ gõ theo từng ứng dụng",
                cfg.smart_switch,
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());

            if !method_menu.is_null() {
                append_item(
                    method_menu,
                    CMD_METHOD_TELEX,
                    "Telex",
                    matches!(cfg.engine.input_method, InputMethod::Telex),
                );
                append_item(
                    method_menu,
                    CMD_METHOD_VNI,
                    "VNI",
                    matches!(cfg.engine.input_method, InputMethod::Vni),
                );
                append_submenu(menu, method_menu, "Kiểu gõ");
            }

            if !charset_menu.is_null() {
                append_item(
                    charset_menu,
                    CMD_CHARSET_UNICODE,
                    "Unicode",
                    matches!(cfg.charset, Charset::Unicode),
                );
                append_item(
                    charset_menu,
                    CMD_CHARSET_TCVN3,
                    "TCVN3",
                    matches!(cfg.charset, Charset::Tcvn3),
                );
                append_item(
                    charset_menu,
                    CMD_CHARSET_VNI_WIN,
                    "VNI Windows",
                    matches!(cfg.charset, Charset::VniWindows),
                );
                append_submenu(menu, charset_menu, "Bảng mã");
            }

            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            append_item(
                menu,
                CMD_CLIPBOARD_CONVERT,
                "Chuyển mã Clipboard (Ctrl+Shift+F6)",
                false,
            );
            append_item(
                menu,
                CMD_CLIPBOARD_CASE,
                "Đổi HOA / thường Clipboard",
                false,
            );
            append_item(
                menu,
                CMD_TOGGLE_CLIPBOARD_FALLBACK,
                "Chế độ Clipboard cho Game",
                cfg.clipboard_fallback_enabled,
            );
            AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
            append_item(
                menu,
                CMD_TOGGLE_ADMIN,
                "Chạy với quyền Quản trị (Admin)",
                app_config::is_elevated(),
            );
            append_item(menu, CMD_OPEN_SETTINGS, "Mở bảng cài đặt...", false);
            append_item(menu, CMD_QUIT, "Thoát", false);

            let mut pt: POINT = zeroed();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                ptr::null(),
            );
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            DestroyMenu(menu);
        }
    }

    fn base_nid(self, cfg: &AppConfig) -> NOTIFYICONDATAW {
        let hicon = if cfg.engine.enabled {
            self.icon_vi
        } else {
            self.icon_en
        };
        build_nid(
            self.hwnd,
            hicon,
            cfg.engine.enabled,
            cfg.engine.input_method,
        )
    }
}

fn build_nid(
    hwnd: HWND,
    hicon: HICON,
    enabled: bool,
    input_method: InputMethod,
) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_UID;
    nid.hIcon = hicon;
    write_tooltip(&mut nid.szTip, enabled, input_method);
    nid
}

pub struct Win32Tray {
    handles: TrayHandles,
}

impl Win32Tray {
    pub fn create(hwnd: HWND, callback_msg: u32, cfg: &AppConfig) -> Option<Self> {
        let icon_vi = create_badge_hicon(true)?;
        let icon_en = create_badge_hicon(false)?;
        let handles = TrayHandles {
            hwnd,
            callback_msg,
            icon_vi,
            icon_en,
        };
        handles.add_to_shell(cfg);
        Some(Self { handles })
    }

    pub const fn handles(&self) -> TrayHandles {
        self.handles
    }
}

impl Drop for Win32Tray {
    fn drop(&mut self) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = zeroed();
            nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.handles.hwnd;
            nid.uID = TRAY_UID;
            Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.handles.icon_vi.is_null() {
                DestroyIcon(self.handles.icon_vi);
            }
            if !self.handles.icon_en.is_null() {
                DestroyIcon(self.handles.icon_en);
            }
        }
    }
}

unsafe fn append_item(menu: *mut core::ffi::c_void, id: usize, label: &str, checked: bool) {
    let mut wide = [0u16; 64];
    write_wide_buf(&mut wide, label);
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        AppendMenuW(menu, flags, id, wide.as_ptr());
    }
}

unsafe fn append_submenu(
    menu: *mut core::ffi::c_void,
    submenu: *mut core::ffi::c_void,
    label: &str,
) {
    let mut wide = [0u16; 64];
    write_wide_buf(&mut wide, label);
    unsafe {
        if AppendMenuW(menu, MF_POPUP, submenu as usize, wide.as_ptr()) == 0 {
            DestroyMenu(submenu);
        }
    }
}

fn write_tooltip(buf: &mut [u16; 128], enabled: bool, input_method: InputMethod) {
    let text = if !enabled {
        "CGTypeVN - Tiếng Anh (E)"
    } else {
        match input_method {
            InputMethod::Telex => "CGTypeVN - Tiếng Việt (Telex)",
            InputMethod::Vni => "CGTypeVN - Tiếng Việt (VNI)",
        }
    };
    write_wide_buf(buf, text);
}

fn write_wide_buf<const N: usize>(buf: &mut [u16; N], text: &str) {
    let mut i = 0usize;
    for unit in text.encode_utf16() {
        if i + 1 >= N {
            break;
        }
        buf[i] = unit;
        i += 1;
    }
    buf[i] = 0;
}

fn create_badge_hicon(is_vietnamese: bool) -> Option<HICON> {
    let mut bgra = [0u8; ICON_BUF_LEN];
    render_badge_bgra(is_vietnamese, &mut bgra);

    unsafe {
        let mut hdr: BITMAPV5HEADER = zeroed();
        hdr.bV5Size = size_of::<BITMAPV5HEADER>() as u32;
        hdr.bV5Width = ICON_SIZE as i32;
        hdr.bV5Height = -(ICON_SIZE as i32);
        hdr.bV5Planes = 1;
        hdr.bV5BitCount = 32;
        hdr.bV5Compression = BI_BITFIELDS;
        hdr.bV5RedMask = 0x00FF_0000;
        hdr.bV5GreenMask = 0x0000_FF00;
        hdr.bV5BlueMask = 0x0000_00FF;
        hdr.bV5AlphaMask = 0xFF00_0000;

        let hdc = GetDC(ptr::null_mut());
        let mut bits: *mut core::ffi::c_void = ptr::null_mut();
        let hbm_color: HBITMAP = CreateDIBSection(
            hdc,
            (&hdr as *const BITMAPV5HEADER).cast::<BITMAPINFO>(),
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        );
        ReleaseDC(ptr::null_mut(), hdc);

        if hbm_color.is_null() || bits.is_null() {
            if !hbm_color.is_null() {
                DeleteObject(hbm_color);
            }
            return None;
        }

        ptr::copy_nonoverlapping(bgra.as_ptr(), bits.cast::<u8>(), ICON_BUF_LEN);

        let hbm_mask = CreateBitmap(ICON_SIZE as i32, ICON_SIZE as i32, 1, 1, ptr::null());
        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&icon_info);

        DeleteObject(hbm_color);
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask);
        }

        if hicon.is_null() { None } else { Some(hicon) }
    }
}

// vẽ trực tiếp bitmap bgra 32x32 trên stack để tránh cấp phát heap và không dùng crate ảnh
pub(crate) fn render_badge_bgra(is_vietnamese: bool, buf: &mut [u8; ICON_BUF_LEN]) {
    let bg = if is_vietnamese {
        [216u8, 59, 1]
    } else {
        [37u8, 99, 235]
    };
    let fg = [255u8, 255, 255];

    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let bg_alpha = rounded_rect_coverage(fx, fy, 1.0, 1.0, 30.0, 30.0, 4.0);
            if bg_alpha <= 0.0 {
                continue;
            }

            let letter_alpha = if is_vietnamese {
                letter_v_coverage(fx, fy)
            } else {
                letter_e_coverage(fx, fy)
            };

            let r = lerp_u8(bg[0], fg[0], letter_alpha);
            let g = lerp_u8(bg[1], fg[1], letter_alpha);
            let b = lerp_u8(bg[2], fg[2], letter_alpha);
            let a = (bg_alpha * 255.0).round().clamp(0.0, 255.0) as u8;

            // premultiply theo định dạng dib 32-bit bgra của win32 gdi
            let scale = a as u16;
            let offset = (y * ICON_SIZE + x) * 4;
            buf[offset] = ((b as u16 * scale) / 255) as u8;
            buf[offset + 1] = ((g as u16 * scale) / 255) as u8;
            buf[offset + 2] = ((r as u16 * scale) / 255) as u8;
            buf[offset + 3] = a;
        }
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let v = (a as f32) + ((b as f32) - (a as f32)) * t.clamp(0.0, 1.0);
    v.round().clamp(0.0, 255.0) as u8
}

fn rounded_rect_coverage(x: f32, y: f32, left: f32, top: f32, w: f32, h: f32, r: f32) -> f32 {
    let cx = left + w * 0.5;
    let cy = top + h * 0.5;
    let hx = w * 0.5 - r;
    let hy = h * 0.5 - r;

    let dx = (x - cx).abs() - hx;
    let dy = (y - cy).abs() - hy;
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let inside = dx.max(dy).min(0.0);
    let sdf = outside + inside - r;
    (0.5 - sdf).clamp(0.0, 1.0)
}

fn letter_v_coverage(x: f32, y: f32) -> f32 {
    let d1 = dist_to_segment(x, y, 8.5, 7.5, 16.0, 24.5);
    let d2 = dist_to_segment(x, y, 23.5, 7.5, 16.0, 24.5);
    let dist = d1.min(d2) - 2.0;
    (0.5 - dist).clamp(0.0, 1.0)
}

fn letter_e_coverage(x: f32, y: f32) -> f32 {
    let in_stem = (9.0..=13.0).contains(&x) && (7.0..=25.0).contains(&y);
    let in_top = (9.0..=23.0).contains(&x) && (7.0..=10.5).contains(&y);
    let in_mid = (9.0..=21.0).contains(&x) && (14.5..=17.5).contains(&y);
    let in_bot = (9.0..=23.0).contains(&x) && (21.5..=25.0).contains(&y);
    if in_stem || in_top || in_mid || in_bot {
        1.0
    } else {
        0.0
    }
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 0.0 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let proj_x = ax + t * vx;
    let proj_y = ay + t * vy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{
        GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources,
    };

    #[test]
    fn tray_toggle_badge_and_hicon_cycle_ten_thousand_times_without_gdi_leak() {
        let mut vi = [0u8; ICON_BUF_LEN];
        let mut en = [0u8; ICON_BUF_LEN];
        let mut cfg = AppConfig::default();

        // tạo trước một cặp icon để khởi động bộ nhớ gdi ổn định trước khi đo
        let warmup = create_badge_hicon(true).expect("tạo icon khởi động thất bại");
        unsafe { DestroyIcon(warmup) };

        let proc_handle = unsafe { GetCurrentProcess() };
        let gdi_before = unsafe { GetGuiResources(proc_handle, GR_GDIOBJECTS) };

        for i in 0..10_000usize {
            let enabled = i % 2 == 0;
            cfg.engine.enabled = enabled;
            if enabled {
                render_badge_bgra(true, &mut vi);
            } else {
                render_badge_bgra(false, &mut en);
            }
            let hicon = create_badge_hicon(enabled).expect("tạo hicon trong stress test thất bại");
            unsafe {
                assert_ne!(DestroyIcon(hicon), 0);
            }
        }
        assert_ne!(vi, en);

        let gdi_after = unsafe { GetGuiResources(proc_handle, GR_GDIOBJECTS) };
        assert_eq!(gdi_before, gdi_after, "phát hiện rò rỉ gdi handle");
    }
}
