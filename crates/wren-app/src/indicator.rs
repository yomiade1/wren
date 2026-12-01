//! The recording indicator window: a Tauri webview (`ui/src/indicator.html`) driven by
//! [`wren_hud::Controller`] on its own thread.
//!
//! The window is built top-most, never activated and hidden (Spike B, see
//! `docs/rewrite/decisions/indicator.md`). The HUD thread turns session updates into
//! controller events and carries out the effects: placing the window on the focused window's
//! monitor, sending the view to the page, and moving focus for review. Focus changes run on
//! the UI thread, in order with the window's own focusability change.
//!
//! The debug menu (`--debug-indicator`) switches the indicator to a [`Preview`] session, so
//! every state can be shown and its buttons tried; real session updates wait meanwhile and
//! take over again when the preview goes idle.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{
    AppHandle, Emitter, EventTarget, Manager, PhysicalPosition, PhysicalSize, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder,
};
use wren_core::ShortcutKey;
use wren_hud::preview::{sample_caption, Preview};
use wren_hud::{layout, place, Action, Area, Controller, Effect, Event, Layout, View};
use wren_session::{Command, SessionHandle, Status, Update};
use wren_store::settings::{IndicatorPosition, IndicatorSize};

pub const LABEL: &str = "indicator";
const TITLE: &str = "Wren recording indicator";
/// Show anyway if the page has not reported its height by then.
const LAYOUT_WAIT: Duration = Duration::from_millis(300);
/// Height used before the page has measured itself, in CSS pixels.
const FIRST_HEIGHT: f64 = 96.0;
/// Preview: level and caption updates while the stand-in session is listening.
const PREVIEW_LEVEL_EVERY: Duration = Duration::from_millis(60);
const PREVIEW_WORD_EVERY: u32 = 6; // level ticks per caption word

/// Messages to the HUD thread.
#[cfg_attr(not(feature = "dictation"), allow(dead_code))]
pub enum Msg {
    /// From the dictation session.
    Session(Update),
    /// The session to send the indicator's commands to.
    Attach(SessionHandle),
    /// The page loaded (or reloaded) and needs the current view.
    Ready,
    /// The page measured itself after drawing view `seq`.
    Measured {
        seq: u64,
        height: f64,
    },
    Action {
        action: Action,
        text: Option<String>,
    },
    Settings(IndicatorPosition, IndicatorSize),
    /// Debug menu: show a preview state.
    Preview(String),
    Shutdown,
}

/// Sends to the HUD thread from anywhere. Kept in Tauri's state for the commands below.
#[derive(Clone)]
pub struct Hud(Sender<Msg>);

impl Hud {
    pub fn send(&self, msg: Msg) {
        let _ = self.0.send(msg);
    }

    /// An observer for [`wren_session::Session::start`].
    #[cfg_attr(not(feature = "dictation"), allow(dead_code))]
    pub fn observer(&self) -> wren_session::Observer {
        let tx = Mutex::new(self.0.clone());
        Arc::new(move |update| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(Msg::Session(update));
            }
        })
    }
}

/// Options that only matter for checks and the debug menu.
#[derive(Clone, Copy, Default)]
pub struct Options {
    /// Print each effect on stdout (`--hud-echo`, `--hud-demo`; read by the check script).
    pub echo: bool,
    /// The indicator shows the demo's sample text, not a dictation (`--hud-demo`): the
    /// echo may then print the review text, which the check script compares.
    pub sample_text: bool,
}

/// Builds the hidden indicator window and starts the HUD thread.
pub fn start(
    app: &AppHandle,
    key: ShortcutKey,
    position: IndicatorPosition,
    size: IndicatorSize,
    options: Options,
) -> tauri::Result<Hud> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("indicator.html".into()))
        .title(TITLE)
        .inner_size(layout(position, size).width, FIRST_HEIGHT)
        .decorations(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .shadow(false)
        .visible(false)
        .background_color(tauri::window::Color(0x17, 0x13, 0x1a, 0xff))
        .build()?;
    let (tx, rx) = mpsc::channel();
    let hud = Hud(tx);
    let mut thread = HudThread {
        app: app.clone(),
        own: window.hwnd().map(|h| h.0 as isize).unwrap_or(0),
        window,
        controller: Controller::new(),
        session: None,
        preview: None,
        waiting: None,
        position,
        size,
        seq: 0,
        height: FIRST_HEIGHT,
        area: None,
        shown: false,
        pending_show: None,
        focus_after_show: false,
        return_to: 0,
        options,
        key,
    };
    std::thread::Builder::new()
        .name("wren-hud".into())
        .spawn(move || thread.run(&rx))?;
    Ok(hud)
}

#[derive(Serialize, Clone)]
struct ViewMsg {
    seq: u64,
    view: Option<View>,
    layout: Layout,
    /// First view after being hidden: reset the timer and caption.
    fresh: bool,
}

