//! `--ui-smoke <report.json>`: a UI smoke test run in CI (and locally). The main window and
//! the tray flyout each walk through their pages with the real backend, check what they
//! show (see `ui/src/smoke.ts`) and report here. When both have reported, or after
//! [`TIMEOUT`], the report is written and the app exits: 0 when every check passed, 1 when not.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::AppHandle;

/// Windows that must report.
pub const WINDOWS: [&str; 2] = ["main", crate::tray::FLYOUT];
pub const TIMEOUT: Duration = Duration::from_secs(90);

static REPORTS: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());

pub fn report(app: &AppHandle, path: &Path, window: &str, report: Value) {
    let mut reports = crate::state::lock(&REPORTS);
    reports.retain(|(w, _)| w != window);
    reports.push((window.to_owned(), report));
    if WINDOWS.iter().all(|w| reports.iter().any(|(r, _)| r == w)) {
        let all = reports.clone();
        drop(reports);
        finish(app, path, &all, false);
    }
}

/// Exits with a failure if not every window reported in time.
pub fn watchdog(app: AppHandle, path: std::path::PathBuf) {
    std::thread::spawn(move || {
        std::thread::sleep(TIMEOUT);
        let all = crate::state::lock(&REPORTS).clone();
        finish(&app, &path, &all, true);
    });
}

fn finish(app: &AppHandle, path: &Path, reports: &[(String, Value)], timed_out: bool) {
    let passed = !timed_out
        && WINDOWS.iter().all(|w| {
            reports.iter().any(|(r, v)| {
                r == w
                    && v.get("failures")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty)
            })
        });
    let body = json!({
        "passed": passed,
        "timed_out": timed_out,
        "windows": reports.iter().map(|(w, v)| json!({"window": w, "report": v})).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&body).unwrap_or_default();
    if let Err(error) = std::fs::write(path, text) {
        eprintln!("could not write the smoke report: {error}");
    }
    tracing::info!(passed, timed_out, "ui smoke test finished");
    crate::indicator::stop(app);
    app.exit(i32::from(!passed));
}
