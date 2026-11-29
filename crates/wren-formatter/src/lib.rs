//! Pure text rules applied to a transcript before insertion. Platform-neutral.
//!
//! One entry point, [`format`]. The same words and options always give the same text; nothing
//! here reads the clock, the file system or the system locale, and no language model is
//! involved. Behaviour is pinned by the table of cases in `tests/corpus.json`.
//!
//! Order of the rules:
//!
//! 1. A selection command, if text is selected and the whole utterance is a command.
//! 2. A snippet, if the whole utterance is its trigger. The expansion is returned untouched.
//! 3. The user's vocabulary inside the utterance: snippets, replacements, dictionary terms.
//!    What the user wrote is literal and hidden from every later rule.
//! 4. Spoken punctuation.
//! 5. In terminals and editors ([`Category::ExactWords`]): developer substitutions, then stop.
//!    At [`PolishLevel::Verbatim`]: stop.
//! 6. Fillers, self-corrections, numbers, work terms.
//! 7. Capitals, closing punctuation, per-app options, and the `Polished` layouts.

mod corrections;
mod developer;
mod fillers;
mod finalize;
mod numbers;
mod punctuation;
mod selection;
mod text;
mod types;
mod vocab;
mod work_terms;

pub use text::PAUSE_MARKER;
pub use types::{
    Category, FormatInput, FormatOptions, FormatResult, OutputKind, PolishLevel, Replacement, Rule,
    Snippet, Term, Tone, Vocabulary,
};

use text::{is_token, tidy, Lang, Protected};

/// Formats one utterance.
pub fn format(
    input: &FormatInput<'_>,
    options: &FormatOptions,
    vocabulary: &Vocabulary,
) -> FormatResult {
    let lang = Lang::parse(&options.language);
    let mut result = FormatResult {
        original: input.text.to_owned(),
        text: String::new(),
        kind: OutputKind::Empty,
        trace: Vec::new(),
        matched_snippet: None,
    };

    // Private-use characters are the formatter's own stand-ins; none may come in from outside.
    let cleaned: String = input.text.chars().filter(|c| !is_token(*c)).collect();
    let spoken = cleaned.replace(PAUSE_MARKER, " ");
    let spoken = spoken.trim();
    if spoken.is_empty() {
        return result;
    }

    // 1. Selection command.
    let selection = input.selected_text.filter(|s| !s.trim().is_empty());
    if let (true, Some(selection)) = (options.selection_commands, selection) {
        if let Some(command) = selection::parse(spoken) {
            result.text = selection::apply(command, selection, lang);
            result.kind = OutputKind::SelectionEdit;
            result.trace.push(Rule::SelectionEdit);
            return result;
        }
    }

    // 2. A snippet said on its own.
    if let Some(snippet) = vocab::standalone_snippet(spoken, &vocabulary.snippets, lang) {
        result.text = snippet.expansion.clone();
        result.kind = OutputKind::Snippet;
        result.trace.push(Rule::Snippet);
        result.matched_snippet = Some(snippet.trigger.clone());
        return result;
    }

    let mut trace = Trace::default();
    let mut protected = Protected::default();
    let mut text = cleaned.trim().to_owned();

    // 3. Vocabulary inside the utterance.
    result.matched_snippet =
        vocab::inline_snippets(&mut text, &vocabulary.snippets, lang, &mut protected);
    trace.note(Rule::Snippet, result.matched_snippet.is_some());
    let replaced = vocab::replacements(&mut text, &vocabulary.replacements, lang, &mut protected);
    trace.note(Rule::Replacement, replaced);
    if options.fuzzy_terms {
        let corrected = vocab::term_spelling(&mut text, &vocabulary.terms, lang, &mut protected);
        trace.note(Rule::TermSpelling, corrected);
    }
    let recased = vocab::term_casing(&mut text, &vocabulary.terms, lang, &mut protected);
    trace.note(Rule::TermCasing, recased);

    // 4. Spoken punctuation.
    if options.spoken_punctuation {
        trace.apply(Rule::SpokenPunctuation, &mut text, |t| {
            punctuation::apply(t, lang)
        });
    }

    let exact = options.category == Category::ExactWords;
    if exact || options.polish == PolishLevel::Verbatim {
        // 5. The words as spoken.
        if exact && options.developer_terms && options.category.is_code_context() {
            trace.apply(Rule::DeveloperTerms, &mut text, |t| {
                developer::apply(t, input.workspace_files)
            });
        }
        text = tidy(&text.replace(PAUSE_MARKER, " "));
    } else {
        // 6. Clean-up.
        trace.apply(Rule::Filler, &mut text, |t| fillers::remove(t, lang));
        if options.self_corrections {
            trace.apply(Rule::SelfCorrection, &mut text, |t| {
                corrections::apply(t, lang)
            });
        }
        text = text.replace(PAUSE_MARKER, " ");
        if lang == Lang::En {
            trace.apply(Rule::Numbers, &mut text, numbers::convert);
        }
        trace.apply(Rule::WorkTerms, &mut text, |t| work_terms::apply(t, lang));

        // 7. Shape.
        text = finalize::finalize(&text, options, lang, input.preceding_text, &protected);
        if options.polish == PolishLevel::Polished {
            trace.apply(Rule::Polish, &mut text, |t| {
                finalize::polish(t, options.category, lang)
            });
        }
    }

    result.text = protected.restore(&text);
    result.kind = if result.text.is_empty() {
        OutputKind::Empty
    } else {
        OutputKind::Dictation
    };
    result.trace = trace.rules;
    result
}

