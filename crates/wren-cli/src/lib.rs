//! `wren-cli`: transcribe audio files, and control the running app.
//!
//! File transcription runs in this process with the same engine, model, settings and
//! vocabulary as the app (settings are only read, never written). `status`, `start`,
//! `stop`, `toggle` and `cancel` go to the running app over its named pipe; the exit code
//! says whether the app carried the command out (finding I6).
//!
//! The work is behind [`Backend`] so tests can supply a fake engine and a fake app.

pub mod args;
pub mod outputs;

use std::ffi::OsString;
use std::io::Write;
use std::time::Instant;

use wren_core::{split_data_dir_arg, CancelToken, DataDir, WrenError};
use wren_ipc::{Reply, Request};
use wren_speech::model::ModelSpec;
use wren_speech::SharedEngine;
use wren_store::export::Transcript;
use wren_store::settings::SettingsFile;

use crate::args::{Command, Control, Transcribe};
use crate::outputs::Staged;

/// Exit codes.
pub mod exit {
    /// Done.
    pub const OK: u8 = 0;
    /// The command failed or the app refused it; the reason is on stderr.
    pub const FAILED: u8 = 1;
    /// The command line was wrong.
    pub const USAGE: u8 = 2;
    /// Wren is not running (control commands only).
    pub const NOT_RUNNING: u8 = 3;
}

pub const HELP: &str = "\
Usage: wren-cli [--data-dir <folder>] <command> [options]

