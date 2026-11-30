//! Reading the foreground window and focused field: Win32 for the window, process and focus
//! window; UI Automation for the focused element, password flag, selection and nearby text.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, HWND};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
    TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, SAFEARRAY};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationValuePattern, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Character, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongW, GetWindowTextW,
    GetWindowThreadProcessId, ES_PASSWORD, GUITHREADINFO, GWL_STYLE,
};

use crate::target::{files_from_title, Access, Focus, Target, PRECEDING_CHARS, SELECTION_CHARS};

/// UI Automation calls to a hung app give up after this long.
const UIA_TIMEOUT_MS: u32 = 1_000;

/// A UI Automation client for the current thread (which must have COM initialised).
pub(crate) struct Uia(IUIAutomation);

impl Uia {
    pub(crate) fn new() -> Option<Self> {
        // SAFETY: COM is initialised on this thread by the caller.
        let automation: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok()?;
        if let Ok(two) = automation.cast::<IUIAutomation2>() {
            // SAFETY: plain setters on a live interface.
            unsafe {
                let _ = two.SetConnectionTimeout(UIA_TIMEOUT_MS);
                let _ = two.SetTransactionTimeout(UIA_TIMEOUT_MS);
            }
        }
        Some(Self(automation))
    }

    pub(crate) fn focused(&self) -> Option<IUIAutomationElement> {
        // SAFETY: live interface.
        unsafe { self.0.GetFocusedElement() }.ok()
    }
}

/// Reads the foreground window. `detail` adds the program's name and the elevation check;
/// `read_context` adds the title, selection and text before the cursor.
pub(crate) fn snapshot(uia: Option<&Uia>, detail: bool, read_context: bool) -> Target {
    // SAFETY: no arguments.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return Target::default();
    }
    let mut pid = 0u32;
    // SAFETY: valid out-pointer.
    let thread = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let mut target = Target {
        window: hwnd.0 as isize,
        process_id: pid,
        ..Target::default()
    };
    if detail {
        if let Some(path) = process_path(pid) {
            target.process = path.rsplit('\\').next().unwrap_or(&path).to_owned();
            target.app_name = app_name(&path);
        }
        target.access = access(pid);
    }

    let mut gui = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: valid struct with its size set.
    let focus_window = if thread != 0 && unsafe { GetGUIThreadInfo(thread, &mut gui) }.is_ok() {
        gui.hwndFocus
    } else {
        HWND::default()
    };

    let element = uia
        .and_then(Uia::focused)
        // SAFETY: live interface.
        .filter(|el| unsafe { el.CurrentProcessId() }.is_ok_and(|p| p as u32 == pid));
    let mut focus = Focus {
        window: focus_window.0 as isize,
        ..Focus::default()
    };
    if let Some(el) = &element {
        focus.element = runtime_id(el);
        // SAFETY: live interface.
        focus.is_password = unsafe { el.CurrentIsPassword() }.is_ok_and(|b| b.as_bool());
        if detail {
            // SAFETY: live interface.
            let kind = unsafe { el.CurrentLocalizedControlType() }
                .map(|s| s.to_string())
                .unwrap_or_default();
            // SAFETY: live interface.
            let name = unsafe { el.CurrentName() }
                .map(|s| s.to_string())
                .unwrap_or_default();
            focus.is_search =
                kind.to_lowercase().contains("search") || name.to_lowercase().contains("search");
        }
    } else if !focus_window.is_invalid() {
        // Without UI Automation, a classic password box can still be recognised.
        focus.is_password = is_win32_password_box(focus_window);
    }
    if !focus_window.is_invalid() || !focus.element.is_empty() {
        target.focus = Some(focus);
    }

    if read_context && !target.is_password() {
        let title = window_title(hwnd);
        target.workspace_files = files_from_title(&title);
        target.title = Some(title).filter(|t| !t.is_empty());
        if let Some(el) = &element {
            let (selected, preceding) = selection_and_preceding(el);
            target.selected_text = selected;
            target.preceding_text = preceding;
        }
    }
    target
}

fn window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: valid buffer.
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

fn is_win32_password_box(hwnd: HWND) -> bool {
    let mut class = [0u16; 64];
    // SAFETY: valid buffer and window handle (a stale handle just fails).
    let len = unsafe { GetClassNameW(hwnd, &mut class) };
    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
    // SAFETY: as above.
    class.eq_ignore_ascii_case("Edit")
        && unsafe { GetWindowLongW(hwnd, GWL_STYLE) } & ES_PASSWORD != 0
}

/// The element's UI Automation runtime ID: stable for as long as the element exists.
pub(crate) fn runtime_id(el: &IUIAutomationElement) -> Vec<i32> {
    // SAFETY: the SAFEARRAY returned by GetRuntimeId is a one-dimensional array of i32 owned
    // by us; it is read inside Access/Unaccess and destroyed exactly once.
    unsafe {
        let Ok(array) = el.GetRuntimeId() else {
            return Vec::new();
        };
        if array.is_null() {
            return Vec::new();
        }
        let ids = read_i32_array(array).unwrap_or_default();
        let _ = SafeArrayDestroy(array);
        ids
    }
}

/// # Safety
/// `array` must be a valid one-dimensional SAFEARRAY of `i32`.
unsafe fn read_i32_array(array: *mut SAFEARRAY) -> Option<Vec<i32>> {
    // SAFETY: guaranteed by the caller.
    unsafe {
        let low = SafeArrayGetLBound(array, 1).ok()?;
        let high = SafeArrayGetUBound(array, 1).ok()?;
        let count = usize::try_from(high - low + 1).ok()?;
        let mut data: *mut c_void = std::ptr::null_mut();
        SafeArrayAccessData(array, &mut data).ok()?;
        let ids = if data.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(data as *const i32, count).to_vec()
        };
        let _ = SafeArrayUnaccessData(array);
        Some(ids)
    }
}

