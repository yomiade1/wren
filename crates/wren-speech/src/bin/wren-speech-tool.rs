//! Developer and manual-check tool for M2: microphones, recording with live captions, and
//! file transcription, all through the real engine. Not shipped; the app and `wren-cli`
//! replace it.
//!
//! ```text
//! wren-speech-tool devices
//! wren-speech-tool record [--mic ID] [--seconds N] [--no-cues]
//! wren-speech-tool transcribe FILE [--json]
//! common: [--model ID] [--models DIR] [--threads N]
//! ```
//!
//! `record` stops when you press Enter (type `c` then Enter to cancel instead).
//! `transcribe` cancels when you press Enter.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use wren_core::{CancelToken, WrenError};
use wren_speech::model::{find, locate};
use wren_speech::sherpa::{SherpaEngine, DEFAULT_THREADS};
use wren_speech::{share, transcribe_file, SharedEngine};

struct Args {
    command: String,
    file: Option<PathBuf>,
    mic: Option<String>,
    seconds: Option<u64>,
    cues: bool,
    json: bool,
    model: Option<String>,
    models: Vec<PathBuf>,
    threads: i32,
}

fn parse() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let command = it
        .next()
        .ok_or("missing command: devices, record or transcribe")?;
    let mut args = Args {
        command,
        file: None,
        mic: None,
        seconds: None,
        cues: true,
        json: false,
        model: None,
        models: Vec::new(),
        threads: DEFAULT_THREADS,
    };
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--mic" => args.mic = Some(value("--mic")?),
            "--seconds" => {
                args.seconds = Some(
                    value("--seconds")?
                        .parse()
                        .map_err(|_| "--seconds: not a number")?,
                )
            }
            "--no-cues" => args.cues = false,
            "--json" => args.json = true,
            "--model" => args.model = Some(value("--model")?),
            "--models" => args.models.push(PathBuf::from(value("--models")?)),
            "--threads" => {
                args.threads = value("--threads")?
                    .parse()
                    .map_err(|_| "--threads: not a number")?
            }
            "--" => {
                args.file = it.next().map(PathBuf::from);
                break;
            }
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            s if args.file.is_none() => args.file = Some(PathBuf::from(s)),
            s => return Err(format!("unexpected argument {s}")),
        }
    }
    if args.models.is_empty() {
        // Next to the executable (as installed), then the repository's .deps folder.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                args.models.push(dir.join("models"));
            }
        }
        args.models
            .push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models"));
    }
    Ok(args)
}

fn load(args: &Args) -> Result<SharedEngine, WrenError> {
    let spec = find(args.model.as_deref());
    let t = Instant::now();
    let model = locate(spec, &args.models, &CancelToken::new())?;
    let verified = t.elapsed();
    let engine = SherpaEngine::load(&model, args.threads)?;
    eprintln!(
        "model {} ({}): verified in {:.2} s, loaded in {:.2} s",
        spec.id,
        model.dir.display(),
        verified.as_secs_f64(),
        (t.elapsed() - verified).as_secs_f64()
    );
    Ok(share(engine))
}

/// Cancels `token` when a line arrives on stdin.
fn cancel_on_enter(token: CancelToken) {
    std::thread::spawn(move || {
        let mut line = String::new();
        // A closed stdin (EOF, as under a test harness) is not a request to cancel.
        if std::io::stdin()
            .lock()
            .read_line(&mut line)
            .is_ok_and(|n| n > 0)
        {
            token.cancel();
        }
    });
}

fn transcribe(args: &Args) -> Result<(), WrenError> {
    let file = args.file.clone().ok_or(WrenError::InvalidArgument {
        argument: "transcribe".into(),
        reason: "needs a file".into(),
    })?;
    let engine = load(args)?;
    let cancel = CancelToken::new();
    cancel_on_enter(cancel.clone());
    eprintln!("transcribing (press Enter to cancel)");
    let t = Instant::now();
    let transcript = transcribe_file(&file, &engine, &cancel, &mut |p| {
        match p.fraction() {
            Some(f) => eprint!("\r{:5.1}%  {:6.1} s", f * 100.0, p.done.as_secs_f64()),
            None => eprint!("\r{:6.1} s", p.done.as_secs_f64()),
        }
        let _ = std::io::stderr().flush();
    })?;
    eprintln!(
        "\n{:.1} s of audio in {:.1} s",
        transcript.duration.as_secs_f64(),
        t.elapsed().as_secs_f64()
    );
    if args.json {
        print!("{}", wren_store_free_json(&transcript.segments));
    } else {
        for s in &transcript.segments {
            println!(
                "[{:>8.2} - {:>8.2}] {}",
                s.start_ms as f64 / 1000.0,
                s.end_ms as f64 / 1000.0,
                s.text
            );
        }
    }
    Ok(())
}

/// Time to re-decode trailing windows of different lengths, as live captions do.
fn live_cost(args: &Args) -> Result<(), WrenError> {
    let file = args.file.clone().ok_or(WrenError::InvalidArgument {
        argument: "live-cost".into(),
        reason: "needs a file".into(),
    })?;
    let engine = load(args)?;
    let mut source = wren_audio::open_file(&file)?;
    let one = wren_audio::source::read_to_end(source.as_mut())?;
    let audio: Vec<f32> = one.iter().copied().cycle().take(16_000 * 30).collect();
    let cancel = CancelToken::new();
    for seconds in [2usize, 4, 6, 8, 10, 15] {
        let window = &audio[audio.len() - seconds * 16_000..];
        let mut best = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            wren_speech::recognize(&engine, window, &cancel)?;
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!("window {seconds:>2} s: {best:.3} s per decode");
    }
    Ok(())
}

