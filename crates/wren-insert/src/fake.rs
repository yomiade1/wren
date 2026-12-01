//! Fakes for tests on any platform: a [`Backend`] that records what it was asked to do, and an
//! [`Inserter`] built on it for `wren-session`.

use std::sync::Mutex;
use std::time::Duration;

use wren_core::{CancelToken, WrenError};

use crate::correction::Correction;
use crate::deliver::{deliver, Backend, Delivery, InsertOptions, NotInserted};
use crate::target::Target;
use crate::Inserter;

/// Records every primitive call as a line in [`FakeBackend::log`].
#[derive(Debug, Default)]
pub struct FakeBackend {
    /// What [`Backend::current`] returns.
    pub now: Target,
    /// After this many calls to `current`, focus moves to the given target.
    pub settle_after: Option<(usize, Target)>,
    pub clipboard_busy: bool,
    pub typing_fails: bool,
    /// Typing stops part-way because another window came to the front.
    pub typing_interrupted: bool,
    pub paste_fails: bool,
    pub log: Vec<String>,
    pub slept: Duration,
    /// How long had been slept in total when the paste keystroke was sent.
    pub slept_at_paste: Option<Duration>,
    pub clipboard: Option<String>,
    current_calls: usize,
}

impl FakeBackend {
    pub fn at(now: Target) -> Self {
        Self {
            now,
            ..Self::default()
        }
    }
}

impl Backend for FakeBackend {
    fn current(&mut self) -> Target {
        self.current_calls += 1;
        if let Some((after, target)) = &self.settle_after {
            if self.current_calls > *after {
                self.now = target.clone();
            }
        }
        self.now.clone()
    }

    fn release_modifiers(&mut self, _limit: Duration) {
        self.log.push("release_modifiers".into());
    }

    fn sleep(&mut self, duration: Duration) {
        self.slept += duration;
    }

    fn set_clipboard(&mut self, text: &str, keep_previous: bool) -> Result<(), WrenError> {
        if self.clipboard_busy {
            self.log.push("set_clipboard busy".into());
            return Err(WrenError::ClipboardBusy);
        }
        self.log.push(if keep_previous {
            format!("set_clipboard {text} keep")
        } else {
            format!("set_clipboard {text}")
        });
        self.clipboard = Some(text.to_owned());
        Ok(())
    }

    fn paste(&mut self, shift: bool) -> Result<(), WrenError> {
        if self.paste_fails {
            return Err(WrenError::InputRejected {
                reason: "fake".into(),
            });
        }
        self.slept_at_paste = Some(self.slept);
        self.log.push(if shift {
            "paste ctrl+shift+v".into()
        } else {
            "paste ctrl+v".into()
        });
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<(), WrenError> {
        if self.typing_fails {
            return Err(WrenError::InputRejected {
                reason: "fake".into(),
            });
        }
        if self.typing_interrupted {
            return Err(WrenError::TargetChanged);
        }
        self.log.push(format!("type {text}"));
        Ok(())
    }

    fn restore_clipboard_later(&mut self) {
        self.log.push("restore_later".into());
    }
}

/// What a [`FakeInserter`] knows and has done.
#[derive(Debug, Default)]
pub struct FakeDesktop {
    /// The window and field that has focus.
    pub focused: Target,
    /// Where focus goes on [`Inserter::activate_last_app`]. `None` fails with `NoTarget`.
    pub last_app: Option<Target>,
    pub clipboard_busy: bool,
    pub typing_fails: bool,
    pub paste_fails: bool,
    /// Every call, in order: `capture`, `activate`, then the backend's lines for each insert.
    pub log: Vec<String>,
    /// Texts inserted (or copied) and how.
    pub delivered: Vec<(String, Delivery)>,
    pub clipboard: Option<String>,
    /// What `watch_corrections` reports, if anything.
    pub correction: Option<Correction>,
    pub watched: Vec<String>,
}

/// An [`Inserter`] over a pretend desktop, running the real [`deliver`] procedure.
#[derive(Debug, Default)]
pub struct FakeInserter {
    desktop: Mutex<FakeDesktop>,
}

impl FakeInserter {
    pub fn new(focused: Target) -> Self {
        Self {
            desktop: Mutex::new(FakeDesktop {
                focused,
                ..FakeDesktop::default()
            }),
        }
    }

    /// Reads or changes the pretend desktop.
    pub fn with<R>(&self, f: impl FnOnce(&mut FakeDesktop) -> R) -> R {
        match self.desktop.lock() {
            Ok(mut desktop) => f(&mut desktop),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }
}

impl Inserter for FakeInserter {
    fn capture(&self, read_context: bool) -> Target {
        self.with(|d| {
            d.log.push("capture".into());
            let mut target = d.focused.clone();
            if !read_context || target.is_password() {
                target.title = None;
                target.selected_text = None;
                target.preceding_text = None;
                target.workspace_files.clear();
            }
            target
        })
    }

    fn activate_last_app(&self) -> Result<(), WrenError> {
        self.with(|d| {
            d.log.push("activate".into());
            match d.last_app.clone() {
                Some(app) => {
                    d.focused = app;
                    Ok(())
                }
                None => Err(WrenError::NoTarget),
            }
        })
    }

    fn insert(
        &self,
        target: &Target,
        text: &str,
        options: InsertOptions,
    ) -> Result<Delivery, NotInserted> {
        self.with(|d| {
            let mut backend = FakeBackend {
                now: d.focused.clone(),
                clipboard_busy: d.clipboard_busy,
                typing_fails: d.typing_fails,
                paste_fails: d.paste_fails,
                clipboard: d.clipboard.clone(),
                ..FakeBackend::default()
            };
            let result = deliver(&mut backend, target, text, options);
            d.log.append(&mut backend.log);
            d.clipboard = backend.clipboard;
            if let Ok(how) = &result {
                d.delivered.push((text.to_owned(), *how));
            }
            result
        })
    }

    fn watch_corrections(
        &self,
        _target: &Target,
        pasted: &str,
        cancel: CancelToken,
        found: Box<dyn FnOnce(Correction) + Send>,
    ) {
        let correction = self.with(|d| {
            d.watched.push(pasted.to_owned());
            d.correction.clone()
        });
        if let Some(correction) = correction {
            if !cancel.is_cancelled() {
                found(correction);
            }
        }
    }
}
