//! Voice commands that edit the selected text.
//!
//! A command is recognised only when it is the whole utterance (finding F1). Anything else
//! said while text is selected is ordinary dictation.

use crate::text::{collapse_whitespace, lower, re, upper, Lang};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectionCommand {
    Bullets,
    Uppercase,
    Lowercase,
}

/// "turn this into", "make it", "convert the selection to" and so on.
const LEAD: &str = r"(?:turn|make|convert|change|format|put)\s+(?:this|that|it|these|those|the selection|the selected text|the text)\s+(?:(?:in)?to\s+|as\s+|in\s+)?";

pub(crate) fn parse(utterance: &str) -> Option<SelectionCommand> {
    // Commands are English whatever the spoken language, so plain lower-casing is right.
    let mut said = collapse_whitespace(&utterance.to_lowercase());
    said = said
        .trim_matches(|c: char| ".!?,;:".contains(c) || c.is_whitespace())
        .to_owned();
    if let Some(rest) = said.strip_prefix("please ") {
        said = rest.to_owned();
    }
    if let Some(rest) = said.strip_suffix(" please") {
        said = rest.trim_end_matches(',').to_owned();
    }

    let bullets_with_lead = re!(&format!(
        r"^{LEAD}(?:a\s+)?(?:bullet(?:ed)?\s+(?:points?|list)|bullets|list)$"
    ));
    let bullets_alone = re!(r"^(?:bullet(?:ed)?\s+(?:points?|list)|bullets)$");
    let uppercase = re!(&format!(
        r"^(?:{LEAD})?(?:upper\s?case|all\s+caps|capitals|capital\s+letters)$"
    ));
    let lowercase = re!(&format!(r"^(?:{LEAD})?(?:lower\s?case|small\s+letters)$"));

    if bullets_with_lead.is_match(&said) || bullets_alone.is_match(&said) {
        Some(SelectionCommand::Bullets)
    } else if uppercase.is_match(&said) {
        Some(SelectionCommand::Uppercase)
    } else if lowercase.is_match(&said) {
        Some(SelectionCommand::Lowercase)
    } else {
        None
    }
}

pub(crate) fn apply(command: SelectionCommand, selection: &str, lang: Lang) -> String {
    match command {
        SelectionCommand::Uppercase => upper(selection, lang),
        SelectionCommand::Lowercase => lower(selection, lang),
        SelectionCommand::Bullets => bullets(selection),
    }
}

/// One bullet per line if the selection has several lines, otherwise one per sentence.
fn bullets(selection: &str) -> String {
    let lines: Vec<&str> = selection
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let items: Vec<String> = if lines.len() > 1 {
        lines.iter().map(|line| (*line).to_owned()).collect()
    } else {
        sentences(selection.trim())
    };
    items
        .iter()
        .map(|item| format!("- {}", strip_marker(item)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn strip_marker(item: &str) -> &str {
    ["- ", "* ", "• "]
        .iter()
        .find_map(|marker| item.strip_prefix(marker))
        .unwrap_or(item)
        .trim()
}

fn sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        current.push(c);
        let ends = matches!(c, '.' | '!' | '?') && chars.peek().is_some_and(|n| n.is_whitespace());
        if ends {
            push_trimmed(&mut out, &current);
            current.clear();
        }
    }
    push_trimmed(&mut out, &current);
    out
}

fn push_trimmed(out: &mut Vec<String>, sentence: &str) {
    let sentence = sentence.trim();
    if !sentence.is_empty() {
        out.push(sentence.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_utterance_commands_parse() {
        assert_eq!(parse("Bullet points."), Some(SelectionCommand::Bullets));
        assert_eq!(parse("make it a list"), Some(SelectionCommand::Bullets));
        assert_eq!(parse("ALL CAPS"), Some(SelectionCommand::Uppercase));
        assert_eq!(
            parse("put this in lower case"),
            Some(SelectionCommand::Lowercase)
        );
        assert_eq!(parse("list"), None);
        assert_eq!(parse("Listen, we need bullets"), None);
        assert_eq!(parse("a list of things"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn sentence_split_keeps_punctuation() {
        assert_eq!(sentences("One. Two! Three"), vec!["One.", "Two!", "Three"]);
        assert_eq!(sentences("v1.2 is out"), vec!["v1.2 is out"]);
    }
}
