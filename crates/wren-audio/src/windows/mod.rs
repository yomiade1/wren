//! Windows implementations: WASAPI capture and playback, Media Foundation decoding.
//!
//! Every COM object here lives and dies on one thread that initialised COM for itself
//! (multithreaded apartment), so nothing COM crosses threads.

pub mod capture;
pub mod devices;
pub mod media_foundation;
pub mod render;

pub use capture::WasapiMicrophone;
pub use render::play_cue;

use windows::core::HRESULT;
use windows::Win32::Foundation::{CloseHandle, HANDLE, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// COM for the current thread, released on drop if this guard initialised it.
pub(crate) struct ComGuard {
    owned: bool,
}

impl ComGuard {
    pub(crate) fn init() -> Result<Self, HRESULT> {
        // SAFETY: no reserved pointer; balanced by CoUninitialize in Drop when it succeeded.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self { owned: true })
        } else if hr == RPC_E_CHANGED_MODE {
            // The thread already has COM (single-threaded apartment, e.g. the UI thread).
            // The objects we create are free-threaded, so carry on without owning it.
            Ok(Self { owned: false })
        } else {
            Err(hr)
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: matches the successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// A kernel handle closed on drop.
pub(crate) struct OwnedHandle(pub(crate) HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle was created by us and is closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// `0x8889000A`-style text for logs.
pub(crate) fn hr_text(hr: HRESULT) -> String {
    format!("0x{:08X}", hr.0 as u32)
}