/// Rules that changed the text, each listed once, in order.
#[derive(Default)]
struct Trace {
    rules: Vec<Rule>,
}

impl Trace {
    fn note(&mut self, rule: Rule, applied: bool) {
        if applied && !self.rules.contains(&rule) {
            self.rules.push(rule);
        }
    }

    /// Runs a rule that returns the new text when it changed something.
    fn apply(&mut self, rule: Rule, text: &mut String, run: impl FnOnce(&str) -> Option<String>) {
        if let Some(changed) = run(text) {
            *text = changed;
            self.note(rule, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> FormatResult {
        format(
            &FormatInput::new(text),
            &FormatOptions::default(),
            &Vocabulary::default(),
        )
    }

    #[test]
    fn original_is_kept_verbatim() {
        let result = plain("  um hello  ");
        assert_eq!(result.original, "  um hello  ");
        assert_eq!(result.text, "Hello.");
        assert_eq!(result.kind, OutputKind::Dictation);
        assert_eq!(result.trace, vec![Rule::Filler]);
    }

    #[test]
    fn silence_is_empty_not_a_full_stop() {
        for silence in ["", "  ", "\n", "\u{1F}", "um"] {
            let result = plain(silence);
            assert_eq!(result.text, "", "{silence:?}");
            assert_eq!(result.kind, OutputKind::Empty, "{silence:?}");
        }
    }

    #[test]
    fn rule_ids_are_unique_and_round_trip() {
        for rule in Rule::ALL {
            assert_eq!(Rule::from_id(rule.id()), Some(rule));
            assert!(!rule.label().is_empty());
        }
        assert_eq!(Rule::from_id("nope"), None);
    }

    #[test]
    fn same_input_same_output() {
        let text = "um wait for me at the lobby, scratch that, the cafe at three thirty p m";
        assert_eq!(plain(text), plain(text));
        assert_eq!(plain(text).text, "Wait for me at the cafe at 3:30 PM.");
    }

    #[test]
    fn serde_names_are_stable() {
        // History and settings files store these names.
        assert_eq!(
            serde_json::to_string(&Category::ExactWords).expect("serialize"),
            "\"exact_words\""
        );
        assert_eq!(
            serde_json::to_string(&Rule::SelfCorrection).expect("serialize"),
            "\"self_correction\""
        );
        let snippet: Snippet =
            serde_json::from_str(r#"{"trigger":"a b","expansion":"c"}"#).expect("deserialize");
        assert!(snippet.enabled);
    }
}
