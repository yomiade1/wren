//! Hesitation sounds ("um", "uh") and comma-wrapped discourse markers (", you know,").
//!
//! The sounds differ by language: "er" and "um" are German words, so they are removed only
//! from English (finding F5). A removed filler leaves a [`PAUSE_MARKER`], because a
//! hesitation is a pause; the self-correction rule relies on that.

use regex::Regex;

use crate::text::{re, Lang, PAUSE_MARKER};

fn pattern(lang: Lang) -> &'static Regex {
    match lang {
        Lang::En => re!(r"(?i)\b(?:u+m+|u+h+m*|e+r+m*|h+m+)\b"),
        Lang::De => re!(r"(?i)\b(?:ä+h+m*|ö+h+m*|h+m+)\b"),
        Lang::Fr => re!(r"(?i)\b(?:eu+h+|heu+|h+m+)\b"),
        Lang::Es => re!(r"(?i)\b(?:e+h+|h+m+|m+m+)\b"),
        Lang::Turkic | Lang::Other => re!(r"(?i)\b(?:h+m+|u+h+m+)\b"),
    }
}

const BLANKS: [char; 2] = [' ', '\t'];

fn is_sentence_end(c: char) -> bool {
    matches!(c, '.' | '!' | '?')
}

/// True when the clause that ends at the end of `before` is a single word ("Well", "So").
/// Its comma is then worth keeping after the filler goes.
fn clause_is_one_word(before: &str) -> bool {
    let clause_start = before
        .rfind(|c: char| {
            is_sentence_end(c) || matches!(c, ',' | ';' | ':' | '\n') || c == PAUSE_MARKER
        })
        .map_or(0, |index| index + 1);
    before[clause_start..].split_whitespace().count() == 1
}

/// Removes fillers. Returns `None` when nothing changed.
pub(crate) fn remove(text: &str, lang: Lang) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut changed = false;

    for found in pattern(lang).find_iter(text) {
        if found.start() < last {
            continue;
        }
        let word = found.as_str();
        // "ER" and "UM" in capitals are abbreviations, not hesitations.
        let shouting = word.chars().count() >= 2 && word.chars().all(char::is_uppercase);
        let glued = text[..found.start()].ends_with(['-', '\'', '’'])
            || text[found.end()..].starts_with(['-', '\'', '’']);
        if shouting || glued {
            continue;
        }

        out.push_str(&text[last..found.start()]);
        while out.ends_with(BLANKS) {
            out.pop();
        }
        let lead_comma = out.ends_with(',');
        let at_start = out.is_empty() || out.ends_with(is_sentence_end) || out.ends_with('\n');

        let after = text[found.end()..].trim_start_matches(BLANKS);
        let mut rest = text.len() - after.len();
        let trailing = if after.starts_with("...") {
            3
        } else if after.starts_with('…') {
            '…'.len_utf8()
        } else if after.starts_with(',') {
            1
        } else {
            0
        };
        let ends_sentence = after.chars().next().is_some_and(is_sentence_end) && trailing == 0;
        let skip_blanks = |from: usize| text.len() - text[from..].trim_start_matches(BLANKS).len();

        if at_start {
            // Drop the filler and whatever punctuation hung on it.
            rest += if ends_sentence { 1 } else { trailing };
            rest = skip_blanks(rest);
            if !out.is_empty() && !out.ends_with('\n') && rest < text.len() {
                out.push(' ');
            }
        } else if ends_sentence {
            // "I'm not sure, um." keeps the full stop and loses the comma.
            if lead_comma {
                out.pop();
            }
        } else {
            let keep_lead_comma =
                lead_comma && (trailing == 0 || clause_is_one_word(&out[..out.len() - 1]));
            if lead_comma && !keep_lead_comma {
                out.pop();
            }
            rest = skip_blanks(rest + trailing);
            if rest < text.len() {
                if !keep_lead_comma {
                    out.push(PAUSE_MARKER);
                }
                out.push(' ');
            }
        }
        last = rest;
        changed = true;
    }
    out.push_str(&text[last..]);

    if lang == Lang::En {
        if let Some(without_markers) = remove_discourse_markers(&out) {
            out = without_markers;
            changed = true;
        }
    }
    changed.then_some(out)
}

/// ", you know," ", like," and ", basically," between commas.
fn remove_discourse_markers(text: &str) -> Option<String> {
    let pattern = re!(r"(?i),\s*(?:you know|like|basically)\s*,\s*");
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for found in pattern.find_iter(text) {
        out.push_str(&text[last..found.start()]);
        if clause_is_one_word(&out) {
            out.push(',');
        }
        out.push(' ');
        last = found.end();
    }
    if last == 0 {
        return None;
    }
    out.push_str(&text[last..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(text: &str, lang: Lang) -> String {
        remove(text, lang)
            .unwrap_or_else(|| text.to_owned())
            .replace(PAUSE_MARKER, "|")
    }

    #[test]
    fn english_fillers_leave_a_pause() {
        assert_eq!(
            clean("um I think uh we should", Lang::En),
            "I think| we should"
        );
        assert_eq!(
            clean("I think, uh, we should", Lang::En),
            "I think| we should"
        );
        assert_eq!(clean("Well, um, I disagree", Lang::En), "Well, I disagree");
        assert_eq!(clean("I'm not sure, um.", Lang::En), "I'm not sure.");
        assert_eq!(clean("um", Lang::En), "");
    }

    #[test]
    fn german_words_survive_in_german() {
        assert_eq!(clean("er kommt um drei", Lang::De), "er kommt um drei");
        assert_eq!(clean("äh ja", Lang::De), "ja");
    }

    #[test]
    fn real_words_are_not_fillers() {
        assert_eq!(
            clean("the ER and the umbrella", Lang::En),
            "the ER and the umbrella"
        );
        assert_eq!(clean("uh-oh", Lang::En), "uh-oh");
    }
}
