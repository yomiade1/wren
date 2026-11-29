//! Spoken punctuation: "comma", "period", "new paragraph".
//!
//! A punctuation word is left alone where it is plainly a noun: after an article ("a comma",
//! "the grace period"), after a word that commonly goes with it ("colonial period"), or
//! before one ("colon cancer", "period of time"). Finding F6.

use std::sync::LazyLock;

use regex::Regex;

use crate::text::{collapse_whitespace, Lang};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Text(&'static str),
    Line,
    Paragraph,
}

/// One punctuation word or phrase.
struct Entry {
    phrases: &'static [&'static str],
    mark: Mark,
    /// Words before the phrase that make it a noun.
    after: &'static [&'static str],
    /// Words following the phrase that make it a noun.
    before: &'static [&'static str],
}

struct Table {
    entries: &'static [Entry],
    /// Articles and possessives: a punctuation word straight after one is a noun.
    determiners: &'static [&'static str],
}

const EN: Table = Table {
    determiners: &[
        "a", "an", "the", "my", "your", "our", "their", "its", "each", "every", "another", "per",
    ],
    entries: &[
        Entry {
            phrases: &["new paragraph", "next paragraph"],
            mark: Mark::Paragraph,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["new line", "next line"],
            mark: Mark::Line,
            after: &[],
            before: &["of", "character", "characters"],
        },
        Entry {
            phrases: &["ellipsis", "dot dot dot"],
            mark: Mark::Text("..."),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["exclamation mark", "exclamation point"],
            mark: Mark::Text("!"),
            after: &[],
            before: &["key", "emoji", "icon"],
        },
        Entry {
            phrases: &["question mark"],
            mark: Mark::Text("?"),
            after: &["big", "huge", "giant"],
            before: &["key", "emoji", "icon", "over", "hanging"],
        },
        Entry {
            phrases: &["semi colon", "semicolon"],
            mark: Mark::Text(";"),
            after: &[],
            before: &["key"],
        },
        Entry {
            phrases: &["colon"],
            mark: Mark::Text(":"),
            after: &[
                "his",
                "her",
                "ascending",
                "descending",
                "sigmoid",
                "transverse",
            ],
            before: &[
                "cancer",
                "surgery",
                "cleanse",
                "health",
                "polyp",
                "polyps",
                "exam",
                "screening",
            ],
        },
        Entry {
            phrases: &["comma"],
            mark: Mark::Text(","),
            after: &[
                "oxford", "serial", "missing", "extra", "trailing", "leading", "inverted",
            ],
            before: &[
                "splice",
                "splices",
                "separated",
                "delimited",
                "key",
                "placement",
                "usage",
                "rule",
                "rules",
            ],
        },
        Entry {
            phrases: &["full stop", "period"],
            mark: Mark::Text("."),
            after: &[
                "time",
                "grace",
                "trial",
                "colonial",
                "waiting",
                "notice",
                "billing",
                "pay",
                "rest",
                "probation",
                "probationary",
                "reporting",
                "review",
                "comment",
                "incubation",
                "transition",
                "class",
                "lunch",
                "free",
                "first",
                "second",
                "third",
                "fourth",
                "last",
                "next",
                "same",
                "long",
                "short",
                "brief",
                "extended",
                "entire",
                "whole",
                "early",
                "late",
                "later",
                "busy",
                "quiet",
                "difficult",
                "holiday",
                "accounting",
                "fiscal",
                "historical",
                "medieval",
                "victorian",
                "classical",
                "modern",
                "interim",
                "performance",
                "evaluation",
                "enrollment",
                "recovery",
                "retention",
                "refund",
                "return",
                "warranty",
                "payback",
                "holding",
                "blackout",
                "peak",
                "dry",
                "cooling",
                "menstrual",
                "complete",
                "dead",
            ],
            before: &[
                "of", "piece", "pieces", "drama", "dramas", "costume", "costumes",
            ],
        },
    ],
};

