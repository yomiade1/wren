//! When the indicator appears, updates, takes and returns focus, and hides. Pure, like the
//! session machine: told what happened and what time it is, it answers with [`Effect`]s for
//! the window code to carry out, so every rule here is tested without a window.
//!
//! Rules:
//! - Nothing is on screen while idle (finding U6). A view appears on the monitor of the
//!   focused window when it first shows ([`Effect::Show`]); later states update it in place.
//! - Only review takes focus. Focus goes back to the app before the review's command is sent,
//!   because insertion checks that the app has focus again (R16).
//! - Inserted and "nothing heard" hide on their own by dismissing the session's resting state.
//!   Problems that keep text, or need the person, stay until dismissed.
//! - Level and live caption reach the page only while listening, so nothing animates hidden.

use std::time::{Duration, Instant};

use wren_session::{Command, Status};

use crate::view::{view, Action, View};

#[derive(Debug)]
pub enum Event {
    Status(Status),
    /// Input level, 0..=1.
    Level(f32),
    /// Live caption so far.
    Partial(String),
    /// A button (or Enter/Esc in review) on the indicator. `text` is the review editor's.
    Action {
        action: Action,
        text: Option<String>,
    },
    /// Time passed (sent at [`Controller::deadline`]).
    Tick,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Place the indicator on the focused window's monitor and show this view.
    Show(View),
    /// Already on screen: redraw in place.
    Update(View),
    Hide,
    /// Bring the indicator to the foreground and focus its editor, remembering the app that
    /// had focus.
    TakeFocus,
    /// Give focus back to the app remembered by [`Effect::TakeFocus`] and stop being
    /// focusable.
    ReturnFocus,
    Level(f32),
    Caption(String),
    /// Send to the session.
    Command(Command),
}

#[derive(Debug, Default)]
pub struct Controller {
    view: Option<View>,
    focused: bool,
    hide_at: Option<Instant>,
}

impl Controller {
    pub fn new() -> Self {
        Self::default()
    }

    /// What is on screen now.
    pub fn view(&self) -> Option<&View> {
        self.view.as_ref()
    }

    /// When the controller next needs an [`Event::Tick`].
    pub fn deadline(&self) -> Option<Instant> {
        self.hide_at
    }

    pub fn handle(&mut self, event: Event, now: Instant) -> Vec<Effect> {
        let mut fx = Vec::new();
        match event {
            Event::Status(status) => self.status(&status, now, &mut fx),
            Event::Level(level) => {
                if self.listening() {
                    fx.push(Effect::Level(level.clamp(0.0, 1.0)));
                }
            }
            Event::Partial(text) => {
                if self.listening() {
                    fx.push(Effect::Caption(text));
                }
            }
            Event::Action { action, text } => self.action(action, text, &mut fx),
            Event::Tick => {
                if self.hide_at.is_some_and(|at| now >= at) {
                    self.hide_at = None;
                    fx.push(Effect::Command(Command::Dismiss));
                }
            }
        }
        fx
    }

    fn listening(&self) -> bool {
        self.view.as_ref().is_some_and(|v| v.kind.is_listening())
    }

    fn status(&mut self, status: &Status, now: Instant, fx: &mut Vec<Effect>) {
        let next = view(status);
        if next == self.view {
            // Republished for something the indicator does not show (pause, key health).
            return;
        }
        let wants_focus = next.as_ref().is_some_and(|v| v.wants_focus);
        if self.focused && !wants_focus {
            self.focused = false;
            fx.push(Effect::ReturnFocus);
        }
        self.hide_at = next
            .as_ref()
            .and_then(|v| v.hide_after_ms)
            .map(|ms| now + Duration::from_millis(u64::from(ms)));
        match (&self.view, next) {
            (_, None) => {
                if self.view.is_some() {
                    fx.push(Effect::Hide);
                }
                self.view = None;
            }
            (None, Some(v)) => {
                fx.push(Effect::Show(v.clone()));
                self.view = Some(v);
            }
            (Some(_), Some(v)) => {
                fx.push(Effect::Update(v.clone()));
                self.view = Some(v);
            }
        }
        if wants_focus && !self.focused {
            self.focused = true;
            fx.push(Effect::TakeFocus);
        }
    }

