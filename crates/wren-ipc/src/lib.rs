//! The command pipe between `wren-cli` (or a second `wren.exe`) and the running app.
//!
//! One request and one reply per connection, each a single line of JSON ending in `\n`, at
//! most [`MAX_MESSAGE_BYTES`] long. Both sides give up on a peer that does not finish its
//! message within [`IO_DEADLINE`]. This part is platform-neutral and tested everywhere; the
//! named pipe itself, its access rules and the checks on who is at the other end are in
//! [`windows`] (finding S5).
//!
//! ```text
//! client → {"v":1,"cmd":"start"}\n
//! server → {"v":1,"ok":true,"state":"locked","summary":"Listening · locked","paused":false}\n
//! ```

use std::fmt;
use std::io::{self, Read, Write};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use wren_core::WrenError;

#[cfg(windows)]
pub mod windows;

/// Version of the messages below. A peer speaking another version gets a reply saying so.
pub const PROTOCOL_VERSION: u32 = 1;
/// Longest message in either direction, including the final `\n`.
pub const MAX_MESSAGE_BYTES: usize = 32 * 1024;
/// How long either side waits for the other to finish sending or reading a message.
pub const IO_DEADLINE: Duration = Duration::from_secs(5);

/// What a client asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    /// Report the dictation state.
    Status,
    /// Start a locked dictation into the app that has focus.
    Start,
    /// Finish listening and transcribe.
    Stop,
    Toggle,
    /// Discard the dictation in progress, or dismiss a result.
    Cancel,
    /// Show the app window (a second start of `wren.exe`).
    Show,
    /// Show the window and transcribe this file ("Transcribe with Wren" in Explorer).
    Open {
        path: String,
    },
}

impl Request {
    /// The request's name, as typed on the command line and logged.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Toggle => "toggle",
            Self::Cancel => "cancel",
            Self::Show => "show",
            Self::Open { .. } => "open",
        }
    }
}

#[derive(Serialize, Deserialize)]
struct RequestEnvelope {
    v: u32,
    #[serde(flatten)]
    request: Request,
}

/// Why a request was not carried out, as people see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    /// Stable code from [`WrenError::code`], for scripts and logs.
    pub code: String,
    pub message: String,
    pub next_step: String,
}

impl From<&WrenError> for Failure {
    fn from(error: &WrenError) -> Self {
        Self {
            code: error.code().to_owned(),
            message: error.user_message(),
            next_step: error.next_step().to_owned(),
        }
    }
}

/// The app's answer: the state after the request, and whether the request was carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub v: u32,
    pub ok: bool,
    /// Machine-readable state: `idle`, `listening`, `locked`, `transcribing`, `review`,
    /// `inserting`, `inserted`, `nothing_heard`, `no_microphone`, `recognition_failed`,
    /// `not_inserted` or `starting`.
    pub state: String,
    /// The same sentence the tray shows.
    pub summary: String,
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}

impl Reply {
    pub fn ok(state: impl Into<String>, summary: impl Into<String>, paused: bool) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            ok: true,
            state: state.into(),
            summary: summary.into(),
            paused,
            error: None,
        }
    }

    /// A refusal, still reporting the current state.
    pub fn failed(mut self, error: &WrenError) -> Self {
        self.ok = false;
        self.error = Some(Failure::from(error));
        self
    }
}

