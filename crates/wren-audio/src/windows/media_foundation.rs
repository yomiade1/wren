//! MP3, M4A and MP4 audio (and compressed WAV) through the Media Foundation source reader.
//!
//! Decoding runs on its own thread, which owns every COM object, and hands 16 kHz mono
//! pieces to the [`AudioSource`] through a small bounded channel. Dropping the source stops
//! the thread at its next piece.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::{
    IMFSourceReader, MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFMediaType_Audio, MFShutdown, MFStartup, MFSTARTUP_LITE, MF_E_UNSUPPORTED_BYTESTREAM_TYPE,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_PD_DURATION, MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToUInt64};

use wren_core::WrenError;

use super::{hr_text, ComGuard};
use crate::resample::Converter;
use crate::source::AudioSource;
use crate::SAMPLE_RATE;

/// Decoded pieces buffered ahead of the reader.
const AHEAD: usize = 8;

enum Message {
    Ready(Option<Duration>),
    Audio(Vec<f32>),
    Failed(WrenError),
    End,
}

/// Opens `path` with Media Foundation.
pub fn open(path: &Path) -> Result<Box<dyn AudioSource>, WrenError> {
    let (tx, rx) = mpsc::sync_channel(AHEAD);
    let thread_path = path.to_owned();
    std::thread::Builder::new()
        .name("wren-decode".into())
        .spawn(move || decode_thread(&thread_path, &tx))
        .map_err(|e| WrenError::AudioUnreadable {
            path: path.to_owned(),
            reason: format!("decoder thread: {e}"),
        })?;
    match rx.recv() {
        Ok(Message::Ready(duration)) => Ok(Box::new(MediaFoundationSource {
            rx,
            duration,
            done: false,
            path: path.to_owned(),
        })),
        Ok(Message::Failed(e)) => Err(e),
        Ok(_) | Err(_) => Err(WrenError::AudioUnreadable {
            path: path.to_owned(),
            reason: "decoder ended before it started".into(),
        }),
    }
}

struct MediaFoundationSource {
    rx: mpsc::Receiver<Message>,
    duration: Option<Duration>,
    done: bool,
    path: PathBuf,
}

