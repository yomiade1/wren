//! A stand-in session for the indicator's debug menu (`wren --debug-indicator`): shows any
//! state on request and answers the indicator's buttons the way the real session would, so
//! every state, every button and the review focus hand-off can be tried without speaking.
//!
//! The words are clearly sample text, and the app is named "Wren preview" so the preview never
//! claims a real app.

use wren_core::ShortcutKey;
use wren_insert::Delivery;
use wren_session::{Command, Failure, Problem, ShortcutHealth, State, Status};

/// The app name the preview uses.
pub const APP: &str = "Wren preview";

/// The states the debug menu offers: (id, label). The nine prototype states first.
pub const STATES: [(&str, &str); 12] = [
    ("idle", "Idle"),
    ("listening", "Listening"),
    ("locked", "Locked"),
    ("transcribing", "Transcribing"),
    ("review", "Review"),
    ("inserted", "Inserted"),
    ("nothing_heard", "Nothing heard"),
    ("cant_paste", "Can’t paste"),
    ("no_microphone", "No microphone"),
    ("inserting", "Inserting"),
    ("copied", "Copied only"),
    ("recognition_failed", "Couldn’t transcribe"),
];

/// Sample dictation used by the preview.
pub const SAMPLE: &str =
    "This is sample text from the indicator preview. Edit it, then insert or copy it.";

/// Live caption after `step` words of the sample.
pub fn sample_caption(step: usize) -> String {
    let words: Vec<&str> = SAMPLE.split_whitespace().collect();
    words[..step.min(words.len())].join(" ").to_lowercase()
}

pub struct Preview {
    key: ShortcutKey,
    state: State,
}

impl Preview {
    pub fn new(key: ShortcutKey) -> Self {
        Self {
            key,
            state: State::Idle,
        }
    }

    pub fn status(&self) -> Status {
        Status {
            state: self.state.clone(),
            paused: false,
            key: self.key,
            shortcut: ShortcutHealth::Working,
        }
    }

    /// Jumps to a state from [`STATES`]. `None` for an unknown id.
    pub fn show(&mut self, id: &str) -> Option<Status> {
        let problem = |message: &str, next_step: &'static str| Problem {
            code: "preview",
            message: message.into(),
            next_step,
        };
        self.state = match id {
            "idle" => State::Idle,
            "listening" => State::Listening { locked: false },
            "locked" => State::Listening { locked: true },
            "transcribing" => State::Transcribing,
            "inserting" => State::Inserting,
            "review" => State::Review {
                text: SAMPLE.into(),
                app: APP.into(),
            },
            "inserted" => inserted(Delivery::Pasted, SAMPLE),
            "copied" => inserted(Delivery::Copied, SAMPLE),
            "nothing_heard" => State::Failed(Failure::NothingHeard),
            "cant_paste" => State::Failed(Failure::NotInserted {
                problem: problem(
                    "The cursor moved to a different field (sample)",
                    "Click where the text should go, then try again.",
                ),
                text: SAMPLE.into(),
                app: APP.into(),
                on_clipboard: true,
                saved: true,
            }),
            "no_microphone" => State::Failed(Failure::Microphone(problem(
                "The microphone was disconnected (sample)",
                "Reconnect it, or choose another microphone in Wren's settings.",
            ))),
            "recognition_failed" => State::Failed(Failure::Recognition(problem(
                "The speech engine stopped unexpectedly (sample)",
                "Try again. If it keeps happening, restart Wren.",
            ))),
            _ => return None,
        };
        Some(self.status())
    }

    /// What the real session would do with the indicator's command. `None` if nothing changes.
    pub fn command(&mut self, command: Command) -> Option<Status> {
        let next = match (&self.state, command) {
            (_, Command::Cancel) => State::Idle,
            (State::Inserted { .. } | State::Failed(_), Command::Dismiss) => State::Idle,
            (State::Listening { .. }, Command::Stop) => State::Transcribing,
            (State::Review { .. }, Command::ApproveReview(text)) => {
                inserted(Delivery::Pasted, &text)
            }
            (State::Review { .. }, Command::CopyReview(text)) => inserted(Delivery::Copied, &text),
            (State::Failed(Failure::NotInserted { text, .. }), Command::RetryInsert) => {
                inserted(Delivery::Pasted, &text.clone())
            }
            _ => return None,
        };
        self.state = next;
        Some(self.status())
    }
}

fn inserted(delivery: Delivery, text: &str) -> State {
    State::Inserted {
        delivery,
        app: APP.into(),
        words: text.split_whitespace().count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{view, Kind};

    #[test]
    fn every_listed_state_exists_and_the_nine_come_first() {
        let mut p = Preview::new(ShortcutKey::RightCtrl);
        let kinds: Vec<Option<Kind>> = STATES
            .iter()
            .map(|(id, _)| {
                let status = p.show(id).unwrap_or_else(|| panic!("{id} is a state"));
                view(&status).map(|v| v.kind)
            })
            .collect();
        assert_eq!(
            &kinds[..9],
            [
                None,
                Some(Kind::Listening),
                Some(Kind::Locked),
                Some(Kind::Transcribing),
                Some(Kind::Review),
                Some(Kind::Inserted),
                Some(Kind::NothingHeard),
                Some(Kind::CantPaste),
                Some(Kind::NoMicrophone),
            ]
        );
        assert!(p.show("nope").is_none());
    }

    #[test]
    fn review_approve_counts_the_edited_words() {
        let mut p = Preview::new(ShortcutKey::RightCtrl);
        p.show("review");
        let status = p.command(Command::ApproveReview("two words".into()));
        assert!(matches!(
            status.map(|s| s.state),
            Some(State::Inserted {
                delivery: Delivery::Pasted,
                words: 2,
                ..
            })
        ));
    }

    #[test]
    fn dismiss_only_clears_results() {
        let mut p = Preview::new(ShortcutKey::RightCtrl);
        p.show("listening");
        assert!(p.command(Command::Dismiss).is_none());
        assert!(p.command(Command::Stop).is_some());
        p.show("nothing_heard");
        assert_eq!(
            p.command(Command::Dismiss).map(|s| s.state),
            Some(State::Idle)
        );
    }

    #[test]
    fn caption_grows_word_by_word() {
        assert_eq!(sample_caption(0), "");
        assert_eq!(sample_caption(2), "this is");
        assert_eq!(sample_caption(1000), SAMPLE.to_lowercase());
    }
}
