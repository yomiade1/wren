//! The tray icon, its menu, and the flyout that opens next to it.
//!
//! The icon shows ready, recording, paused and problem states (U9) and its tooltip is rebuilt
//! on every status change (R22). A left click opens the flyout next to the icon on whichever
//! edge and monitor the taskbar is (`flyout_place`); it closes when it loses focus or on Esc
//! (R22). Right click shows a short menu.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder,
};
use wren_session::Status;

use crate::flyout_place::{flyout_rect, Rect};
use crate::health::{self, Engine};
use crate::state::lock;
use crate::tray_icon::{self, Badge};

pub const FLYOUT: &str = "flyout";
const TRAY_ID: &str = "wren";
/// Flyout width and first height in CSS pixels; the page reports its real height.
const FLYOUT_WIDTH: f64 = 360.0;
const FLYOUT_FIRST_HEIGHT: f64 = 420.0;
const GAP: f64 = 12.0;

struct Icons {
    ready: Image<'static>,
    recording: Image<'static>,
    paused: Image<'static>,
    problem: Image<'static>,
}

struct TrayState {
    /// Where the icon was last clicked, to place the flyout.
    icon_rect: Option<Rect>,
    /// When the flyout last hid on focus loss: a click on the icon right after is the same
    /// gesture and must not reopen it.
    hidden_at: Option<Instant>,
    /// Height the page asked for, in CSS pixels.
    height: f64,
    badge: Option<Badge>,
    tooltip: String,
    pause_item: Option<MenuItem<tauri::Wry>>,
}

static STATE: OnceLock<Mutex<TrayState>> = OnceLock::new();
static ICONS: OnceLock<Icons> = OnceLock::new();

fn state() -> &'static Mutex<TrayState> {
    STATE.get_or_init(|| {
        Mutex::new(TrayState {
            icon_rect: None,
            hidden_at: None,
            height: FLYOUT_FIRST_HEIGHT,
            badge: None,
            tooltip: String::new(),
            pause_item: None,
        })
    })
}

fn icons() -> &'static Icons {
    ICONS.get_or_init(|| {
        let source = Image::from_bytes(include_bytes!("../../../assets/AppIcon.png")).ok();
        let make = |badge| {
            let pixels = match &source {
                Some(img) => tray_icon::render(img.rgba(), img.width(), img.height(), badge),
                None => vec![0; (tray_icon::SIZE * tray_icon::SIZE * 4) as usize],
            };
            Image::new_owned(pixels, tray_icon::SIZE, tray_icon::SIZE)
        };
        Icons {
            ready: make(Badge::None),
            recording: make(Badge::Recording),
            paused: make(Badge::Paused),
            problem: make(Badge::Problem),
        }
    })
}

fn image(badge: Badge) -> Image<'static> {
    let icons = icons();
    match badge {
        Badge::None => icons.ready.clone(),
        Badge::Recording => icons.recording.clone(),
        Badge::Paused => icons.paused.clone(),
        Badge::Problem => icons.problem.clone(),
    }
}

/// Creates the tray icon, its menu and the (hidden) flyout window.
pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Wren", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, "pause", "Pause the shortcut", true, None::<&str>)?;
    let transcribe =
        MenuItem::with_id(app, "transcribe", "Transcribe a file…", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Wren", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &open,
            &pause,
            &transcribe,
            &PredefinedMenuItem::separator(app)?,
            &quit_item,
        ],
    )?;
    lock(state()).pause_item = Some(pause);

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(image(Badge::None))
        // Explorer keeps the tooltip given at registration as part of the icon's accessible
        // name, so it is only the app name; the live state follows in `update`.
        .tooltip("Wren")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app, None),
            "transcribe" => show_main(app, Some("transcribe")),
            "pause" => toggle_pause(app),
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                rect,
                ..
            } = event
            {
                let position = rect.position.to_physical::<i32>(1.0);
                let size = rect.size.to_physical::<i32>(1.0);
                lock(state()).icon_rect =
                    Some(Rect::new(position.x, position.y, size.width, size.height));
                toggle_flyout(tray.app_handle());
            }
        })
        .build(app)?;

    WebviewWindowBuilder::new(app, FLYOUT, WebviewUrl::App("flyout.html".into()))
        .title("Wren")
        .inner_size(FLYOUT_WIDTH, FLYOUT_FIRST_HEIGHT)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(true)
        .visible(false)
        .build()?;
    Ok(())
}