const DE: Table = Table {
    determiners: &[
        "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "kein",
        "keinen", "dieser", "diesen", "diesem", "dieses", "jeder", "jeden", "jedem", "zum", "im",
        "am", "vom", "beim", "mein", "dein", "sein", "ihr", "unser",
    ],
    entries: &[
        Entry {
            phrases: &["neuer absatz"],
            mark: Mark::Paragraph,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["neue zeile"],
            mark: Mark::Line,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["ausrufezeichen"],
            mark: Mark::Text("!"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["fragezeichen"],
            mark: Mark::Text("?"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["semikolon", "strichpunkt"],
            mark: Mark::Text(";"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["doppelpunkt"],
            mark: Mark::Text(":"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["komma"],
            mark: Mark::Text(","),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["punkt"],
            mark: Mark::Text("."),
            after: &[],
            before: &[],
        },
    ],
};

// French and Spanish have no bare full-stop word: "point" and "punto" are too common as
// ordinary nouns. The engine's own punctuation covers sentence ends.
const FR: Table = Table {
    determiners: &[
        "un", "une", "le", "la", "les", "des", "ce", "cette", "chaque", "sa", "son", "ma", "mon",
        "notre",
    ],
    entries: &[
        Entry {
            phrases: &["nouveau paragraphe"],
            mark: Mark::Paragraph,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["nouvelle ligne", "à la ligne"],
            mark: Mark::Line,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["points de suspension"],
            mark: Mark::Text("..."),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["point d'exclamation"],
            mark: Mark::Text("!"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["point d'interrogation"],
            mark: Mark::Text("?"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["point-virgule", "point virgule"],
            mark: Mark::Text(";"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["deux-points", "deux points"],
            mark: Mark::Text(":"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["virgule"],
            mark: Mark::Text(","),
            after: &[],
            before: &[],
        },
    ],
};

const ES: Table = Table {
    determiners: &[
        "un", "una", "el", "la", "los", "las", "en", "de", "del", "su", "mi",
    ],
    entries: &[
        Entry {
            phrases: &["nuevo párrafo"],
            mark: Mark::Paragraph,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["nueva línea"],
            mark: Mark::Line,
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["puntos suspensivos"],
            mark: Mark::Text("..."),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["signo de exclamación"],
            mark: Mark::Text("!"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["signo de interrogación"],
            mark: Mark::Text("?"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["punto y coma"],
            mark: Mark::Text(";"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["dos puntos"],
            mark: Mark::Text(":"),
            after: &[],
            before: &[],
        },
        Entry {
            phrases: &["coma"],
            mark: Mark::Text(","),
            after: &[],
            before: &[],
        },
    ],
};

fn pattern_for(table: &Table) -> Regex {
    let mut phrases: Vec<&str> = table
        .entries
        .iter()
        .flat_map(|entry| entry.phrases.iter().copied())
        .collect();
    // Longest first, so "semi colon" is tried before "colon".
    phrases.sort_by_key(|phrase| std::cmp::Reverse(phrase.len()));
    let alternatives: Vec<String> = phrases
        .iter()
        .map(|phrase| {
            regex::escape(phrase)
                .replace(' ', r"\s+")
                .replace('\'', "['’]")
        })
        .collect();
    Regex::new(&format!(r"(?i)\b(?:{})\b", alternatives.join("|")))
        .expect("punctuation table builds a valid pattern")
}

fn table_for(lang: Lang) -> Option<(&'static Table, &'static Regex)> {
    static EN_RE: LazyLock<Regex> = LazyLock::new(|| pattern_for(&EN));
    static DE_RE: LazyLock<Regex> = LazyLock::new(|| pattern_for(&DE));
    static FR_RE: LazyLock<Regex> = LazyLock::new(|| pattern_for(&FR));
    static ES_RE: LazyLock<Regex> = LazyLock::new(|| pattern_for(&ES));
    match lang {
        Lang::En => Some((&EN, &EN_RE)),
        Lang::De => Some((&DE, &DE_RE)),
        Lang::Fr => Some((&FR, &FR_RE)),
        Lang::Es => Some((&ES, &ES_RE)),
        Lang::Turkic | Lang::Other => None,
    }
}

fn is_word_part(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '’' || c == '-'
}

/// The word directly before `at`, with only spaces between, and where it starts.
fn word_before(text: &str, at: usize) -> Option<(usize, String)> {
    let head = text[..at].trim_end_matches([' ', '\t']);
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word_part(*c))
        .last()
        .map(|(index, _)| index)?;
    Some((start, head[start..].to_lowercase()))
}

/// The word directly after `at`, with only spaces between, and where it ends.
fn word_after(text: &str, at: usize) -> Option<(usize, String)> {
    let tail = &text[at..];
    let trimmed = tail.trim_start_matches([' ', '\t']);
    let offset = at + (tail.len() - trimmed.len());
    let len: usize = trimmed
        .chars()
        .take_while(|c| is_word_part(*c))
        .map(char::len_utf8)
        .sum();
    (len > 0).then(|| (offset + len, trimmed[..len].to_lowercase()))
}

/// Replaces spoken punctuation. Returns `None` when nothing changed.
pub(crate) fn apply(text: &str, lang: Lang) -> Option<String> {
    let (table, pattern) = table_for(lang)?;
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    // Words up to here belong to a phrase already judged to be a noun ("period of time"),
    // so they cannot make the next punctuation word a noun as well.
    let mut shielded_to = 0;
    let mut changed = false;

    for found in pattern.find_iter(text) {
        if found.start() < last {
            continue;
        }
        let said = collapse_whitespace(&found.as_str().to_lowercase()).replace('’', "'");
        let Some(entry) = table
            .entries
            .iter()
            .find(|entry| entry.phrases.contains(&said.as_str()))
        else {
            continue;
        };

        let previous = word_before(text, found.start()).filter(|(start, _)| *start >= shielded_to);
        let next = word_after(text, found.end());
        let noun_by_previous = previous.as_ref().is_some_and(|(_, word)| {
            table.determiners.contains(&word.as_str()) || entry.after.contains(&word.as_str())
        });
        let noun_by_next = next
            .as_ref()
            .is_some_and(|(_, word)| entry.before.contains(&word.as_str()));
        if noun_by_previous || noun_by_next {
            if let Some((end, _)) = next.filter(|_| noun_by_next) {
                // Shield the following word and the one after it: "period [of time]".
                shielded_to = word_after(text, end).map_or(end, |(end, _)| end);
            }
            continue;
        }

        out.push_str(&text[last..found.start()]);
        let mut rest = found.end();
        match entry.mark {
            Mark::Text(mark) => {
                trim_blanks(&mut out);
                // Punctuation the engine wrote around the spoken word is replaced by it.
                if out.ends_with([',', ';', ':', '.', '!', '?']) && !out.ends_with("..") {
                    out.pop();
                    trim_blanks(&mut out);
                }
                out.push_str(mark);
                rest += punctuation_len(&text[rest..]);
                let tail = &text[rest..];
                let blanks = tail.len() - tail.trim_start_matches([' ', '\t']).len();
                if blanks > 0 {
                    rest += blanks;
                    if !text[rest..].starts_with('\n') && rest < text.len() {
                        out.push(' ');
                    }
                }
            }
            Mark::Line | Mark::Paragraph => {
                trim_blanks(&mut out);
                out.push_str(if entry.mark == Mark::Line {
                    "\n"
                } else {
                    "\n\n"
                });
                rest += punctuation_len(&text[rest..]);
                let tail = &text[rest..];
                rest += tail.len() - tail.trim_start().len();
            }
        }
        last = rest;
        changed = true;
    }

    if !changed {
        return None;
    }
    out.push_str(&text[last..]);
    Some(out)
}

fn trim_blanks(out: &mut String) {
    while out.ends_with([' ', '\t']) {
        out.pop();
    }
}

/// Length of any punctuation the engine put straight after a spoken punctuation word.
fn punctuation_len(tail: &str) -> usize {
    tail.chars()
        .take_while(|c| ",;:.!?".contains(*c))
        .map(char::len_utf8)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en(text: &str) -> String {
        apply(text, Lang::En).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn marks_replace_words_and_engine_punctuation() {
        assert_eq!(en("hello comma world period"), "hello, world.");
        assert_eq!(en("Hello comma, world period."), "Hello, world.");
        assert_eq!(en("Are you sure? Question mark."), "Are you sure?");
        assert_eq!(
            en("one new line two new paragraph three"),
            "one\ntwo\n\nthree"
        );
    }

    #[test]
    fn nouns_are_left_alone() {
        assert_eq!(en("the colonial period"), "the colonial period");
        assert_eq!(en("a long period of time period"), "a long period of time.");
        assert_eq!(en("colon cancer"), "colon cancer");
        assert_eq!(en("semi colon"), ";");
    }

    #[test]
    fn languages_without_a_table_are_untouched() {
        assert!(apply("nokta virgül", Lang::Turkic).is_none());
        assert!(apply("hello comma", Lang::De).is_none());
    }

    #[test]
    fn every_table_compiles() {
        for lang in [Lang::En, Lang::De, Lang::Fr, Lang::Es] {
            assert!(table_for(lang).is_some());
            let _ = apply("x", lang);
        }
    }
}