/// Why a message could not be read or written.
#[derive(Debug)]
pub enum FrameError {
    /// The message is longer than [`MAX_MESSAGE_BYTES`].
    TooLong,
    /// The peer closed the connection before the end of the message.
    Eof,
    /// The peer did not finish within the deadline.
    Timeout,
    /// The local side was asked to stop (the app is quitting).
    Cancelled,
    /// The message is not UTF-8 or not the expected JSON.
    Malformed(String),
    Io(io::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "message longer than {MAX_MESSAGE_BYTES} bytes"),
            Self::Eof => f.write_str("connection closed before the message ended"),
            Self::Timeout => write!(f, "no complete message within {IO_DEADLINE:?}"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Malformed(why) => write!(f, "malformed message: {why}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FrameError {}

impl From<FrameError> for WrenError {
    fn from(error: FrameError) -> Self {
        match error {
            FrameError::Cancelled => WrenError::Cancelled,
            other => WrenError::IpcFailed {
                reason: other.to_string(),
            },
        }
    }
}

/// Transports report a passed deadline as `TimedOut` and a stop request as
/// `ConnectionAborted`; a closed pipe reads as end of file.
fn frame_io(error: io::Error) -> FrameError {
    match error.kind() {
        io::ErrorKind::TimedOut => FrameError::Timeout,
        io::ErrorKind::ConnectionAborted => FrameError::Cancelled,
        io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof => FrameError::Eof,
        _ => FrameError::Io(error),
    }
}

/// Reads one message: bytes up to the first `\n` (a `\r` before it is dropped). Anything
/// after the newline is ignored; there is one message per direction.
pub fn read_message(reader: &mut impl Read) -> Result<String, FrameError> {
    let mut message = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        // Never ask for more than would still fit, so an endless sender is cut off at the limit.
        let room = MAX_MESSAGE_BYTES - message.len();
        if room == 0 {
            return Err(FrameError::TooLong);
        }
        let want = room.min(chunk.len());
        let n = match reader.read(&mut chunk[..want]) {
            Ok(0) => return Err(FrameError::Eof),
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(frame_io(e)),
        };
        if let Some(end) = chunk[..n].iter().position(|&b| b == b'\n') {
            message.extend_from_slice(&chunk[..end]);
            if message.last() == Some(&b'\r') {
                message.pop();
            }
            return String::from_utf8(message)
                .map_err(|_| FrameError::Malformed("not UTF-8".to_owned()));
        }
        message.extend_from_slice(&chunk[..n]);
    }
}

/// Writes one message followed by `\n`. Refuses messages over the limit before writing.
pub fn write_message(writer: &mut impl Write, message: &str) -> Result<(), FrameError> {
    if message.contains('\n') {
        return Err(FrameError::Malformed(
            "message contains a newline".to_owned(),
        ));
    }
    if message.len() + 1 > MAX_MESSAGE_BYTES {
        return Err(FrameError::TooLong);
    }
    let mut bytes = Vec::with_capacity(message.len() + 1);
    bytes.extend_from_slice(message.as_bytes());
    bytes.push(b'\n');
    writer.write_all(&bytes).map_err(frame_io)?;
    writer.flush().map_err(frame_io)
}

pub fn encode_request(request: &Request) -> String {
    serde_json::to_string(&RequestEnvelope {
        v: PROTOCOL_VERSION,
        request: request.clone(),
    })
    .unwrap_or_default()
}

/// Parses a request. A request from another protocol version is refused with a reason the
/// server can send back.
pub fn decode_request(line: &str) -> Result<Request, WrenError> {
    #[derive(Deserialize)]
    struct Version {
        v: u32,
    }
    let malformed = |why: String| WrenError::IpcFailed {
        reason: format!("malformed request: {why}"),
    };
    let version: Version = serde_json::from_str(line).map_err(|e| malformed(e.to_string()))?;
    if version.v != PROTOCOL_VERSION {
        return Err(WrenError::IpcFailed {
            reason: format!(
                "request uses protocol version {}, this Wren speaks {PROTOCOL_VERSION}; use the wren-cli that came with this Wren",
                version.v
            ),
        });
    }
    serde_json::from_str::<RequestEnvelope>(line)
        .map(|e| e.request)
        .map_err(|e| malformed(e.to_string()))
}

pub fn encode_reply(reply: &Reply) -> String {
    serde_json::to_string(reply).unwrap_or_default()
}

pub fn decode_reply(line: &str) -> Result<Reply, WrenError> {
    let reply: Reply = serde_json::from_str(line).map_err(|e| WrenError::IpcFailed {
        reason: format!("malformed reply: {e}"),
    })?;
    if reply.v != PROTOCOL_VERSION {
        return Err(WrenError::IpcFailed {
            reason: format!(
                "the running Wren speaks protocol version {}, this wren-cli speaks {PROTOCOL_VERSION}",
                reply.v
            ),
        });
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// A reader that hands out one byte per call, like a slow peer.
    struct Trickle<'a>(&'a [u8]);
    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.split_first() {
                Some((b, rest)) if !buf.is_empty() => {
                    buf[0] = *b;
                    self.0 = rest;
                    Ok(1)
                }
                _ => Ok(0),
            }
        }
    }

