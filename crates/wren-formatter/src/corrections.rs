//! Spoken self-corrections: "at the lobby, scratch that, the cafe".
//!
//! A cue counts only after a pause: punctuation from the engine, a dash, or a
//! [`PAUSE_MARKER`]. Without one the words are ordinary speech ("we need to scratch that
//! itch", "the park I mean it was fun") and are left alone. Finding F2.
//!
//! What a cue replaces, in order of preference:
//! 1. a number, when the correction starts with one ("3 tickets, make that 4");
//! 2. everything from the last place the correction's first word was said ("at the lobby,
//!    scratch that, the cafe");
//! 3. the last prepositional phrase, when the correction starts with a preposition;
//! 4. the last word, when the correction is a single word;
//! 5. the whole sentence so far, for cues that can only mean "discard" (scratch that, no
//!    wait, never mind).
//!
//! Cues that are also ordinary phrases ("I mean", "or rather", "make that") only make the
//! small repairs 1 to 4 and only with a short correction. When no repair fits, nothing changes.

use std::ops::Range;

use regex::Regex;

use crate::numbers::is_number_word;
use crate::text::{fold, re, Lang, PAUSE_MARKER};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cue {
    /// Can only mean "discard what I just said".
    Discard,
    /// Also an ordinary phrase; repairs a phrase at most.
    Rephrase,
    /// Corrects a number and nothing else ("40, sorry, 45").
    NumberOnly,
}

struct Rules {
    pattern: &'static Regex,
    rephrase: &'static [&'static str],
    number_only: &'static [&'static str],
    prepositions: &'static [&'static str],
    /// Subject pronouns. A correction that starts with one is usually a new clause, not a
    /// repair, so a rephrasing cue does not anchor on it.
    pronouns: &'static [&'static str],
}

fn rules(lang: Lang) -> Option<Rules> {
    Some(match lang {
        Lang::En => Rules {
            pattern: re!(
                r"(?i)\b(?:scratch that|strike that|no wait|no weight|wait no|actually no|never\s?mind|make that|or rather|i mean|sorry)\b"
            ),
            rephrase: &["make that", "or rather", "i mean"],
            number_only: &["sorry"],
            prepositions: &[
                "at", "in", "on", "to", "for", "with", "from", "by", "into", "onto", "until",
                "before", "after", "about", "around",
            ],
            pronouns: &["i", "we", "you", "he", "she", "it", "they"],
        },
        Lang::De => Rules {
            pattern: re!(
                r"(?i)\b(?:streich das|streiche das|nein warte|ich meine|oder besser|oder vielmehr)\b"
            ),
            rephrase: &["ich meine", "oder besser", "oder vielmehr"],
            number_only: &[],
            prepositions: &[
                "in", "im", "am", "an", "auf", "bei", "beim", "zu", "zum", "zur", "mit", "von",
                "vom", "für", "nach", "um",
            ],
            pronouns: &["ich", "wir", "du", "er", "sie", "es", "ihr"],
        },
        Lang::Fr => Rules {
            pattern: re!(r"(?i)\b(?:en fait non|non attends|je veux dire|ou plutôt)\b"),
            rephrase: &["je veux dire", "ou plutôt"],
            number_only: &[],
            prepositions: &[
                "à", "au", "aux", "en", "dans", "sur", "chez", "avec", "pour", "de", "du",
            ],
            pronouns: &[
                "je", "nous", "tu", "vous", "il", "elle", "on", "ils", "elles",
            ],
        },
        Lang::Es => Rules {
            pattern: re!(r"(?i)\b(?:borra eso|no espera|quiero decir|o mejor dicho|mejor dicho)\b"),
            rephrase: &["quiero decir", "o mejor dicho", "mejor dicho"],
            number_only: &[],
            prepositions: &["en", "a", "al", "de", "del", "con", "para", "por"],
            pronouns: &["yo", "nosotros", "tú", "él", "ella", "ellos", "ellas"],
        },
        Lang::Turkic | Lang::Other => return None,
    })
}

