//! Transcript export: plain text, Markdown, SubRip (SRT), WebVTT and JSON.
//!
//! These are pure functions from segments to text; writing files (with collision protection)
//! belongs to the caller. Subtitle cues are sanitised so that nothing in the spoken text can
//! break the file's structure (finding I6): a blank line inside a cue would end it early, and
//! `-->`, `<` and `&` have meaning in WebVTT.
//!
//! Lines end with `\n`. Timestamps come from the segments and are never estimated.

use serde::Serialize;
use wren_core::TranscriptSegment;

/// The formats Wren can export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExportFormat {
    Text,
    Markdown,
    Srt,
    WebVtt,
    Json,
}

impl ExportFormat {
    pub const ALL: [ExportFormat; 5] = [
        ExportFormat::Text,
        ExportFormat::Markdown,
        ExportFormat::Srt,
        ExportFormat::WebVtt,
        ExportFormat::Json,
    ];

    /// File extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Text => "txt",
            Self::Markdown => "md",
            Self::Srt => "srt",
            Self::WebVtt => "vtt",
            Self::Json => "json",
        }
    }

    /// Name shown on the export buttons.
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Markdown => "Markdown",
            Self::Srt => "SRT",
            Self::WebVtt => "WebVTT",
            Self::Json => "JSON",
        }
    }
}

/// A transcript and where it came from.
#[derive(Debug, Clone, Copy)]
pub struct Transcript<'a> {
    /// Name of the audio file, for titles. Not a path.
    pub source_name: &'a str,
    /// Identifier of the speech model used.
    pub engine: &'a str,
    /// Spoken language as a BCP 47 tag.
    pub language: &'a str,
    pub segments: &'a [TranscriptSegment],
}

impl Transcript<'_> {
    /// Renders the transcript in `format`.
    pub fn render(&self, format: ExportFormat) -> String {
        match format {
            ExportFormat::Text => self.text(),
            ExportFormat::Markdown => self.markdown(),
            ExportFormat::Srt => self.srt(),
            ExportFormat::WebVtt => self.webvtt(),
            ExportFormat::Json => self.json(),
        }
    }

    fn spoken(&self) -> impl Iterator<Item = &TranscriptSegment> {
        self.segments
            .iter()
            .filter(|segment| !segment.text.trim().is_empty())
    }

    /// The formatted text, one segment per line.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for segment in self.spoken() {
            out.push_str(&clean(&segment.text));
            out.push('\n');
        }
        out
    }

    pub fn markdown(&self) -> String {
        let mut out = format!("# Transcript of {}\n\n", inline_code(self.source_name));
        for segment in self.spoken() {
            out.push_str(&clean(&segment.text));
            out.push_str("\n\n");
        }
        out.push_str("## Timestamps\n\n");
        for segment in self.spoken() {
            let (start, _) = span(segment);
            out.push_str(&format!(
                "- `{}` {}\n",
                timestamp(start, '.'),
                one_line(&segment.text)
            ));
        }
        out
    }

    pub fn srt(&self) -> String {
        let mut out = String::new();
        for (index, segment) in self.spoken().enumerate() {
            let (start, end) = span(segment);
            out.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                index + 1,
                timestamp(start, ','),
                timestamp(end, ','),
                // SRT has no escape syntax; the arrow is the one sequence that confuses parsers.
                cue_lines(&segment.text).replace("-->", "->")
            ));
        }
        out
    }

    pub fn webvtt(&self) -> String {
        let mut out = String::from("WEBVTT\n\n");
        for segment in self.spoken() {
            let (start, end) = span(segment);
            let text = cue_lines(&segment.text)
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            out.push_str(&format!(
                "{} --> {}\n{}\n\n",
                timestamp(start, '.'),
                timestamp(end, '.'),
                text
            ));
        }
        out
    }

    pub fn json(&self) -> String {
        #[derive(Serialize)]
        struct Document<'a> {
            format: &'static str,
            version: u32,
            source: &'a str,
            engine: &'a str,
            language: &'a str,
            text: String,
            segments: Vec<Piece<'a>>,
        }
        #[derive(Serialize)]
        struct Piece<'a> {
            index: usize,
            start_ms: u64,
            end_ms: u64,
            start: String,
            end: String,
            raw_text: &'a str,
            text: &'a str,
        }
        let document = Document {
            format: "wren-transcript",
            version: 1,
            source: self.source_name,
            engine: self.engine,
            language: self.language,
            text: self.text().trim_end().to_owned(),
            segments: self
                .segments
                .iter()
                .enumerate()
                .map(|(index, segment)| {
                    let (start, end) = span(segment);
                    Piece {
                        index,
                        start_ms: start,
                        end_ms: end,
                        start: timestamp(start, '.'),
                        end: timestamp(end, '.'),
                        raw_text: &segment.raw_text,
                        text: &segment.text,
                    }
                })
                .collect(),
        };
        // Serialising plain strings and numbers cannot fail.
        let mut out = serde_json::to_string_pretty(&document).unwrap_or_default();
        out.push('\n');
        out
    }
}

