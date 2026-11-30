//! Getting dictated text into the app the person is typing in.
//!
//! Platform-neutral (built and tested on Linux): the [`Target`] captured when dictation
//! starts and the check that it still has focus ([`target::verify`]); the insertion procedure
//! with a defined outcome for every failure ([`deliver`]); spotting a word the person fixed
//! afterwards ([`correction`]); and fakes ([`fake`]).
//!
//! Windows only ([`windows`]): capture through UI Automation, the elevation check, the
//! clipboard (snapshot, exclusion from clipboard history, restore), `SendInput` paste and
//! typing, the tracker of the last app that was not Wren, and the correction observer.

pub mod correction;
pub mod deliver;
pub mod fake;
pub mod target;
#[cfg(windows)]
pub mod windows;

use wren_core::{CancelToken, WrenError};

pub use correction::Correction;
pub use deliver::{Delivery, InsertOptions, NotInserted};
pub use target::{Access, Focus, Target};

/// Everything the dictation session needs from the desktop.
pub trait Inserter: Send + Sync {
    /// The window and field with keyboard focus now. With `read_context`, also the window
    /// title, selected text and text before the cursor (never from a password field).
    fn capture(&self, read_context: bool) -> Target;

    /// Gives focus back to the last app that was not Wren, so text chosen in Wren's own
    /// windows (history, the tray flyout) goes there and not into Wren (finding R7).
    fn activate_last_app(&self) -> Result<(), WrenError>;

    /// Inserts `text` into `target`; see [`deliver::deliver`] for the steps and outcomes.
    fn insert(
        &self,
        target: &Target,
        text: &str,
        options: InsertOptions,
    ) -> Result<Delivery, NotInserted>;

    /// Watches the field for a short while for a hand correction of the `pasted` text and
    /// calls `found` at most once. Returns at once; stops early when `cancel` is set.
    fn watch_corrections(
        &self,
        target: &Target,
        pasted: &str,
        cancel: CancelToken,
        found: Box<dyn FnOnce(Correction) + Send>,
    );
}
