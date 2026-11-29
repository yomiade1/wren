//! WASAPI microphone capture on a dedicated thread (findings R12, R13).
//!
//! - Shared mode, event driven. Windows converts whatever the device delivers to 16 kHz
//!   mono float (`AUTOCONVERTPCM` with its default-quality resampler), so no conversion runs
//!   here.
//! - The thread only copies packets into memory and posts events; nothing re-enters WASAPI
//!   from a callback (the legacy waveIn code re-queued buffers inside its callback).
//! - Device loss (`AUDCLNT_E_DEVICE_INVALIDATED`, or no packets for [`STALL`]) never leaves
//!   capture stuck: when following the Windows default, capture reopens the new default
//!   device and carries on; otherwise it ends with [`CaptureEnd::DeviceLost`] and keeps
//!   the audio recorded so far.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::HRESULT;
use windows::Win32::Foundation::{E_ACCESSDENIED, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_DEVICE_IN_USE, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use wren_core::WrenError;

use super::devices::{device_id, device_name, enumerator, list, resolve};
use super::{hr_text, ComGuard, OwnedHandle};
use crate::capture::{
    Accumulator, CaptureEnd, CaptureEvent, CaptureOptions, Captured, DeviceInfo, EventSink,
    Microphone, MicrophoneChoice, Recording,
};
use crate::SAMPLE_RATE;

/// No packets for this long while running means the device has gone, even if Windows has
/// not said so (some USB and Bluetooth devices just stop).
const STALL: Duration = Duration::from_secs(2);
/// When following the default device, how long to wait for Windows to pick a new one.
const REOPEN_WINDOW: Duration = Duration::from_secs(3);
/// WASAPI buffer: 200 ms, in 100 ns units.
const BUFFER_HNS: i64 = 2_000_000;
/// Longest wait for the capture thread to report that it started.
const START_TIMEOUT: Duration = Duration::from_secs(5);

/// The real microphone.
#[derive(Debug, Default, Clone, Copy)]
pub struct WasapiMicrophone;

impl Microphone for WasapiMicrophone {
    fn devices(&self) -> Result<Vec<DeviceInfo>, WrenError> {
        list()
    }

    fn start(
        &self,
        options: CaptureOptions,
        events: EventSink,
    ) -> Result<Box<dyn Recording>, WrenError> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(), WrenError>>(1);
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("wren-capture".into())
            .spawn(move || capture_thread(options, events, thread_stop, ready_tx))
            .map_err(|e| WrenError::MicrophoneUnavailable {
                reason: format!("capture thread: {e}"),
            })?;
        let mut recording = WasapiRecording {
            stop,
            thread: Some(thread),
        };
        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(Box::new(recording)),
            Ok(Err(e)) => {
                recording.join();
                Err(e)
            }
            Err(_) => {
                tracing::warn!("capture thread did not start within {START_TIMEOUT:?}");
                // Do not join: the thread may be stuck inside the driver.
                recording.stop.store(true, Ordering::SeqCst);
                recording.thread = None;
                Err(WrenError::MicrophoneUnavailable {
                    reason: "start timed out".into(),
                })
            }
        }
    }
}

struct WasapiRecording {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Option<Captured>>>,
}

impl WasapiRecording {
    fn join(&mut self) -> Option<Captured> {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().and_then(|t| t.join().ok().flatten())
    }
}

impl Recording for WasapiRecording {
    fn stop(mut self: Box<Self>) -> Result<Captured, WrenError> {
        let captured = self
            .join()
            .ok_or_else(|| WrenError::MicrophoneUnavailable {
                reason: "capture thread ended without audio".into(),
            })?;
        if captured.samples.is_empty() {
            match captured.end {
                CaptureEnd::DeviceLost => return Err(WrenError::MicrophoneLost),
                CaptureEnd::Failed => {
                    return Err(WrenError::MicrophoneUnavailable {
                        reason: "capture failed before any audio".into(),
                    })
                }
                CaptureEnd::Stopped | CaptureEnd::TimeLimit => {}
            }
        }
        Ok(captured)
    }

