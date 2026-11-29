//! Live captions while someone is speaking (gap 1).
//!
//! Spike A found no streaming model fast enough, so partial results come from re-decoding
//! the recent audio with the normal model every [`LiveOptions::interval`] (about 0.025 s of CPU
//! per second of audio on the test PC). The work runs on its own thread, never blocks
//! capture, backs off when decoding is slow, and skips a round rather than wait while the
//! shared engine is busy with something else. The final text is a normal full decode.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wren_core::{CancelToken, WrenError};

use crate::long::{ms, samples};
use crate::{Recognition, SharedEngine};

#[derive(Debug, Clone)]
pub struct LiveOptions {
    /// Time between partial results.
    pub interval: Duration,
    /// Only the most recent audio, up to this long, is re-decoded for a partial.
    pub window: Duration,
    /// No partial before this much audio.
    pub min_audio: Duration,
}

impl Default for LiveOptions {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(700),
            // Measured in M2 (release, i7-9700, 2 threads): re-decoding costs about 0.025 s
            // per second of audio, so a 6 s window is about 0.15 s of work every 0.7 s.
            window: Duration::from_secs(6),
            min_audio: Duration::from_millis(400),
        }
    }
}

/// A partial result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partial {
    /// What the engine hears in the recent audio. Changes as more audio arrives.
    pub text: String,
    /// `false` when the recording is longer than the window and the text is only its end.
    pub from_start: bool,
    /// Length of the audio so far.
    pub audio_ms: u64,
}

/// Receives partial results, on the live-caption thread.
pub type PartialSink = Box<dyn FnMut(Partial) + Send>;

enum Command {
    Audio(Vec<f32>),
    Stop,
}

/// Produces partial results for a recording in progress.
pub struct LiveTranscriber {
    tx: mpsc::Sender<Command>,
    thread: Option<JoinHandle<Vec<f32>>>,
    engine: SharedEngine,
    stop: CancelToken,
}

impl LiveTranscriber {
    pub fn start(engine: SharedEngine, options: LiveOptions, on_partial: PartialSink) -> Self {
        let (tx, rx) = mpsc::channel();
        let stop = CancelToken::new();
        let worker_engine = SharedEngine::clone(&engine);
        let worker_stop = stop.clone();
        let thread = std::thread::Builder::new()
            .name("wren-live".into())
            .spawn(move || worker(&worker_engine, &options, &rx, on_partial, &worker_stop))
            .ok();
        Self {
            tx,
            thread,
            engine,
            stop,
        }
    }

    /// Adds audio. Cheap; safe to call from the capture thread.
    pub fn push(&self, audio: &[f32]) {
        let _ = self.tx.send(Command::Audio(audio.to_vec()));
    }

    /// Stops partials and returns all audio received.
    fn stop_worker(&mut self) -> Vec<f32> {
        self.stop.cancel();
        let _ = self.tx.send(Command::Stop);
        self.thread
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default()
    }

    /// Stops partials and decodes everything received.
    pub fn finish(mut self, cancel: &CancelToken) -> Result<Recognition, WrenError> {
        let audio = self.stop_worker();
        crate::recognize(&self.engine, &audio, cancel)
    }

    /// Stops partials and discards the audio.
    pub fn cancel(mut self) {
        self.stop_worker();
    }
}

