//! What the indicator shows for each session state. Pure: a [`Status`] in, a [`View`] out.
//!
//! The nine states of the prototype (`docs/proposal/wren-ui-prototype.html`, "Recording
//! indicator") map onto [`Kind`]: idle is no view at all; listening, locked, transcribing,
//! review, inserted, nothing heard, can't paste and no microphone each have a kind. Two more
//! states exist in the session and get their own kind: inserting (a moment between review
//! and inserted) and a speech-engine failure.
//!
//! Every word on screen comes from the status: no sample data, no invented app names.

use serde::Serialize;
use wren_core::ShortcutKey;
use wren_insert::Delivery;
use wren_session::{Command, Failure, Problem, State, Status};

/// Auto-hide after a successful insertion (prototype: 2.6 s).
pub const INSERTED_HIDE_MS: u32 = 2600;
/// Auto-hide after copy-only delivery: a little longer, because it asks the person to paste.
pub const COPIED_HIDE_MS: u32 = 4000;
/// Auto-hide after "Didn't catch anything" (prototype: 5.2 s).
pub const NOTHING_HEARD_HIDE_MS: u32 = 5200;

/// Which of the indicator's layouts to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Listening,
    Locked,
    Transcribing,
    Inserting,
    Review,
    Inserted,
    NothingHeard,
    CantPaste,
    NoMicrophone,
    /// The speech engine failed.
    RecognitionFailed,
}

impl Kind {
    /// Microphone open: level meter, timer and live caption apply.
    pub fn is_listening(self) -> bool {
        matches!(self, Self::Listening | Self::Locked)
    }
}

/// Buttons the indicator can show. Each maps to one session [`Command`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Stop listening and discard (Esc while listening or transcribing).
    Cancel,
    /// Finish listening and transcribe.
    Finish,
    /// Review: insert the (edited) text.
    Insert,
    /// Review: copy the (edited) text instead of inserting.
    Copy,
    /// Review: throw the text away.
    Discard,
    /// After "Couldn't paste": paste the kept text where the cursor is now.
    TryAgain,
    /// After "Couldn't paste", when the text is not on the clipboard: put it there.
    CopyKept,
    /// Clear a result or a problem.
    Dismiss,
}

impl Action {
    /// The session command for this button. `text` is the review editor's content, used by
    /// [`Action::Insert`] and [`Action::Copy`] only.
    pub fn command(self, text: Option<String>) -> Command {
        match self {
            Self::Cancel | Self::Discard => Command::Cancel,
            Self::Finish => Command::Stop,
            Self::Insert => Command::ApproveReview(text.unwrap_or_default()),
            Self::Copy => Command::CopyReview(text.unwrap_or_default()),
            Self::TryAgain => Command::RetryInsert,
            Self::CopyKept => Command::CopyKept,
            Self::Dismiss => Command::Dismiss,
        }
    }

