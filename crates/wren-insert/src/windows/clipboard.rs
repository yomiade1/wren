//! The clipboard: saving what is there, putting dictated text there (excluded from clipboard
//! history and cloud sync), and putting the saved content back.
//!
//! The legacy app copied every format and gave up the whole insertion if any one could not
//! be read (finding R5). Here unreadable formats, and formats that are handles to GDI objects
//! rather than memory, are skipped; the rest is restored. A clipboard larger than
//! [`MAX_SNAPSHOT_BYTES`] is not saved (the dictated text then stays on the clipboard).

use std::time::Duration;

use windows::core::HSTRING;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{CopyEnhMetaFileW, DeleteEnhMetaFile, HENHMETAFILE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{CF_ENHMETAFILE, CF_UNICODETEXT};
use wren_core::WrenError;

/// Clipboards bigger than this are not saved for restoring.
pub(crate) const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;
const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY: Duration = Duration::from_millis(50);

/// Formats whose data is a GDI handle or owner-drawn, which cannot be copied as memory.
fn is_handle_format(format: u32) -> bool {
    matches!(
        format,
        2 /* CF_BITMAP */ | 3 /* CF_METAFILEPICT */ | 9 /* CF_PALETTE */
        | 0x80 /* CF_OWNERDISPLAY */ | 0x82 /* CF_DSPBITMAP */ | 0x83 /* CF_DSPMETAFILEPICT */
    ) || (0x200..=0x3FF).contains(&format) // CF_PRIVATEFIRST..CF_GDIOBJLAST
}

fn is_enhanced_metafile(format: u32) -> bool {
    format == u32::from(CF_ENHMETAFILE.0) || format == 0x8E // CF_DSPENHMETAFILE
}

enum Data {
    Bytes(Vec<u8>),
    Metafile(HENHMETAFILE),
}

/// What was on the clipboard.
pub(crate) struct Saved {
    items: Vec<(u32, Data)>,
    /// Formats that could not be saved, for the log.
    pub(crate) skipped: usize,
}

// SAFETY: the saved data is plain memory plus enhanced-metafile handles, which are
// process-wide GDI handles usable from any thread.
unsafe impl Send for Saved {}

impl Drop for Saved {
    fn drop(&mut self) {
        for (_, data) in self.items.drain(..) {
            if let Data::Metafile(handle) = data {
                // SAFETY: a copy we own that was never handed to the clipboard.
                let _ = unsafe { DeleteEnhMetaFile(Some(handle)) };
            }
        }
    }
}

/// The clipboard, open. Closed on drop.
pub(crate) struct Open(());

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: we opened it.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Opens the clipboard for `owner`, retrying while another app holds it.
pub(crate) fn open(owner: HWND, mut sleep: impl FnMut(Duration)) -> Result<Open, WrenError> {
    for attempt in 0..OPEN_ATTEMPTS {
        // SAFETY: plain call; `owner` is our own window.
        if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
            return Ok(Open(()));
        }
        if attempt + 1 < OPEN_ATTEMPTS {
            sleep(OPEN_RETRY);
        }
    }
    Err(WrenError::ClipboardBusy)
}

/// Saves the clipboard's contents. `None` when it is too large to keep.
pub(crate) fn save(_open: &Open) -> Option<Saved> {
    let mut saved = Saved {
        items: Vec::new(),
        skipped: 0,
    };
    let mut total = 0usize;
    let mut format = 0u32;
    loop {
        // SAFETY: the clipboard is open (`_open`).
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            break;
        }
        if is_handle_format(format) {
            saved.skipped += 1;
            continue;
        }
        // SAFETY: as above. The returned handle belongs to the clipboard; we only read it.
        let Ok(handle) = (unsafe { GetClipboardData(format) }) else {
            saved.skipped += 1;
            continue;
        };
        if handle.is_invalid() {
            saved.skipped += 1;
            continue;
        }
        if is_enhanced_metafile(format) {
            // SAFETY: the handle is an HENHMETAFILE for these formats; the copy is ours.
            let copy = unsafe { CopyEnhMetaFileW(HENHMETAFILE(handle.0), None) };
            if copy.is_invalid() {
                saved.skipped += 1;
            } else {
                saved.items.push((format, Data::Metafile(copy)));
            }
            continue;
        }
        // SAFETY: every other non-GDI format is global memory; it is locked for the copy only.
        let bytes = unsafe {
            let memory = HGLOBAL(handle.0);
            let size = GlobalSize(memory);
            // Checked before copying, so a huge clipboard is never copied just to be dropped.
            if total.saturating_add(size) > MAX_SNAPSHOT_BYTES {
                tracing::info!("clipboard too large to save; it will not be restored");
                return None;
            }
            let ptr = GlobalLock(memory);
            if ptr.is_null() {
                None
            } else {
                let copy = std::slice::from_raw_parts(ptr as *const u8, size).to_vec();
                let _ = GlobalUnlock(memory);
                Some(copy)
            }
        };
        match bytes {
            Some(bytes) => {
                total += bytes.len();
                if total > MAX_SNAPSHOT_BYTES {
                    tracing::info!("clipboard too large to save; it will not be restored");
                    return None;
                }
                saved.items.push((format, Data::Bytes(bytes)));
            }
            None => saved.skipped += 1,
        }
    }
    Some(saved)
}

