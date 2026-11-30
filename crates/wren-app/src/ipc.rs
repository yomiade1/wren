//! The app's end of the command pipe (`wren-ipc`): answers `wren-cli` and second starts of
//! `wren.exe` (Explorer's "Transcribe with Wren").
//!
//! A control command is checked against the current state first and refused with a reason
//! when it cannot be carried out (paused, busy, nothing to stop). Otherwise it is sent to
//! the session, and the reply waits briefly for the state to change, so that, for example,
//! `start` with no microphone is reported as a failure (finding I6: exit codes reflect the
//! reply).

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use wren_core::WrenError;
use wren_ipc::windows::{Listener, Stopper};
use wren_ipc::{Failure as ReplyFailure, Reply, Request};
use wren_session::{Command, Failure, State, Status};

use crate::health;
use crate::state::App;

/// How long a reply waits for the session to act on a command.
const SETTLE: Duration = Duration::from_secs(3);
/// How long a request that arrives while the app is starting waits for it.
const STARTING: Duration = Duration::from_secs(8);

/// Serves the pipe on its own thread. Requests wait for `app` to be set (the app is still
/// starting until then).
pub fn serve(listener: Listener, app: Arc<OnceLock<Arc<App>>>) -> Result<Stopper, String> {
    let stopper = listener.stopper();
    std::thread::Builder::new()
        .name("wren-ipc".into())
        .spawn(move || listener.serve(|request, _peer| handle(&app, request)))
        .map_err(|e| e.to_string())?;
    Ok(stopper)
}

