//! Spike B (M0): can a Tauri window be the recording indicator?
//!
//! Requirements: top-most, never takes focus (on show or on click), placed on the monitor of
//! the focused window, and still exposed to screen readers. Run with
//! `cargo run -p wren-app --example spike_indicator -- [seconds]` and drive it with
//! `docs/rewrite/decisions/spike-indicator-check.ps1`. See `docs/rewrite/decisions/indicator.md`.
//!
//! This is throwaway proof code; M4 builds the real indicator in `wren-hud`.

#![allow(clippy::unwrap_used)] // spike code: failing loudly is the point

#[cfg(not(windows))]
fn main() {
    eprintln!("spike_indicator is Windows-only");
}

#[cfg(windows)]
fn main() {
    imp::main();
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use tauri::http::Response;
    use tauri::{PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOPMOST,
    };

    const PAGE: &str = r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>Wren recording indicator</title>
<style>
html,body{margin:0;height:100%;background:#17131a;color:#f6f2f7;font:600 15px/1.2 "Segoe UI",system-ui,sans-serif}
body{display:flex;align-items:center;justify-content:center;gap:10px;border-radius:14px}
.dot{width:10px;height:10px;border-radius:50%;background:#f6699a}
</style></head><body>
<span class="dot" aria-hidden="true"></span>
<div id="state" role="status" aria-live="polite">Listening</div>
</body></html>"#;

    const STATES: [&str; 4] = ["Listening", "Transcribing", "Inserted", "Nothing heard"];
    const WIDTH: f64 = 260.0;
    const HEIGHT: f64 = 56.0;

    pub fn main() {
        let seconds: u64 = std::env::args()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(20);
        let mut context = tauri::generate_context!();
        context.config_mut().app.windows.clear(); // no main window, only the indicator

        tauri::Builder::default()
            .register_uri_scheme_protocol("spike", |_ctx, _req| {
                Response::builder()
                    .header("Content-Type", "text/html; charset=utf-8")
                    .body(PAGE.as_bytes().to_vec())
                    .unwrap()
            })
            .setup(move |app| {
                let handle = app.handle().clone();
                std::thread::spawn(move || run(handle, seconds));
                Ok(())
            })
            .run(context)
            .unwrap();
    }

    fn run(app: tauri::AppHandle, seconds: u64) {
        // Give the harness time to put another app in the foreground.
        std::thread::sleep(Duration::from_secs(3));
        let foreground = unsafe { GetForegroundWindow() };

        let window = WebviewWindowBuilder::new(
            &app,
            "indicator",
            WebviewUrl::CustomProtocol("spike://localhost/".parse().unwrap()),
        )
        .title("Wren recording indicator")
        .inner_size(WIDTH, HEIGHT)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .shadow(false)
        .visible(false)
        .build()
        .unwrap();

        // Bottom centre of the work area of the monitor holding the foreground window.
        let hwnd = window.hwnd().unwrap();
        let (left, top, right, bottom, mon_dpi) = unsafe {
            let monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(monitor, &mut info).ok().unwrap();
            let w = info.rcWork;
            (
                w.left,
                w.top,
                w.right,
                w.bottom,
                GetDpiForWindow(foreground),
            )
        };
        let scale = window.scale_factor().unwrap();
        let (w, h) = ((WIDTH * scale) as i32, (HEIGHT * scale) as i32);
        let x = left + (right - left - w) / 2;
        let y = bottom - h - (24.0 * scale) as i32;
        window.set_position(PhysicalPosition::new(x, y)).unwrap();
        window.show().unwrap();
        std::thread::sleep(Duration::from_millis(300));

        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let after = unsafe { GetForegroundWindow() };
        println!(
            "SPIKE shown hwnd={} foreground_before={} foreground_after={} topmost={} noactivate={} work_area={left},{top},{right},{bottom} target_dpi={mon_dpi} scale={scale} pos={x},{y} size={w}x{h}",
            hwnd.0 as isize,
            foreground.0 as isize,
            after.0 as isize,
            ex & WS_EX_TOPMOST.0 != 0,
            ex & WS_EX_NOACTIVATE.0 != 0,
        );

        let ticks = seconds * 2;
        for i in 0..ticks {
            let state = STATES[(i as usize / 3) % STATES.len()];
            let _ = window.eval(format!(
                "document.getElementById('state').textContent = {state:?};"
            ));
            std::thread::sleep(Duration::from_millis(500));
        }
        let fg = unsafe { GetForegroundWindow() };
        println!("SPIKE done foreground_end={}", fg.0 as isize);
        app.exit(0);
    }
}