struct PreviewRun {
    preview: Preview,
    next_feed: Option<Instant>,
    tick: u32,
}

struct HudThread {
    app: AppHandle,
    window: WebviewWindow,
    own: isize,
    controller: Controller,
    session: Option<SessionHandle>,
    preview: Option<PreviewRun>,
    /// The latest real status, held while the preview is on screen.
    waiting: Option<Status>,
    position: IndicatorPosition,
    size: IndicatorSize,
    seq: u64,
    /// Page content height in CSS pixels.
    height: f64,
    /// Work area and scale chosen when the indicator last appeared.
    area: Option<(Area, f64)>,
    shown: bool,
    /// Shown once the page has measured view `seq`, or at the deadline.
    pending_show: Option<(u64, Instant)>,
    focus_after_show: bool,
    /// The app to give focus back to after review.
    return_to: isize,
    options: Options,
    key: ShortcutKey,
}

impl HudThread {
    fn run(&mut self, rx: &Receiver<Msg>) {
        loop {
            let deadline = [
                self.controller.deadline(),
                self.pending_show.map(|(_, at)| at),
                self.preview.as_ref().and_then(|p| p.next_feed),
            ]
            .into_iter()
            .flatten()
            .min();
            let msg = match deadline {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(msg) => Some(msg),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(msg) => Some(msg),
                    Err(_) => break,
                },
            };
            match msg {
                Some(Msg::Shutdown) => break,
                Some(msg) => self.message(msg),
                None => self.timers(),
            }
        }
        let _ = self.window.hide();
    }

    fn timers(&mut self) {
        let now = Instant::now();
        if self.pending_show.is_some_and(|(_, at)| now >= at) {
            tracing::debug!("indicator page did not measure itself in time; showing anyway");
            self.show_now();
        }
        if self.controller.deadline().is_some_and(|at| now >= at) {
            self.event(Event::Tick);
        }
        self.feed_preview(now);
    }

    fn message(&mut self, msg: Msg) {
        match msg {
            Msg::Session(update) => match update {
                Update::Status(status) => {
                    self.key = status.key;
                    if self.preview.is_some() {
                        self.waiting = Some(status);
                    } else {
                        self.event(Event::Status(status));
                    }
                }
                Update::Level(level) if self.preview.is_none() => self.event(Event::Level(level)),
                Update::Partial(text) if self.preview.is_none() => self.event(Event::Partial(text)),
                Update::Correction { .. } => {
                    // The "remember this spelling" offer belongs to the app window (M5).
                    tracing::debug!("correction noticed");
                }
                _ => {}
            },
            Msg::Attach(session) => self.session = Some(session),
            Msg::Ready => {
                // The page (re)loaded: give it the current view.
                let view = self.controller.view().cloned();
                self.send_view(view, true);
            }
            Msg::Measured { seq, height } => {
                if height.is_finite() && height > 0.0 {
                    self.height = height;
                }
                match self.pending_show {
                    Some((wanted, _)) if seq >= wanted => self.show_now(),
                    Some(_) => {}
                    None if self.shown => self.apply_placement(),
                    None => {}
                }
            }
            Msg::Action { action, text } => {
                self.echo(format!("action {action:?}"));
                self.event(Event::Action { action, text });
            }
            Msg::Settings(position, size) => {
                self.position = position;
                self.size = size;
                let view = self.controller.view().cloned();
                self.send_view(view, false);
            }
            Msg::Preview(id) => {
                let run = self.preview.get_or_insert_with(|| PreviewRun {
                    preview: Preview::new(self.key),
                    next_feed: None,
                    tick: 0,
                });
                if let Some(status) = run.preview.show(&id) {
                    self.echo(format!("preview {id}"));
                    self.preview_status(status);
                }
            }
            Msg::Shutdown => {}
        }
    }

    fn preview_status(&mut self, status: Status) {
        let listening = matches!(status.state, wren_session::State::Listening { .. });
        let idle = status.state == wren_session::State::Idle;
        if let Some(run) = &mut self.preview {
            run.next_feed = listening.then(|| Instant::now() + PREVIEW_LEVEL_EVERY);
            if !listening {
                run.tick = 0;
            }
        }
        self.event(Event::Status(status));
        if idle {
            // Back to the real session, showing whatever it is doing now.
            self.preview = None;
            if let Some(status) = self.waiting.take() {
                self.event(Event::Status(status));
            }
        }
    }

    fn feed_preview(&mut self, now: Instant) {
        let Some(run) = &mut self.preview else { return };
        if !run.next_feed.is_some_and(|at| now >= at) {
            return;
        }
        run.tick += 1;
        run.next_feed = Some(now + PREVIEW_LEVEL_EVERY);
        let t = f64::from(run.tick);
        let level = (0.45 + 0.35 * (t * 0.7).sin() * (t * 0.13).cos()) as f32;
        let words = (run.tick / PREVIEW_WORD_EVERY) as usize;
        let new_word = run.tick % PREVIEW_WORD_EVERY == 0;
        self.event(Event::Level(level));
        if new_word {
            self.event(Event::Partial(sample_caption(words)));
        }
    }

    fn event(&mut self, event: Event) {
        for effect in self.controller.handle(event, Instant::now()) {
            self.apply(effect);
        }
    }

    fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::Show(view) => {
                self.echo(format!("show {:?}", view.kind));
                self.area = Some(wren_hud::windows::focused_monitor());
                self.focus_after_show = false;
                let seq = self.send_view(Some(view), true);
                self.pending_show = Some((seq, Instant::now() + LAYOUT_WAIT));
                // Size and place it now so a page that measures late is still nearly right.
                self.apply_placement();
            }
            Effect::Update(view) => {
                self.echo(format!("update {:?}", view.kind));
                self.send_view(Some(view), false);
            }
            Effect::Hide => {
                self.echo("hide".into());
                self.pending_show = None;
                self.focus_after_show = false;
                self.shown = false;
                let _ = self.window.hide();
                self.send_view(None, false);
            }
            Effect::TakeFocus => {
                if self.shown {
                    self.take_focus();
                } else {
                    self.focus_after_show = true;
                }
            }
            Effect::ReturnFocus => {
                self.focus_after_show = false;
                self.return_focus();
            }
            Effect::Level(level) => {
                let _ = self
                    .app
                    .emit_to(EventTarget::webview_window(LABEL), "hud:level", level);
            }
            Effect::Caption(text) => {
                let _ = self
                    .app
                    .emit_to(EventTarget::webview_window(LABEL), "hud:caption", text);
            }
            Effect::Command(command) => {
                // `Command`'s Debug prints lengths, never dictated text.
                self.echo(format!("command {command:?}"));
                if self.options.echo && self.options.sample_text {
                    if let Command::ApproveReview(text) | Command::CopyReview(text) = &command {
                        println!("HUD review-text {text}");
                    }
                }
                self.command(command);
            }
        }
    }

    fn command(&mut self, command: Command) {
        if let Some(run) = &mut self.preview {
            if let Some(status) = run.preview.command(command) {
                self.preview_status(status);
            }
            return;
        }
        match &self.session {
            Some(session) => session.command(command),
            None => tracing::warn!(?command, "no dictation session to send to"),
        }
    }

    fn send_view(&mut self, view: Option<View>, fresh: bool) -> u64 {
        self.seq += 1;
        let msg = ViewMsg {
            seq: self.seq,
            view,
            layout: layout(self.position, self.size),
            fresh,
        };
        if let Err(error) = self
            .app
            .emit_to(EventTarget::webview_window(LABEL), "hud:view", msg)
        {
            tracing::warn!(%error, "could not update the indicator page");
        }
        self.seq
    }

    fn show_now(&mut self) {
        self.pending_show = None;
        self.apply_placement();
        if !self.shown {
            let _ = self.window.set_always_on_top(true);
            if let Err(error) = self.window.show() {
                tracing::warn!(%error, "could not show the indicator");
            }
            self.shown = true;
            if self.options.echo {
                // Read back once Windows has shown it, for the check script.
                let (own, area) = (self.own, self.area);
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(400));
                    let (topmost, noactivate, r) = wren_hud::windows::describe(own);
                    let work = area.map(|(a, s)| {
                        format!("{},{},{},{} scale={s}", a.left, a.top, a.right, a.bottom)
                    });
                    println!(
                        "HUD visible hwnd={own} foreground={} topmost={topmost} noactivate={noactivate} rect={},{},{},{} work={}",
                        wren_hud::windows::foreground(),
                        r.left,
                        r.top,
                        r.right,
                        r.bottom,
                        work.unwrap_or_default()
                    );
                });
            }
        }
        if std::mem::take(&mut self.focus_after_show) {
            self.take_focus();
        }
    }

    fn apply_placement(&mut self) {
        let Some((area, scale)) = self.area else {
            return;
        };
        let wanted = layout(self.position, self.size);
        let p = place(area, scale, self.position, wanted.width, self.height);
        // Move first so a change of monitor (and DPI) happens before sizing, then size and
        // place again in that monitor's pixels.
        let _ = self.window.set_position(PhysicalPosition::new(p.x, p.y));
        let _ = self
            .window
            .set_size(PhysicalSize::new(p.width as u32, p.height as u32));
        let _ = self.window.set_position(PhysicalPosition::new(p.x, p.y));
        wren_hud::windows::set_rounded(self.own, !wanted.edge);
    }

    fn take_focus(&mut self) {
        let before = wren_hud::windows::foreground();
        if before != self.own {
            self.return_to = before;
        }
        let window = self.window.clone();
        let own = self.own;
        let ok = self.on_ui_thread(move || {
            let _ = window.set_focusable(true);
            wren_hud::windows::take_focus(own)
        });
        self.echo(format!(
            "focus taken ok={} from={} foreground={}",
            ok.unwrap_or(false),
            self.return_to,
            wren_hud::windows::foreground()
        ));
        if ok != Some(true) {
            // Still focusable, so a click on the indicator gives it focus.
            tracing::info!("review could not take focus by itself");
        }
        let _ = self
            .app
            .emit_to(EventTarget::webview_window(LABEL), "hud:focus", true);
    }

    fn return_focus(&mut self) {
        let window = self.window.clone();
        let to = std::mem::take(&mut self.return_to);
        let ok = self.on_ui_thread(move || {
            let ok = wren_hud::windows::give_focus(to);
            let _ = window.set_focusable(false);
            ok
        });
        self.echo(format!(
            "focus returned ok={} to={to} foreground={}",
            ok.unwrap_or(false),
            wren_hud::windows::foreground()
        ));
    }

    /// Runs `work` on the UI thread and waits for it (briefly), so focus is where it should
    /// be before the next step, such as the session checking the target app.
    fn on_ui_thread<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        let sent = self.app.run_on_main_thread(move || {
            let _ = tx.send(work());
        });
        if sent.is_err() {
            return None;
        }
        rx.recv_timeout(Duration::from_millis(500)).ok()
    }

    fn echo(&self, line: String) {
        tracing::debug!(target: "wren_hud", "{line}");
        if self.options.echo {
            println!("HUD {line}");
        }
    }
}