impl AudioSource for MediaFoundationSource {
    fn duration(&self) -> Option<Duration> {
        self.duration
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<usize, WrenError> {
        if self.done {
            return Ok(0);
        }
        match self.rx.recv() {
            Ok(Message::Audio(audio)) => {
                out.extend_from_slice(&audio);
                Ok(audio.len())
            }
            Ok(Message::End) => {
                self.done = true;
                Ok(0)
            }
            Ok(Message::Failed(e)) => {
                self.done = true;
                Err(e)
            }
            Ok(Message::Ready(_)) | Err(_) => {
                self.done = true;
                Err(WrenError::AudioUnreadable {
                    path: self.path.clone(),
                    reason: "decoder stopped".into(),
                })
            }
        }
    }
}

/// Media Foundation for the current thread, shut down on drop.
struct MfGuard;

impl MfGuard {
    fn start() -> windows::core::Result<Self> {
        // SAFETY: balanced by MFShutdown in Drop.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }?;
        Ok(Self)
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        // SAFETY: matches the successful MFStartup.
        let _ = unsafe { MFShutdown() };
    }
}

fn decode_thread(path: &Path, tx: &mpsc::SyncSender<Message>) {
    let unreadable = |reason: String| WrenError::AudioUnreadable {
        path: path.to_owned(),
        reason,
    };
    let Ok(_com) = ComGuard::init() else {
        let _ = tx.send(Message::Failed(unreadable("COM".into())));
        return;
    };
    let _mf = match MfGuard::start() {
        Ok(mf) => mf,
        Err(e) => {
            let _ = tx.send(Message::Failed(unreadable(format!(
                "Media Foundation {}",
                hr_text(e.code())
            ))));
            return;
        }
    };
    if let Err(e) = decode(path, tx) {
        let _ = tx.send(Message::Failed(e));
    }
}

const FIRST_AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// Asks the reader for float PCM and returns (rate, channels) of what it will deliver.
fn configure(reader: &IMFSourceReader) -> windows::core::Result<(u32, u16)> {
    // SAFETY: COM calls on live interfaces on this thread.
    unsafe {
        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
        reader.SetCurrentMediaType(FIRST_AUDIO, None, &wanted)?;
        current_format(reader)
    }
}

fn current_format(reader: &IMFSourceReader) -> windows::core::Result<(u32, u16)> {
    // SAFETY: COM calls on live interfaces on this thread.
    unsafe {
        let actual = reader.GetCurrentMediaType(FIRST_AUDIO)?;
        let rate = actual.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
        let channels = actual.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
        Ok((rate, u16::try_from(channels).unwrap_or(0)))
    }
}

fn decode(path: &Path, tx: &mpsc::SyncSender<Message>) -> Result<(), WrenError> {
    let unreadable = |reason: String| WrenError::AudioUnreadable {
        path: path.to_owned(),
        reason,
    };
    // SAFETY: COM call with a wide string that outlives it.
    let reader = unsafe { MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None) }
        .map_err(|e| {
            if e.code() == MF_E_UNSUPPORTED_BYTESTREAM_TYPE {
                WrenError::AudioFormatUnsupported {
                    path: path.to_owned(),
                }
            } else {
                unreadable(format!("open {}", hr_text(e.code())))
            }
        })?;
    // SAFETY: COM calls on a live interface.
    unsafe {
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .map_err(|e| unreadable(format!("streams {}", hr_text(e.code()))))?;
        reader
            .SetStreamSelection(FIRST_AUDIO, true)
            .map_err(|_| unreadable("the file has no audio track".into()))?;
    }
    let (rate, channels) =
        configure(&reader).map_err(|e| unreadable(format!("format {}", hr_text(e.code()))))?;
    if rate == 0 || channels == 0 {
        return Err(unreadable("impossible audio format".into()));
    }
    // SAFETY: COM call on a live interface; the PROPVARIANT is cleared after use.
    let duration = unsafe {
        reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|mut value| {
                let hns = PropVariantToUInt64(&value).ok();
                let _ = PropVariantClear(&mut value);
                hns
            })
            .map(|hns| Duration::from_nanos(hns.saturating_mul(100)))
    };
    if tx.send(Message::Ready(duration)).is_err() {
        return Ok(());
    }

    let mut converter = Converter::new(rate, channels, SAMPLE_RATE);
    loop {
        let mut flags = 0u32;
        let mut sample = None;
        // SAFETY: COM call on a live interface with valid out pointers.
        unsafe {
            reader.ReadSample(
                FIRST_AUDIO,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )
        }
        .map_err(|e| unreadable(format!("read {}", hr_text(e.code()))))?;
        if flags & (MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
            let mut tail = Vec::new();
            converter.finish(&mut tail);
            if !tail.is_empty() && tx.send(Message::Audio(tail)).is_err() {
                return Ok(());
            }
            let (rate, channels) = current_format(&reader)
                .map_err(|e| unreadable(format!("format {}", hr_text(e.code()))))?;
            converter = Converter::new(rate, channels.max(1), SAMPLE_RATE);
        }
        if let Some(sample) = sample {
            let mut out = Vec::new();
            // SAFETY: the locked buffer holds `len` bytes of f32 frames until Unlock.
            unsafe {
                let buffer = sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| unreadable(format!("buffer {}", hr_text(e.code()))))?;
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut len = 0u32;
                buffer
                    .Lock(&mut data, None, Some(&mut len))
                    .map_err(|e| unreadable(format!("lock {}", hr_text(e.code()))))?;
                if !data.is_null() && len >= 4 {
                    let frames = std::slice::from_raw_parts(data as *const f32, len as usize / 4);
                    let clean: Vec<f32> = frames
                        .iter()
                        .map(|s| {
                            if s.is_finite() {
                                s.clamp(-1.0, 1.0)
                            } else {
                                0.0
                            }
                        })
                        .collect();
                    converter.process(&clean, &mut out);
                }
                let _ = buffer.Unlock();
            }
            if !out.is_empty() && tx.send(Message::Audio(out)).is_err() {
                return Ok(()); // the reader was dropped: cancelled
            }
        }
        if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            let mut tail = Vec::new();
            converter.finish(&mut tail);
            if !tail.is_empty() {
                let _ = tx.send(Message::Audio(tail));
            }
            let _ = tx.send(Message::End);
            return Ok(());
        }
    }
}