fn is_gap(c: char) -> bool {
    c == ' ' || c == '\t' || c == PAUSE_MARKER
}

/// Punctuation that ends a clause wherever it stands.
fn is_soft_break(c: char) -> bool {
    matches!(c, ',' | ';' | '—' | '–' | '…' | '\n') || c == PAUSE_MARKER
}

/// Punctuation that ends a clause only when white space or the end follows ("3:30", "v1.2").
fn is_hard_break(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ':')
}

/// A word of a clause: where it is, and its bare lower-case form for comparison.
struct Word {
    range: Range<usize>,
    bare: String,
}

fn words(clause: &str, lang: Lang) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, c) in clause.char_indices().chain([(clause.len(), ' ')]) {
        match (c.is_whitespace() || c == PAUSE_MARKER, start) {
            (false, None) => start = Some(index),
            (true, Some(from)) => {
                let raw = &clause[from..index];
                let bare = raw.trim_matches(|c: char| !c.is_alphanumeric());
                if !bare.is_empty() {
                    let offset = from + raw.find(bare).unwrap_or(0);
                    out.push(Word {
                        range: offset..offset + bare.len(),
                        bare: fold(bare, lang),
                    });
                }
                start = None;
            }
            _ => {}
        }
    }
    out
}

fn is_number(word: &Word) -> bool {
    let digits = word.bare.chars().all(|c| c.is_ascii_digit() || c == '.');
    (digits && word.bare.starts_with(|c: char| c.is_ascii_digit())) || is_number_word(&word.bare)
}

/// Applies self-corrections. Returns `None` when nothing changed.
pub(crate) fn apply(text: &str, lang: Lang) -> Option<String> {
    let rules = rules(lang)?;
    let mut current = text.to_owned();
    let mut changed = false;
    let mut from = 0;
    // Every pass either consumes a cue or moves past it, so this ends; the cap is a guard.
    for _ in 0..512 {
        let Some((next, resume)) = next_repair(&current, from, &rules, lang) else {
            break;
        };
        match next {
            Some(repaired) => {
                current = repaired;
                changed = true;
                from = resume.min(current.len());
            }
            None => from = resume,
        }
    }
    changed.then_some(current)
}

/// Looks at the first cue at or after `from`. Returns the repaired text (or `None` if the cue
/// is not a correction) and where to look next.
fn next_repair(
    text: &str,
    from: usize,
    rules: &Rules,
    lang: Lang,
) -> Option<(Option<String>, usize)> {
    let found = rules.pattern.find_at(text, from)?;
    let skip = (None, found.end());
    let said = fold(&crate::text::collapse_whitespace(found.as_str()), lang);
    let cue = if rules.number_only.contains(&said.as_str()) {
        Cue::NumberOnly
    } else if rules.rephrase.contains(&said.as_str()) {
        Cue::Rephrase
    } else {
        Cue::Discard
    };

    // 1. There must be a pause straight before the cue.
    let head = &text[..found.start()];
    let before_gap = head.trim_end_matches(is_gap);
    let marker_pause = head[before_gap.len()..].contains(PAUSE_MARKER);
    let Some(mark) = before_gap.chars().next_back() else {
        return Some(skip);
    };
    let spaced_hyphen = mark == '-' && before_gap[..before_gap.len() - 1].ends_with(' ');
    let punctuated = is_soft_break(mark) || is_hard_break(mark) || spaced_hyphen;
    if !punctuated && !marker_pause {
        return Some(skip);
    }
    let said_end = if punctuated {
        before_gap.len() - mark.len_utf8()
    } else {
        before_gap.len()
    };

    // 2. What was said: the sentence up to the pause.
    let spoken = &text[..said_end];
    let sentence_start = sentence_start(spoken);
    let (prefix, said_clause) = (&text[..sentence_start], spoken[sentence_start..].trim_end());
    let said_words = words(said_clause, lang);
    if said_words.is_empty() {
        return Some(skip);
    }

    // 3. The correction: what follows the cue, up to the next break.
    let mut at = found.end();
    at += text[at..].len() - text[at..].trim_start_matches(is_gap).len();
    if let Some(c) = text[at..].chars().next() {
        if is_soft_break(c) || is_hard_break(c) || c == '-' {
            at += c.len_utf8();
        }
    }
    at += text[at..].len() - text[at..].trim_start_matches(is_gap).len();
    let correction_end = clause_end(text, at);
    let correction = text[at..correction_end].trim();
    let rest = &text[correction_end..];
    let fix_words = words(correction, lang);

    let repaired_clause = repair(
        cue,
        said_clause,
        &said_words,
        correction,
        &fix_words,
        is_hard_break(mark) && mark != ':',
        rules,
    );
    let Some(clause) = repaired_clause else {
        return Some(skip);
    };

    let mut out = String::with_capacity(text.len());
    out.push_str(prefix);
    out.push_str(&clause);
    if clause.is_empty() {
        // The sentence was discarded; drop the punctuation that would have closed it.
        let rest =
            rest.trim_start_matches(|c: char| is_hard_break(c) || is_soft_break(c) || is_gap(c));
        while out.ends_with(' ') && rest.is_empty() {
            out.pop();
        }
        out.push_str(rest);
    } else {
        out.push_str(rest);
    }
    Some((Some(out), prefix.len()))
}