    /// Ends the review, so focus must go back to the app first.
    pub fn ends_review(self) -> bool {
        matches!(self, Self::Insert | Self::Copy | Self::Discard)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Button {
    pub action: Action,
    pub label: String,
    /// Key hint shown in the button. Only for keys that really work in that state.
    pub key: Option<String>,
    pub primary: bool,
}

/// Everything the indicator page needs to draw one state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct View {
    pub kind: Kind,
    /// Bold first line.
    pub title: String,
    /// Small text at the end of the first line (word count, target app).
    pub meta: Option<String>,
    /// Explanation and next step, under the title.
    pub detail: Option<String>,
    /// The dictated text: editable in review, shown read-only when it could not be pasted.
    pub text: Option<String>,
    pub buttons: Vec<Button>,
    /// One sentence for screen readers, read when the state changes.
    pub announce: String,
    /// The indicator takes keyboard focus (review only) and gives it back afterwards.
    pub wants_focus: bool,
    /// Hide on its own after this long.
    pub hide_after_ms: Option<u32>,
}

/// The view for a status, or `None` when nothing should be on screen.
pub fn view(status: &Status) -> Option<View> {
    let key = status.key;
    let v = match &status.state {
        State::Idle => return None,
        State::Listening { locked: false } => View {
            kind: Kind::Listening,
            title: "Listening".into(),
            meta: None,
            detail: None,
            text: None,
            buttons: vec![
                button(Action::Cancel, "Cancel", Some("Esc"), false),
                button(Action::Finish, "Release to insert", None, true),
            ],
            announce: "Listening.".into(),
            wants_focus: false,
            hide_after_ms: None,
        },
        State::Listening { locked: true } => View {
            kind: Kind::Locked,
            title: "Listening · locked".into(),
            meta: None,
            detail: None,
            text: None,
            buttons: vec![
                button(Action::Cancel, "Cancel", Some("Esc"), false),
                button(Action::Finish, "Done", Some(short_key(key)), true),
            ],
            announce: format!(
                "Listening, locked. Press {} when you are done.",
                key.label()
            ),
            wants_focus: false,
            hide_after_ms: None,
        },
        State::Transcribing => simple(
            Kind::Transcribing,
            "Transcribing…",
            "Transcribing.",
            vec![button(Action::Cancel, "Cancel", Some("Esc"), false)],
        ),
        State::Inserting => simple(Kind::Inserting, "Inserting…", "Inserting.", vec![]),
        State::Review { text, app } => View {
            kind: Kind::Review,
            title: "Review before inserting".into(),
            meta: non_empty(app).map(|app| format!("into {app}")),
            detail: None,
            text: Some(text.clone()),
            buttons: vec![
                button(Action::Discard, "Discard", Some("Esc"), false),
                button(Action::Copy, "Copy", None, false),
                button(Action::Insert, "Insert", Some("Enter"), true),
            ],
            announce: "Review the text before inserting. Enter inserts, Escape discards.".into(),
            wants_focus: true,
            hide_after_ms: None,
        },
        State::Inserted {
            delivery,
            app,
            words,
        } => inserted(*delivery, app, *words),
        State::Failed(failure) => failed(failure),
    };
    Some(v)
}

fn inserted(delivery: Delivery, app: &str, words: usize) -> View {
    let count = if words == 1 {
        "1 word".to_owned()
    } else {
        format!("{words} words")
    };
    let (title, meta, detail, hide) = match delivery {
        Delivery::Pasted | Delivery::Typed => {
            let title = match non_empty(app) {
                Some(app) => format!("Inserted into {app}"),
                None => "Inserted".to_owned(),
            };
            let meta = if delivery == Delivery::Typed {
                format!("{count} · typed")
            } else {
                count
            };
            let detail = (delivery == Delivery::Typed).then(|| {
                "Another app was using the clipboard, so Wren typed the text instead.".to_owned()
            });
            (title, meta, detail, INSERTED_HIDE_MS)
        }
        Delivery::Copied => (
            "Copied to the clipboard".to_owned(),
            count,
            Some("Paste it with Ctrl+V where you want it.".to_owned()),
            COPIED_HIDE_MS,
        ),
    };
    let announce = sentence(&[&title, &meta, detail.as_deref().unwrap_or("")]);
    View {
        kind: Kind::Inserted,
        title,
        meta: Some(meta),
        detail,
        text: None,
        buttons: vec![],
        announce,
        wants_focus: false,
        hide_after_ms: Some(hide),
    }
}

fn failed(failure: &Failure) -> View {
    let dismiss = || button(Action::Dismiss, "Dismiss", None, false);
    match failure {
        Failure::NothingHeard => {
            let detail = "Nothing was inserted. Try again and speak a little longer, or check that the right microphone is selected.";
            View {
                kind: Kind::NothingHeard,
                title: "Didn’t catch anything".into(),
                meta: None,
                detail: Some(detail.into()),
                text: None,
                buttons: vec![dismiss()],
                announce: sentence(&["Didn’t catch anything", detail]),
                wants_focus: false,
                hide_after_ms: Some(NOTHING_HEARD_HIDE_MS),
            }
        }
        Failure::Microphone(problem) => problem_view(
            Kind::NoMicrophone,
            "Microphone unavailable",
            problem,
            vec![dismiss()],
        ),
        Failure::Recognition(problem) => problem_view(
            Kind::RecognitionFailed,
            "Couldn’t transcribe",
            problem,
            vec![dismiss()],
        ),
        Failure::NotInserted {
            problem,
            text,
            app,
            on_clipboard,
            saved,
        } => {
            let title = match non_empty(app) {
                Some(app) => format!("Couldn’t paste into {app}"),
                None => "Couldn’t paste here".to_owned(),
            };
            let kept = match (*on_clipboard, *saved) {
                (true, true) => "Your text is safe: it’s on the clipboard and in History.",
                (true, false) => "Your text is safe: it’s on the clipboard.",
                (false, true) => "Your text is safe: it’s in History.",
                (false, false) => {
                    "Wren couldn’t put it on the clipboard or in History, so it stays here until you dismiss it."
                }
            };
            let detail = sentence(&[&problem.message, kept]);
            View {
                kind: Kind::CantPaste,
                announce: sentence(&[&title, &detail]),
                title,
                meta: None,
                detail: Some(detail),
                text: Some(text.clone()),
                // Text in a window that never takes focus cannot be selected, so when Wren
                // could not put it on the clipboard at the time there is a button to try now.
                buttons: [
                    Some(dismiss()),
                    (!*on_clipboard).then(|| button(Action::CopyKept, "Copy", None, false)),
                    Some(button(Action::TryAgain, "Try pasting again", None, true)),
                ]
                .into_iter()
                .flatten()
                .collect(),
                wants_focus: false,
                hide_after_ms: None,
            }
        }
    }
}

fn problem_view(kind: Kind, title: &str, problem: &Problem, buttons: Vec<Button>) -> View {
    let detail = sentence(&[&problem.message, problem.next_step]);
    View {
        kind,
        title: title.into(),
        meta: None,
        announce: sentence(&[title, &detail]),
        detail: Some(detail),
        text: None,
        buttons,
        wants_focus: false,
        hide_after_ms: None,
    }
}

fn simple(kind: Kind, title: &str, announce: &str, buttons: Vec<Button>) -> View {
    View {
        kind,
        title: title.into(),
        meta: None,
        detail: None,
        text: None,
        buttons,
        announce: announce.into(),
        wants_focus: false,
        hide_after_ms: None,
    }
}

fn button(action: Action, label: &str, key: Option<&str>, primary: bool) -> Button {
    Button {
        action,
        label: label.into(),
        key: key.map(str::to_owned),
        primary,
    }
}

/// Key name short enough for a button hint ("F23 (Copilot key)" becomes "F23").
fn short_key(key: ShortcutKey) -> &'static str {
    let label = key.label();
    label.split(" (").next().unwrap_or(label)
}