    fn action(&mut self, action: Action, text: Option<String>, fx: &mut Vec<Effect>) {
        let Some(view) = &self.view else {
            return; // a late click on a hidden indicator
        };
        if !view.buttons.iter().any(|b| b.action == action) {
            return; // not offered in this state (a stale page or a key pressed too late)
        }
        if action.ends_review() && self.focused {
            self.focused = false;
            fx.push(Effect::ReturnFocus);
        }
        fx.push(Effect::Command(action.command(text)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wren_core::ShortcutKey;
    use wren_insert::Delivery;
    use wren_session::{Failure, ShortcutHealth, State};

    use crate::view::{Kind, INSERTED_HIDE_MS};

    fn status(state: State) -> Event {
        Event::Status(Status {
            state,
            paused: false,
            key: ShortcutKey::RightCtrl,
            shortcut: ShortcutHealth::Working,
        })
    }

    fn review() -> State {
        State::Review {
            text: "Hello".into(),
            app: "Notepad".into(),
        }
    }

    fn inserted() -> State {
        State::Inserted {
            delivery: Delivery::Pasted,
            app: "Notepad".into(),
            words: 1,
        }
    }

    fn kinds(fx: &[Effect]) -> Vec<String> {
        fx.iter()
            .map(|e| match e {
                Effect::Show(v) => format!("show {:?}", v.kind),
                Effect::Update(v) => format!("update {:?}", v.kind),
                Effect::Hide => "hide".into(),
                Effect::TakeFocus => "take focus".into(),
                Effect::ReturnFocus => "return focus".into(),
                Effect::Level(_) => "level".into(),
                Effect::Caption(_) => "caption".into(),
                Effect::Command(c) => format!("command {c:?}"),
            })
            .collect()
    }

    #[test]
    fn idle_start_shows_nothing() {
        let mut c = Controller::new();
        let fx = c.handle(status(State::Idle), Instant::now());
        assert!(fx.is_empty());
        assert_eq!(c.view(), None);
    }

    #[test]
    fn a_plain_dictation_shows_updates_and_hides_without_focus() {
        let mut c = Controller::new();
        let t = Instant::now();
        let steps = [
            (State::Listening { locked: false }, "show Listening"),
            (State::Transcribing, "update Transcribing"),
            (State::Inserting, "update Inserting"),
            (inserted(), "update Inserted"),
        ];
        for (state, expect) in steps {
            assert_eq!(kinds(&c.handle(status(state), t)), [expect]);
        }
        assert_eq!(kinds(&c.handle(status(State::Idle), t)), ["hide"]);
    }

    #[test]
    fn republished_status_with_the_same_view_does_nothing() {
        let mut c = Controller::new();
        let t = Instant::now();
        c.handle(status(State::Listening { locked: false }), t);
        let paused = Event::Status(Status {
            state: State::Listening { locked: false },
            paused: true,
            key: ShortcutKey::RightCtrl,
            shortcut: ShortcutHealth::Working,
        });
        assert!(c.handle(paused, t).is_empty());
    }

    #[test]
    fn review_takes_focus_after_showing_and_returns_it_before_the_command() {
        let mut c = Controller::new();
        let t = Instant::now();
        c.handle(status(State::Transcribing), t);
        assert_eq!(
            kinds(&c.handle(status(review()), t)),
            ["update Review", "take focus"]
        );
        let fx = c.handle(
            Event::Action {
                action: Action::Insert,
                text: Some("Hello, edited".into()),
            },
            t,
        );
        assert_eq!(
            fx,
            [
                Effect::ReturnFocus,
                Effect::Command(Command::ApproveReview("Hello, edited".into()))
            ]
        );
        // The session then moves on; focus is not returned twice.
        assert_eq!(
            kinds(&c.handle(status(State::Inserting), t)),
            ["update Inserting"]
        );
    }

    #[test]
    fn review_shown_from_hidden_shows_then_takes_focus() {
        let mut c = Controller::new();
        assert_eq!(
            kinds(&c.handle(status(review()), Instant::now())),
            ["show Review", "take focus"]
        );
    }

    #[test]
    fn copy_and_discard_also_return_focus_first() {
        for (action, command) in [
            (Action::Copy, Command::CopyReview("x".into())),
            (Action::Discard, Command::Cancel),
        ] {
            let mut c = Controller::new();
            let t = Instant::now();
            c.handle(status(review()), t);
            let fx = c.handle(
                Event::Action {
                    action,
                    text: Some("x".into()),
                },
                t,
            );
            assert_eq!(fx, [Effect::ReturnFocus, Effect::Command(command)]);
        }
    }

    #[test]
    fn esc_in_review_through_the_hook_returns_focus_and_hides() {
        // Esc during review is taken by the keyboard hook and cancels the session, so the
        // indicator learns about it as a status.
        let mut c = Controller::new();
        let t = Instant::now();
        c.handle(status(review()), t);
        assert_eq!(
            kinds(&c.handle(status(State::Idle), t)),
            ["return focus", "hide"]
        );
    }

    #[test]
    fn inserted_dismisses_itself_after_its_time() {
        let mut c = Controller::new();
        let t = Instant::now();
        c.handle(status(State::Listening { locked: false }), t);
        c.handle(status(inserted()), t);
        let due = t + Duration::from_millis(u64::from(INSERTED_HIDE_MS));
        assert_eq!(c.deadline(), Some(due));
        assert!(c
            .handle(Event::Tick, due - Duration::from_millis(1))
            .is_empty());
        assert_eq!(
            c.handle(Event::Tick, due),
            [Effect::Command(Command::Dismiss)]
        );
        assert_eq!(c.deadline(), None);
        assert!(c.handle(Event::Tick, due).is_empty(), "dismisses once");
    }

    #[test]
    fn a_new_dictation_cancels_the_pending_hide() {
        let mut c = Controller::new();
        let t = Instant::now();
        c.handle(status(inserted()), t);
        c.handle(status(State::Listening { locked: false }), t);
        assert_eq!(c.deadline(), None);
    }

    #[test]
    fn problems_that_keep_text_stay_until_dismissed() {
        let mut c = Controller::new();
        let t = Instant::now();
        c.handle(
            status(State::Failed(Failure::NotInserted {
                problem: wren_session::Problem {
                    code: "x",
                    message: "m".into(),
                    next_step: "n",
                },
                text: "kept".into(),
                app: "Word".into(),
                on_clipboard: true,
                saved: true,
            })),
            t,
        );
        assert_eq!(c.deadline(), None);
        assert_eq!(
            c.handle(
                Event::Action {
                    action: Action::TryAgain,
                    text: None
                },
                t
            ),
            [Effect::Command(Command::RetryInsert)]
        );
    }

    #[test]
    fn level_and_caption_only_while_listening() {
        let mut c = Controller::new();
        let t = Instant::now();
        assert!(c.handle(Event::Level(0.5), t).is_empty(), "hidden");
        c.handle(status(State::Listening { locked: true }), t);
        assert_eq!(c.handle(Event::Level(1.5), t), [Effect::Level(1.0)]);
        assert_eq!(
            c.handle(Event::Partial("hello".into()), t),
            [Effect::Caption("hello".into())]
        );
        c.handle(status(State::Transcribing), t);
        assert!(c.handle(Event::Level(0.5), t).is_empty());
        assert!(
            c.handle(Event::Partial("late".into()), t).is_empty(),
            "a partial after stopping is dropped"
        );
    }

    #[test]
    fn actions_not_offered_in_the_current_state_are_ignored() {
        let mut c = Controller::new();
        let t = Instant::now();
        let insert = || Event::Action {
            action: Action::Insert,
            text: Some("x".into()),
        };
        assert!(c.handle(insert(), t).is_empty(), "nothing on screen");
        c.handle(status(State::Listening { locked: false }), t);
        assert!(c.handle(insert(), t).is_empty(), "not in review");
        assert_eq!(
            c.handle(
                Event::Action {
                    action: Action::Finish,
                    text: None
                },
                t
            ),
            [Effect::Command(Command::Stop)]
        );
    }

    #[test]
    fn every_session_state_is_reachable() {
        // The nine prototype states plus inserting and recognition failure.
        let mut seen = std::collections::BTreeSet::new();
        for state in crate::view::tests::all_states() {
            let mut c = Controller::new();
            c.handle(status(state), Instant::now());
            if let Some(v) = c.view() {
                seen.insert(format!("{:?}", v.kind));
            }
        }
        let all = [
            Kind::Listening,
            Kind::Locked,
            Kind::Transcribing,
            Kind::Inserting,
            Kind::Review,
            Kind::Inserted,
            Kind::NothingHeard,
            Kind::CantPaste,
            Kind::NoMicrophone,
            Kind::RecognitionFailed,
        ];
        for kind in all {
            assert!(seen.contains(&format!("{kind:?}")), "{kind:?}");
        }
    }
}