fn ready(cell: &OnceLock<Arc<App>>) -> Option<Arc<App>> {
    let give_up = Instant::now() + STARTING;
    loop {
        if let Some(app) = cell.get() {
            return Some(Arc::clone(app));
        }
        if Instant::now() >= give_up {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn handle(cell: &OnceLock<Arc<App>>, request: Request) -> Reply {
    let Some(app) = ready(cell) else {
        return Reply::ok("starting", "Starting", false).failed(&WrenError::DictationUnavailable);
    };
    match request {
        Request::Status => reply(&app, app.status().as_ref()),
        Request::Show => {
            crate::tray::show_main(&app.handle, None);
            reply(&app, app.status().as_ref())
        }
        Request::Open { path } => {
            let path = PathBuf::from(path);
            if !path.is_absolute() || !path.is_file() {
                let error = WrenError::Io {
                    context: "find the audio file",
                    path,
                    source: std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"),
                };
                return reply(&app, app.status().as_ref()).failed(&error);
            }
            app.open_file(path);
            reply(&app, app.status().as_ref())
        }
        Request::Start | Request::Stop | Request::Toggle | Request::Cancel => {
            control(&app, &request)
        }
    }
}

fn reply(app: &App, status: Option<&Status>) -> Reply {
    let summary = health::summary(status, &app.engine());
    match status {
        Some(s) => Reply::ok(health::state_id(s), summary, s.paused),
        None => Reply::ok("starting", summary, false),
    }
}

/// What to send to the session and the state that shows it took effect.
#[derive(Debug, PartialEq, Eq)]
enum Plan {
    /// Nothing to do (cancel with nothing in progress).
    Nothing,
    Send(Command, Until),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    /// Listening, or failed trying (no microphone).
    Started,
    /// No longer listening.
    Stopped,
    Idle,
}

impl Until {
    fn reached(self, status: &Status) -> bool {
        match self {
            Self::Started => matches!(status.state, State::Listening { .. } | State::Failed(_)),
            Self::Stopped => !matches!(status.state, State::Listening { .. }),
            Self::Idle => matches!(status.state, State::Idle),
        }
    }
}

fn busy(state: &State) -> Option<WrenError> {
    let doing = match state {
        State::Listening { .. } => "it is already listening",
        State::Transcribing => "it is transcribing",
        State::Review { .. } => "it is waiting for you to review the text",
        State::Inserting => "it is inserting text",
        State::Idle | State::Inserted { .. } | State::Failed(_) => return None,
    };
    Some(WrenError::DictationBusy {
        doing: doing.to_owned(),
    })
}

/// Whether `request` can be carried out in `status`, and how.
fn plan(status: Option<&Status>, request: &Request) -> Result<Plan, WrenError> {
    let Some(status) = status else {
        return Err(WrenError::DictationUnavailable);
    };
    let listening = matches!(status.state, State::Listening { .. });
    let start = || -> Result<Plan, WrenError> {
        if status.paused {
            return Err(WrenError::DictationPaused);
        }
        match busy(&status.state) {
            Some(error) => Err(error),
            None => Ok(Plan::Send(Command::Start, Until::Started)),
        }
    };
    match request {
        Request::Start => start(),
        Request::Stop if listening => Ok(Plan::Send(Command::Stop, Until::Stopped)),
        Request::Stop => Err(WrenError::NotListening),
        Request::Toggle if listening => Ok(Plan::Send(Command::Toggle, Until::Stopped)),
        Request::Toggle => start().map(|_| Plan::Send(Command::Toggle, Until::Started)),
        Request::Cancel => match status.state {
            State::Idle => Ok(Plan::Nothing),
            State::Inserting => Err(WrenError::DictationBusy {
                doing: "it is inserting text, which can't be taken back".to_owned(),
            }),
            _ => Ok(Plan::Send(Command::Cancel, Until::Idle)),
        },
        _ => Ok(Plan::Nothing),
    }
}

/// A failure shown after a command (for example no microphone after `start`).
fn failure_after(status: &Status) -> Option<ReplyFailure> {
    let problem = match &status.state {
        State::Failed(Failure::Microphone(p) | Failure::Recognition(p)) => p,
        _ => return None,
    };
    Some(ReplyFailure {
        code: problem.code.to_owned(),
        message: problem.message.clone(),
        next_step: problem.next_step.to_owned(),
    })
}

fn control(app: &App, request: &Request) -> Reply {
    let status = app.status();
    let planned = if app.session().is_none() {
        Err(WrenError::DictationUnavailable)
    } else {
        plan(status.as_ref(), request)
    };
    let (command, until) = match planned {
        Ok(Plan::Nothing) => return reply(app, status.as_ref()),
        Ok(Plan::Send(command, until)) => (command, until),
        Err(error) => {
            tracing::info!(
                request = request.name(),
                code = error.code(),
                "pipe command refused"
            );
            return reply(app, status.as_ref()).failed(&error);
        }
    };
    if let Err(message) = app.command(command) {
        tracing::warn!(%message, "pipe command not delivered");
        return reply(app, status.as_ref()).failed(&WrenError::DictationUnavailable);
    }
    let after = app.wait_status(SETTLE, |s| until.reached(s));
    let mut answer = reply(app, after.as_ref());
    if until == Until::Started {
        if let Some(failure) = after.as_ref().and_then(failure_after) {
            answer.ok = false;
            answer.error = Some(failure);
        }
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use wren_core::ShortcutKey;
    use wren_insert::Delivery;
    use wren_session::{Problem, ShortcutHealth};

    fn status(state: State, paused: bool) -> Status {
        Status {
            state,
            paused,
            key: ShortcutKey::default(),
            shortcut: ShortcutHealth::Working,
        }
    }

    fn problem() -> Problem {
        Problem::from(&WrenError::MicrophoneBlocked)
    }

    fn p(s: Option<&Status>, r: &Request) -> Option<Plan> {
        plan(s, r).ok()
    }

    fn code(r: Result<Plan, WrenError>) -> &'static str {
        match r {
            Ok(_) => "ok",
            Err(e) => e.code(),
        }
    }

    #[test]
    fn start_is_refused_unless_idle_or_resting_and_not_paused() {
        let idle = status(State::Idle, false);
        assert_eq!(
            p(Some(&idle), &Request::Start),
            Some(Plan::Send(Command::Start, Until::Started))
        );
        let rested = status(
            State::Inserted {
                delivery: Delivery::Pasted,
                app: "Notepad".into(),
                words: 3,
            },
            false,
        );
        assert_eq!(code(plan(Some(&rested), &Request::Start)), "ok");
        let failed = status(State::Failed(Failure::NothingHeard), false);
        assert_eq!(code(plan(Some(&failed), &Request::Start)), "ok");

        assert_eq!(
            code(plan(Some(&status(State::Idle, true)), &Request::Start)),
            "dictation_paused"
        );
        for busy in [
            State::Listening { locked: true },
            State::Transcribing,
            State::Review {
                text: "x".into(),
                app: "x".into(),
            },
            State::Inserting,
        ] {
            assert_eq!(
                code(plan(Some(&status(busy, false)), &Request::Start)),
                "dictation_busy"
            );
        }
        assert_eq!(code(plan(None, &Request::Start)), "dictation_unavailable");
    }

    #[test]
    fn stop_needs_listening() {
        let listening = status(State::Listening { locked: false }, false);
        assert_eq!(
            p(Some(&listening), &Request::Stop),
            Some(Plan::Send(Command::Stop, Until::Stopped))
        );
        assert_eq!(
            code(plan(Some(&status(State::Idle, false)), &Request::Stop)),
            "not_listening"
        );
        assert_eq!(
            code(plan(
                Some(&status(State::Transcribing, false)),
                &Request::Stop
            )),
            "not_listening"
        );
    }

    #[test]
    fn toggle_starts_or_stops() {
        let listening = status(State::Listening { locked: true }, false);
        assert_eq!(
            p(Some(&listening), &Request::Toggle),
            Some(Plan::Send(Command::Toggle, Until::Stopped))
        );
        assert_eq!(
            p(Some(&status(State::Idle, false)), &Request::Toggle),
            Some(Plan::Send(Command::Toggle, Until::Started))
        );
        assert_eq!(
            code(plan(Some(&status(State::Idle, true)), &Request::Toggle)),
            "dictation_paused"
        );
        assert_eq!(
            code(plan(
                Some(&status(State::Transcribing, false)),
                &Request::Toggle
            )),
            "dictation_busy"
        );
    }

    #[test]
    fn cancel_succeeds_unless_inserting() {
        assert_eq!(
            p(Some(&status(State::Idle, false)), &Request::Cancel),
            Some(Plan::Nothing)
        );
        assert_eq!(
            p(Some(&status(State::Transcribing, false)), &Request::Cancel),
            Some(Plan::Send(Command::Cancel, Until::Idle))
        );
        assert_eq!(
            code(plan(
                Some(&status(State::Inserting, false)),
                &Request::Cancel
            )),
            "dictation_busy"
        );
    }

    #[test]
    fn a_microphone_failure_after_start_is_a_failure() {
        let failed = status(State::Failed(Failure::Microphone(problem())), false);
        assert!(Until::Started.reached(&failed));
        let f = failure_after(&failed);
        assert_eq!(f.map(|f| f.code), Some("microphone_blocked".to_owned()));
        assert!(failure_after(&status(State::Listening { locked: true }, false)).is_none());
        assert!(failure_after(&status(State::Failed(Failure::NothingHeard), false)).is_none());
    }
}
