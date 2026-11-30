//! Developer and manual-check tool for M3: the whole dictation path for real (keyboard hook,
//! microphone, speech engine, formatter, insertion, history), reporting each step in the
//! console. Not shipped; the app replaces it once the indicator (M4) and tray (M5) exist.
//!
//! ```text
//! wren-dictate-tool [--key ID] [--mode hold|hold_and_lock|tap_toggle] [--copy-only]
//!                   [--no-restore] [--no-cues] [--no-context] [--captions]
//!                   [--data-dir DIR] [--model ID] [--models DIR] [--threads N]
//! ```
//!
//! While it runs, type a letter and press Enter in its window: `p` pause or resume the key,
//! `s` start or stop listening, `h` show the last five dictations, `q` quit.
//!
//! Settings come from `settings.json` in the data folder (by default
//! `%TEMP%\wren-dictate-tool`, never Wren's own data), then the options above. History is
//! kept in that folder too.

#[cfg(not(windows))]
fn main() {
    eprintln!("wren-dictate-tool runs on Windows only.");
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    tool::main()
}

#[cfg(windows)]
mod tool {
    use std::io::BufRead;
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use wren_audio::{Cue, CueGate};
    use wren_core::{CancelToken, ShortcutKey, WrenError};
    use wren_input::windows::{HookEvent, KeyboardHook};
    use wren_input::HookShared;
    use wren_insert::windows::WindowsInserter;
    use wren_insert::Delivery;
    use wren_session::{
        Command, CuePlayer, Failure, Problem, Services, Session, ShortcutHealth, State, Status,
        Update,
    };
    use wren_speech::model::{find, locate};
    use wren_speech::sherpa::{SherpaEngine, DEFAULT_THREADS};
    use wren_speech::{share, SharedEngine};
    use wren_store::history::Query;
    use wren_store::settings::{Config, InsertMode, SettingsFile, ShortcutMode};
    use wren_store::{Limits, Store};

    struct Args {
        key: Option<ShortcutKey>,
        mode: Option<ShortcutMode>,
        copy_only: bool,
        no_restore: bool,
        no_cues: bool,
        no_context: bool,
        captions: bool,
        data_dir: PathBuf,
        model: Option<String>,
        models: Vec<PathBuf>,
        threads: i32,
    }

