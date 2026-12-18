use core::mem::{size_of, zeroed};
use core::ptr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use win_hook::is_ignored_shell_window;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible,
};
use windows_sys::core::BOOL;

const CORE_WINDOW_CLASS_WIDE: &[u16] = &[
    b'W' as u16,
    b'i' as u16,
    b'n' as u16,
    b'd' as u16,
    b'o' as u16,
    b'w' as u16,
    b's' as u16,
    b'.' as u16,
    b'U' as u16,
    b'I' as u16,
    b'.' as u16,
    b'C' as u16,
    b'o' as u16,
    b'r' as u16,
    b'e' as u16,
    b'.' as u16,
    b'C' as u16,
    b'o' as u16,
    b'r' as u16,
    b'e' as u16,
    b'W' as u16,
    b'i' as u16,
    b'n' as u16,
    b'd' as u16,
    b'o' as u16,
    b'w' as u16,
    0,
];

#[derive(Debug, Clone)]
pub struct PickedWindow {
    pub exe_name: String,
    pub exe_path: String,
    pub title: String,
}

pub fn browse_executable_dialog(owner: HWND) -> Option<PathBuf> {
    let mut file_buf = [0u16; 520];
    let filter: Vec<u16> = "Executable (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn: OPENFILENAMEW = unsafe { zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])))
}

pub fn capture_other_foreground_window() -> Option<PickedWindow> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() || is_ignored_shell_window(hwnd) {
            return None;
        }
        let (exe_path, exe_name) = resolve_window_exe(hwnd, true)?;
        if matches!(
            exe_name.to_ascii_lowercase().as_str(),
            "cgtypevn.exe" | "cgtypevn-settings.exe"
        ) {
            return None;
        }

        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&title_buf[..tlen as usize])
        } else {
            String::new()
        };
        Some(PickedWindow {
            exe_name,
            exe_path,
            title,
        })
    }
}

pub fn enumerate_running_window_apps() -> HashMap<String, String> {
    let mut apps = HashMap::new();
    let ptr = (&mut apps as *mut HashMap<String, String>) as LPARAM;
    unsafe {
        EnumWindows(Some(enum_windows_proc), ptr);
    }
    apps
}

pub fn resolve_fallback_exe_path(exe_name: &str) -> Option<String> {
    let trimmed = exe_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if Path::new(trimmed).exists() {
        return Some(trimmed.to_string());
    }
    if let Ok(sys_root) = std::env::var("SystemRoot") {
        let sys32 = Path::new(&sys_root).join("System32").join(trimmed);
        if sys32.exists() {
            return Some(sys32.to_string_lossy().to_string());
        }
        let root_exe = Path::new(&sys_root).join(trimmed);
        if root_exe.exists() {
            return Some(root_exe.to_string_lossy().to_string());
        }
    }
    None
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if unsafe { IsWindowVisible(hwnd) } == 0 || is_ignored_shell_window(hwnd) {
        return 1;
    }
    if let Some((exe_path, exe_name)) = resolve_window_exe(hwnd, true) {
        let lower = exe_name.to_ascii_lowercase();
        if !matches!(lower.as_str(), "cgtypevn.exe" | "cgtypevn-settings.exe") {
            let map = unsafe { &mut *(lparam as *mut HashMap<String, String>) };
            map.entry(lower).or_insert(exe_path);
        }
    }
    1
}

fn resolve_window_exe(hwnd: HWND, exclude_self: bool) -> Option<(String, String)> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 || (exclude_self && pid == std::process::id()) {
        return None;
    }

    let (mut exe_path, mut exe_name) = query_pid_exe(pid)?;
    if exe_name.eq_ignore_ascii_case("applicationframehost.exe") {
        let core_hwnd = unsafe {
            FindWindowExW(
                hwnd,
                ptr::null_mut(),
                CORE_WINDOW_CLASS_WIDE.as_ptr(),
                ptr::null(),
            )
        };
        if !core_hwnd.is_null() {
            let mut child_pid = 0u32;
            unsafe { GetWindowThreadProcessId(core_hwnd, &mut child_pid) };
            if child_pid != 0
                && child_pid != pid
                && let Some((cpath, cname)) = query_pid_exe(child_pid)
            {
                exe_path = cpath;
                exe_name = cname;
            }
        }
    }
    Some((exe_path, exe_name))
}

fn query_pid_exe(pid: u32) -> Option<(String, String)> {
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_handle.is_null() {
        return None;
    }
    let mut path_buf = [0u16; 260];
    let mut len = path_buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(proc_handle, 0, path_buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(proc_handle) };
    if ok == 0 || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&path_buf[..len as usize]);
    let name = full.rsplit('\\').next()?.to_string();
    if name.is_empty() {
        return None;
    }
    Some((full, name))
}
