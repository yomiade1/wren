//! The recording indicator, apart from the window itself.
//!
//! - [`view`]: what each session state looks like (title, detail, buttons, screen-reader
//!   sentence), straight from [`wren_session::Status`].
//! - [`controller`]: when the indicator shows, updates, takes and returns focus, and hides.
//! - [`place`]: where it goes on the focused window's monitor.
//! - [`preview`]: a stand-in session for the debug menu, so every state can be shown and
//!   clicked through without speaking.
//! - `windows` (Windows only): the monitor under the focused window, and moving focus to the
//!   indicator and back.
//!
//! The window is a Tauri webview built by `wren-app` (see `docs/rewrite/decisions/indicator.md`);
//! everything here is platform-neutral except `windows`, so it is tested on Linux too.

pub mod controller;
pub mod place;
pub mod preview;
pub mod view;
#[cfg(windows)]
pub mod windows;

pub use controller::{Controller, Effect, Event};
pub use place::{layout, place, Area, Layout, Placement};
pub use view::{view, Action, Button, Kind, View};