/// Where the sentence containing the end of `spoken` begins.
fn sentence_start(spoken: &str) -> usize {
    let mut start = 0;
    let mut chars = spoken.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let next_is_space = chars.peek().is_some_and(|(_, n)| n.is_whitespace());
        if c == '\n' || (matches!(c, '.' | '!' | '?') && next_is_space) {
            start = index + c.len_utf8();
        }
    }
    start + (spoken[start..].len() - spoken[start..].trim_start().len())
}

/// Where the clause starting at `from` ends.
fn clause_end(text: &str, from: usize) -> usize {
    let mut chars = text[from..].char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        let next_is_space = chars.peek().is_none_or(|(_, n)| n.is_whitespace());
        let spaced_hyphen = c == '-' && next_is_space && text[..from + index].ends_with(' ');
        if is_soft_break(c) || (is_hard_break(c) && next_is_space) || spaced_hyphen {
            return from + index;
        }
    }
    text.len()
}

/// The repaired clause, or `None` when the cue should be left as ordinary speech.
fn repair(
    cue: Cue,
    said: &str,
    said_words: &[Word],
    fix: &str,
    fix_words: &[Word],
    after_full_stop: bool,
    rules: &Rules,
) -> Option<String> {
    let Some(first) = fix_words.first() else {
        // Nothing follows the cue: "bring snacks, scratch that."
        return (cue == Cue::Discard).then(String::new);
    };

    if is_number(first) {
        return repair_number(said, said_words, fix, fix_words);
    }
    if cue == Cue::NumberOnly || (cue == Cue::Rephrase && fix_words.len() > 3) {
        return None;
    }

    // Only the end of what was said is open to a small repair.
    let window = said_words.len().saturating_sub(4);
    let anchorable = cue == Cue::Discard || !starts_with_pronoun(&first.bare, rules);
    if anchorable {
        if let Some(anchor) = said_words[window..]
            .iter()
            .rev()
            .find(|word| word.bare == first.bare)
        {
            // Keep the wording up to the repeated word, in its original capitals.
            return Some(format!(
                "{}{}",
                &said[..anchor.range.end],
                &fix[first.range.end..]
            ));
        }
    }
    if rules.prepositions.contains(&first.bare.as_str()) {
        if let Some(preposition) = said_words[window..]
            .iter()
            .rev()
            .find(|word| rules.prepositions.contains(&word.bare.as_str()))
        {
            return Some(format!("{}{}", &said[..preposition.range.start], fix));
        }
    }
    if fix_words.len() == 1 {
        let last = said_words.last()?;
        let replaced = &said[last.range.clone()];
        // A capital that only came from the engine starting a new sentence is undone.
        let fix = if after_full_stop && replaced.starts_with(char::is_lowercase) {
            lower_first(fix)
        } else {
            fix.to_owned()
        };
        return Some(format!(
            "{}{}{}",
            &said[..last.range.start],
            fix,
            &said[last.range.end..]
        ));
    }
    (cue == Cue::Discard).then(|| fix.to_owned())
}