fn selection_and_preceding(el: &IUIAutomationElement) -> (Option<String>, Option<String>) {
    // SAFETY: COM calls on live interfaces; every result is checked.
    unsafe {
        let Ok(pattern) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
        else {
            return (None, None);
        };
        let Ok(ranges) = pattern.GetSelection() else {
            return (None, None);
        };
        if ranges.Length().unwrap_or(0) < 1 {
            return (None, None);
        }
        let Ok(range) = ranges.GetElement(0) else {
            return (None, None);
        };
        let selected = range
            .GetText(SELECTION_CHARS as i32)
            .map(|s| s.to_string())
            .ok()
            .filter(|s| !s.is_empty());
        let preceding = range.Clone().ok().and_then(|before| {
            before
                .MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    &range,
                    TextPatternRangeEndpoint_Start,
                )
                .ok()?;
            before
                .MoveEndpointByUnit(
                    TextPatternRangeEndpoint_Start,
                    TextUnit_Character,
                    -(PRECEDING_CHARS as i32),
                )
                .ok()?;
            let text = before.GetText(PRECEDING_CHARS as i32 * 2).ok()?.to_string();
            let tail: String = {
                let chars: Vec<char> = text.chars().collect();
                chars[chars.len().saturating_sub(PRECEDING_CHARS)..]
                    .iter()
                    .collect()
            };
            Some(tail)
        });
        (selected, preceding)
    }
}

/// The whole text of a field, up to `limit` characters, for the correction observer.
pub(crate) fn field_text(el: &IUIAutomationElement, limit: i32) -> Option<String> {
    // SAFETY: COM calls on live interfaces.
    unsafe {
        if let Ok(pattern) = el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            if let Ok(text) = pattern.DocumentRange().and_then(|r| r.GetText(limit)) {
                return Some(text.to_string());
            }
        }
        let value = el
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .ok()?;
        value.CurrentValue().ok().map(|s| s.to_string())
    }
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle we opened, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open_process(pid: u32) -> Option<Handle> {
    // SAFETY: plain call; the handle is closed by `Handle`.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(Handle)
}

fn process_path(pid: u32) -> Option<String> {
    let process = open_process(pid)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buffer and length match.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

/// The program's description from its version resource ("Microsoft Word"), or its file name
/// without `.exe`. Cached per path.
fn app_name(path: &str) -> String {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(name) = cache.lock().ok().and_then(|c| c.get(path).cloned()) {
        return name;
    }
    let file = path.rsplit('\\').next().unwrap_or(path);
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file);
    let name = file_description(path)
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| stem.to_owned());
    if let Ok(mut cache) = cache.lock() {
        cache.insert(path.to_owned(), name.clone());
    }
    name
}

fn file_description(path: &str) -> Option<String> {
    let wide = HSTRING::from(path);
    // SAFETY: version-info calls with buffers sized as the API reports; pointers returned by
    // VerQueryValueW point inside `data`, which outlives their use.
    unsafe {
        let size = GetFileVersionInfoSizeW(&wide, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&wide, None, size, data.as_mut_ptr() as *mut c_void).ok()?;
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let mut key = "\\StringFileInfo\\040904b0\\FileDescription".to_owned();
        if VerQueryValueW(
            data.as_ptr() as *const c_void,
            &HSTRING::from("\\VarFileInfo\\Translation"),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            && len >= 4
            && !ptr.is_null()
        {
            let pair = std::slice::from_raw_parts(ptr as *const u16, 2);
            key = format!(
                "\\StringFileInfo\\{:04x}{:04x}\\FileDescription",
                pair[0], pair[1]
            );
        }
        if !VerQueryValueW(
            data.as_ptr() as *const c_void,
            &HSTRING::from(key),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || ptr.is_null()
        {
            return None;
        }
        PCWSTR(ptr as *const u16).to_string().ok()
    }
}

fn integrity_level(process: HANDLE) -> windows::core::Result<u32> {
    // SAFETY: token handle closed below; the buffer is u64-aligned and sized as reported,
    // and holds a TOKEN_MANDATORY_LABEL whose SID points inside it.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token)?;
        let token = Handle(token);
        let mut len = 0u32;
        let _ = GetTokenInformation(token.0, TokenIntegrityLevel, None, 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(buf.as_mut_ptr() as *mut c_void),
            len,
            &mut len,
        )?;
        let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let count = *GetSidSubAuthorityCount(label.Label.Sid);
        Ok(*GetSidSubAuthority(
            label.Label.Sid,
            u32::from(count.saturating_sub(1)),
        ))
    }
}

/// Whether the process runs with higher rights than Wren, in which case Windows drops Wren's
/// keystrokes to it (UIPI).
fn access(pid: u32) -> Access {
    static OWN: OnceLock<Option<u32>> = OnceLock::new();
    // SAFETY: pseudo-handle for this process; need not be closed.
    let own = *OWN.get_or_init(|| integrity_level(unsafe { GetCurrentProcess() }).ok());
    let Some(own) = own else {
        return Access::Unknown;
    };
    let Some(process) = open_process(pid) else {
        return Access::Unknown;
    };
    match integrity_level(process.0) {
        Ok(level) if level > own => Access::Elevated,
        Ok(_) => Access::Normal,
        // A medium-integrity process may not open the token of an elevated one.
        Err(e) if e.code() == E_ACCESSDENIED => Access::Elevated,
        Err(_) => Access::Unknown,
    }
}