    /// A reader that fails with `kind` after `ok` bytes.
    struct FailAfter(Vec<u8>, io::ErrorKind);
    impl Read for FailAfter {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Err(io::Error::from(self.1));
            }
            let n = self.0.len().min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0.drain(..n);
            Ok(n)
        }
    }

    #[test]
    fn reads_one_line() {
        let mut r = Cursor::new(b"status\r\nignored".to_vec());
        assert_eq!(read_message(&mut r).ok().as_deref(), Some("status"));
        let mut r = Trickle(b"{\"v\":1}\n");
        assert_eq!(read_message(&mut r).ok().as_deref(), Some("{\"v\":1}"));
    }

    // Legacy regression check "IPC rejects oversized messages".
    #[test]
    fn rejects_oversized_messages() {
        let mut r = Cursor::new(vec![b'a'; MAX_MESSAGE_BYTES]);
        assert!(matches!(read_message(&mut r), Err(FrameError::TooLong)));
        // An endless sender is cut off without reading past the limit.
        let mut endless = io::repeat(b'a');
        assert!(matches!(
            read_message(&mut endless),
            Err(FrameError::TooLong)
        ));
        // The largest allowed message still reads.
        let mut ok = vec![b'a'; MAX_MESSAGE_BYTES - 1];
        ok.push(b'\n');
        assert!(read_message(&mut Cursor::new(ok)).is_ok());
        // And writing refuses before sending anything.
        let mut out = Vec::new();
        let long = "a".repeat(MAX_MESSAGE_BYTES);
        assert!(matches!(
            write_message(&mut out, &long),
            Err(FrameError::TooLong)
        ));
        assert!(out.is_empty());
    }

    // Legacy regression check "IPC rejects unterminated messages".
    #[test]
    fn rejects_unterminated_messages() {
        let mut r = Cursor::new(b"start".to_vec());
        assert!(matches!(read_message(&mut r), Err(FrameError::Eof)));
        let mut r = FailAfter(b"sta".to_vec(), io::ErrorKind::BrokenPipe);
        assert!(matches!(read_message(&mut r), Err(FrameError::Eof)));
    }

    #[test]
    fn deadline_and_stop_are_reported() {
        let mut r = FailAfter(b"sta".to_vec(), io::ErrorKind::TimedOut);
        assert!(matches!(read_message(&mut r), Err(FrameError::Timeout)));
        let mut r = FailAfter(Vec::new(), io::ErrorKind::ConnectionAborted);
        let e = read_message(&mut r).err().map(WrenError::from);
        assert!(matches!(e, Some(WrenError::Cancelled)));
    }

    #[test]
    fn rejects_invalid_utf8_and_embedded_newlines() {
        let mut r = Cursor::new(vec![0xff, 0xfe, b'\n']);
        assert!(matches!(
            read_message(&mut r),
            Err(FrameError::Malformed(_))
        ));
        let mut out = Vec::new();
        assert!(write_message(&mut out, "a\nb").is_err());
    }

    #[test]
    fn requests_round_trip() {
        for request in [
            Request::Status,
            Request::Start,
            Request::Stop,
            Request::Toggle,
            Request::Cancel,
            Request::Show,
            Request::Open {
                path: r"C:\Users\me\Ünïcode talk.mp3".into(),
            },
        ] {
            let line = encode_request(&request);
            assert!(!line.contains('\n'));
            assert_eq!(decode_request(&line).ok(), Some(request));
        }
        assert_eq!(encode_request(&Request::Start), r#"{"v":1,"cmd":"start"}"#);
    }

    #[test]
    fn unknown_or_foreign_requests_are_refused() {
        assert!(decode_request(r#"{"v":1,"cmd":"format_disk"}"#).is_err());
        assert!(decode_request(r#"{"cmd":"status"}"#).is_err());
        assert!(decode_request("status").is_err());
        let e = decode_request(r#"{"v":2,"cmd":"status"}"#).err();
        assert!(matches!(e, Some(WrenError::IpcFailed { reason }) if reason.contains("version 2")));
    }

    #[test]
    fn replies_round_trip() {
        let ok = Reply::ok("locked", "Listening · locked", false);
        assert_eq!(decode_reply(&encode_reply(&ok)).ok(), Some(ok.clone()));
        let refused = ok.failed(&WrenError::DictationPaused);
        let back = decode_reply(&encode_reply(&refused)).ok();
        assert_eq!(back.as_ref().map(|r| r.ok), Some(false));
        assert_eq!(
            back.and_then(|r| r.error).map(|f| f.code),
            Some("dictation_paused".to_owned())
        );
        assert!(
            decode_reply(r#"{"v":7,"ok":true,"state":"idle","summary":"","paused":false}"#)
                .is_err()
        );
    }
}
