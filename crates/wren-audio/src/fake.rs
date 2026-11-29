//! A scripted [`Microphone`] for tests on any platform (used by `wren-session` in M3).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wren_core::WrenError;

use crate::capture::{
    Accumulator, CaptureEnd, CaptureEvent, CaptureOptions, Captured, DeviceInfo, EventSink,
    Microphone, MicrophoneChoice, Recording,
};

/// How a fake start fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeStartFailure {
    NoMicrophone,
    Blocked,
}

/// What the fake does when started.
#[derive(Debug, Clone)]
pub struct FakeScript {
    /// Audio to deliver, 16 kHz mono.
    pub audio: Vec<f32>,
    /// Samples per delivery.
    pub chunk: usize,
    /// Wall-clock time between deliveries. `None` delivers as fast as possible.
    pub pace: Option<Duration>,
    /// The device disappears after this many samples.
    pub lose_after: Option<usize>,
    /// When following the default device, the device recording continues on after a loss.
    /// `None` means no other device is available.
    pub replacement: Option<String>,
    pub start_failure: Option<FakeStartFailure>,
}

impl FakeScript {
    pub fn speaking(audio: Vec<f32>) -> Self {
        Self {
            audio,
            chunk: 160,
            pace: None,
            lose_after: None,
            replacement: None,
            start_failure: None,
        }
    }
}

/// A microphone that plays back a [`FakeScript`].
pub struct FakeMicrophone {
    devices: Vec<DeviceInfo>,
    script: Mutex<FakeScript>,
}

impl FakeMicrophone {
    /// One default device called "Fake microphone" with id `fake-default`.
    pub fn new(script: FakeScript) -> Self {
        Self::with_devices(
            vec![DeviceInfo {
                id: "fake-default".into(),
                name: "Fake microphone".into(),
                is_default: true,
            }],
            script,
        )
    }

    pub fn with_devices(devices: Vec<DeviceInfo>, script: FakeScript) -> Self {
        Self {
            devices,
            script: Mutex::new(script),
        }
    }

    /// Replaces the script for the next [`Microphone::start`].
    pub fn set_script(&self, script: FakeScript) {
        match self.script.lock() {
            Ok(mut s) => *s = script,
            Err(p) => *p.into_inner() = script,
        }
    }

    fn script(&self) -> FakeScript {
        match self.script.lock() {
            Ok(s) => s.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }
}

impl Microphone for FakeMicrophone {
    fn devices(&self) -> Result<Vec<DeviceInfo>, WrenError> {
        Ok(self.devices.clone())
    }

