//! Throws many odd utterances at the formatter. It must never panic, and its own internal
//! marks (pause markers, protected-text stand-ins) must never reach the output.

use wren_formatter::{
    format, Category, FormatInput, FormatOptions, PolishLevel, Replacement, Snippet, Term, Tone,
    Vocabulary, PAUSE_MARKER,
};

const PIECES: [&str; 64] = [
    "um",
    "uh,",
    "Er",
    "scratch that",
    ", scratch that,",
    "no wait",
    "I mean",
    ", I mean",
    "make that",
    "sorry",
    "never mind",
    "the",
    "a",
    "at",
    "in",
    "lobby",
    "cafe",
    "3",
    "45",
    "3.5",
    "twenty",
    "five",
    "hundred",
    "thousand",
    "million",
    "point",
    "oh",
    "percent",
    "dollars",
    "and",
    "cents",
    "p",
    "m",
    "pm",
    "first",
    "second",
    "of",
    "by",
    "over",
    "inches",
    "period",
    "comma",
    "new line",
    "new paragraph",
    "question mark",
    "colon",
    ".",
    ",",
    "?",
    "!",
    "...",
    "—",
    "-",
    ":",
    "\n",
    "dot cs",
    "dash dash",
    "camel case",
    "get status",
    "my calendar link",
    "super base",
    "İstanbul",
    "ığ",
    "日本語🙂",
];

/// Small deterministic generator, so a failure can be reproduced from its seed.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % bound
    }
}

fn vocabulary() -> Vocabulary {
    Vocabulary {
        terms: vec![
            Term::new("Supabase"),
            Term::new("iPhone"),
            Term::new("İstanbul"),
        ],
        replacements: vec![
            Replacement::new("super base", "$1 \\0 Supabase."),
            Replacement::new("cafe", ""),
            Replacement::new("ığ", "IĞ"),
        ],
        snippets: vec![
            Snippet::new("my calendar link", "https://cal.example.com/you\n"),
            Snippet::new("lobby cafe", "period comma um scratch that"),
        ],
    }
}

#[test]
fn odd_input_never_panics_or_leaks_internal_marks() {
    let vocabulary = vocabulary();
    let categories = [
        Category::StandardProse,
        Category::ExactWords,
        Category::Search,
        Category::Email,
        Category::MarkdownNote,
        Category::ChatMessage,
    ];
    let tones = [Tone::Auto, Tone::VeryCasual, Tone::Enthusiastic];
    let levels = [
        PolishLevel::Verbatim,
        PolishLevel::Clean,
        PolishLevel::Polished,
    ];
    let languages = ["en", "de", "fr", "es", "tr", "ja", ""];
    let files = vec![
        "src/LobbyCafe.cs".to_owned(),
        "weird name.rs".to_owned(),
        "noext".to_owned(),
    ];

    let mut rng = Lcg(0x5EED);
    for round in 0..20_000 {
        let mut text = String::new();
        for _ in 0..rng.next(12) {
            text.push_str(PIECES[rng.next(PIECES.len())]);
            match rng.next(6) {
                0 => text.push(PAUSE_MARKER),
                1 => {}
                2 => text.push_str("  "),
                _ => text.push(' '),
            }
        }
        let options = FormatOptions {
            polish: levels[rng.next(levels.len())],
            category: categories[rng.next(categories.len())],
            tone: tones[rng.next(tones.len())],
            language: languages[rng.next(languages.len())].to_owned(),
            fuzzy_terms: rng.next(2) == 0,
            lowercase_start: rng.next(4) == 0,
            drop_trailing_period: rng.next(4) == 0,
            ..FormatOptions::default()
        };
        let selected = (rng.next(5) == 0).then_some("Some selected text. More.");
        let preceding = match rng.next(4) {
            0 => Some("Hello"),
            1 => Some("Done.\n"),
            _ => None,
        };
        let input = FormatInput {
            text: &text,
            selected_text: selected,
            preceding_text: preceding,
            workspace_files: &files,
        };
        let result = format(&input, &options, &vocabulary);

        assert_eq!(result.original, text, "round {round}");
        let leaked = result
            .text
            .chars()
            .any(|c| c == PAUSE_MARKER || ('\u{E000}'..='\u{F8FF}').contains(&c));
        assert!(
            !leaked,
            "round {round}: internal mark in {:?} from {text:?}",
            result.text
        );
        // The same call again gives the same answer.
        assert_eq!(
            format(&input, &options, &vocabulary),
            result,
            "round {round}"
        );
    }
}

#[test]
fn very_long_input_is_handled() {
    let text = "um the meeting is at three thirty p m, scratch that, four pm period ".repeat(2_000);
    let result = format(
        &FormatInput::new(&text),
        &FormatOptions::default(),
        &Vocabulary::default(),
    );
    assert!(!result.text.is_empty());
}