/// Updates the icon and tooltip from the session status and engine state.
pub fn update(app: &AppHandle, status: Option<&Status>, engine: &Engine) {
    let badge = health::badge(status, engine);
    let tooltip = format!("Wren · {}", health::summary(status, engine));
    let paused = status.is_some_and(|s| s.paused);
    let mut st = lock(state());
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    if st.badge != Some(badge) {
        let _ = tray.set_icon(Some(image(badge)));
        st.badge = Some(badge);
    }
    if st.tooltip != tooltip {
        let _ = tray.set_tooltip(Some(&tooltip));
        st.tooltip = tooltip;
    }
    if let Some(item) = &st.pause_item {
        let _ = item.set_text(if paused {
            "Resume the shortcut"
        } else {
            "Pause the shortcut"
        });
    }
}

fn toggle_pause(app: &AppHandle) {
    if let Some(state) = app.try_state::<std::sync::Arc<crate::state::App>>() {
        let paused = state.status().is_some_and(|s| s.paused);
        let _ = state.command(wren_session::Command::SetPaused(!paused));
    }
}

pub fn quit(app: &AppHandle) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_visible(false);
    }
    crate::indicator::stop(app);
    app.exit(0);
}

/// Shows the main window, optionally on `page`.
pub fn show_main(app: &AppHandle, page: Option<&str>) {
    hide_flyout(app);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        if let Some(page) = page {
            let _ = window.emit("wren:go", page);
        }
    }
}

fn toggle_flyout(app: &AppHandle) {
    let Some(window) = app.get_webview_window(FLYOUT) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        hide_flyout(app);
        return;
    }
    let just_hidden = lock(state())
        .hidden_at
        .is_some_and(|at| at.elapsed() < Duration::from_millis(400));
    if just_hidden {
        return;
    }
    place_flyout(app);
    let _ = window.emit("flyout:open", ());
    let _ = window.show();
    let _ = window.set_focus();
}

/// Places the flyout by the tray icon at its current height.
pub fn place_flyout(app: &AppHandle) {
    let Some(window) = app.get_webview_window(FLYOUT) else {
        return;
    };
    let (icon, height) = {
        let st = lock(state());
        (st.icon_rect, st.height)
    };
    let monitor = match icon {
        Some(r) => app
            .monitor_from_point(f64::from(r.x + r.width / 2), f64::from(r.y + r.height / 2))
            .ok()
            .flatten(),
        None => None,
    }
    .or_else(|| app.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return };
    let scale = monitor.scale_factor();
    let m = Rect::new(
        monitor.position().x,
        monitor.position().y,
        monitor.size().width as i32,
        monitor.size().height as i32,
    );
    let w = monitor.work_area();
    let work = Rect::new(
        w.position.x,
        w.position.y,
        w.size.width as i32,
        w.size.height as i32,
    );
    let size = (
        (FLYOUT_WIDTH * scale).round() as i32,
        (height * scale).round() as i32,
    );
    let r = flyout_rect(m, work, icon, size, (GAP * scale).round() as i32);
    let _ = window.set_size(PhysicalSize::new(r.width as u32, r.height as u32));
    let _ = window.set_position(PhysicalPosition::new(r.x, r.y));
}

/// The flyout page measured its content.
pub fn flyout_height(app: &AppHandle, height: f64) {
    if height.is_finite() && height > 40.0 {
        lock(state()).height = height;
        if app
            .get_webview_window(FLYOUT)
            .is_some_and(|w| w.is_visible().unwrap_or(false))
        {
            place_flyout(app);
        }
    }
}

pub fn hide_flyout(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(FLYOUT) {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
            lock(state()).hidden_at = Some(Instant::now());
        }
    }
}

/// The flyout lost focus: it closes, like the system flyouts.
pub fn flyout_blurred(app: &AppHandle) {
    hide_flyout(app);
}

/// `--ui-smoke`: shows the flyout by the clock so its page runs its checks.
pub fn open_flyout_for_check(app: &AppHandle) {
    place_flyout(app);
    if let Some(window) = app.get_webview_window(FLYOUT) {
        let _ = window.emit("flyout:open", ());
        let _ = window.show();
    }
}
