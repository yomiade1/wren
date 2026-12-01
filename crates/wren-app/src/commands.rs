//! Commands the pages call. Each returns `Err` with a sentence a person can act on; nothing
//! here invents a value when the real one is unavailable.
//!
//! Commands are `async` so they run on Tauri's worker threads, not the UI thread: store
//! calls, device listing and dialogs block.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use wren_core::ShortcutKey;
use wren_formatter::{format, FormatInput, Replacement, Term};
use wren_session::Command;
use wren_store::export::ExportFormat;
use wren_store::history::{Outcome, Query};
use wren_store::settings::Config;

use crate::dialog::{self, Filter};
use crate::health;
use crate::state::{lock, App};
use crate::vocab_io;

type Shared<'a> = State<'a, Arc<App>>;
type Res<T> = Result<T, String>;

fn hwnd(window: &WebviewWindow) -> isize {
    window.hwnd().map(|h| h.0 as isize).unwrap_or(0)
}

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|e| e.to_string())
}

fn store(app: &App) -> Res<Arc<std::sync::Mutex<wren_store::Store>>> {
    app.store().ok_or_else(|| match app.history_state() {
        health::History::Failed(p) => {
            format!("History is unavailable. {} {}", p.message, p.next_step)
        }
        _ => "History is unavailable.".to_owned(),
    })
}

fn err(e: &wren_core::WrenError) -> String {
    format!("{} {}", e.user_message(), e.next_step())
}

// --- App, settings, status -----------------------------------------------------------------

#[derive(Serialize)]
pub struct KeyInfo {
    id: &'static str,
    label: &'static str,
    warning: Option<&'static str>,
}

#[derive(Serialize)]
pub struct ModelInfo {
    id: &'static str,
    name: &'static str,
    languages: &'static [&'static str],
    bundled: bool,
    installed: bool,
    size_mb: u64,
    attribution: &'static str,
}

