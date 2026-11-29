//! The user's own vocabulary: snippets, replacements and dictionary terms.
//!
//! Everything the user wrote is literal and, once placed in the text, protected from every
//! later rule (findings S3 and F4).

use crate::text::{
    collapse_whitespace, find_phrase, fold, levenshtein, re, replace_ranges, Lang, Protected,
};
use crate::types::{Replacement, Snippet, Term};

fn usable(snippet: &&Snippet) -> bool {
    snippet.enabled && !snippet.trigger.trim().is_empty()
}

fn key(trigger: &str, lang: Lang) -> String {
    fold(&collapse_whitespace(trigger), lang)
}

/// The snippet the whole utterance names, if any.
///
/// Exact matches are looked for across all snippets before any near match is considered, and
/// among near matches the closest wins, so one snippet can never shadow another's exact
/// trigger (finding F4).
pub(crate) fn standalone_snippet<'a>(
    utterance: &str,
    snippets: &'a [Snippet],
    lang: Lang,
) -> Option<&'a Snippet> {
    let said = key(
        utterance
            .trim()
            .trim_end_matches(|c: char| ".!?,;:".contains(c)),
        lang,
    );
    if said.is_empty() {
        return None;
    }
    let without_lead = re!(r"^(?:please\s+)?(?:insert|add|paste|use|put in)\s+")
        .replace(&said, "")
        .into_owned();

    let candidates: Vec<(&Snippet, String, usize)> = snippets
        .iter()
        .filter(usable)
        .map(|snippet| {
            let trigger = key(&snippet.trigger, lang);
            let words = trigger.split(' ').count();
            (snippet, trigger, words)
        })
        .collect();

    let exact = candidates
        .iter()
        .find(|(_, trigger, words)| said == *trigger || (*words >= 2 && without_lead == *trigger));
    if let Some((snippet, _, _)) = exact {
        return Some(snippet);
    }

    let said_chars: Vec<char> = said.chars().collect();
    let lead_chars: Vec<char> = without_lead.chars().collect();
    candidates
        .iter()
        .filter_map(|(snippet, trigger, words)| {
            let trigger: Vec<char> = trigger.chars().collect();
            // Near matches only for longer, multi-word triggers, and in proportion to length.
            let allowed = (trigger.len() / 8).min(2);
            if *words < 2 || trigger.len() < 10 {
                return None;
            }
            let distance =
                levenshtein(&said_chars, &trigger).min(levenshtein(&lead_chars, &trigger));
            (distance <= allowed).then_some((distance, *snippet))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, snippet)| snippet)
}

/// Expands multi-word triggers spoken inside a longer utterance. Returns the first trigger
/// that matched.
pub(crate) fn inline_snippets(
    text: &mut String,
    snippets: &[Snippet],
    lang: Lang,
    protected: &mut Protected,
) -> Option<String> {
    let mut ordered: Vec<&Snippet> = snippets
        .iter()
        .filter(usable)
        .filter(|snippet| snippet.trigger.split_whitespace().count() >= 2)
        .collect();
    // Longest trigger first, so "my link for work" is not cut short by "my link".
    ordered.sort_by_key(|snippet| std::cmp::Reverse(snippet.trigger.trim().chars().count()));

    let mut matched = None;
    for snippet in ordered {
        if substitute(text, &snippet.trigger, &snippet.expansion, lang, protected) {
            matched.get_or_insert_with(|| snippet.trigger.clone());
        }
    }
    matched
}

/// Applies "heard, written" replacements. Returns whether any applied.
pub(crate) fn replacements(
    text: &mut String,
    replacements: &[Replacement],
    lang: Lang,
    protected: &mut Protected,
) -> bool {
    let mut changed = false;
    for replacement in replacements {
        if replacement.enabled && !replacement.heard.trim().is_empty() {
            changed |= substitute(
                text,
                &replacement.heard,
                &replacement.written,
                lang,
                protected,
            );
        }
    }
    changed
}

fn substitute(
    text: &mut String,
    phrase: &str,
    literal: &str,
    lang: Lang,
    protected: &mut Protected,
) -> bool {
    let ranges = find_phrase(text, phrase, lang);
    if ranges.is_empty() {
        return false;
    }
    *text = replace_ranges(text, &ranges, |_| {
        if literal.is_empty() {
            String::new()
        } else {
            protected.hide(literal)
        }
    });
    true
}