fn global_copy(bytes: &[u8]) -> Option<HGLOBAL> {
    // SAFETY: a fresh allocation, written within its size and unlocked before use.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).ok()?;
        let ptr = GlobalLock(memory);
        if ptr.is_null() {
            let _ = GlobalFree(Some(memory));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
        let _ = GlobalUnlock(memory);
        Some(memory)
    }
}

/// Hands memory to the clipboard; frees it if the clipboard refuses it.
fn set_bytes(format: u32, bytes: &[u8]) -> bool {
    let Some(memory) = global_copy(bytes) else {
        return false;
    };
    // SAFETY: the clipboard is open and emptied by the caller. On success the system owns the
    // memory; on failure we still do and free it.
    unsafe {
        if SetClipboardData(format, Some(HANDLE(memory.0))).is_ok() {
            true
        } else {
            let _ = GlobalFree(Some(memory));
            false
        }
    }
}

fn register(name: &str) -> u32 {
    // SAFETY: plain call with a valid string.
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

/// Marks the clipboard content so Windows clipboard history and cloud clipboard skip it
/// (section 4 of the plan).
fn exclude_from_history(skip: &[u32]) {
    for (name, value) in [
        ("ExcludeClipboardContentFromMonitorProcessing", 1u32),
        ("CanIncludeInClipboardHistory", 0),
        ("CanUploadToCloudClipboard", 0),
    ] {
        let format = register(name);
        if format != 0 && !skip.contains(&format) {
            set_bytes(format, &value.to_le_bytes());
        }
    }
}

/// Replaces the clipboard with `text`. The window the clipboard was opened for becomes its
/// owner. Read [`sequence`] only after the clipboard is closed again.
pub(crate) fn put_text(_open: &Open, text: &str) -> Result<(), WrenError> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    // SAFETY: the clipboard is open; `wide` is viewed as bytes for the copy.
    let bytes = unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard() }.map_err(|_| WrenError::ClipboardBusy)?;
    if !set_bytes(u32::from(CF_UNICODETEXT.0), bytes) {
        return Err(WrenError::ClipboardBusy);
    }
    exclude_from_history(&[]);
    Ok(())
}

/// The clipboard's change counter. Windows raises it again when a changed clipboard is
/// closed (it adds the formats it derives itself), so the number that identifies "what we
/// put there" is the one read after closing. Reading it while the clipboard was still open
/// meant the previous clipboard was never put back (found by the M8 Notepad run).
pub(crate) fn sequence() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetClipboardSequenceNumber() }
}

/// The clipboard still holds what `owner` put there: nothing has changed it since
/// `sequence` was read, and `owner` is still its owner (another app taking the clipboard
/// between our closing it and reading the counter changes the owner).
pub(crate) fn still_ours(owner: HWND, sequence: u32) -> bool {
    // SAFETY: no arguments.
    let current = unsafe { GetClipboardOwner() };
    self::sequence() == sequence && current.is_ok_and(|current| current == owner)
}

/// Puts saved content back (an empty clipboard if nothing was saved).
pub(crate) fn restore(_open: &Open, mut saved: Saved) {
    // SAFETY: the clipboard is open.
    if unsafe { EmptyClipboard() }.is_err() {
        return;
    }
    let mut restored = Vec::with_capacity(saved.items.len());
    for (format, data) in saved.items.drain(..) {
        match data {
            Data::Bytes(bytes) => {
                if set_bytes(format, &bytes) {
                    restored.push(format);
                }
            }
            Data::Metafile(handle) => {
                // SAFETY: on success the clipboard owns the metafile; otherwise we delete it.
                unsafe {
                    if SetClipboardData(format, Some(HANDLE(handle.0))).is_ok() {
                        restored.push(format);
                    } else {
                        let _ = DeleteEnhMetaFile(Some(handle));
                    }
                }
            }
        }
    }
    if !restored.is_empty() {
        // The person's own content is already in their clipboard history; do not add it twice.
        exclude_from_history(&restored);
    }
}