    fn parse() -> Result<Args, String> {
        let mut args = Args {
            key: None,
            mode: None,
            copy_only: false,
            no_restore: false,
            no_cues: false,
            no_context: false,
            captions: false,
            data_dir: std::env::temp_dir().join("wren-dictate-tool"),
            model: None,
            models: Vec::new(),
            threads: DEFAULT_THREADS,
        };
        let mut it = std::env::args().skip(1);
        while let Some(a) = it.next() {
            let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
            match a.as_str() {
                "--key" => {
                    let id = value("--key")?;
                    args.key = Some(ShortcutKey::from_id(&id).ok_or_else(|| {
                        let ids: Vec<&str> = ShortcutKey::ALL.iter().map(|k| k.id()).collect();
                        format!("--key: unknown key {id}; one of {}", ids.join(", "))
                    })?);
                }
                "--mode" => {
                    args.mode = Some(match value("--mode")?.as_str() {
                        "hold" => ShortcutMode::Hold,
                        "hold_and_lock" => ShortcutMode::HoldAndLock,
                        "tap_toggle" => ShortcutMode::TapToggle,
                        other => return Err(format!("--mode: unknown mode {other}")),
                    })
                }
                "--copy-only" => args.copy_only = true,
                "--no-restore" => args.no_restore = true,
                "--no-cues" => args.no_cues = true,
                "--no-context" => args.no_context = true,
                "--captions" => args.captions = true,
                "--data-dir" => args.data_dir = PathBuf::from(value("--data-dir")?),
                "--model" => args.model = Some(value("--model")?),
                "--models" => args.models.push(PathBuf::from(value("--models")?)),
                "--threads" => {
                    args.threads = value("--threads")?
                        .parse()
                        .map_err(|_| "--threads: not a number")?
                }
                other => return Err(format!("unknown option {other} (see the file header)")),
            }
        }
        if args.models.is_empty() {
            if let Some(dir) = std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(PathBuf::from))
            {
                args.models.push(dir.join("models"));
            }
            args.models
                .push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models"));
        }
        Ok(args)
    }

    fn load_engine(args: &Args) -> Result<SharedEngine, WrenError> {
        let spec = find(args.model.as_deref());
        let model = locate(spec, &args.models, &CancelToken::new())?;
        Ok(share(SherpaEngine::load(&model, args.threads)?))
    }

    struct WasapiCues;

    impl CuePlayer for WasapiCues {
        fn play(&self, cue: Cue, gate: Option<CueGate>) {
            wren_audio::windows::play_cue(cue, gate);
        }
    }

    fn say_problem(p: &Problem) -> String {
        format!("{} {}", p.message, p.next_step)
    }

    fn describe(status: &Status) -> String {
        let mut line = match &status.state {
            State::Idle => "Ready.".to_owned(),
            State::Listening { locked: false } => "Listening...".to_owned(),
            State::Listening { locked: true } => {
                "Listening (locked: press the key again to finish)...".to_owned()
            }
            State::Transcribing => "Transcribing...".to_owned(),
            State::Review { text, .. } => format!("Review: \"{text}\""),
            State::Inserting => "Inserting...".to_owned(),
            State::Inserted {
                delivery,
                app,
                words,
            } => {
                let how = match delivery {
                    Delivery::Pasted => "pasted",
                    Delivery::Typed => "typed, because the clipboard was busy",
                    Delivery::Copied => "copied to the clipboard only",
                };
                format!("Inserted into {app}: {words} words, {how}.")
            }
            State::Failed(Failure::NothingHeard) => {
                "Didn't catch anything. Nothing was inserted.".to_owned()
            }
            State::Failed(Failure::Microphone(p)) => {
                format!("Microphone problem: {}", say_problem(p))
            }
            State::Failed(Failure::Recognition(p)) => {
                format!("Speech recognition problem: {}", say_problem(p))
            }
            State::Failed(Failure::NotInserted {
                problem,
                text,
                app,
                on_clipboard,
                saved,
            }) => {
                let mut kept = Vec::new();
                if *on_clipboard {
                    kept.push("on the clipboard");
                }
                if *saved {
                    kept.push("in history");
                }
                let kept = if kept.is_empty() {
                    "shown here only".to_owned()
                } else {
                    kept.join(" and ")
                };
                format!(
                    "Couldn't paste into {app}: {} Your text is {kept}: \"{text}\"",
                    say_problem(problem)
                )
            }
        };
        if status.paused {
            line.push_str(&format!(
                " [key paused: {} works normally]",
                status.key.label()
            ));
        }
        if let ShortcutHealth::Unavailable(p) = &status.shortcut {
            line.push_str(&format!(" [shortcut not working: {}]", say_problem(p)));
        }
        line
    }

    pub fn main() -> ExitCode {
        let args = match parse() {
            Ok(args) => args,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
        };
        if let Err(e) = std::fs::create_dir_all(&args.data_dir) {
            eprintln!("cannot create {}: {e}", args.data_dir.display());
            return ExitCode::from(2);
        }
        let mut config: Config = match SettingsFile::in_dir(&args.data_dir).load() {
            Ok(loaded) => loaded.config,
            Err(e) => {
                eprintln!("{} {}", e.user_message(), e.next_step());
                return ExitCode::from(2);
            }
        };
        let dictation = &mut config.settings.dictation;
        if let Some(key) = args.key {
            dictation.shortcut_key = key;
        }
        if let Some(mode) = args.mode {
            dictation.shortcut_mode = mode;
        }
        if args.copy_only {
            dictation.insert_mode = InsertMode::CopyOnly;
        }
        if args.no_restore {
            dictation.restore_clipboard = false;
        }
        if args.no_cues {
            dictation.sound_cues = false;
        }
        // Review needs the indicator window (M4).
        dictation.review_before_insert = false;
        if args.no_context {
            config.settings.formatting.use_context = false;
        }
        let key = config.settings.dictation.shortcut_key;
        let mode = config.settings.dictation.shortcut_mode;

        println!("Loading the speech model...");
        let engine = match load_engine(&args) {
            Ok(engine) => engine,
            Err(e) => {
                eprintln!("{} {}", e.user_message(), e.next_step());
                return ExitCode::from(1);
            }
        };
        let store = match Store::open(&args.data_dir, None, Limits::default()) {
            Ok(store) => Some(Arc::new(Mutex::new(store))),
            Err(e) => {
                eprintln!(
                    "History unavailable ({}); dictation still works.",
                    e.user_message()
                );
                None
            }
        };
        let inserter = match WindowsInserter::start() {
            Ok(inserter) => Arc::new(inserter),
            Err(e) => {
                eprintln!("{} {}", e.user_message(), e.next_step());
                return ExitCode::from(1);
            }
        };

        let hook_shared = Arc::new(HookShared::new(key));
        let captions = args.captions;
        let session = Session::start(
            Services {
                microphone: Arc::new(wren_audio::windows::WasapiMicrophone),
                engine,
                inserter,
                cues: Arc::new(WasapiCues),
                store: store.clone(),
                hook: Arc::clone(&hook_shared),
            },
            config,
            Arc::new(move |update| {
                match update {
                Update::Status(status) => println!("{}", describe(&status)),
                Update::Partial(text) if captions => println!("  hearing: {text}"),
                Update::Correction {
                    heard,
                    corrected,
                    app,
                } => println!(
                    "You changed \"{heard}\" to \"{corrected}\" in {app}. Wren would offer to remember that spelling."
                ),
                _ => {}
            }
            }),
        );

        let (hook_tx, hook_rx) = mpsc::channel();
        let _hook = match KeyboardHook::start(Arc::clone(&hook_shared), hook_tx) {
            Ok(hook) => Some(hook),
            Err(e) => {
                session
                    .handle()
                    .shortcut(ShortcutHealth::Unavailable(Problem::from(&e)));
                None
            }
        };
        let keys = session.handle();
        std::thread::spawn(move || {
            for event in hook_rx {
                match event {
                    HookEvent::Key(key) => keys.key(key),
                    HookEvent::Reinstalled => {
                        println!("(Windows had removed the keyboard hook; Wren put it back.)");
                        keys.shortcut(ShortcutHealth::Working);
                    }
                    HookEvent::Failed { reason } => keys.shortcut(ShortcutHealth::Unavailable(
                        Problem::from(&WrenError::ShortcutUnavailable { reason }),
                    )),
                }
            }
        });

        let how = match mode {
            ShortcutMode::Hold => format!("Hold {} and speak; let go to insert.", key.label()),
            ShortcutMode::HoldAndLock => format!(
                "Hold {} and speak; let go to insert. Double-tap it to keep listening hands-free; press it again to finish.",
                key.label()
            ),
            ShortcutMode::TapToggle => {
                format!("Tap {} to start listening and tap it again to finish.", key.label())
            }
        };
        println!("{how} Esc cancels.");
        if let Some(warning) = key.warning() {
            println!("Note: {warning}");
        }
        println!(
            "Type p (pause), s (start/stop), h (history) or q (quit) here, then Enter. Data folder: {}",
            args.data_dir.display()
        );

        let handle = session.handle();
        let mut paused = false;
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match line.trim() {
                "q" => break,
                "p" => {
                    paused = !paused;
                    handle.command(Command::SetPaused(paused));
                }
                "s" => handle.command(Command::Toggle),
                "h" => match &store {
                    Some(store) => {
                        let page = store.lock().map_err(|_| ()).and_then(|s| {
                            s.history()
                                .page(&Query {
                                    limit: 5,
                                    ..Query::default()
                                })
                                .map_err(|_| ())
                        });
                        match page {
                            Ok(page) if page.entries.is_empty() => println!("History is empty."),
                            Ok(page) => {
                                for e in page.entries {
                                    println!(
                                        "  #{} {:?} into {} ({} ms): \"{}\"",
                                        e.id, e.outcome, e.app_name, e.duration_ms, e.text
                                    );
                                }
                            }
                            Err(()) => println!("Could not read history."),
                        }
                    }
                    None => println!("History is unavailable."),
                },
                "" => {}
                other => println!("Unknown command {other:?}: p, s, h or q."),
            }
        }
        drop(session);
        ExitCode::SUCCESS
    }
}
