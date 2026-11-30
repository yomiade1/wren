//! The dictation session: the only place that sequences the key, the microphone, the speech
//! engine, the formatter and insertion.
//!
//! - [`machine`]: the state machine, pure and platform-neutral, tested transition by
//!   transition with explicit times.
//! - [`driver`]: runs the machine on its own thread and carries out its effects through the
//!   [`wren_audio::Microphone`], [`wren_speech::SharedEngine`], [`wren_insert::Inserter`] and
//!   [`wren_store::Store`] it is given, so tests run it with fakes.

pub mod driver;
pub mod machine;

pub use driver::{CuePlayer, Observer, Services, Session, SessionHandle, Silent, Update};
pub use machine::{
    Command, Failure, Heard, Machine, Problem, ShortcutHealth, State, Status, DOUBLE_TAP,
    NO_SPEECH_STOP, TAP, VOICE_LEVEL,
};