    fn start(
        &self,
        options: CaptureOptions,
        mut events: EventSink,
    ) -> Result<Box<dyn Recording>, WrenError> {
        let script = self.script();
        match script.start_failure {
            Some(FakeStartFailure::NoMicrophone) => {
                return Err(WrenError::MicrophoneUnavailable {
                    reason: "fake: no device".into(),
                })
            }
            Some(FakeStartFailure::Blocked) => return Err(WrenError::MicrophoneBlocked),
            None => {}
        }
        let device = match &options.microphone {
            MicrophoneChoice::SystemDefault => {
                self.devices.iter().find(|d| d.is_default).ok_or_else(|| {
                    WrenError::MicrophoneUnavailable {
                        reason: "fake: no default".into(),
                    }
                })?
            }
            MicrophoneChoice::Endpoint(id) => self
                .devices
                .iter()
                .find(|d| &d.id == id)
                .ok_or_else(|| WrenError::MicrophoneMissing { id: id.clone() })?,
        }
        .name
        .clone();
        let follow_default = options.microphone == MicrophoneChoice::SystemDefault;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        events(CaptureEvent::Started {
            device: device.clone(),
        });
        let thread = std::thread::Builder::new()
            .name("wren-fake-capture".into())
            .spawn(move || {
                let mut acc = Accumulator::new(&options);
                let mut device = device;
                let mut end = None;
                let mut delivered = 0usize;
                for chunk in script.audio.chunks(script.chunk.max(1)) {
                    if thread_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Some(after) = script.lose_after {
                        if delivered >= after {
                            match (&script.replacement, follow_default) {
                                (Some(next), true) if device != *next => {
                                    device = next.clone();
                                    events(CaptureEvent::Switched {
                                        device: device.clone(),
                                    });
                                }
                                (Some(_), true) => {}
                                _ => {
                                    end = Some(CaptureEnd::DeviceLost);
                                    events(CaptureEvent::Ended(CaptureEnd::DeviceLost));
                                    break;
                                }
                            }
                        }
                    }
                    delivered += chunk.len();
                    if acc.push(chunk, Instant::now(), &mut events) {
                        end = Some(CaptureEnd::TimeLimit);
                        events(CaptureEvent::Ended(CaptureEnd::TimeLimit));
                        break;
                    }
                    if let Some(pace) = script.pace {
                        std::thread::sleep(pace);
                    }
                }
                while end.is_none() && !thread_stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                acc.finish(end.unwrap_or(CaptureEnd::Stopped), device)
            })
            .map_err(|e| WrenError::MicrophoneUnavailable {
                reason: format!("fake: thread: {e}"),
            })?;
        Ok(Box::new(FakeRecording {
            stop,
            thread: Some(thread),
        }))
    }
}

struct FakeRecording {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Captured>>,
}

impl FakeRecording {
    fn join(&mut self) -> Option<Captured> {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().and_then(|t| t.join().ok())
    }
}

impl Recording for FakeRecording {
    fn stop(mut self: Box<Self>) -> Result<Captured, WrenError> {
        let captured = self
            .join()
            .ok_or_else(|| WrenError::MicrophoneUnavailable {
                reason: "fake: capture thread panicked".into(),
            })?;
        if captured.samples.is_empty() && captured.end == CaptureEnd::DeviceLost {
            return Err(WrenError::MicrophoneLost);
        }
        Ok(captured)
    }