impl Drop for LiveTranscriber {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

fn worker(
    engine: &SharedEngine,
    options: &LiveOptions,
    rx: &mpsc::Receiver<Command>,
    mut on_partial: PartialSink,
    stop: &CancelToken,
) -> Vec<f32> {
    let mut audio = Vec::new();
    let mut decoded_len = 0usize;
    let mut last_text = String::new();
    let mut next_at = Instant::now() + options.interval;
    loop {
        let wait = next_at.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(Command::Audio(a)) => {
                audio.extend_from_slice(&a);
                continue;
            }
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => return audio,
            Err(RecvTimeoutError::Timeout) => {}
        }
        // Drain anything that arrived meanwhile.
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Command::Audio(a) => audio.extend_from_slice(&a),
                Command::Stop => return audio,
            }
        }
        let grown = audio.len().saturating_sub(decoded_len) >= samples(Duration::from_millis(100));
        if audio.len() < samples(options.min_audio) || !grown {
            next_at = Instant::now() + options.interval;
            continue;
        }
        let start = audio.len().saturating_sub(samples(options.window));
        let began = Instant::now();
        // Never wait for the engine: if a file or the final decode holds it, skip this round.
        let result = match engine.try_lock() {
            Ok(mut e) => Some(e.recognize(&audio[start..], stop)),
            Err(std::sync::TryLockError::Poisoned(p)) => {
                Some(p.into_inner().recognize(&audio[start..], stop))
            }
            Err(std::sync::TryLockError::WouldBlock) => None,
        };
        let took = began.elapsed();
        if result.is_some() {
            decoded_len = audio.len();
        }
        match result {
            Some(Ok(r)) => {
                let text = r.text.trim().to_owned();
                if text != last_text {
                    last_text.clone_from(&text);
                    on_partial(Partial {
                        text,
                        from_start: start == 0,
                        audio_ms: ms(audio.len()),
                    });
                }
            }
            Some(Err(WrenError::Cancelled)) => return audio,
            Some(Err(e)) => tracing::warn!(code = e.code(), "live caption decode failed: {e}"),
            None => {}
        }
        // Back off when decoding is slow so captions never eat the CPU.
        next_at = Instant::now() + options.interval.max(took * 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{speech, FakeEngine};
    use std::sync::{Arc, Mutex};

    fn quick() -> LiveOptions {
        LiveOptions {
            interval: Duration::from_millis(20),
            window: Duration::from_secs(15),
            min_audio: Duration::from_millis(100),
        }
    }

    fn collector() -> (PartialSink, Arc<Mutex<Vec<Partial>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink_seen = Arc::clone(&seen);
        (
            Box::new(move |p| sink_seen.lock().expect("lock").push(p)),
            seen,
        )
    }

    fn wait_until(mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn partials_follow_the_audio_and_the_final_covers_everything() {
        let engine = crate::share(FakeEngine::new());
        let (sink, seen) = collector();
        let live = LiveTranscriber::start(engine, quick(), sink);
        live.push(&speech(&[(10, 300)], 200));
        wait_until(|| seen.lock().expect("lock").iter().any(|p| p.text == "w10"));
        live.push(&speech(&[(20, 300)], 200));
        wait_until(|| {
            seen.lock()
                .expect("lock")
                .iter()
                .any(|p| p.text == "w10 w20")
        });
        let last = seen.lock().expect("lock").last().cloned().expect("partial");
        assert!(last.from_start);
        assert_eq!(last.audio_ms, 1_000);
        let r = live.finish(&CancelToken::new()).expect("final");
        assert_eq!(r.text, "w10 w20");
    }

    #[test]
    fn long_recordings_only_re_decode_the_window() {
        let fake = FakeEngine::new();
        let longest = fake.longest.clone();
        let engine = crate::share(fake);
        let (sink, seen) = collector();
        let options = LiveOptions {
            window: Duration::from_secs(2),
            ..quick()
        };
        let live = LiveTranscriber::start(engine, options, sink);
        live.push(&speech(&[(10, 300), (20, 300), (30, 300), (40, 300)], 700));
        wait_until(|| !seen.lock().expect("lock").is_empty());
        let last = seen.lock().expect("lock").last().cloned().expect("partial");
        assert!(!last.from_start);
        assert!(longest.load(std::sync::atomic::Ordering::SeqCst) <= 32_000);
        live.cancel();
    }

    #[test]
    fn a_busy_engine_is_skipped_not_waited_for() {
        let engine = crate::share(FakeEngine::new());
        let held = engine.lock().expect("lock");
        let (sink, seen) = collector();
        let live = LiveTranscriber::start(SharedEngine::clone(&engine), quick(), sink);
        live.push(&speech(&[(10, 300)], 200));
        std::thread::sleep(Duration::from_millis(100));
        assert!(seen.lock().expect("lock").is_empty());
        drop(held);
        wait_until(|| !seen.lock().expect("lock").is_empty());
        drop(live);
    }

    #[test]
    fn dropping_stops_promptly_even_while_decoding() {
        let engine = crate::share(FakeEngine {
            delay: Duration::from_secs(10),
            ..FakeEngine::new()
        });
        let (sink, _seen) = collector();
        let live = LiveTranscriber::start(engine, quick(), sink);
        live.push(&speech(&[(10, 300)], 200));
        std::thread::sleep(Duration::from_millis(60));
        let started = Instant::now();
        drop(live);
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