    fn cancel(mut self: Box<Self>) {
        self.join();
    }
}

impl Drop for WasapiRecording {
    fn drop(&mut self) {
        self.join();
    }
}

/// An open, started capture stream.
struct Stream {
    // Field order is drop order: stop using the clients before the device goes.
    capture: IAudioCaptureClient,
    client: IAudioClient,
    _device: IMMDevice,
    event: OwnedHandle,
    name: String,
    id: String,
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: COM call on a live interface; failure (device gone) is harmless here.
        let _ = unsafe { self.client.Stop() };
    }
}

fn open_error(hr: HRESULT, what: &str) -> WrenError {
    if hr == E_ACCESSDENIED {
        WrenError::MicrophoneBlocked
    } else if hr == AUDCLNT_E_DEVICE_IN_USE {
        WrenError::MicrophoneUnavailable {
            reason: "device in use by another app in exclusive mode".into(),
        }
    } else if hr == AUDCLNT_E_DEVICE_INVALIDATED {
        WrenError::MicrophoneLost
    } else {
        WrenError::MicrophoneUnavailable {
            reason: format!("{what}: {}", hr_text(hr)),
        }
    }
}

fn open(enumerator: &IMMDeviceEnumerator, choice: &MicrophoneChoice) -> Result<Stream, WrenError> {
    let device = resolve(enumerator, choice)?;
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: 1,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    // SAFETY: COM calls on live interfaces; `format` outlives Initialize, and the event
    // handle outlives the client (both owned by the returned Stream, client dropped first).
    unsafe {
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| open_error(e.code(), "activate"))?;
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_HNS,
                0,
                &format,
                None,
            )
            .map_err(|e| open_error(e.code(), "initialize"))?;
        let event = OwnedHandle(
            CreateEventW(None, false, false, None).map_err(|e| open_error(e.code(), "event"))?,
        );
        client
            .SetEventHandle(event.0)
            .map_err(|e| open_error(e.code(), "event handle"))?;
        let capture: IAudioCaptureClient = client
            .GetService()
            .map_err(|e| open_error(e.code(), "capture service"))?;
        client.Start().map_err(|e| open_error(e.code(), "start"))?;
        Ok(Stream {
            name: device_name(&device),
            id: device_id(&device),
            capture,
            client,
            _device: device,
            event,
        })
    }
}

enum Pump {
    /// Keep going.
    Running,
    /// Time limit reached.
    Full,
    /// The device is gone.
    Lost,
    /// Another WASAPI failure.
    Failed(HRESULT),
}

/// Moves every waiting packet into the accumulator.
fn pump(stream: &Stream, acc: &mut Accumulator, sink: &mut EventSink, got: &mut bool) -> Pump {
    loop {
        // SAFETY: COM call on a live interface.
        match unsafe { stream.capture.GetNextPacketSize() } {
            Ok(0) => return Pump::Running,
            Ok(_) => {}
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => return Pump::Lost,
            Err(e) => return Pump::Failed(e.code()),
        }
        // SAFETY: COM calls on live interfaces. The buffer returned by GetBuffer is valid for
        // `frames` mono f32 frames until ReleaseBuffer, and is only read in between.
        let mut read = || -> windows::core::Result<bool> {
            unsafe {
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                stream
                    .capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let arrived = Instant::now();
                let full = if frames == 0 {
                    false
                } else if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                    acc.push(&vec![0.0; frames as usize], arrived, sink)
                } else {
                    let samples = std::slice::from_raw_parts(data as *const f32, frames as usize);
                    acc.push(samples, arrived, sink)
                };
                stream.capture.ReleaseBuffer(frames)?;
                if frames > 0 {
                    *got = true;
                }
                Ok(full)
            }
        };
        match read() {
            Ok(true) => return Pump::Full,
            Ok(false) => {}
            Err(e) if e.code() == AUDCLNT_E_DEVICE_INVALIDATED => return Pump::Lost,
            Err(e) => return Pump::Failed(e.code()),
        }
    }
}