Transcribe audio files:
  wren-cli transcribe [options] [--] <file>...
      Writes <name>.txt beside each file. WAV, MP3, M4A and MP4 files are accepted.
      --txt --md --srt --vtt --json
                       Formats to write (any number; text if none is given)
      --out-dir <folder>
                       Write into this folder instead of beside each file
      --force          Replace existing files; each old file is kept as <name>.bak
                       (an existing .bak is never replaced)
      --model <id>     Speech model (default: the one chosen in Wren)
      --language <tag> Spoken language, such as en or de-DE (default: Wren's setting)
      --raw            Write the engine's words without Wren's formatting
      -q, --quiet      No progress messages
      --               Everything after this is a file name
  Every file of the batch is checked before work starts, and nothing is written unless
  every file was transcribed.

Control the running Wren:
  wren-cli status [--json]   Show what dictation is doing
  wren-cli start  [--json]   Start dictating into the app that has focus
  wren-cli stop   [--json]   Stop listening and insert the text
  wren-cli toggle [--json]   Start or stop
  wren-cli cancel [--json]   Discard the dictation in progress
  The text is pasted only if the app that had focus at start still has it, so start and
  stop suit hotkey tools and scripts that do not take focus.

  wren-cli --version | --help

Options for every command:
  --data-dir <folder>        Use this data folder (and the Wren started with it)

Exit codes: 0 done; 1 failed or refused (reason on stderr); 2 wrong command line;
3 Wren is not running.";

/// What the CLI needs from the outside world.
pub trait Backend {
    /// Starts logging into the data folder. Errors are ignored.
    fn start_log(&self, _data: &DataDir) {}
    /// Loads and verifies `model`.
    fn engine(&self, model: &'static ModelSpec, data: &DataDir) -> Result<SharedEngine, WrenError>;
    /// Sends a request to the app running with `data`.
    fn send(&self, data: &DataDir, request: &Request) -> Result<Reply, WrenError>;
}

/// Standard output and error.
pub struct Io<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// Error output is a terminal: progress may rewrite its line.
    pub err_is_terminal: bool,
}

/// Runs the CLI with `args` (without the program name) and returns the exit code.
pub fn run(args: Vec<OsString>, backend: &dyn Backend, io: &mut Io<'_>) -> u8 {
    match run_inner(args, backend, io) {
        Ok(code) => code,
        Err(error) => report(&error, io),
    }
}

fn report(error: &WrenError, io: &mut Io<'_>) -> u8 {
    // The error's own text can name the audio file; the log keeps paths at debug level.
    tracing::warn!(code = error.code(), "command failed");
    tracing::debug!(%error, "command failed");
    let _ = writeln!(
        io.err,
        "wren-cli: {} {}",
        error.user_message(),
        error.next_step()
    );
    match error {
        WrenError::InvalidArgument { .. } => exit::USAGE,
        WrenError::AppNotRunning => exit::NOT_RUNNING,
        _ => exit::FAILED,
    }
}

fn run_inner(args: Vec<OsString>, backend: &dyn Backend, io: &mut Io<'_>) -> Result<u8, WrenError> {
    let (data_dir, rest) = split_data_dir_arg(args)?;
    let command = args::parse(&rest)?;
    match command {
        Command::Help => {
            let _ = writeln!(io.out, "{HELP}");
            Ok(exit::OK)
        }
        Command::Version => {
            let _ = writeln!(io.out, "wren-cli {}", wren_core::VERSION);
            Ok(exit::OK)
        }
        Command::Transcribe(t) => {
            let data = DataDir::resolve(data_dir.as_deref())?;
            backend.start_log(&data);
            transcribe(&t, &data, backend, io)
        }
        Command::Control { request, json } => {
            let data = DataDir::resolve(data_dir.as_deref())?;
            backend.start_log(&data);
            control(request, json, &data, backend, io)
        }
    }
}

fn control(
    request: Control,
    json: bool,
    data: &DataDir,
    backend: &dyn Backend,
    io: &mut Io<'_>,
) -> Result<u8, WrenError> {
    let request = match request {
        Control::Status => Request::Status,
        Control::Start => Request::Start,
        Control::Stop => Request::Stop,
        Control::Toggle => Request::Toggle,
        Control::Cancel => Request::Cancel,
    };
    let reply = backend.send(data, &request)?;
    if json {
        let _ = writeln!(io.out, "{}", wren_ipc::encode_reply(&reply));
    } else if matches!(request, Request::Status) {
        let _ = writeln!(io.out, "state: {}", reply.state);
        let _ = writeln!(io.out, "summary: {}", reply.summary);
        let _ = writeln!(
            io.out,
            "paused: {}",
            if reply.paused { "yes" } else { "no" }
        );
    } else if reply.ok {
        let _ = writeln!(io.out, "{}", reply.summary);
    }
    if reply.ok {
        return Ok(exit::OK);
    }
    match &reply.error {
        Some(f) => {
            let _ = writeln!(io.err, "wren-cli: {} {}", f.message, f.next_step);
        }
        None => {
            let _ = writeln!(io.err, "wren-cli: Wren refused the command.");
        }
    }
    Ok(exit::FAILED)
}

fn transcribe(
    t: &Transcribe,
    data: &DataDir,
    backend: &dyn Backend,
    io: &mut Io<'_>,
) -> Result<u8, WrenError> {
    // Read only: the app may be running and owns the settings file.
    let config = SettingsFile::in_dir(data.root()).read_only()?;
    let language = t
        .language
        .clone()
        .unwrap_or_else(|| config.settings.speech.language.clone());
    let spec = wren_speech::model::find(
        t.model
            .as_deref()
            .or(config.settings.speech.model.as_deref()),
    );
    if !spec.supports(&language) {
        return Err(WrenError::InvalidArgument {
            argument: "--language".to_owned(),
            reason: format!(
                "the model {} does not recognise “{language}”; choose another --model ({})",
                spec.id,
                args::model_ids()
            ),
        });
    }

    // Every input and output is checked before the model is loaded.
    let plan = outputs::plan(t)?;
    let engine = backend.engine(spec, data)?;
    let cancel = CancelToken::new();
    let total = plan.len();
    let mut staged = Vec::new();
    for (index, item) in plan.iter().enumerate() {
        let name = item
            .input
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !t.quiet {
            let _ = writeln!(io.err, "Transcribing {name} ({} of {total})…", index + 1);
        }
        let started = Instant::now();
        let mut last = Instant::now();
        let tty = io.err_is_terminal && !t.quiet;
        let err = &mut *io.err;
        let mut progress = |p: wren_speech::FileProgress| {
            if tty && last.elapsed().as_millis() >= 250 {
                last = Instant::now();
                if let Some(f) = p.fraction() {
                    let _ = write!(err, "\r  {:>3}%", (f * 100.0).round() as u32);
                    let _ = err.flush();
                }
            }
        };
        let result = wren_speech::transcribe_file(&item.input, &engine, &cancel, &mut progress);
        if tty {
            let _ = write!(io.err, "\r      \r");
        }
        let mut transcript = result?;
        if !t.raw {
            config.format_segments(&mut transcript.segments, &language);
        }
        if !t.quiet {
            let spoken = transcript
                .segments
                .iter()
                .filter(|s| !s.text.trim().is_empty())
                .count();
            if spoken == 0 {
                let _ = writeln!(io.err, "  No speech was found in {name}.");
            } else {
                let _ = writeln!(
                    io.err,
                    "  {spoken} segment{} in {:.1} s",
                    if spoken == 1 { "" } else { "s" },
                    started.elapsed().as_secs_f64()
                );
            }
        }
        let rendered = Transcript {
            source_name: &name,
            engine: spec.name,
            language: &language,
            segments: &transcript.segments,
        };
        for (format, path) in &item.outputs {
            staged.push(Staged {
                path: path.clone(),
                bytes: rendered.render(*format).into_bytes(),
            });
        }
    }

    for path in outputs::commit(&staged, t.force)? {
        let _ = writeln!(io.out, "{}", path.display());
    }
    Ok(exit::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::Mutex;
    use wren_speech::fake::{speech, FakeEngine};

    struct Fake {
        engine: FakeEngine,
        engine_loads: Mutex<usize>,
        reply: Mutex<Option<Result<Reply, WrenError>>>,
        sent: Mutex<Vec<Request>>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                engine: FakeEngine::new(),
                engine_loads: Mutex::new(0),
                reply: Mutex::new(None),
                sent: Mutex::new(Vec::new()),
            }
        }
        fn loads(&self) -> usize {
            *self.engine_loads.lock().unwrap_or_else(|e| e.into_inner())
        }
    }

    impl Backend for Fake {
        fn engine(&self, _: &'static ModelSpec, _: &DataDir) -> Result<SharedEngine, WrenError> {
            *self.engine_loads.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            Ok(wren_speech::share(self.engine.clone()))
        }
        fn send(&self, _: &DataDir, request: &Request) -> Result<Reply, WrenError> {
            self.sent
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(request.clone());
            self.reply
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .unwrap_or(Err(WrenError::AppNotRunning))
        }
    }

    struct Run {
        code: u8,
        out: String,
        err: String,
    }

    fn run_with(backend: &Fake, args: &[&OsString]) -> Run {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(
            args.iter().map(|a| (*a).clone()).collect(),
            backend,
            &mut Io {
                out: &mut out,
                err: &mut err,
                err_is_terminal: false,
            },
        );
        Run {
            code,
            out: String::from_utf8_lossy(&out).into_owned(),
            err: String::from_utf8_lossy(&err).into_owned(),
        }
    }

    fn os(s: impl AsRef<std::ffi::OsStr>) -> OsString {
        s.as_ref().to_owned()
    }

    struct Setup {
        dir: tempfile::TempDir,
        data: OsString,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let data = os(dir.path().join("data"));
        Setup { dir, data }
    }

    /// A WAV the fake engine hears as "w30 w50".
    fn speech_wav(path: &Path) {
        let samples = speech(&[(30, 300), (50, 300)], 400);
        fs::write(
            path,
            wren_audio::wav::encode_pcm16(&samples, wren_audio::SAMPLE_RATE),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    }

    #[test]
    fn transcribes_to_text_beside_the_file() {
        let s = setup();
        let wav = s.dir.path().join("talk.wav");
        speech_wav(&wav);
        let fake = Fake::new();
        let r = run_with(
            &fake,
            &[&os("--data-dir"), &s.data, &os("transcribe"), &os(&wav)],
        );
        assert_eq!(r.code, exit::OK, "{}", r.err);
        let txt = s.dir.path().join("talk.txt");
        let text = fs::read_to_string(&txt).unwrap_or_else(|e| panic!("{e}"));
        // Formatted like the app does it: capital and full stop.
        assert_eq!(
            text,
            "W30 w50.
"
        );
        assert_eq!(r.out.trim(), txt.display().to_string());
        assert!(r.err.contains("Transcribing talk.wav (1 of 1)"));
        // Settings were only read.
        assert!(!Path::new(&s.data).join("settings.json").exists());
    }

    #[test]
    fn raw_skips_formatting() {
        let s = setup();
        let wav = s.dir.path().join("talk.wav");
        speech_wav(&wav);
        let fake = Fake::new();
        let r = run_with(
            &fake,
            &[
                &os("--data-dir"),
                &s.data,
                &os("transcribe"),
                &os("--raw"),
                &os(&wav),
            ],
        );
        assert_eq!(r.code, exit::OK, "{}", r.err);
        let text = fs::read_to_string(s.dir.path().join("talk.txt")).unwrap_or_default();
        assert_eq!(
            text,
            "w30 w50
"
        );
    }

    #[test]
    fn writes_every_requested_format() {
        let s = setup();
        let wav = s.dir.path().join("talk.wav");
        speech_wav(&wav);
        let fake = Fake::new();
        let args = ["--srt", "--vtt", "--md", "--json", "--txt", "-q"].map(os);
        let mut all: Vec<&OsString> = vec![];
        let (d, data, tr, w) = (os("--data-dir"), s.data.clone(), os("transcribe"), os(&wav));
        all.extend([&d, &data, &tr]);
        all.extend(args.iter());
        all.push(&w);
        let r = run_with(&fake, &all);
        assert_eq!(r.code, exit::OK, "{}", r.err);
        assert!(r.err.is_empty(), "quiet: {}", r.err);
        for ext in ["srt", "vtt", "md", "json", "txt"] {
            assert!(s.dir.path().join(format!("talk.{ext}")).is_file(), "{ext}");
        }
        let vtt = fs::read_to_string(s.dir.path().join("talk.vtt")).unwrap_or_default();
        assert!(vtt.starts_with("WEBVTT"));
    }

    // Preflight: an existing output stops the batch before the model is even loaded.
    #[test]
    fn existing_output_stops_before_any_work() {
        let s = setup();
        let wav = s.dir.path().join("silence.wav");
        speech_wav(&wav);
        let srt = s.dir.path().join("silence.srt");
        fs::write(&srt, "existing subtitles").unwrap_or_else(|e| panic!("{e}"));
        let fake = Fake::new();
        let r = run_with(
            &fake,
            &[
                &os("--data-dir"),
                &s.data,
                &os("transcribe"),
                &os(&wav),
                &os("--srt"),
            ],
        );
        assert_eq!(r.code, exit::FAILED);
        assert!(r.err.contains("already exists"), "{}", r.err);
        assert_eq!(
            fs::read_to_string(&srt).unwrap_or_default(),
            "existing subtitles"
        );
        assert_eq!(fake.loads(), 0, "the model must not be loaded");
        assert_eq!(fake.engine.calls(), 0);
    }

    // A failure in any file of the batch writes nothing at all.
    #[test]
    fn failed_batch_writes_nothing() {
        let s = setup();
        let a = s.dir.path().join("a.wav");
        let b = s.dir.path().join("b.wav");
        speech_wav(&a);
        speech_wav(&b);
        let mut fake = Fake::new();
        fake.engine.fail_after = Some(1);
        let r = run_with(
            &fake,
            &[
                &os("--data-dir"),
                &s.data,
                &os("transcribe"),
                &os(&a),
                &os(&b),
            ],
        );
        assert_eq!(r.code, exit::FAILED);
        assert!(!s.dir.path().join("a.txt").exists());
        assert!(!s.dir.path().join("b.txt").exists());
    }

    // Legacy regression check "CLI catches unavailable storage without unhandled exception".
    #[test]
    fn unusable_data_folder_fails_cleanly() {
        let s = setup();
        let file = s.dir.path().join("not-a-folder");
        fs::write(&file, "x").unwrap_or_else(|e| panic!("{e}"));
        let wav = s.dir.path().join("talk.wav");
        speech_wav(&wav);
        let fake = Fake::new();
        let r = run_with(
            &fake,
            &[&os("transcribe"), &os(&wav), &os("--data-dir"), &os(&file)],
        );
        assert_eq!(r.code, exit::FAILED);
        assert!(r.err.starts_with("wren-cli: Wren can't use"), "{}", r.err);
    }

    #[test]
    fn usage_errors_exit_2() {
        let fake = Fake::new();
        for args in [
            vec!["transcribe", "--bogus"],
            vec!["transcribe", "--language"],
            vec!["--data-dir"],
            vec!["frobnicate"],
        ] {
            let args: Vec<OsString> = args.into_iter().map(os).collect();
            let refs: Vec<&OsString> = args.iter().collect();
            let r = run_with(&fake, &refs);
            assert_eq!(r.code, exit::USAGE, "{args:?}");
            assert!(r.err.contains("--help"), "{}", r.err);
        }
    }

    #[test]
    fn model_must_support_the_language() {
        let s = setup();
        let wav = s.dir.path().join("talk.wav");
        speech_wav(&wav);
        let fake = Fake::new();
        let r = run_with(
            &fake,
            &[
                &os("--data-dir"),
                &s.data,
                &os("transcribe"),
                &os("--language"),
                &os("de"),
                &os(&wav),
            ],
        );
        assert_eq!(r.code, exit::USAGE, "{}", r.err);
        assert!(r.err.contains("does not recognise"));
    }

    // I6: control commands exit with what the app answered.
    #[test]
    fn control_exit_codes_follow_the_reply() {
        let s = setup();
        let fake = Fake::new();
        let d = os("--data-dir");

        let r = run_with(&fake, &[&d, &s.data, &os("status")]);
        assert_eq!(r.code, exit::NOT_RUNNING);
        assert!(r.err.contains("Wren isn't running"));

        *fake.reply.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Ok(Reply::ok("locked", "Listening · locked", false)));
        let r = run_with(&fake, &[&d, &s.data, &os("start")]);
        assert_eq!(r.code, exit::OK);
        assert_eq!(r.out.trim(), "Listening · locked");

        *fake.reply.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ok(Reply::ok(
            "idle", "Paused", true,
        )
        .failed(&WrenError::DictationPaused)));
        let r = run_with(&fake, &[&d, &s.data, &os("start"), &os("--json")]);
        assert_eq!(r.code, exit::FAILED);
        assert!(r.out.contains("\"ok\":false"), "{}", r.out);
        assert!(r.err.contains("Dictation is paused."), "{}", r.err);

        *fake.reply.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Err(WrenError::IpcUntrusted {
                reason: "owner".into(),
            }));
        let r = run_with(&fake, &[&d, &s.data, &os("stop")]);
        assert_eq!(r.code, exit::FAILED);

        let sent = fake.sent.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(
            sent,
            vec![
                Request::Status,
                Request::Start,
                Request::Start,
                Request::Stop
            ]
        );
    }
}