    fn cancel(mut self: Box<Self>) {
        self.join();
    }
}

impl Drop for FakeRecording {
    fn drop(&mut self) {
        self.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn channel_sink() -> (EventSink, mpsc::Receiver<CaptureEvent>) {
        let (tx, rx) = mpsc::channel();
        (
            Box::new(move |e| {
                let _ = tx.send(e);
            }),
            rx,
        )
    }

    fn wait_for_end(rx: &mpsc::Receiver<CaptureEvent>) -> CaptureEnd {
        loop {
            match rx.recv_timeout(Duration::from_secs(5)).expect("event") {
                CaptureEvent::Ended(end) => return end,
                _ => continue,
            }
        }
    }

    #[test]
    fn records_until_stopped() {
        let mic = FakeMicrophone::new(FakeScript::speaking(vec![0.25; 8_000]));
        let (sink, rx) = channel_sink();
        let rec = mic.start(CaptureOptions::default(), sink).expect("start");
        assert_eq!(
            rx.recv().expect("event"),
            CaptureEvent::Started {
                device: "Fake microphone".into()
            }
        );
        // Wait until all audio is delivered.
        let mut got = 0;
        while got < 8_000 {
            if let CaptureEvent::Audio(a) = rx.recv().expect("event") {
                got += a.len();
            }
        }
        let captured = rec.stop().expect("stop");
        assert_eq!(captured.samples.len(), 8_000);
        assert_eq!(captured.end, CaptureEnd::Stopped);
    }

    #[test]
    fn missing_or_blocked_microphones_fail_to_start() {
        let mic = FakeMicrophone::new(FakeScript::speaking(vec![]));
        let (sink, _rx) = channel_sink();
        let err = mic
            .start(
                CaptureOptions {
                    microphone: MicrophoneChoice::Endpoint("gone".into()),
                    ..CaptureOptions::default()
                },
                sink,
            )
            .err()
            .expect("missing device");
        assert!(matches!(err, WrenError::MicrophoneMissing { .. }));
        let mut script = FakeScript::speaking(vec![]);
        script.start_failure = Some(FakeStartFailure::Blocked);
        mic.set_script(script);
        let (sink, _rx) = channel_sink();
        assert!(matches!(
            mic.start(CaptureOptions::default(), sink).err(),
            Some(WrenError::MicrophoneBlocked)
        ));
    }

    #[test]
    fn losing_a_chosen_device_keeps_what_was_said() {
        let mut script = FakeScript::speaking(vec![0.3; 16_000]);
        script.lose_after = Some(4_800);
        script.replacement = Some("Laptop microphone".into());
        let mic = FakeMicrophone::new(script);
        let (sink, rx) = channel_sink();
        let rec = mic
            .start(
                CaptureOptions {
                    microphone: MicrophoneChoice::Endpoint("fake-default".into()),
                    ..CaptureOptions::default()
                },
                sink,
            )
            .expect("start");
        assert_eq!(wait_for_end(&rx), CaptureEnd::DeviceLost);
        let captured = rec.stop().expect("partial audio kept");
        assert_eq!(captured.samples.len(), 4_800);
        assert_eq!(captured.end, CaptureEnd::DeviceLost);
    }

    #[test]
    fn following_the_default_switches_to_the_new_device() {
        let mut script = FakeScript::speaking(vec![0.3; 16_000]);
        script.lose_after = Some(4_800);
        script.replacement = Some("Laptop microphone".into());
        let mic = FakeMicrophone::new(script);
        let (sink, rx) = channel_sink();
        let rec = mic.start(CaptureOptions::default(), sink).expect("start");
        let mut switched = None;
        let mut got = 0;
        while got < 16_000 {
            match rx.recv_timeout(Duration::from_secs(5)).expect("event") {
                CaptureEvent::Switched { device } => switched = Some(device),
                CaptureEvent::Audio(a) => got += a.len(),
                _ => {}
            }
        }
        let captured = rec.stop().expect("stop");
        assert_eq!(switched.as_deref(), Some("Laptop microphone"));
        assert_eq!(captured.device, "Laptop microphone");
        assert_eq!(captured.samples.len(), 16_000);
    }

    #[test]
    fn losing_the_device_before_any_audio_is_an_error() {
        let mut script = FakeScript::speaking(vec![0.3; 1_000]);
        script.lose_after = Some(0);
        let mic = FakeMicrophone::new(script);
        let (sink, rx) = channel_sink();
        let rec = mic.start(CaptureOptions::default(), sink).expect("start");
        assert_eq!(wait_for_end(&rx), CaptureEnd::DeviceLost);
        assert!(matches!(rec.stop(), Err(WrenError::MicrophoneLost)));
    }

    #[test]
    fn the_time_limit_ends_the_recording() {
        let mic = FakeMicrophone::new(FakeScript::speaking(vec![0.1; 48_000]));
        let (sink, rx) = channel_sink();
        let rec = mic
            .start(
                CaptureOptions {
                    max_duration: Duration::from_secs(1),
                    ..CaptureOptions::default()
                },
                sink,
            )
            .expect("start");
        assert_eq!(wait_for_end(&rx), CaptureEnd::TimeLimit);
        let captured = rec.stop().expect("stop");
        assert_eq!(captured.samples.len(), 16_000);
        assert_eq!(captured.end, CaptureEnd::TimeLimit);
    }

    #[test]
    fn cancel_and_drop_stop_the_thread() {
        let mut script = FakeScript::speaking(vec![0.1; 160_000]);
        script.pace = Some(Duration::from_millis(1));
        let mic = FakeMicrophone::new(script);
        let (sink, _rx) = channel_sink();
        let started = Instant::now();
        mic.start(CaptureOptions::default(), sink)
            .expect("start")
            .cancel();
        let (sink, _rx) = channel_sink();
        drop(mic.start(CaptureOptions::default(), sink).expect("start"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
