//! Strict command-line parsing. Unknown options, missing or repeated values, and options
//! after `--` are all handled explicitly; nothing is guessed.

use std::ffi::OsString;
use std::path::PathBuf;

use wren_core::WrenError;
use wren_store::export::ExportFormat;

/// What to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Transcribe(Transcribe),
    Control { request: Control, json: bool },
}

/// Commands sent to the running app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Status,
    Start,
    Stop,
    Toggle,
    Cancel,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Transcribe {
    pub inputs: Vec<PathBuf>,
    /// In the order given, without repeats. Empty means text only.
    pub formats: Vec<ExportFormat>,
    pub out_dir: Option<PathBuf>,
    pub force: bool,
    pub model: Option<String>,
    pub language: Option<String>,
    /// Skip Wren's formatting; write the engine's words.
    pub raw: bool,
    pub quiet: bool,
}

fn invalid(argument: &str, reason: &str) -> WrenError {
    WrenError::InvalidArgument {
        argument: argument.to_owned(),
        reason: reason.to_owned(),
    }
}

fn text(arg: &OsString) -> Result<&str, WrenError> {
    arg.to_str().ok_or_else(|| {
        invalid(
            &arg.to_string_lossy(),
            "is not valid text; only file names may contain any characters",
        )
    })
}

/// Parses everything after the program name, with `--data-dir` already removed.
pub fn parse(args: &[OsString]) -> Result<Command, WrenError> {
    let Some(first) = args.first() else {
        return Ok(Command::Help);
    };
    let rest = &args[1..];
    match text(first)? {
        "-h" | "--help" | "help" => {
            no_more(rest)?;
            Ok(Command::Help)
        }
        "-V" | "--version" => {
            no_more(rest)?;
            Ok(Command::Version)
        }
        "transcribe" => transcribe(rest).map(Command::Transcribe),
        "status" => control(Control::Status, rest),
        "start" => control(Control::Start, rest),
        "stop" => control(Control::Stop, rest),
        "toggle" => control(Control::Toggle, rest),
        "cancel" => control(Control::Cancel, rest),
        other if other.starts_with('-') => Err(invalid(other, "unknown option")),
        other => Err(invalid(
            other,
            "unknown command; the commands are transcribe, status, start, stop, toggle and cancel",
        )),
    }
}

fn no_more(rest: &[OsString]) -> Result<(), WrenError> {
    match rest.first() {
        None => Ok(()),
        Some(arg) => Err(invalid(&arg.to_string_lossy(), "unexpected argument")),
    }
}

fn control(request: Control, rest: &[OsString]) -> Result<Command, WrenError> {
    let mut json = false;
    for arg in rest {
        match text(arg)? {
            "--json" if !json => json = true,
            "--json" => return Err(invalid("--json", "given twice")),
            other if other.starts_with('-') => return Err(invalid(other, "unknown option")),
            other => return Err(invalid(other, "unexpected argument")),
        }
    }
    Ok(Command::Control { request, json })
}

fn transcribe(rest: &[OsString]) -> Result<Transcribe, WrenError> {
    let mut t = Transcribe::default();
    let mut iter = rest.iter();
    let mut literal = false;
    while let Some(arg) = iter.next() {
        if literal {
            t.inputs.push(PathBuf::from(arg));
            continue;
        }
        // A file name may be any characters; only options need to be text.
        let Some(s) = arg.to_str() else {
            t.inputs.push(PathBuf::from(arg));
            continue;
        };
        if s == "--" {
            literal = true;
            continue;
        }
        if !s.starts_with('-') || s == "-" {
            t.inputs.push(PathBuf::from(arg));
            continue;
        }
        let (name, inline) = match s.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (s, None),
        };
        let mut value = |name: &str| -> Result<String, WrenError> {
            let v = match inline {
                Some(v) => v.to_owned(),
                None => match iter.next() {
                    Some(v) => text(v)?.to_owned(),
                    None => return Err(invalid(name, "needs a value")),
                },
            };
            if v.is_empty() || (inline.is_none() && v.starts_with("--")) {
                return Err(invalid(name, "needs a value"));
            }
            Ok(v)
        };
        let format = match name {
            "--txt" => Some(ExportFormat::Text),
            "--md" => Some(ExportFormat::Markdown),
            "--srt" => Some(ExportFormat::Srt),
            "--vtt" => Some(ExportFormat::WebVtt),
            "--json" => Some(ExportFormat::Json),
            _ => None,
        };
        if let Some(format) = format {
            if inline.is_some() {
                return Err(invalid(name, "takes no value"));
            }
            if t.formats.contains(&format) {
                return Err(invalid(name, "given twice"));
            }
            t.formats.push(format);
            continue;
        }
        let flag = |set: &mut bool| -> Result<(), WrenError> {
            if inline.is_some() {
                return Err(invalid(name, "takes no value"));
            }
            if *set {
                return Err(invalid(name, "given twice"));
            }
            *set = true;
            Ok(())
        };
        match name {
            "--force" => flag(&mut t.force)?,
            "--raw" => flag(&mut t.raw)?,
            "--quiet" | "-q" => flag(&mut t.quiet)?,
            "--out-dir" => {
                if t.out_dir.is_some() {
                    return Err(invalid(name, "given twice"));
                }
                t.out_dir = Some(PathBuf::from(value(name)?));
            }
            "--model" => {
                if t.model.is_some() {
                    return Err(invalid(name, "given twice"));
                }
                let id = value(name)?;
                if !wren_speech::model::catalogue().iter().any(|m| m.id == id) {
                    return Err(invalid(
                        name,
                        &format!("unknown model “{id}”; the models are {}", model_ids()),
                    ));
                }
                t.model = Some(id);
            }
            "--language" => {
                if t.language.is_some() {
                    return Err(invalid(name, "given twice"));
                }
                let tag = value(name)?;
                if !looks_like_language_tag(&tag) {
                    return Err(invalid(
                        name,
                        &format!("“{tag}” is not a language tag such as en or en-GB"),
                    ));
                }
                t.language = Some(tag);
            }
            _ => return Err(invalid(name, "unknown option")),
        }
    }
    if t.inputs.is_empty() {
        return Err(invalid("transcribe", "needs at least one audio file"));
    }
    Ok(t)
}

