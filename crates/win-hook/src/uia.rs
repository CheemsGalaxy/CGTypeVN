use core::ffi::c_void;
use core::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, S_OK, SysFreeString, SysStringLen};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, PostMessageW,
};
use windows_sys::core::{GUID, HRESULT};

use crate::game_mode::{ActiveGameKeys, GameProfile};
use crate::state::{
    FOCUS_FLAG_CLIPBOARD_FALLBACK, FOCUS_FLAG_OMNIBOX, FOCUS_FLAG_PACED_INJECTION,
    FOCUS_FLAG_UIA_READY, SharedState,
};

const CLSID_CUI_AUTOMATION: GUID = GUID::from_u128(0xff48dba4_60ef_4201_aa87_54103eef594e);
const IID_IUI_AUTOMATION: GUID = GUID::from_u128(0x30cbe57d_d9d0_452a_ab13_7ac5ac4825ee);
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_FOCUS_CHANGED_HANDLER: GUID = GUID::from_u128(0xc270f6b5_5c69_4290_9745_7a7c97169468);

const UIA_EDIT_CONTROL_TYPE_ID: i32 = 50004;
const UIA_DOCUMENT_CONTROL_TYPE_ID: i32 = 50030;
const UIA_COMBOBOX_CONTROL_TYPE_ID: i32 = 50003;
const UIA_TEXT_CONTROL_TYPE_ID: i32 = 50020;
const UIA_PANE_CONTROL_TYPE_ID: i32 = 50033;

const E_NOINTERFACE: HRESULT = 0x8000_4002u32 as i32;
const DEBOUNCE_MS: u64 = 15;
const BYPASS_RECOVERY_POLL_MS: u64 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusRule {
    pub exe: Box<str>,
    pub title: Box<str>,
    pub control_type: Box<str>,
    pub allow: bool,
}

#[derive(Debug, Clone)]
pub struct ContextPolicy {
    pub paced_apps: Box<[Box<str>]>,
    pub clipboard_fallback_enabled: bool,
    pub clipboard_fallback_apps: Box<[Box<str>]>,
    pub game_profiles: Box<[GameProfile]>,
    pub rules: Box<[FocusRule]>,
}

impl Default for ContextPolicy {
    fn default() -> Self {
        Self {
            paced_apps: Box::default(),
            clipboard_fallback_enabled: true,
            clipboard_fallback_apps: Box::default(),
            game_profiles: Box::default(),
            rules: Box::default(),
        }
    }
}

impl ContextPolicy {
    pub fn match_game_profile(
        &self,
        exe_path_lower: &str,
        exe_name_lower: &str,
    ) -> Option<&GameProfile> {
        self.game_profiles
            .iter()
            .find(|p| p.matches_process(exe_path_lower, exe_name_lower))
    }

    pub fn evaluate(
        &self,
        is_password: bool,
        exe_lower: &str,
        window_title: &str,
        control_type: &str,
        is_omnibox: bool,
    ) -> (bool, u8) {
        self.evaluate_with_path(
            is_password,
            exe_lower,
            exe_lower,
            window_title,
            control_type,
            is_omnibox,
        )
    }

    pub fn evaluate_with_path(
        &self,
        is_password: bool,
        exe_path_lower: &str,
        exe_name_lower: &str,
        window_title: &str,
        control_type: &str,
        is_omnibox: bool,
    ) -> (bool, u8) {
        let mut flags = FOCUS_FLAG_UIA_READY;
        if is_omnibox {
            flags |= FOCUS_FLAG_OMNIBOX;
        }
        if self
            .paced_apps
            .iter()
            .any(|app| wildcard_match_ci(app, exe_name_lower))
        {
            flags |= FOCUS_FLAG_PACED_INJECTION;
        }
        if self.clipboard_fallback_enabled
            && self
                .clipboard_fallback_apps
                .iter()
                .any(|app| wildcard_match_ci(app, exe_name_lower))
        {
            flags |= FOCUS_FLAG_CLIPBOARD_FALLBACK;
        }

        if is_password {
            return (true, flags);
        }

        // ưu tiên game profile để không bị exclusion chặn khi người dùng mở khung chat
        if self
            .match_game_profile(exe_path_lower, exe_name_lower)
            .is_some()
        {
            return (false, flags);
        }

        for rule in self.rules.iter() {
            if wildcard_match_ci(&rule.exe, exe_name_lower)
                && wildcard_match_ci(&rule.title, window_title)
                && wildcard_match_ci(&rule.control_type, control_type)
            {
                return (!rule.allow, flags);
            }
        }

        (false, flags)
    }
}