/// Gives dictionary terms their exact spelling wherever they were said. Returns whether the
/// spelling of any occurrence changed.
pub(crate) fn term_casing(
    text: &mut String,
    terms: &[Term],
    lang: Lang,
    protected: &mut Protected,
) -> bool {
    let mut ordered: Vec<&str> = terms
        .iter()
        .map(|term| term.text.trim())
        .filter(|term| term.chars().count() >= 2)
        .collect();
    ordered.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));

    let mut changed = false;
    for term in ordered {
        let ranges = find_phrase(text, term, lang);
        if ranges.is_empty() {
            continue;
        }
        changed |= ranges.iter().any(|range| &text[range.clone()] != term);
        // Hidden even when already right, so "iPhone" survives sentence capitalisation.
        *text = replace_ranges(text, &ranges, |_| protected.hide(term));
    }
    changed
}

/// How many edits a near miss of a term may have: none for short terms, where a real word
/// is always nearby ("reads" is two edits from "Redis"), then one, then two.
fn allowed_edits(term_chars: usize) -> usize {
    match term_chars {
        0..=5 => 0,
        6..=11 => 1,
        _ => 2,
    }
}

/// Corrects near misses of dictionary terms ("supabace", "super base"). Opt-in.
pub(crate) fn term_spelling(
    text: &mut String,
    terms: &[Term],
    lang: Lang,
    protected: &mut Protected,
) -> bool {
    let terms: Vec<(&str, Vec<char>)> = terms
        .iter()
        .map(|term| term.text.trim())
        .map(|term| (term, fold(term, lang).chars().collect::<Vec<char>>()))
        .filter(|(_, folded)| allowed_edits(folded.len()) > 0)
        .collect();
    if terms.is_empty() {
        return false;
    }

    let near = |heard: &[char]| -> Option<&str> {
        terms.iter().find_map(|(term, folded)| {
            let close = heard.first() == folded.first()
                && heard != folded.as_slice()
                && levenshtein(heard, folded) <= allowed_edits(folded.len());
            close.then_some(*term)
        })
    };
    let exact = |heard: &[char]| terms.iter().any(|(_, folded)| heard == folded.as_slice());

    let words: Vec<regex::Match<'_>> = re!(r"[\p{L}\p{N}]+(?:['’-][\p{L}\p{N}]+)*")
        .find_iter(text)
        .collect();
    let folded: Vec<Vec<char>> = words
        .iter()
        .map(|word| fold(word.as_str(), lang).chars().collect())
        .collect();

    let mut edits: Vec<(std::ops::Range<usize>, &str)> = Vec::new();
    let mut index = 0;
    while index < words.len() {
        // Two words that together are a term heard as one ("super base").
        if index + 1 < words.len() {
            let gap = &text[words[index].end()..words[index + 1].start()];
            let (a, b) = (&folded[index], &folded[index + 1]);
            if gap == " " && a.len() >= 2 && b.len() >= 2 && !exact(a) && !exact(b) {
                let joined: Vec<char> = a.iter().chain(b.iter()).copied().collect();
                let hit = terms.iter().find_map(|(term, target)| {
                    let close = joined.first() == target.first()
                        && levenshtein(&joined, target) <= allowed_edits(target.len());
                    close.then_some(*term)
                });
                if let Some(term) = hit {
                    edits.push((words[index].start()..words[index + 1].end(), term));
                    index += 2;
                    continue;
                }
            }
        }
        if let Some(term) = near(&folded[index]) {
            edits.push((words[index].range(), term));
        }
        index += 1;
    }
    if edits.is_empty() {
        return false;
    }

    let ranges: Vec<_> = edits.iter().map(|(range, _)| range.clone()).collect();
    let mut replacements = edits.iter().map(|(_, term)| *term);
    *text = replace_ranges(text, &ranges, |original| {
        replacements
            .next()
            .map_or_else(|| original.to_owned(), |term| protected.hide(term))
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippets(pairs: &[(&str, &str)]) -> Vec<Snippet> {
        pairs
            .iter()
            .map(|(trigger, expansion)| Snippet::new(*trigger, *expansion))
            .collect()
    }

    #[test]
    fn exact_trigger_beats_an_earlier_near_match() {
        let list = snippets(&[("send the invoice now", "A"), ("send the invoice new", "B")]);
        let hit = standalone_snippet("send the invoice new", &list, Lang::En);
        assert_eq!(hit.map(|s| s.expansion.as_str()), Some("B"));
    }

    #[test]
    fn closest_near_match_wins() {
        let list = snippets(&[("my calendar links", "far"), ("my calendar link", "near")]);
        let hit = standalone_snippet("my calender link", &list, Lang::En);
        assert_eq!(hit.map(|s| s.expansion.as_str()), Some("near"));
    }

    #[test]
    fn short_triggers_never_match_fuzzily() {
        let list = snippets(&[("sign off", "x")]);
        assert!(standalone_snippet("sign of", &list, Lang::En).is_none());
    }

    #[test]
    fn edit_budget_grows_with_term_length() {
        assert_eq!(allowed_edits(5), 0);
        assert_eq!(allowed_edits(8), 1);
        assert_eq!(allowed_edits(12), 2);
    }
}