/// Start and end of a cue. A cue must end after it starts, so a zero-length or reversed
/// segment gets the shortest possible duration rather than an invalid one.
fn span(segment: &TranscriptSegment) -> (u64, u64) {
    let end = segment.end_ms.max(segment.start_ms.saturating_add(1));
    (segment.start_ms, end)
}

/// `HH:MM:SS,mmm` (SRT) or `HH:MM:SS.mmm` (WebVTT), from milliseconds.
fn timestamp(ms: u64, fraction_mark: char) -> String {
    let (hours, minutes, seconds, millis) = (
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1_000 % 60,
        ms % 1_000,
    );
    format!("{hours:02}:{minutes:02}:{seconds:02}{fraction_mark}{millis:03}")
}

fn is_unsafe_control(c: char) -> bool {
    c.is_control() && c != '\n' && c != '\t'
}

/// Removes control characters and normalises line endings; blank lines are kept.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !is_unsafe_control(*c))
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Cue text: no blank lines (a blank line ends a cue), no stray white space.
fn cue_lines(text: &str) -> String {
    clean(text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn one_line(text: &str) -> String {
    clean(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A Markdown code span that survives backticks in the content.
fn inline_code(text: &str) -> String {
    let text = one_line(text);
    let longest_run = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest_run + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transcript(segments: &[TranscriptSegment]) -> Transcript<'_> {
        Transcript {
            source_name: "standup.wav",
            engine: "test-model",
            language: "en",
            segments,
        }
    }

    #[test]
    fn subtitles_use_the_real_timestamps() {
        let segments = [TranscriptSegment::new(12_250, 13_500, "Hello.")];
        let t = transcript(&segments);
        assert_eq!(t.srt(), "1\n00:00:12,250 --> 00:00:13,500\nHello.\n\n");
        assert_eq!(
            t.webvtt(),
            "WEBVTT\n\n00:00:12.250 --> 00:00:13.500\nHello.\n\n"
        );
    }

    #[test]
    fn long_recordings_roll_over_into_hours() {
        assert_eq!(timestamp(0, ','), "00:00:00,000");
        assert_eq!(timestamp(3_723_004, ','), "01:02:03,004");
        assert_eq!(timestamp(100 * 3_600_000 + 59_999, '.'), "100:00:59.999");
    }

    /// Finding I6: "new paragraph" inside a cue used to split it in two.
    #[test]
    fn a_paragraph_break_cannot_split_a_cue() {
        let segments = [
            TranscriptSegment::new(0, 2_000, "First part.\n\nSecond part.\r\n\r\n  \nThird."),
            TranscriptSegment::new(2_000, 3_000, "Next cue."),
        ];
        let t = transcript(&segments);
        let srt = t.srt();
        assert_eq!(
            srt,
            "1\n00:00:00,000 --> 00:00:02,000\nFirst part.\nSecond part.\nThird.\n\n\
             2\n00:00:02,000 --> 00:00:03,000\nNext cue.\n\n"
        );
        // Exactly one blank line per cue, each at the end of the cue.
        assert_eq!(srt.matches("\n\n").count(), 2);
        assert_eq!(t.webvtt().matches("\n\n").count(), 3);
    }

    /// Finding I6: `<`, `&` and `-->` were written raw into WebVTT.
    #[test]
    fn webvtt_escapes_markup_and_arrows() {
        let segments = [TranscriptSegment::new(
            0,
            1_000,
            "if a < b && c --> d <v Bob>hi</v>",
        )];
        let vtt = transcript(&segments).webvtt();
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\n\
             if a &lt; b &amp;&amp; c --&gt; d &lt;v Bob&gt;hi&lt;/v&gt;\n\n"
        );
        assert_eq!(
            vtt.matches("-->").count(),
            1,
            "only the timing line has an arrow"
        );
    }

    #[test]
    fn srt_cue_text_cannot_contain_a_timing_arrow() {
        let segments = [TranscriptSegment::new(
            0,
            1_000,
            "00:00:05,000 --> 00:00:06,000\nfake",
        )];
        let srt = transcript(&segments).srt();
        assert_eq!(srt.matches("-->").count(), 1);
        assert!(srt.contains("00:00:05,000 -> 00:00:06,000\nfake"));
    }

    #[test]
    fn control_characters_are_removed() {
        let segments = [TranscriptSegment::new(
            0,
            1_000,
            "be\u{0}ll\u{7}\u{1b}[31m red\u{1f}",
        )];
        let t = transcript(&segments);
        for format in ExportFormat::ALL {
            if format == ExportFormat::Json {
                continue; // JSON carries the text as data, escaped by the encoder.
            }
            let out = t.render(format);
            assert!(!out.chars().any(is_unsafe_control), "{format:?}: {out:?}");
            assert!(out.contains("bell[31m red"), "{format:?}: {out:?}");
        }
    }

    #[test]
    fn empty_and_reversed_segments_never_make_invalid_cues() {
        let segments = [
            TranscriptSegment::new(1_000, 2_000, "   \n "),
            TranscriptSegment::new(5_000, 5_000, "Zero length."),
            TranscriptSegment::new(9_000, 8_000, "Reversed."),
        ];
        let t = transcript(&segments);
        assert_eq!(
            t.srt(),
            "1\n00:00:05,000 --> 00:00:05,001\nZero length.\n\n\
             2\n00:00:09,000 --> 00:00:09,001\nReversed.\n\n"
        );
        assert_eq!(t.text(), "Zero length.\nReversed.\n");
        assert_eq!(transcript(&[]).srt(), "");
        assert_eq!(transcript(&[]).webvtt(), "WEBVTT\n\n");
        assert_eq!(transcript(&[]).text(), "");
    }

    #[test]
    fn text_and_markdown() {
        let segments = [
            TranscriptSegment::new(0, 1_500, "Good morning."),
            TranscriptSegment::new(61_000, 62_000, "First item.\nSecond item."),
        ];
        let t = transcript(&segments);
        assert_eq!(t.text(), "Good morning.\nFirst item.\nSecond item.\n");
        assert_eq!(
            t.markdown(),
            "# Transcript of `standup.wav`\n\n\
             Good morning.\n\n\
             First item.\nSecond item.\n\n\
             ## Timestamps\n\n\
             - `00:00:00.000` Good morning.\n\
             - `00:01:01.000` First item. Second item.\n"
        );
    }

    #[test]
    fn markdown_title_survives_odd_file_names() {
        let segments = [TranscriptSegment::new(0, 1, "x")];
        let t = Transcript {
            source_name: "my `best`\nrecording``.wav",
            ..transcript(&segments)
        };
        let first_line = t
            .markdown()
            .lines()
            .next()
            .map(str::to_owned)
            .unwrap_or_default();
        assert_eq!(
            first_line,
            "# Transcript of ```my `best` recording``.wav```"
        );
    }

    #[test]
    fn json_is_valid_and_keeps_both_texts() {
        let mut segment = TranscriptSegment::new(12_250, 13_500, "Hello, \"world\".\n<b>");
        segment.raw_text = "hello world".to_owned();
        let segments = [segment];
        let json = transcript(&segments).json();
        let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(value["format"], "wren-transcript");
        assert_eq!(value["version"], 1);
        assert_eq!(value["source"], "standup.wav");
        assert_eq!(value["engine"], "test-model");
        assert_eq!(value["language"], "en");
        assert_eq!(value["segments"][0]["start_ms"], 12_250);
        assert_eq!(value["segments"][0]["end"], "00:00:13.500");
        assert_eq!(value["segments"][0]["raw_text"], "hello world");
        assert_eq!(value["segments"][0]["text"], "Hello, \"world\".\n<b>");
        assert!(json.ends_with("}\n"));
    }

    #[test]
    fn every_format_has_an_extension_and_renders() {
        let segments = [TranscriptSegment::new(0, 1_000, "Hi.")];
        let t = transcript(&segments);
        let mut extensions: Vec<_> = ExportFormat::ALL.iter().map(|f| f.extension()).collect();
        extensions.sort_unstable();
        extensions.dedup();
        assert_eq!(extensions.len(), ExportFormat::ALL.len());
        for format in ExportFormat::ALL {
            assert!(t.render(format).contains("Hi."), "{format:?}");
            assert!(!format.label().is_empty());
        }
    }
}