pub fn model_ids() -> String {
    wren_speech::model::catalogue()
        .iter()
        .map(|m| m.id)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A BCP 47 shape check: a 2 or 3 letter language, then letter or digit subtags.
fn looks_like_language_tag(tag: &str) -> bool {
    let mut parts = tag.split(['-', '_']);
    let primary = parts.next().unwrap_or_default();
    (2..=3).contains(&primary.len())
        && primary.chars().all(|c| c.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    fn ok(args: &[&str]) -> Command {
        parse(&os(args)).unwrap_or_else(|e| panic!("{args:?}: {e}"))
    }

    fn err(args: &[&str]) -> String {
        match parse(&os(args)) {
            Err(e) => e.user_message(),
            Ok(c) => panic!("{args:?} parsed as {c:?}"),
        }
    }

    #[test]
    fn commands() {
        assert_eq!(ok(&[]), Command::Help);
        assert_eq!(ok(&["--help"]), Command::Help);
        assert_eq!(ok(&["-V"]), Command::Version);
        assert_eq!(
            ok(&["status", "--json"]),
            Command::Control {
                request: Control::Status,
                json: true
            }
        );
        for (word, request) in [
            ("start", Control::Start),
            ("stop", Control::Stop),
            ("toggle", Control::Toggle),
            ("cancel", Control::Cancel),
        ] {
            assert_eq!(
                ok(&[word]),
                Command::Control {
                    request,
                    json: false
                }
            );
        }
    }

    // Legacy regression check "CLI rejects unknown options and missing values".
    #[test]
    fn rejects_unknown_options_and_missing_values() {
        assert!(err(&["transcribe", "--bogus", "a.wav"]).contains("unknown option"));
        assert!(err(&["transcribe", "--language"]).contains("needs a value"));
        assert!(err(&["transcribe", "--language", "--txt", "a.wav"]).contains("needs a value"));
        assert!(err(&["transcribe", "--language=", "a.wav"]).contains("needs a value"));
        assert!(err(&["transcribe", "--model", "parakeet", "a.wav"]).contains("unknown model"));
        assert!(err(&["transcribe", "--language", "english!", "a.wav"]).contains("language tag"));
        assert!(err(&["transcribe"]).contains("at least one"));
        assert!(err(&["transcribe", "--srt", "--srt", "a.wav"]).contains("twice"));
        assert!(err(&["transcribe", "--force=yes", "a.wav"]).contains("no value"));
        assert!(err(&["status", "now"]).contains("unexpected"));
        assert!(err(&["start", "--force"]).contains("unknown option"));
        assert!(err(&["--version", "x"]).contains("unexpected"));
        assert!(err(&["dictate"]).contains("unknown command"));
        assert!(err(&["--verbose"]).contains("unknown option"));
    }

    #[test]
    fn transcribe_options() {
        let Command::Transcribe(t) = ok(&[
            "transcribe",
            "--srt",
            "a.wav",
            "--model=parakeet-tdt-0.6b-v3",
            "--language",
            "de-DE",
            "--out-dir",
            "out",
            "--force",
            "--txt",
            "b.mp3",
        ]) else {
            panic!("not transcribe");
        };
        assert_eq!(
            t.inputs,
            vec![PathBuf::from("a.wav"), PathBuf::from("b.mp3")]
        );
        assert_eq!(t.formats, vec![ExportFormat::Srt, ExportFormat::Text]);
        assert_eq!(t.model.as_deref(), Some("parakeet-tdt-0.6b-v3"));
        assert_eq!(t.language.as_deref(), Some("de-DE"));
        assert_eq!(t.out_dir, Some(PathBuf::from("out")));
        assert!(t.force && !t.raw && !t.quiet);
    }

    #[test]
    fn double_dash_ends_options() {
        let Command::Transcribe(t) = ok(&["transcribe", "--md", "--", "--force", "-q"]) else {
            panic!("not transcribe");
        };
        assert_eq!(
            t.inputs,
            vec![PathBuf::from("--force"), PathBuf::from("-q")]
        );
        assert!(!t.force && !t.quiet);
        assert_eq!(t.formats, vec![ExportFormat::Markdown]);
    }
}
