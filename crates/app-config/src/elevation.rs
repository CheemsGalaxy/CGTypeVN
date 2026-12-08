use core::mem::{size_of, zeroed};
use core::ptr;
use std::path::Path;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::to_wide_null;

// truy vấn token hệ thống để phản ánh chính xác tiến trình hiện tại có đang chạy quyền admin không
pub fn is_elevated() -> bool {
    let mut token: HANDLE = ptr::null_mut();
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if opened == 0 || token.is_null() {
        return false;
    }

    let mut elevation: TOKEN_ELEVATION = unsafe { zeroed() };
    let mut returned = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    unsafe { CloseHandle(token) };
    ok != 0 && elevation.TokenIsElevated != 0
}

// nâng quyền qua verb runas và trả về lỗi hệ thống nếu người dùng bấm cancel trên hộp thoại uac
pub fn relaunch_elevated(exe: &Path, args: &str) -> Result<(), u32> {
    let verb = to_wide_null("runas");
    let file = to_wide_null(&exe.to_string_lossy());
    let params = to_wide_null(args);
    let params_ptr = if args.is_empty() {
        ptr::null()
    } else {
        params.as_ptr()
    };

    let res = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params_ptr,
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };

    if (res as isize) > 32 {
        Ok(())
    } else {
        Err(unsafe { GetLastError() })
    }
}

// hạ quyền bằng cách nhờ explorer.exe khởi chạy exe dưới token medium-integrity của người dùng thường
pub fn relaunch_de_elevated(exe: &Path) -> Result<(), u32> {
    let verb = to_wide_null("open");
    let explorer = to_wide_null("explorer.exe");
    let quoted_exe = format!("\"{}\"", exe.display());
    let params = to_wide_null(&quoted_exe);

    let res = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            explorer.as_ptr(),
            params.as_ptr(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };

    if (res as isize) > 32 {
        Ok(())
    } else {
        Err(unsafe { GetLastError() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_elevated_executes_without_error() {
        let _ = is_elevated();
    }
}