pub fn wildcard_match_ci(pattern: &str, text: &str) -> bool {
    if pattern == "*" || pattern.is_empty() {
        return true;
    }
    let pat: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let txt: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();

    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < txt.len() {
        if pi < pat.len() && (pat[pi] == '?' || pat[pi] == txt[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == '*' {
            star_idx = Some(pi);
            pi += 1;
            match_idx = ti;
        } else if let Some(s) = star_idx {
            pi = s + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < pat.len() && pat[pi] == '*' {
        pi += 1;
    }
    pi == pat.len()
}

pub fn is_omnibox_element(control_type: i32, name: &str, automation_id: &str) -> bool {
    if control_type != UIA_EDIT_CONTROL_TYPE_ID {
        return false;
    }
    let id_lower = automation_id.to_ascii_lowercase();
    if matches!(
        id_lower.as_str(),
        "view_1012" | "urlbar-input" | "addresseditbox"
    ) {
        return true;
    }
    let name_lower = name.to_lowercase();
    name_lower.contains("address and search bar")
        || name_lower.contains("search or enter address")
        || name_lower.contains("thanh địa chỉ")
        || name_lower.contains("address bar")
}

pub fn control_type_name(id: i32) -> &'static str {
    match id {
        UIA_EDIT_CONTROL_TYPE_ID => "Edit",
        UIA_DOCUMENT_CONTROL_TYPE_ID => "Document",
        UIA_COMBOBOX_CONTROL_TYPE_ID => "ComboBox",
        UIA_TEXT_CONTROL_TYPE_ID => "Text",
        UIA_PANE_CONTROL_TYPE_ID => "Pane",
        _ => "Other",
    }
}

enum UiaSignal {
    FocusChanged,
    Shutdown,
}

static UIA_WAKE_TX: RwLock<Option<SyncSender<UiaSignal>>> = RwLock::new(None);

// đánh thức luồng ngữ cảnh khi chuyển sang game directx vốn không phát sự kiện uia focus
pub(crate) fn notify_foreground_changed() {
    if let Ok(guard) = UIA_WAKE_TX.try_read()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.try_send(UiaSignal::FocusChanged);
    }
}

pub struct UiaMonitorHandle {
    policy: Arc<RwLock<ContextPolicy>>,
    signal_tx: SyncSender<UiaSignal>,
    join_handle: Option<JoinHandle<()>>,
}

impl UiaMonitorHandle {
    pub fn start(shared: Arc<SharedState>, initial_policy: ContextPolicy) -> Self {
        Self::start_with_notify(shared, initial_policy, 0, 0)
    }

    pub fn start_with_notify(
        shared: Arc<SharedState>,
        initial_policy: ContextPolicy,
        notify_hwnd: usize,
        game_focus_msg: u32,
    ) -> Self {
        let policy = Arc::new(RwLock::new(initial_policy));
        let worker_policy = Arc::clone(&policy);
        let (signal_tx, signal_rx) = sync_channel::<UiaSignal>(8);
        let cb_tx = signal_tx.clone();
        if let Ok(mut guard) = UIA_WAKE_TX.write() {
            *guard = Some(signal_tx.clone());
        }

        let join_handle = thread::Builder::new()
            .name("cgtype-uia-context".to_string())
            .spawn(move || {
                run_uia_loop(
                    shared,
                    worker_policy,
                    cb_tx,
                    signal_rx,
                    notify_hwnd,
                    game_focus_msg,
                )
            })
            .ok();

        Self {
            policy,
            signal_tx,
            join_handle,
        }
    }

    pub fn update_policy(&self, next: ContextPolicy) {
        if let Ok(mut guard) = self.policy.write() {
            *guard = next;
        }
        let _ = self.signal_tx.try_send(UiaSignal::FocusChanged);
    }

    pub fn refresh_focus(&self) {
        let _ = self.signal_tx.try_send(UiaSignal::FocusChanged);
    }

    pub fn shutdown(&mut self) {
        if let Ok(mut guard) = UIA_WAKE_TX.write() {
            *guard = None;
        }
        let _ = self.signal_tx.try_send(UiaSignal::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for UiaMonitorHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// bố cục vtable khớp trực tiếp với win32 metadata chính chủ microsoft (windows 0.101)
#[repr(C)]
struct FocusHandlerVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    handle_focus_changed: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct FocusHandlerObj {
    vtbl: *const FocusHandlerVtbl,
    ref_count: AtomicU32,
    tx: SyncSender<UiaSignal>,
}

static FOCUS_HANDLER_VTBL: FocusHandlerVtbl = FocusHandlerVtbl {
    query_interface: focus_handler_qi,
    add_ref: focus_handler_add_ref,
    release: focus_handler_release,
    handle_focus_changed: focus_handler_on_event,
};

unsafe extern "system" fn focus_handler_qi(
    this: *mut c_void,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    if ppv.is_null() || riid.is_null() {
        return E_NOINTERFACE;
    }
    let iid = unsafe { *riid };
    if guid_eq(iid, IID_IUNKNOWN) || guid_eq(iid, IID_FOCUS_CHANGED_HANDLER) {
        unsafe {
            *ppv = this;
            focus_handler_add_ref(this);
        }
        S_OK
    } else {
        unsafe { *ppv = ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn focus_handler_add_ref(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const FocusHandlerObj) };
    obj.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn focus_handler_release(this: *mut c_void) -> u32 {
    let obj = unsafe { &*(this as *const FocusHandlerObj) };
    let prev = obj.ref_count.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        unsafe {
            drop(Box::from_raw(this as *mut FocusHandlerObj));
        }
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn focus_handler_on_event(
    this: *mut c_void,
    _sender: *mut c_void,
) -> HRESULT {
    // không gọi truy vấn com nặng trong callback uia mà chỉ đánh thức luồng debounce
    let obj = unsafe { &*(this as *const FocusHandlerObj) };
    let _ = obj.tx.try_send(UiaSignal::FocusChanged);
    S_OK
}

fn guid_eq(a: GUID, b: GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

fn run_uia_loop(
    shared: Arc<SharedState>,
    policy: Arc<RwLock<ContextPolicy>>,
    cb_tx: SyncSender<UiaSignal>,
    signal_rx: std::sync::mpsc::Receiver<UiaSignal>,
    notify_hwnd: usize,
    game_focus_msg: u32,
) {
    let com_hr = unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32) };
    let com_inited = com_hr >= 0;

    let mut uia_raw: *mut c_void = ptr::null_mut();
    let created = unsafe {
        CoCreateInstance(
            &CLSID_CUI_AUTOMATION,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IUI_AUTOMATION,
            &mut uia_raw,
        )
    };
    if created < 0 || uia_raw.is_null() {
        if com_inited {
            unsafe { CoUninitialize() };
        }
        return;
    }

    let handler_ptr = Box::into_raw(Box::new(FocusHandlerObj {
        vtbl: &FOCUS_HANDLER_VTBL,
        ref_count: AtomicU32::new(1),
        tx: cb_tx,
    })) as *mut c_void;

    let subscribed = unsafe { uia_add_focus_handler(uia_raw, handler_ptr) } >= 0;
    let mut last_game_focus: Option<(usize, ActiveGameKeys)> = None;

    inspect_and_publish(
        uia_raw,
        &shared,
        &policy,
        &mut last_game_focus,
        notify_hwnd,
        game_focus_msg,
    );

    loop {
        // chỉ kiểm tra định kỳ khi đang bật force_bypass để tránh kẹt trạng thái nếu uia bỏ lỡ sự kiện focus
        let next_signal = if shared.is_force_bypass() {
            match signal_rx.recv_timeout(Duration::from_millis(BYPASS_RECOVERY_POLL_MS)) {
                Ok(sig) => Ok(sig),
                Err(RecvTimeoutError::Timeout) => {
                    inspect_and_publish(
                        uia_raw,
                        &shared,
                        &policy,
                        &mut last_game_focus,
                        notify_hwnd,
                        game_focus_msg,
                    );
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => Err(()),
            }
        } else {
            signal_rx.recv().map_err(|_| ())
        };

        match next_signal {
            Ok(UiaSignal::Shutdown) | Err(()) => break,
            Ok(UiaSignal::FocusChanged) => {
                // gộp nhiều sự kiện alt+tab liên tiếp trong cửa sổ 40ms để giữ cpu tối thiểu
                loop {
                    match signal_rx.recv_timeout(Duration::from_millis(DEBOUNCE_MS)) {
                        Ok(UiaSignal::FocusChanged) => continue,
                        Ok(UiaSignal::Shutdown) | Err(RecvTimeoutError::Disconnected) => {
                            cleanup_uia(uia_raw, handler_ptr, subscribed, com_inited);
                            return;
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                    }
                }
                inspect_and_publish(
                    uia_raw,
                    &shared,
                    &policy,
                    &mut last_game_focus,
                    notify_hwnd,
                    game_focus_msg,
                );
            }
        }
    }

    cleanup_uia(uia_raw, handler_ptr, subscribed, com_inited);
}

fn cleanup_uia(uia_raw: *mut c_void, handler_ptr: *mut c_void, subscribed: bool, com_inited: bool) {
    unsafe {
        if subscribed {
            let _ = uia_remove_focus_handler(uia_raw, handler_ptr);
        }
        com_release(handler_ptr);
        com_release(uia_raw);
        if com_inited {
            CoUninitialize();
        }
    }
}

fn inspect_and_publish(
    uia_raw: *mut c_void,
    shared: &SharedState,
    policy: &RwLock<ContextPolicy>,
    last_game_focus: &mut Option<(usize, ActiveGameKeys)>,
    notify_hwnd: usize,
    game_focus_msg: u32,
) {
    let mut is_password = false;
    let mut ctrl_type = 0i32;
    let mut name = String::new();
    let mut auto_id = String::new();

    let elem = unsafe { uia_get_focused_element(uia_raw) };
    if !elem.is_null() {
        unsafe {
            is_password = elem_is_password(elem);
            ctrl_type = elem_control_type(elem);
            name = elem_name(elem);
            auto_id = elem_automation_id(elem);
            com_release(elem);
        }
    }

    let hwnd = unsafe { GetForegroundWindow() };
    let (exe_path_lower, exe_name_lower) = foreground_exe_info_lower(hwnd);
    let title = foreground_window_title(hwnd);
    let is_omnibox = is_omnibox_element(ctrl_type, &name, &auto_id);
    let ctrl_str = control_type_name(ctrl_type);

    // tránh ghi đè cờ của cửa sổ mới nếu người dùng đã alt-tab trong lúc truy vấn com
    if unsafe { GetForegroundWindow() } != hwnd {
        return;
    }

    if let Ok(guard) = policy.read() {
        let (force_bypass, focus_flags) = guard.evaluate_with_path(
            is_password,
            &exe_path_lower,
            &exe_name_lower,
            &title,
            ctrl_str,
            is_omnibox,
        );
        shared.set_force_bypass(force_bypass);
        shared.set_focus_flags(focus_flags);

        if notify_hwnd != 0 && game_focus_msg != 0 {
            let next_keys = match guard.match_game_profile(&exe_path_lower, &exe_name_lower) {
                Some(profile) => ActiveGameKeys::from_profile(profile, 0),
                None => ActiveGameKeys::default(),
            };
            let next_focus = (hwnd as usize, next_keys);
            if last_game_focus.as_ref() != Some(&next_focus) {
                *last_game_focus = Some(next_focus);
                shared.update_active_game(next_keys);
                unsafe {
                    PostMessageW(notify_hwnd as HWND, game_focus_msg, 0, 0);
                }
            }
        }
    }
}

fn foreground_window_title(hwnd: HWND) -> String {
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn foreground_exe_info_lower(hwnd: HWND) -> (String, String) {
    if hwnd.is_null() {
        return (String::new(), String::new());
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 {
        return (String::new(), String::new());
    }
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_handle.is_null() {
        return (String::new(), String::new());
    }

    let mut path_buf = [0u16; 260];
    let mut len = path_buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(proc_handle, 0, path_buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(proc_handle) };
    if ok == 0 || len == 0 {
        return (String::new(), String::new());
    }

    let full_lower = String::from_utf16_lossy(&path_buf[..len as usize]).to_ascii_lowercase();
    let name_lower = full_lower
        .rsplit('\\')
        .next()
        .unwrap_or(&full_lower)
        .to_string();
    (full_lower, name_lower)
}

unsafe fn vtbl_slot(obj: *mut c_void, slot: usize) -> *const c_void {
    unsafe {
        let vtbl = *(obj as *const *const *const c_void);
        *vtbl.add(slot)
    }
}

unsafe fn com_release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 =
            core::mem::transmute(vtbl_slot(obj, 2));
        f(obj);
    }
}

unsafe fn uia_get_focused_element(uia: *mut c_void) -> *mut c_void {
    let mut elem: *mut c_void = ptr::null_mut();
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
            core::mem::transmute(vtbl_slot(uia, 8));
        if f(uia, &mut elem) >= 0 {
            elem
        } else {
            ptr::null_mut()
        }
    }
}

unsafe fn uia_add_focus_handler(uia: *mut c_void, handler: *mut c_void) -> HRESULT {
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT =
            core::mem::transmute(vtbl_slot(uia, 39));
        f(uia, ptr::null_mut(), handler)
    }
}

unsafe fn uia_remove_focus_handler(uia: *mut c_void, handler: *mut c_void) -> HRESULT {
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT =
            core::mem::transmute(vtbl_slot(uia, 40));
        f(uia, handler)
    }
}

unsafe fn elem_control_type(elem: *mut c_void) -> i32 {
    let mut val = 0i32;
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT =
            core::mem::transmute(vtbl_slot(elem, 21));
        if f(elem, &mut val) >= 0 { val } else { 0 }
    }
}

unsafe fn elem_is_password(elem: *mut c_void) -> bool {
    let mut val = 0i32;
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut i32) -> HRESULT =
            core::mem::transmute(vtbl_slot(elem, 35));
        f(elem, &mut val) >= 0 && val != 0
    }
}

unsafe fn elem_name(elem: *mut c_void) -> String {
    unsafe { read_bstr_slot(elem, 23) }
}

unsafe fn elem_automation_id(elem: *mut c_void) -> String {
    unsafe { read_bstr_slot(elem, 29) }
}

unsafe fn read_bstr_slot(elem: *mut c_void, slot: usize) -> String {
    let mut bstr: *mut u16 = ptr::null_mut();
    unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> HRESULT =
            core::mem::transmute(vtbl_slot(elem, slot));
        if f(elem, &mut bstr) < 0 || bstr.is_null() {
            return String::new();
        }
        let max_len = (SysStringLen(bstr) as usize).min(512);
        let mut len = 0usize;
        while len < max_len && *bstr.add(len) != 0 {
            len += 1;
        }
        let text = String::from_utf16_lossy(core::slice::from_raw_parts(bstr, len));
        SysFreeString(bstr);
        text
    }
}