/// Minimal JSON without pulling the store into this tool.
fn wren_store_free_json(segments: &[wren_core::TranscriptSegment]) -> String {
    let esc = |s: &str| {
        s.chars()
            .flat_map(|c| match c {
                '"' => vec!['\\', '"'],
                '\\' => vec!['\\', '\\'],
                c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
                c => vec![c],
            })
            .collect::<String>()
    };
    let items: Vec<String> = segments
        .iter()
        .map(|s| {
            format!(
                "{{\"start_ms\":{},\"end_ms\":{},\"text\":\"{}\"}}",
                s.start_ms,
                s.end_ms,
                esc(&s.text)
            )
        })
        .collect();
    format!("[{}]\n", items.join(","))
}

#[cfg(windows)]
fn devices() -> Result<(), WrenError> {
    use wren_audio::Microphone;
    for d in wren_audio::windows::WasapiMicrophone.devices()? {
        println!(
            "{} {}\n    {}",
            if d.is_default { "*" } else { " " },
            d.name,
            d.id
        );
    }
    Ok(())
}

#[cfg(windows)]
fn record(args: &Args) -> Result<(), WrenError> {
    use std::sync::mpsc;
    use wren_audio::{
        CaptureEvent, CaptureOptions, Cue, CueGate, Microphone, MicrophoneChoice, MAX_CAPTURE,
    };
    use wren_speech::{LiveOptions, LiveTranscriber};

    let engine = load(args)?;
    let (tx, rx) = mpsc::channel::<CaptureEvent>();
    let gate = args.cues.then(|| CueGate::pending(Instant::now()));
    if let Some(gate) = &gate {
        wren_audio::windows::play_cue(Cue::Start, Some(gate.clone()));
    }
    let options = CaptureOptions {
        microphone: MicrophoneChoice::from_setting(args.mic.as_deref()),
        max_duration: args.seconds.map_or(MAX_CAPTURE, Duration::from_secs),
        cue_gate: gate,
    };
    let recording = wren_audio::windows::WasapiMicrophone.start(
        options,
        Box::new(move |e| {
            let _ = tx.send(e);
        }),
    )?;
    let live = LiveTranscriber::start(
        SharedEngine::clone(&engine),
        LiveOptions::default(),
        Box::new(|p| eprintln!("\r\x1b[2K  … {}", p.text)),
    );
    let (line_tx, line_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin()
            .lock()
            .read_line(&mut line)
            .is_ok_and(|n| n > 0)
        {
            let _ = line_tx.send(line);
        }
    });
    eprintln!("recording (Enter to stop, c + Enter to cancel)");
    let started = Instant::now();
    let mut cancelled = false;
    loop {
        if let Ok(line) = line_rx.try_recv() {
            cancelled = line.trim().eq_ignore_ascii_case("c");
            break;
        }
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(CaptureEvent::Started { device }) => eprintln!("started on: {device}"),
            Ok(CaptureEvent::Audio(a)) => live.push(&a),
            Ok(CaptureEvent::Level(l)) => {
                let bars = (l.meter * 30.0).round() as usize;
                eprint!(
                    "\r[{:<30}] {:5.1} s",
                    "#".repeat(bars),
                    started.elapsed().as_secs_f64()
                );
                let _ = std::io::stderr().flush();
            }
            Ok(CaptureEvent::Switched { device }) => eprintln!("\nswitched to: {device}"),
            Ok(CaptureEvent::Ended(end)) => {
                eprintln!("\ncapture ended by itself: {end:?}");
                break;
            }
            Err(_) => {}
        }
    }
    if cancelled {
        recording.cancel();
        live.cancel();
        eprintln!("\ncancelled; nothing kept");
        return Ok(());
    }
    let captured = recording.stop()?;
    if args.cues {
        wren_audio::windows::play_cue(Cue::Stop, None);
    }
    // Drain audio that arrived before stop so the live transcriber has all of it.
    while let Ok(e) = rx.try_recv() {
        if let CaptureEvent::Audio(a) = e {
            live.push(&a);
        }
    }
    live.cancel();
    eprintln!(
        "\n{:.1} s captured on {} ({:?})",
        captured.duration().as_secs_f64(),
        captured.device,
        captured.end
    );
    let cancel = CancelToken::new();
    let t = Instant::now();
    let r = wren_speech::recognize(&engine, &captured.samples, &cancel)?;
    eprintln!("final in {:.2} s", t.elapsed().as_secs_f64());
    if r.is_empty() {
        println!("(nothing heard)");
    } else {
        println!("{}", r.text);
    }
    std::thread::sleep(Duration::from_millis(300)); // let the stop cue finish
    Ok(())
}

#[cfg(not(windows))]
fn devices() -> Result<(), WrenError> {
    Err(WrenError::MicrophoneUnavailable {
        reason: "capture is Windows-only".into(),
    })
}

#[cfg(not(windows))]
fn record(_: &Args) -> Result<(), WrenError> {
    devices()
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("wren-speech-tool: {e}");
            return ExitCode::from(2);
        }
    };
    let result = match args.command.as_str() {
        "devices" => devices(),
        "record" => record(&args),
        "transcribe" => transcribe(&args),
        "live-cost" => live_cost(&args),
        other => {
            eprintln!("wren-speech-tool: unknown command {other}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!(
                "wren-speech-tool: {} {} [{}: {e}]",
                e.user_message(),
                e.next_step(),
                e.code()
            );
            ExitCode::FAILURE
        }
    }
}