// Commands called by the indicator page and the debug menu.

#[tauri::command]
pub fn hud_ready(hud: tauri::State<'_, Hud>) {
    hud.send(Msg::Ready);
}

#[tauri::command]
pub fn hud_measured(hud: tauri::State<'_, Hud>, seq: u64, height: f64) {
    hud.send(Msg::Measured { seq, height });
}

#[tauri::command]
pub fn hud_action(hud: tauri::State<'_, Hud>, action: Action, text: Option<String>) {
    hud.send(Msg::Action { action, text });
}

/// Whether the debug menu is on (`--debug-indicator`, or a debug build).
pub struct DebugMenu(pub bool);

#[derive(Serialize)]
pub struct DebugInfo {
    enabled: bool,
    states: Vec<(&'static str, &'static str)>,
}

#[tauri::command]
pub fn debug_indicator_info(debug: tauri::State<'_, DebugMenu>) -> DebugInfo {
    DebugInfo {
        enabled: debug.0,
        states: wren_hud::preview::STATES.to_vec(),
    }
}

#[tauri::command]
pub fn debug_indicator_show(
    hud: tauri::State<'_, Hud>,
    debug: tauri::State<'_, DebugMenu>,
    id: String,
    delay_ms: u64,
) {
    if !debug.0 {
        return;
    }
    let hud = hud.inner().clone();
    let delay = Duration::from_millis(delay_ms.min(10_000));
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        hud.send(Msg::Preview(id));
    });
}