#[derive(Serialize)]
pub struct Info {
    version: &'static str,
    debug_build: bool,
    data_dir: String,
    logs_dir: String,
    keys: Vec<KeyInfo>,
    models: Vec<ModelInfo>,
    languages: &'static [(&'static str, &'static str)],
    /// The model in use since start; a different `speech.model` takes effect on restart.
    running_model: Option<String>,
    smoke: bool,
    debug_indicator: bool,
    categories: Vec<(String, &'static str)>,
    tones: Vec<(String, &'static str)>,
}

fn id_of<T: Serialize>(value: T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[tauri::command]
pub async fn app_info(app: Shared<'_>, debug: State<'_, crate::indicator::DebugMenu>) -> Res<Info> {
    use wren_formatter::{Category, Tone};
    let dirs = crate::dictation::model_dirs(&app.data);
    let models = wren_speech::model::catalogue()
        .iter()
        .map(|m| ModelInfo {
            id: m.id,
            name: m.name,
            languages: m.languages,
            bundled: m.bundled,
            installed: dirs.iter().any(|d| d.join(m.id).is_dir()),
            size_mb: m.total_size() / 1_000_000,
            attribution: m.attribution,
        })
        .collect();
    let categories = [
        Category::StandardProse,
        Category::ChatMessage,
        Category::Email,
        Category::ExactWords,
        Category::MarkdownNote,
        Category::AiPrompt,
        Category::Issue,
        Category::PublicPost,
        Category::Search,
    ]
    .into_iter()
    .map(|c| (id_of(c), c.label()))
    .collect();
    let tones = [
        Tone::Auto,
        Tone::VeryCasual,
        Tone::Casual,
        Tone::Neutral,
        Tone::Professional,
        Tone::Enthusiastic,
    ]
    .into_iter()
    .map(|t| (id_of(t), t.label()))
    .collect();
    Ok(Info {
        version: wren_core::VERSION,
        debug_build: cfg!(debug_assertions),
        data_dir: app.data.root().display().to_string(),
        logs_dir: app.data.logs().display().to_string(),
        keys: ShortcutKey::ALL
            .iter()
            .map(|k| KeyInfo {
                id: k.id(),
                label: k.label(),
                warning: k.warning(),
            })
            .collect(),
        models,
        languages: health::LANGUAGES,
        running_model: app.started_model.clone(),
        smoke: app.smoke.is_some(),
        debug_indicator: debug.0,
        categories,
        tones,
    })
}

#[tauri::command]
pub async fn get_config(app: Shared<'_>) -> Res<Config> {
    Ok(app.config())
}

#[tauri::command]
pub async fn update_config(app: Shared<'_>, patch: Value) -> Res<Config> {
    app.update_config(&patch)
}

#[derive(Serialize)]
pub struct StatusView {
    summary: String,
    state: &'static str,
    paused: bool,
    key: &'static str,
    key_label: &'static str,
    shortcut_ok: bool,
    engine_ready: bool,
}

#[tauri::command]
pub async fn get_status(app: Shared<'_>) -> Res<StatusView> {
    let status = app.status();
    let engine = app.engine();
    let key = status
        .as_ref()
        .map_or(app.config().settings.dictation.shortcut_key, |s| s.key);
    Ok(StatusView {
        summary: health::summary(status.as_ref(), &engine),
        state: status.as_ref().map_or("starting", health::state_id),
        paused: status.as_ref().is_some_and(|s| s.paused),
        key: key.id(),
        key_label: key.label(),
        shortcut_ok: status
            .as_ref()
            .is_some_and(|s| matches!(s.shortcut, wren_session::ShortcutHealth::Working)),
        engine_ready: matches!(engine, health::Engine::Ready { .. }),
    })
}

#[tauri::command]
pub async fn get_health(app: Shared<'_>) -> Res<Vec<health::Check>> {
    let app = Arc::clone(&app);
    blocking(move || app.health()).await
}

#[tauri::command]
pub async fn get_notices(app: Shared<'_>) -> Res<Vec<crate::state::Notice>> {
    Ok(app.notices())
}

#[tauri::command]
pub async fn notice_action(
    app: Shared<'_>,
    handle: AppHandle,
    updates: State<'_, crate::updates::Updates>,
    id: String,
    action: String,
) -> Res<()> {
    match action.as_str() {
        "restore_backup" => app.restore_backup(),
        "update_install" => {
            app.dismiss_notice(&id);
            install_update(&app, &handle, &updates).await
        }
        _ => {
            app.dismiss_notice(&id);
            Ok(())
        }
    }
}

// --- Updates (D4, src/updates.rs) -----------------------------------------------------------

#[derive(Serialize)]
pub struct UpdateView {
    current: &'static str,
    #[serde(flatten)]
    state: crate::updates::UpdateState,
}

#[tauri::command]
pub async fn update_state(updates: State<'_, crate::updates::Updates>) -> Res<UpdateView> {
    Ok(UpdateView {
        current: wren_core::VERSION,
        state: updates.state(),
    })
}

#[tauri::command]
pub async fn update_check(
    handle: AppHandle,
    updates: State<'_, crate::updates::Updates>,
) -> Res<UpdateView> {
    let state = updates.check(&handle).await;
    Ok(UpdateView {
        current: wren_core::VERSION,
        state,
    })
}

#[tauri::command]
pub async fn update_install(
    app: Shared<'_>,
    handle: AppHandle,
    updates: State<'_, crate::updates::Updates>,
) -> Res<()> {
    install_update(&app, &handle, &updates).await
}

/// Installing closes Wren, so not in the middle of a dictation or a file transcription.
async fn install_update(
    app: &App,
    handle: &AppHandle,
    updates: &crate::updates::Updates,
) -> Res<()> {
    let may_close = || {
        use wren_session::State as S;
        let dictating = app.status().is_some_and(|s| {
            matches!(
                s.state,
                S::Listening { .. } | S::Transcribing | S::Review { .. } | S::Inserting
            )
        });
        if dictating {
            return Err("Wren is dictating. Install the update when it has finished.".to_owned());
        }
        if app.jobs.busy() {
            return Err(
                "Wren is transcribing a file. Install the update when it has finished, or cancel it."
                    .to_owned(),
            );
        }
        Ok(())
    };
    // Asked now, and again by `install` once the download is done.
    may_close()?;
    updates.install(handle, may_close).await
}

#[tauri::command]
pub async fn get_suggestions(app: Shared<'_>) -> Res<Vec<crate::state::Suggestion>> {
    Ok(app.suggestions())
}

/// Remembers a hand correction: as a replacement when the words differ, as a term when only
/// the capitalisation does.
#[tauri::command]
pub async fn suggestion_accept(app: Shared<'_>, heard: String, corrected: String) -> Res<Config> {
    let mut vocabulary = app.config().vocabulary;
    if heard.to_lowercase() == corrected.to_lowercase() {
        vocabulary.terms.push(Term::new(corrected.clone()));
    } else {
        vocabulary
            .replacements
            .push(Replacement::new(heard.clone(), corrected.clone()));
    }
    let config = app.update_config(&json!({ "vocabulary": vocabulary }))?;
    app.drop_suggestion(&heard, &corrected);
    Ok(config)
}

#[tauri::command]
pub async fn suggestion_dismiss(app: Shared<'_>, heard: String, corrected: String) -> Res<()> {
    app.drop_suggestion(&heard, &corrected);
    Ok(())
}

#[tauri::command]
pub async fn set_paused(app: Shared<'_>, paused: bool) -> Res<()> {
    tracing::info!(paused, "pause requested from the app");
    app.command(Command::SetPaused(paused))
}

/// Starts a locked dictation from the tray flyout: the flyout closes and focus goes back to
/// the app the person was in, so the text lands there (R7).
#[tauri::command]
pub async fn start_dictation(app: Shared<'_>, handle: AppHandle) -> Res<()> {
    crate::tray::hide_flyout(&handle);
    if let Some(inserter) = app.inserter() {
        let _ = blocking(move || inserter.activate_last_app()).await?;
    }
    app.command(Command::Start)
}

/// Pastes text chosen in Wren (history, flyout) into the last app the person used (R7).
#[tauri::command]
pub async fn paste_text(app: Shared<'_>, handle: AppHandle, text: String) -> Res<()> {
    // The session gives focus back to the last app that was not Wren before pasting.
    crate::tray::hide_flyout(&handle);
    app.command(Command::PasteText(text))
}

#[tauri::command]
pub async fn microphones() -> Res<Vec<health::Device>> {
    blocking(crate::mic::devices).await?.map_err(|e| err(&e))
}

#[tauri::command]
pub async fn mic_monitor_start(
    app: Shared<'_>,
    monitor: State<'_, crate::mic::Monitor>,
    window: WebviewWindow,
    microphone: Option<String>,
) -> Res<u64> {
    let app = Arc::clone(&app);
    monitor.start(&app, window.label().to_owned(), microphone)
}

#[tauri::command]
pub async fn mic_monitor_stop(monitor: State<'_, crate::mic::Monitor>) -> Res<()> {
    monitor.stop();
    Ok(())
}

#[tauri::command]
pub async fn startup_set(app: Shared<'_>, on: bool) -> Res<()> {
    crate::startup::set(on)?;
    app.update_config(&json!({ "settings": { "general": { "start_at_sign_in": on } } }))?;
    app.changed("health");
    Ok(())
}

#[tauri::command]
pub async fn open_place(app: Shared<'_>, which: String) -> Res<()> {
    let target = match which.as_str() {
        "data" => app.data.root().display().to_string(),
        "logs" => {
            let logs = app.data.logs();
            let _ = std::fs::create_dir_all(&logs);
            logs.display().to_string()
        }
        "startup_settings" => "ms-settings:startupapps".to_owned(),
        "microphone_privacy" => "ms-settings:privacy-microphone".to_owned(),
        "sound_settings" => "ms-settings:sound".to_owned(),
        _ => return Err("Unknown place.".to_owned()),
    };
    std::process::Command::new("explorer.exe")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open it: {e}"))
}

/// Text for a support request: versions, states and paths. Never dictated text or audio.
#[tauri::command]
pub async fn diagnostics(app: Shared<'_>) -> Res<String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let config = app.config();
        let mut out = format!(
            "Wren {} ({} build)\nWindows: {}\nData folder: {}\n",
            wren_core::VERSION,
            if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            windows_version(),
            app.data.root().display(),
        );
        out.push_str(&format!(
            "Key: {} · mode: {} · insert: {} · model: {} · language: {}\n",
            config.settings.dictation.shortcut_key.id(),
            id_of(config.settings.dictation.shortcut_mode),
            id_of(config.settings.dictation.insert_mode),
            config.settings.speech.model.as_deref().unwrap_or("bundled"),
            config.settings.speech.language,
        ));
        out.push_str(&format!(
            "Vocabulary: {} terms, {} replacements, {} snippets · {} app rules\n",
            config.vocabulary.terms.len(),
            config.vocabulary.replacements.len(),
            config.vocabulary.snippets.len(),
            config.settings.formatting.app_rules.len()
        ));
        for check in app.health() {
            out.push_str(&format!(
                "[{}] {}: {}\n",
                id_of(check.level),
                check.title,
                check.detail
            ));
        }
        out
    })
    .await
}

fn windows_version() -> String {
    std::process::Command::new("cmd")
        .args(["/c", "ver"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

#[tauri::command]
pub async fn restart_app(handle: AppHandle) -> Res<()> {
    crate::indicator::stop(&handle);
    handle.restart();
}

#[tauri::command]
pub async fn quit_app(handle: AppHandle) -> Res<()> {
    crate::tray::quit(&handle);
    Ok(())
}

#[tauri::command]
pub async fn show_main(handle: AppHandle, page: Option<String>) -> Res<()> {
    crate::tray::show_main(&handle, page.as_deref());
    Ok(())
}

#[tauri::command]
pub async fn hide_window(window: WebviewWindow) -> Res<()> {
    if window.label() == crate::tray::FLYOUT {
        crate::tray::hide_flyout(window.app_handle());
    } else {
        let _ = window.hide();
    }
    Ok(())
}

#[tauri::command]
pub async fn flyout_measured(handle: AppHandle, height: f64) -> Res<()> {
    crate::tray::flyout_height(&handle, height);
    Ok(())
}

// --- History -------------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct PageQuery {
    text: Option<String>,
    app: Option<String>,
    before_id: Option<i64>,
    limit: Option<usize>,
}

#[derive(Serialize)]
pub struct EntryView {
    id: i64,
    at_ms: i64,
    app: String,
    text: String,
    raw: String,
    words: u32,
    duration_ms: u32,
    has_audio: bool,
    outcome: Outcome,
}

#[derive(Serialize)]
pub struct PageView {
    entries: Vec<EntryView>,
    next_before_id: Option<i64>,
    total: u64,
    keep_history: bool,
}

#[tauri::command]
pub async fn history_page(app: Shared<'_>, query: PageQuery) -> Res<PageView> {
    let store = store(&app)?;
    let keep_history = app.config().settings.privacy.keep_history;
    blocking(move || {
        let store = lock(&store);
        let history = store.history();
        let page = history
            .page(&Query {
                text: query.text.filter(|t| !t.trim().is_empty()),
                app: query.app.filter(|a| !a.is_empty()),
                before_id: query.before_id,
                limit: query.limit.unwrap_or(50).clamp(1, 200),
            })
            .map_err(|e| err(&e))?;
        Ok(PageView {
            entries: page
                .entries
                .into_iter()
                .map(|e| EntryView {
                    id: e.id,
                    at_ms: e.created_at_ms,
                    app: e.app_name,
                    text: e.text,
                    raw: e.raw_text,
                    words: e.word_count,
                    duration_ms: e.duration_ms,
                    has_audio: e.recording.is_some(),
                    outcome: e.outcome,
                })
                .collect(),
            next_before_id: page.next_before_id,
            total: history.count().map_err(|e| err(&e))?,
            keep_history,
        })
    })
    .await?
}

#[tauri::command]
pub async fn history_apps(app: Shared<'_>) -> Res<Vec<String>> {
    let store = store(&app)?;
    blocking(move || lock(&store).history().apps().map_err(|e| err(&e))).await?
}

#[tauri::command]
pub async fn history_delete(app: Shared<'_>, id: i64) -> Res<bool> {
    let store = store(&app)?;
    let deleted = blocking(move || lock(&store).delete(id).map_err(|e| err(&e))).await??;
    app.changed("history");
    Ok(deleted)
}

#[tauri::command]
pub async fn history_clear(app: Shared<'_>) -> Res<u64> {
    let store = store(&app)?;
    let n = blocking(move || lock(&store).clear().map_err(|e| err(&e))).await??;
    app.changed("history");
    Ok(n)
}

/// The recording of an entry as WAV bytes (an ArrayBuffer on the page).
#[tauri::command]
pub async fn history_recording(app: Shared<'_>, id: i64) -> Result<Response, String> {
    let store = store(&app)?;
    let bytes = blocking(move || lock(&store).recording(id).map_err(|e| err(&e))).await??;
    bytes
        .map(Response::new)
        .ok_or_else(|| "This recording is no longer kept.".to_owned())
}

#[derive(Serialize)]
pub struct StatsView {
    dictations: u64,
    words: u64,
    duration_ms: u64,
}

/// Totals per `[from, to)` range in milliseconds; the page sends local calendar days.
#[tauri::command]
pub async fn history_stats(app: Shared<'_>, ranges: Vec<(i64, i64)>) -> Res<Vec<StatsView>> {
    let store = store(&app)?;
    blocking(move || {
        let store = lock(&store);
        ranges
            .into_iter()
            .take(62)
            .map(|(from, to)| {
                store
                    .history()
                    .stats_between(from, to)
                    .map(|s| StatsView {
                        dictations: s.dictations,
                        words: s.words,
                        duration_ms: s.duration_ms,
                    })
                    .map_err(|e| err(&e))
            })
            .collect()
    })
    .await?
}

// --- Formatting ----------------------------------------------------------------------------

#[derive(Serialize)]
pub struct Preview {
    text: String,
    rules: Vec<&'static str>,
}

/// Runs the real formatter on `text` with the saved settings (the "Try it" boxes).
#[tauri::command]
pub async fn format_preview(
    app: Shared<'_>,
    text: String,
    process: Option<String>,
) -> Res<Preview> {
    let config = app.config();
    let options = config
        .settings
        .formatting
        .options_for(process.as_deref(), &config.settings.speech.language);
    let result = format(&FormatInput::new(&text), &options, &config.vocabulary);
    let mut rules: Vec<&'static str> = result.trace.iter().map(|r| r.label()).collect();
    rules.dedup();
    Ok(Preview {
        text: result.text,
        rules,
    })
}

// --- Vocabulary import and export ----------------------------------------------------------

#[tauri::command]
pub async fn vocab_import(
    app: Shared<'_>,
    window: WebviewWindow,
    kind: vocab_io::Kind,
) -> Res<Option<vocab_io::Imported>> {
    let owner = hwnd(&window);
    let picked = blocking(move || {
        dialog::open(
            owner,
            "Import vocabulary",
            &[Filter {
                name: "Text or CSV (*.txt;*.csv)",
                patterns: "*.txt;*.csv",
            }],
        )
    })
    .await??;
    let Some(path) = picked else { return Ok(None) };
    // Size checked before reading, and the read itself stops at the limit.
    const LIMIT: u64 = 4 * 1024 * 1024;
    let bytes =
        match wren_store::files::read_limited(&path, LIMIT) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => return Err(
                "That file is larger than 4 MB, which is more than a vocabulary list should be."
                    .into(),
            ),
            Err(e) => return Err(format!("Could not read the file: {e}")),
        };
    let text = String::from_utf8(bytes)
        .map_err(|_| "The file is not UTF-8 text. Save it as UTF-8 and try again.".to_owned())?;
    let mut vocabulary = app.config().vocabulary;
    let imported = vocab_io::import(&text, kind, &mut vocabulary);
    if imported.added > 0 {
        app.update_config(&json!({ "vocabulary": vocabulary }))?;
    }
    Ok(Some(imported))
}

#[tauri::command]
pub async fn vocab_export(app: Shared<'_>, window: WebviewWindow) -> Res<Option<String>> {
    let csv = vocab_io::export(&app.config().vocabulary);
    let owner = hwnd(&window);
    let picked = blocking(move || {
        dialog::save(
            owner,
            "Export vocabulary",
            &[Filter {
                name: "CSV (*.csv)",
                patterns: "*.csv",
            }],
            "wren-vocabulary.csv",
        )
    })
    .await??;
    let Some(path) = picked else { return Ok(None) };
    write_file(&path, csv.as_bytes())?;
    Ok(Some(display_name(&path)))
}

fn write_file(path: &std::path::Path, bytes: &[u8]) -> Res<()> {
    // The store's atomic write: a new, randomly named file beside the target (never one that
    // already exists or a link someone left there), moved into place, so a failed write
    // leaves no half file.
    wren_store::files::atomic_write(path, bytes, wren_store::files::Backup::None)
        .map_err(|e| format!("Could not save the file: {e}"))
}

fn display_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

// --- File transcription --------------------------------------------------------------------

#[derive(Serialize)]
pub struct Started {
    job: u64,
    name: String,
    bytes: u64,
}

fn start_job(app: &Arc<App>, window: &WebviewWindow, path: PathBuf) -> Res<Started> {
    let bytes = std::fs::metadata(&path)
        .map_err(|e| format!("Could not open the file: {e}"))?
        .len();
    let name = display_name(&path);
    let job = app.jobs.start(app, window.label().to_owned(), path)?;
    Ok(Started { job, name, bytes })
}

#[tauri::command]
pub async fn transcribe_pick(app: Shared<'_>, window: WebviewWindow) -> Res<Option<Started>> {
    let owner = hwnd(&window);
    let picked = blocking(move || {
        dialog::open(
            owner,
            "Transcribe a file",
            &[
                Filter {
                    name: "Audio and video (*.wav;*.mp3;*.m4a;*.mp4)",
                    patterns: "*.wav;*.mp3;*.m4a;*.mp4",
                },
                Filter {
                    name: "All files (*.*)",
                    patterns: "*.*",
                },
            ],
        )
    })
    .await??;
    match picked {
        Some(path) => start_job(&app, &window, path).map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn transcribe_start(
    app: Shared<'_>,
    window: WebviewWindow,
    path: String,
) -> Res<Started> {
    // A file can arrive while the model is still loading (Explorer's "Transcribe with
    // Wren" starts Wren with the file); wait for it rather than fail.
    let waiting = Arc::clone(&app);
    blocking(move || waiting.wait_for_engine(std::time::Duration::from_secs(90))).await?;
    start_job(&app, &window, PathBuf::from(path))
}

#[tauri::command]
pub async fn transcribe_cancel(app: Shared<'_>) -> Res<()> {
    app.jobs.cancel();
    Ok(())
}

/// A file handed over by Explorer's "Transcribe with Wren" (or `wren.exe --transcribe`),
/// once; the page then starts it like a dropped file.
#[tauri::command]
pub async fn take_pending_file(app: Shared<'_>) -> Res<Option<String>> {
    Ok(app
        .take_pending_file()
        .map(|p| p.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn transcribe_save(
    app: Shared<'_>,
    window: WebviewWindow,
    format: String,
) -> Res<Option<String>> {
    let format = match format.as_str() {
        "txt" => ExportFormat::Text,
        "md" => ExportFormat::Markdown,
        "srt" => ExportFormat::Srt,
        "vtt" => ExportFormat::WebVtt,
        "json" => ExportFormat::Json,
        _ => return Err("Unknown format.".into()),
    };
    let (name, text) = app
        .jobs
        .render(format)
        .ok_or("There is no transcript to save.")?;
    let owner = hwnd(&window);
    let pattern = format!("*.{}", format.extension());
    let label = format!("{} (*.{})", format.label(), format.extension());
    let picked = blocking(move || {
        dialog::save(
            owner,
            "Save transcript",
            &[Filter {
                name: &label,
                patterns: &pattern,
            }],
            &name,
        )
    })
    .await??;
    let Some(path) = picked else { return Ok(None) };
    write_file(&path, text.as_bytes())?;
    Ok(Some(display_name(&path)))
}

// --- Setup and checks ----------------------------------------------------------------------

#[tauri::command]
pub async fn setup_done(app: Shared<'_>) -> Res<Config> {
    app.update_config(&json!({ "settings": { "general": { "setup_completed": true } } }))
}

/// `--ui-smoke`: the page reports what it checked; the app writes it next to the data and
/// exits with 0 when every check passed.
#[tauri::command]
pub async fn smoke_report(
    app: Shared<'_>,
    handle: AppHandle,
    window: WebviewWindow,
    report: Value,
) -> Res<()> {
    let Some(path) = app.smoke.clone() else {
        return Err("Not in a smoke test.".into());
    };
    crate::smoke::report(&handle, &path, window.label(), report);
    Ok(())
}

/// `--ui-smoke` only: resizes the main window so the page can check its layout at the
/// default and the minimum size.
#[tauri::command]
pub async fn smoke_resize(
    app: Shared<'_>,
    window: WebviewWindow,
    width: f64,
    height: f64,
) -> Res<()> {
    if app.smoke.is_none() {
        return Err("Not in a smoke test.".into());
    }
    window
        .set_size(tauri::LogicalSize::new(width, height))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn practice_start(
    app: Shared<'_>,
    practice: State<'_, crate::mic::Practice>,
    window: WebviewWindow,
) -> Res<()> {
    let app = Arc::clone(&app);
    practice.start(&app, window.label().to_owned())
}

#[tauri::command]
pub async fn practice_stop(
    app: Shared<'_>,
    practice: State<'_, crate::mic::Practice>,
) -> Res<crate::mic::PracticeResult> {
    let app = Arc::clone(&app);
    practice.finish(&app)
}

#[tauri::command]
pub async fn practice_cancel(practice: State<'_, crate::mic::Practice>) -> Res<()> {
    practice.cancel();
    Ok(())
}