fn capture_thread(
    options: CaptureOptions,
    mut sink: EventSink,
    stop: Arc<AtomicBool>,
    ready: mpsc::SyncSender<Result<(), WrenError>>,
) -> Option<Captured> {
    let com = match ComGuard::init() {
        Ok(com) => com,
        Err(hr) => {
            let _ = ready.send(Err(WrenError::MicrophoneUnavailable {
                reason: format!("COM: {}", hr_text(hr)),
            }));
            return None;
        }
    };
    let captured = run(&options, &mut sink, &stop, &ready);
    drop(com);
    captured
}

fn run(
    options: &CaptureOptions,
    sink: &mut EventSink,
    stop: &AtomicBool,
    ready: &mpsc::SyncSender<Result<(), WrenError>>,
) -> Option<Captured> {
    let enumerator = match enumerator() {
        Ok(e) => e,
        Err(e) => {
            let _ = ready.send(Err(e));
            return None;
        }
    };
    let mut stream = match open(&enumerator, &options.microphone) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(code = e.code(), "microphone did not start: {e}");
            let _ = ready.send(Err(e));
            return None;
        }
    };
    tracing::info!("capture started");
    sink(CaptureEvent::Started {
        device: stream.name.clone(),
    });
    let _ = ready.send(Ok(()));

    let follow_default = options.microphone == MicrophoneChoice::SystemDefault;
    let mut acc = Accumulator::new(options);
    let mut last_packet = Instant::now();
    let end = loop {
        if stop.load(Ordering::SeqCst) {
            break CaptureEnd::Stopped;
        }
        // SAFETY: waiting on an event handle owned by `stream`.
        let woke = unsafe { WaitForSingleObject(stream.event.0, 50) };
        if stop.load(Ordering::SeqCst) {
            break CaptureEnd::Stopped;
        }
        let mut got = false;
        let outcome = if woke == WAIT_OBJECT_0 {
            pump(&stream, &mut acc, sink, &mut got)
        } else {
            Pump::Running
        };
        if got {
            last_packet = Instant::now();
        }
        let outcome = match outcome {
            Pump::Running if last_packet.elapsed() > STALL => {
                tracing::warn!("no audio packets for {STALL:?}; treating the device as lost");
                Pump::Lost
            }
            other => other,
        };
        match outcome {
            Pump::Running => {}
            Pump::Full => {
                tracing::info!("capture reached its time limit");
                sink(CaptureEvent::Ended(CaptureEnd::TimeLimit));
                break CaptureEnd::TimeLimit;
            }
            Pump::Failed(hr) => {
                tracing::warn!("capture failed: {}", hr_text(hr));
                sink(CaptureEvent::Ended(CaptureEnd::Failed));
                break CaptureEnd::Failed;
            }
            Pump::Lost => {
                tracing::warn!("microphone lost during recording");
                let old_id = stream.id.clone();
                drop(stream);
                match follow_default
                    .then(|| reopen_default(&enumerator, stop))
                    .flatten()
                {
                    Some(next) => {
                        if next.id != old_id {
                            tracing::info!("capture continued on the new default device");
                        }
                        sink(CaptureEvent::Switched {
                            device: next.name.clone(),
                        });
                        stream = next;
                        last_packet = Instant::now();
                        continue;
                    }
                    None => {
                        if !stop.load(Ordering::SeqCst) {
                            sink(CaptureEvent::Ended(CaptureEnd::DeviceLost));
                        }
                        return Some(acc.finish(CaptureEnd::DeviceLost, String::new()));
                    }
                }
            }
        }
    };
    let name = stream.name.clone();
    drop(stream);
    Some(acc.finish(end, name))
}

/// Waits up to [`REOPEN_WINDOW`] for Windows to offer a working default device.
fn reopen_default(enumerator: &IMMDeviceEnumerator, stop: &AtomicBool) -> Option<Stream> {
    let deadline = Instant::now() + REOPEN_WINDOW;
    while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
        match open(enumerator, &MicrophoneChoice::SystemDefault) {
            Ok(stream) => return Some(stream),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    None
}
