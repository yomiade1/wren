//! The dictation key: a low-level keyboard hook on its own thread.
//!
//! Platform-neutral (built and tested on Linux): [`filter`], which decides for every key
//! whether it is passed on, swallowed or replayed, and what the dictation session is told.
//!
//! Windows only ([`windows`]): the hook thread, its install check and the watchdog that puts
//! the hook back when Windows removes it (finding R1).

pub mod filter;
#[cfg(windows)]
pub mod windows;

pub use filter::{
    Decision, Filter, HookShared, KeyEvent, RawKey, Synthetic, CHORD_WINDOW, PROBE_TAG,
    WREN_INPUT_TAG,
};