fn starts_with_pronoun(bare: &str, rules: &Rules) -> bool {
    let stem = bare.split(['\'', '’']).next().unwrap_or(bare);
    rules.pronouns.contains(&stem)
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// "Bring 3 tickets, make that 4": swaps the last number said for the corrected one.
fn repair_number(said: &str, said_words: &[Word], fix: &str, fix_words: &[Word]) -> Option<String> {
    // The last run of number words in what was said.
    let end = said_words.iter().rposition(is_number)? + 1;
    let start = said_words[..end]
        .iter()
        .rposition(|word| !is_number(word))
        .map_or(0, |index| index + 1);
    let fix_count = fix_words.iter().take_while(|word| is_number(word)).count();

    let old_tail = &said_words[end..];
    let new_tail = &fix_words[fix_count..];
    let number = &fix[..fix_words[fix_count - 1].range.end];
    let head = &said[..said_words[start].range.start];
    let said_tail = said[said_words[end - 1].range.end..].to_owned();

    // "at 3 PM, make that 4 PM": the corrected words repeat what followed the old number.
    let repeats_tail = new_tail.len() <= old_tail.len()
        && new_tail
            .iter()
            .zip(old_tail)
            .all(|(new, old)| new.bare == old.bare);
    let tail = if new_tail.is_empty() || repeats_tail {
        said_tail
    } else {
        fix[fix_words[fix_count - 1].range.end..].to_owned()
    };
    Some(format!("{head}{number}{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(text: &str) -> String {
        apply(text, Lang::En).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn a_cue_without_a_pause_is_speech() {
        assert_eq!(
            fix("we need to scratch that itch"),
            "we need to scratch that itch"
        );
        assert_eq!(
            fix("the park I mean it was fun"),
            "the park I mean it was fun"
        );
        assert_eq!(fix("scratch that"), "scratch that");
    }

    #[test]
    fn repairs_prefer_the_smallest_change() {
        assert_eq!(fix("at the lobby, scratch that, the cafe"), "at the cafe");
        assert_eq!(fix("in the lobby, no wait, at the cafe"), "at the cafe");
        assert_eq!(fix("on Tuesday, I mean Wednesday"), "on Wednesday");
        assert_eq!(fix("Call Dana, never mind, I'll do it"), "I'll do it");
        assert_eq!(fix("Bring snacks, scratch that."), "");
    }

    #[test]
    fn numbers_are_swapped_in_place() {
        assert_eq!(fix("Bring 3 tickets, make that 4"), "Bring 4 tickets");
        assert_eq!(fix("at 3 PM, make that 4 PM"), "at 4 PM");
        assert_eq!(fix("five thousand, no wait, six thousand"), "six thousand");
        assert_eq!(fix("the tickets, make that 4"), "the tickets, make that 4");
    }

    #[test]
    fn marker_pauses_count() {
        let text = format!("at the lobby{PAUSE_MARKER} scratch that{PAUSE_MARKER} the cafe");
        assert_eq!(fix(&text), "at the cafe");
    }

    #[test]
    fn earlier_sentences_are_kept() {
        assert_eq!(
            fix("Thanks. Meet Monday, scratch that, Tuesday."),
            "Thanks. Meet Tuesday."
        );
    }
}
