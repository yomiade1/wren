//! Public types: what the formatter is told, and what it returns.

use serde::{Deserialize, Serialize};

/// How much the formatter may change what was said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolishLevel {
    /// Vocabulary substitutions and spoken punctuation only.
    Verbatim,
    /// Fillers, self-corrections, numbers, capitals and a closing full stop.
    #[default]
    Clean,
    /// `Clean`, plus the layout refinements for notes and email.
    Polished,
}

/// The kind of place the text is going. Chosen per app (see `wren-store`'s app rules).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// Terminals and code editors: the words as spoken, no sentence shaping.
    ExactWords,
    AiPrompt,
    ChatMessage,
    Email,
    MarkdownNote,
    Issue,
    PublicPost,
    Search,
    #[default]
    StandardProse,
}

impl Category {
    /// Developer substitutions ("get status" to "git status", spoken file names) apply only
    /// here, so they can never rewrite ordinary prose (finding F5).
    pub fn is_code_context(self) -> bool {
        matches!(self, Self::ExactWords)
    }

    /// Name shown in the per-app rules table.
    pub fn label(self) -> &'static str {
        match self {
            Self::ExactWords => "Exact words",
            Self::AiPrompt => "AI prompt",
            Self::ChatMessage => "Chat message",
            Self::Email => "Email",
            Self::MarkdownNote => "Markdown note",
            Self::Issue => "Issue",
            Self::PublicPost => "Public post",
            Self::Search => "Search",
            Self::StandardProse => "Standard prose",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// No tone-specific changes.
    #[default]
    Auto,
    /// No capital at the start and no closing full stop on a single line.
    VeryCasual,
    Casual,
    Neutral,
    Professional,
    /// Ends with an exclamation mark unless the sentence already ends another way.
    Enthusiastic,
}

impl Tone {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::VeryCasual => "Very casual",
            Self::Casual => "Casual",
            Self::Neutral => "Neutral",
            Self::Professional => "Professional",
            Self::Enthusiastic => "Enthusiastic",
        }
    }
}

/// A word or name Wren should spell exactly this way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub text: String,
}

impl Term {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

/// "When Wren hears `heard`, write `written`." `written` is literal text, never a pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Replacement {
    pub heard: String,
    pub written: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
}

impl Replacement {
    pub fn new(heard: impl Into<String>, written: impl Into<String>) -> Self {
        Self {
            heard: heard.into(),
            written: written.into(),
            enabled: true,
        }
    }
}

/// "When I say `trigger`, insert `expansion`." The expansion is inserted exactly as written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub trigger: String,
    pub expansion: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
}

impl Snippet {
    pub fn new(trigger: impl Into<String>, expansion: impl Into<String>) -> Self {
        Self {
            trigger: trigger.into(),
            expansion: expansion.into(),
            enabled: true,
        }
    }
}

fn enabled_by_default() -> bool {
    true
}

/// The user's terms, replacements and snippets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vocabulary {
    pub terms: Vec<Term>,
    pub replacements: Vec<Replacement>,
    pub snippets: Vec<Snippet>,
}

/// Which rules run and how the result is shaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOptions {
    pub polish: PolishLevel,
    pub category: Category,
    pub tone: Tone,
    /// Spoken language as a BCP 47 tag ("en", "en-GB", "de-DE"). Decides which spoken
    /// punctuation, fillers, correction cues and case rules apply. Never the system locale.
    pub language: String,
    pub spoken_punctuation: bool,
    pub self_corrections: bool,
    /// Only has an effect where [`Category::is_code_context`] is true.
    pub developer_terms: bool,
    /// Only has an effect when text is selected.
    pub selection_commands: bool,
    /// Correct near-misses of dictionary terms. Off by default (finding F4).
    pub fuzzy_terms: bool,
    /// Per-app option: start with a lower-case letter.
    pub lowercase_start: bool,
    /// Per-app option: leave off a closing full stop.
    pub drop_trailing_period: bool,
}