fn non_empty(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty()).then_some(s)
}

/// Joins parts into sentences: each ends with a full stop unless it already has one.
fn sentence(parts: &[&str]) -> String {
    let mut out = String::new();
    for part in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
        if !part.ends_with(['.', '!', '?', '…']) {
            out.push('.');
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use wren_session::ShortcutHealth;

    fn status(state: State) -> Status {
        Status {
            state,
            paused: false,
            key: ShortcutKey::RightCtrl,
            shortcut: ShortcutHealth::Working,
        }
    }

    fn problem(message: &str, next: &'static str) -> Problem {
        Problem {
            code: "test",
            message: message.into(),
            next_step: next,
        }
    }

    #[test]
    fn idle_shows_nothing() {
        assert_eq!(view(&status(State::Idle)), None);
    }

    #[test]
    fn sentences_get_one_full_stop() {
        assert_eq!(sentence(&["A", "B.", " ", "C?"]), "A. B. C?");
        assert_eq!(sentence(&["Wait…"]), "Wait…");
    }

    #[test]
    fn short_key_drops_the_bracket() {
        assert_eq!(short_key(ShortcutKey::F23), "F23");
        assert_eq!(short_key(ShortcutKey::RightCtrl), "Right Ctrl");
    }

    #[test]
    fn locked_names_the_real_key() {
        let mut s = status(State::Listening { locked: true });
        s.key = ShortcutKey::F23;
        let v = view(&s).unwrap_or_else(|| panic!("locked has a view"));
        assert_eq!(v.kind, Kind::Locked);
        assert_eq!(v.buttons[1].key.as_deref(), Some("F23"));
        assert!(v.announce.contains("F23 (Copilot key)"));
    }

    #[test]
    fn review_takes_focus_and_carries_the_text() {
        let v = view(&status(State::Review {
            text: "Hello there".into(),
            app: "Notepad".into(),
        }))
        .unwrap_or_else(|| panic!("review has a view"));
        assert!(v.wants_focus);
        assert_eq!(v.text.as_deref(), Some("Hello there"));
        assert_eq!(v.meta.as_deref(), Some("into Notepad"));
        let actions: Vec<Action> = v.buttons.iter().map(|b| b.action).collect();
        assert_eq!(actions, [Action::Discard, Action::Copy, Action::Insert]);
    }

    #[test]
    fn only_review_wants_focus() {
        for state in all_states() {
            let wants = matches!(state, State::Review { .. });
            if let Some(v) = view(&status(state)) {
                assert_eq!(v.wants_focus, wants, "{:?}", v.kind);
            }
        }
    }

    #[test]
    fn esc_hint_only_where_the_hook_takes_esc() {
        // The keyboard hook takes Esc while listening, transcribing and in review (see
        // wren_session::machine::publish). Elsewhere a hint would be a lie.
        for state in all_states() {
            let esc_works = matches!(
                state,
                State::Listening { .. } | State::Transcribing | State::Review { .. }
            );
            if let Some(v) = view(&status(state)) {
                if !esc_works {
                    assert!(
                        v.buttons.iter().all(|b| b.key.as_deref() != Some("Esc")),
                        "{:?}",
                        v.kind
                    );
                }
            }
        }
    }

    #[test]
    fn every_state_announces_something() {
        for state in all_states() {
            if let Some(v) = view(&status(state)) {
                assert!(!v.announce.trim().is_empty(), "{:?}", v.kind);
                assert!(!v.title.trim().is_empty(), "{:?}", v.kind);
            }
        }
    }

    #[test]
    fn inserted_counts_words_and_hides() {
        let v = view(&status(State::Inserted {
            delivery: Delivery::Pasted,
            app: "Notepad".into(),
            words: 1,
        }))
        .unwrap_or_else(|| panic!("inserted has a view"));
        assert_eq!(v.title, "Inserted into Notepad");
        assert_eq!(v.meta.as_deref(), Some("1 word"));
        assert_eq!(v.hide_after_ms, Some(INSERTED_HIDE_MS));
        assert_eq!(v.announce, "Inserted into Notepad. 1 word.");
    }

    #[test]
    fn inserted_without_app_does_not_invent_one() {
        let v = view(&status(State::Inserted {
            delivery: Delivery::Typed,
            app: " ".into(),
            words: 3,
        }))
        .unwrap_or_else(|| panic!("inserted has a view"));
        assert_eq!(v.title, "Inserted");
        assert_eq!(v.meta.as_deref(), Some("3 words · typed"));
        assert!(v.detail.is_some());
    }

    #[test]
    fn copy_only_says_so() {
        let v = view(&status(State::Inserted {
            delivery: Delivery::Copied,
            app: "Notepad".into(),
            words: 2,
        }))
        .unwrap_or_else(|| panic!("copied has a view"));
        assert_eq!(v.title, "Copied to the clipboard");
        assert_eq!(v.hide_after_ms, Some(COPIED_HIDE_MS));
    }

    #[test]
    fn cant_paste_keeps_the_text_visible_and_says_where_else_it_is() {
        let cases = [
            (true, true, "on the clipboard and in History"),
            (true, false, "it’s on the clipboard."),
            (false, true, "it’s in History."),
            (false, false, "stays here until you dismiss it"),
        ];
        for (on_clipboard, saved, expect) in cases {
            let v = view(&status(State::Failed(Failure::NotInserted {
                problem: problem("The cursor moved to a different field", "unused"),
                text: "Kept text".into(),
                app: "Word".into(),
                on_clipboard,
                saved,
            })))
            .unwrap_or_else(|| panic!("can't paste has a view"));
            assert_eq!(v.kind, Kind::CantPaste);
            assert_eq!(v.title, "Couldn’t paste into Word");
            assert_eq!(v.text.as_deref(), Some("Kept text"));
            let detail = v.detail.unwrap_or_default();
            assert!(detail.starts_with("The cursor moved to a different field."));
            assert!(detail.contains(expect), "{detail}");
            assert_eq!(v.hide_after_ms, None, "the text must stay visible");
            assert!(v.buttons.iter().any(|b| b.action == Action::TryAgain));
            // Copy is offered exactly when the text is not already on the clipboard.
            assert_eq!(
                v.buttons.iter().any(|b| b.action == Action::CopyKept),
                !on_clipboard
            );
        }
    }

    #[test]
    fn microphone_problem_shows_message_and_next_step_without_code() {
        let v = view(&status(State::Failed(Failure::Microphone(problem(
            "Jabra Evolve2 65 was disconnected",
            "Reconnect it or choose another microphone.",
        )))))
        .unwrap_or_else(|| panic!("no microphone has a view"));
        assert_eq!(v.kind, Kind::NoMicrophone);
        assert_eq!(
            v.detail.as_deref(),
            Some("Jabra Evolve2 65 was disconnected. Reconnect it or choose another microphone.")
        );
        assert!(!v.announce.contains("test"), "internal code must not show");
        assert_eq!(v.hide_after_ms, None);
    }

    #[test]
    fn nothing_heard_hides_itself() {
        let v = view(&status(State::Failed(Failure::NothingHeard)))
            .unwrap_or_else(|| panic!("nothing heard has a view"));
        assert_eq!(v.hide_after_ms, Some(NOTHING_HEARD_HIDE_MS));
    }

    #[test]
    fn actions_map_to_session_commands() {
        assert_eq!(Action::Cancel.command(None), Command::Cancel);
        assert_eq!(Action::Discard.command(None), Command::Cancel);
        assert_eq!(Action::Finish.command(None), Command::Stop);
        assert_eq!(
            Action::Insert.command(Some("edited".into())),
            Command::ApproveReview("edited".into())
        );
        assert_eq!(
            Action::Copy.command(Some("edited".into())),
            Command::CopyReview("edited".into())
        );
        assert_eq!(Action::TryAgain.command(None), Command::RetryInsert);
        assert_eq!(Action::CopyKept.command(None), Command::CopyKept);
        assert_eq!(Action::Dismiss.command(None), Command::Dismiss);
    }

    #[test]
    fn serialises_for_the_page() {
        let v = view(&status(State::Listening { locked: false }))
            .unwrap_or_else(|| panic!("listening has a view"));
        let json = serde_json::to_value(&v).unwrap_or_default();
        assert_eq!(json["kind"], "listening");
        assert_eq!(json["buttons"][1]["action"], "finish");
        let action: Action = serde_json::from_str("\"try_again\"").unwrap_or(Action::Cancel);
        assert_eq!(action, Action::TryAgain);
    }

    /// One status per state the session can publish.
    pub(crate) fn all_states() -> Vec<State> {
        vec![
            State::Idle,
            State::Listening { locked: false },
            State::Listening { locked: true },
            State::Transcribing,
            State::Review {
                text: "t".into(),
                app: "a".into(),
            },
            State::Inserting,
            State::Inserted {
                delivery: Delivery::Pasted,
                app: "a".into(),
                words: 2,
            },
            State::Inserted {
                delivery: Delivery::Typed,
                app: "a".into(),
                words: 2,
            },
            State::Inserted {
                delivery: Delivery::Copied,
                app: "a".into(),
                words: 2,
            },
            State::Failed(Failure::NothingHeard),
            State::Failed(Failure::Microphone(problem("m", "n"))),
            State::Failed(Failure::Recognition(problem("m", "n"))),
            State::Failed(Failure::NotInserted {
                problem: problem("m", "n"),
                text: "t".into(),
                app: "a".into(),
                on_clipboard: true,
                saved: true,
            }),
        ]
    }
}
