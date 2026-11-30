//! Win32 pieces of the indicator: the monitor of the focused window, and moving keyboard
//! focus to the indicator for review and back to the app afterwards.
//!
//! Window handles are passed as `isize` so callers can keep them across threads.

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND,
    DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, SetForegroundWindow, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    WS_EX_TOPMOST,
};

use crate::place::Area;

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

/// The window that has focus now, or 0.
pub fn foreground() -> isize {
    // SAFETY: no arguments; returns a handle value or null.
    unsafe { GetForegroundWindow() }.0 as isize
}

/// The work area and scale (1.0 = 96 DPI) of the monitor holding the focused window. With no
/// focused window, the monitor under the mouse pointer.
pub fn focused_monitor() -> (Area, f64) {
    // SAFETY: plain Win32 queries with valid out-pointers.
    unsafe {
        let fg = GetForegroundWindow();
        let monitor = if fg.0.is_null() {
            let mut point = POINT::default();
            if GetCursorPos(&mut point).is_ok() {
                MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST)
            } else {
                MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
            }
        } else {
            MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
        };
        monitor_area(monitor)
    }
}

unsafe fn monitor_area(monitor: HMONITOR) -> (Area, f64) {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid MONITORINFO with cbSize set.
    let work = if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        info.rcWork
    } else {
        windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        }
    };
    let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
    // SAFETY: valid out-pointers.
    let scale =
        match unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
            Ok(()) if dpi_x > 0 => f64::from(dpi_x) / 96.0,
            _ => 1.0,
        };
    (
        Area {
            left: work.left,
            top: work.top,
            right: work.right,
            bottom: work.bottom,
        },
        scale,
    )
}

/// Brings `window` to the foreground so it gets keyboard input. Windows only lets the
/// foreground app do that freely, so when a plain request is refused this joins the
/// foreground thread's input queue for the moment of the call (no key presses are faked).
/// Returns whether `window` is now in the foreground.
pub fn take_focus(window: isize) -> bool {
    let target = hwnd(window);
    // SAFETY: Win32 calls on a window handle owned by this process; the input queues are
    // detached again before returning.
    unsafe {
        if SetForegroundWindow(target).as_bool() && GetForegroundWindow() == target {
            return true;
        }
        let fg = GetForegroundWindow();
        let fg_thread = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        let attached = fg_thread != 0
            && fg_thread != me
            && windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, true).as_bool();
        let _ = BringWindowToTop(target);
        let _ = SetForegroundWindow(target);
        let _ = SetFocus(Some(target));
        if attached {
            let _ = windows::Win32::System::Threading::AttachThreadInput(me, fg_thread, false);
        }
        GetForegroundWindow() == target
    }
}

/// Gives focus back to `window` (the app that had it before review). Allowed because Wren is
/// the foreground app at that moment. Returns whether it worked.
pub fn give_focus(window: isize) -> bool {
    let target = hwnd(window);
    if window == 0 {
        return false;
    }
    // SAFETY: IsWindow guards against a handle that was closed during review.
    unsafe {
        if !IsWindow(Some(target)).as_bool() {
            return false;
        }
        let _ = SetForegroundWindow(target);
        GetForegroundWindow() == target
    }
}

/// For checks: whether a window is top-most and never activated, and where it is.
pub fn describe(window: isize) -> (bool, bool, Area) {
    let mut rect = windows::Win32::Foundation::RECT::default();
    // SAFETY: plain queries; a stale handle just fails and leaves the defaults.
    let ex = unsafe {
        let _ = GetWindowRect(hwnd(window), &mut rect);
        GetWindowLongPtrW(hwnd(window), GWL_EXSTYLE) as u32
    };
    (
        ex & WS_EX_TOPMOST.0 != 0,
        ex & WS_EX_NOACTIVATE.0 != 0,
        Area {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        },
    )
}

/// Rounded corners on Windows 11 for a floating indicator, square when it sits on the top
/// edge. Windows 10 ignores this and keeps square corners.
pub fn set_rounded(window: isize, rounded: bool) {
    let preference: DWM_WINDOW_CORNER_PREFERENCE = if rounded {
        DWMWCP_ROUND
    } else {
        DWMWCP_DONOTROUND
    };
    // SAFETY: the attribute value is a DWM_WINDOW_CORNER_PREFERENCE of the size given.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd(window),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const preference).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_monitor_has_a_real_work_area_and_scale() {
        let (area, scale) = focused_monitor();
        assert!(area.width() > 0 && area.height() > 0, "{area:?}");
        assert!((0.5..=5.0).contains(&scale), "{scale}");
    }

    #[test]
    fn giving_focus_to_nothing_fails_quietly() {
        assert!(!give_focus(0));
    }
}