impl Default for FormatOptions {
    fn default() -> Self {
        Self {
            polish: PolishLevel::Clean,
            category: Category::StandardProse,
            tone: Tone::Auto,
            language: "en".to_owned(),
            spoken_punctuation: true,
            self_corrections: true,
            developer_terms: true,
            selection_commands: true,
            fuzzy_terms: false,
            lowercase_start: false,
            drop_trailing_period: false,
        }
    }
}

/// One utterance and what is known about where it is going.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatInput<'a> {
    /// The transcript from the speech engine. May contain [`crate::PAUSE_MARKER`].
    pub text: &'a str,
    /// Text selected in the target field, if any.
    pub selected_text: Option<&'a str>,
    /// Text just before the cursor, if known. Decides whether the result starts a sentence.
    pub preceding_text: Option<&'a str>,
    /// File names (or paths) of the project in the target window, for spoken file names.
    pub workspace_files: &'a [String],
}

impl<'a> FormatInput<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

/// What the returned text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    /// Nothing to insert: silence, or nothing but fillers.
    Empty,
    /// Formatted dictation, to insert at the cursor.
    Dictation,
    /// The utterance was a snippet trigger; the text is its expansion, untouched.
    Snippet,
    /// The utterance was a command; the text replaces the selection.
    SelectionEdit,
}

/// A rule that changed the text. The trace lists rules, never the text they changed, so it is
/// safe to store and to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    SelectionEdit,
    Snippet,
    Replacement,
    TermSpelling,
    TermCasing,
    SpokenPunctuation,
    Filler,
    SelfCorrection,
    Numbers,
    WorkTerms,
    DeveloperTerms,
    Polish,
}

impl Rule {
    pub const ALL: [Rule; 12] = [
        Rule::SelectionEdit,
        Rule::Snippet,
        Rule::Replacement,
        Rule::TermSpelling,
        Rule::TermCasing,
        Rule::SpokenPunctuation,
        Rule::Filler,
        Rule::SelfCorrection,
        Rule::Numbers,
        Rule::WorkTerms,
        Rule::DeveloperTerms,
        Rule::Polish,
    ];

    /// Stable identifier, used in history and in the test corpus.
    pub fn id(self) -> &'static str {
        match self {
            Self::SelectionEdit => "selection_edit",
            Self::Snippet => "snippet",
            Self::Replacement => "replacement",
            Self::TermSpelling => "term_spelling",
            Self::TermCasing => "term_casing",
            Self::SpokenPunctuation => "spoken_punctuation",
            Self::Filler => "filler",
            Self::SelfCorrection => "self_correction",
            Self::Numbers => "numbers",
            Self::WorkTerms => "work_terms",
            Self::DeveloperTerms => "developer_terms",
            Self::Polish => "polish",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rule| rule.id() == id)
    }

    /// Short label for the "rules applied" chips in the UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::SelectionEdit => "Selection edited",
            Self::Snippet => "Snippet",
            Self::Replacement => "Replacement",
            Self::TermSpelling => "Spelling corrected",
            Self::TermCasing => "Dictionary term",
            Self::SpokenPunctuation => "Spoken punctuation",
            Self::Filler => "Filler removed",
            Self::SelfCorrection => "Self-correction",
            Self::Numbers => "Numbers formatted",
            Self::WorkTerms => "Work terms",
            Self::DeveloperTerms => "Developer terms",
            Self::Polish => "Layout",
        }
    }
}

/// The formatted text and how it was reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatResult {
    /// The transcript exactly as it was given.
    pub original: String,
    /// The text to insert.
    pub text: String,
    pub kind: OutputKind,
    /// Rules that changed the text, in the order they first applied.
    pub trace: Vec<Rule>,
    /// The trigger of the snippet that was expanded, if one was.
    pub matched_snippet: Option<String>,
}