#[tauri::command]
pub fn debug_indicator_layout(
    hud: tauri::State<'_, Hud>,
    debug: tauri::State<'_, DebugMenu>,
    position: IndicatorPosition,
    size: IndicatorSize,
) {
    if debug.0 {
        hud.send(Msg::Settings(position, size));
    }
}

/// `--hud-demo`: walks through every state on its own for the check script
/// (`docs/rewrite/checklists/m4-indicator-check.ps1`). Review waits for the script to press Enter.
pub fn run_demo(app: AppHandle, hud: Hud) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.hide();
    }
    std::thread::spawn(move || {
        let step = |id: &str, ms: u64| {
            hud.send(Msg::Preview(id.into()));
            std::thread::sleep(Duration::from_millis(ms));
        };
        std::thread::sleep(Duration::from_secs(3));
        println!("HUD demo start");
        step("listening", 4000);
        step("locked", 4000);
        step("transcribing", 1500);
        // Review: the check script types and presses Enter, which inserts (preview) and
        // auto-hides after INSERTED_HIDE_MS.
        hud.send(Msg::Preview("review".into()));
        std::thread::sleep(Duration::from_secs(12));
        step("nothing_heard", 6500); // hides by itself after 5.2 s
        step("cant_paste", 2500);
        step("no_microphone", 2500);
        step("recognition_failed", 2000);
        step("idle", 1500);
        println!("HUD demo end");
        app.exit(0);
    });
}

/// Ends the HUD thread (on exit).
pub fn stop(app: &AppHandle) {
    if let Some(hud) = app.try_state::<Hud>() {
        hud.send(Msg::Shutdown);
    }
}
