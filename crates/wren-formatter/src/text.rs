//! Shared text helpers: language, case folding, literal phrase search, protected spans.
//!
//! Nothing here consults the operating system's locale. Case rules follow the spoken language
//! passed in by the caller, so a Turkish Windows cannot change how English is matched (F6).

use std::ops::Range;

/// Declares a pattern that is compiled once, on first use.
macro_rules! re {
    ($pattern:expr) => {{
        static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new($pattern).expect("static pattern is valid")
        });
        &*RE
    }};
}
pub(crate) use re;

/// Marks a pause in the transcript. A speech engine that knows word timings can insert it
/// where the speaker stopped; the formatter also leaves one where it removes a filler.
/// It never reaches the output.
pub const PAUSE_MARKER: char = '\u{1F}';

/// The spoken languages the rule tables know about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lang {
    En,
    De,
    Fr,
    Es,
    /// Turkish and Azerbaijani: dotted and dotless i are different letters.
    Turkic,
    Other,
}

impl Lang {
    pub(crate) fn parse(tag: &str) -> Self {
        let primary = tag
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match primary.as_str() {
            "" | "en" => Self::En,
            "de" => Self::De,
            "fr" => Self::Fr,
            "es" => Self::Es,
            "tr" | "az" => Self::Turkic,
            _ => Self::Other,
        }
    }

    pub(crate) fn is_turkic(self) -> bool {
        self == Self::Turkic
    }
}

/// Lower-cases one character for comparison.
pub(crate) fn fold_char(c: char, lang: Lang) -> char {
    if lang.is_turkic() {
        match c {
            'I' => return 'ı',
            'İ' => return 'i',
            _ => {}
        }
    }
    c.to_lowercase().next().unwrap_or(c)
}

/// Lower-cases a string for comparison.
pub(crate) fn fold(s: &str, lang: Lang) -> String {
    s.chars().map(|c| fold_char(c, lang)).collect()
}

pub(crate) fn upper(s: &str, lang: Lang) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push_upper(&mut out, c, lang);
    }
    out
}

pub(crate) fn lower(s: &str, lang: Lang) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        push_lower(&mut out, c, lang);
    }
    out
}

pub(crate) fn push_upper(out: &mut String, c: char, lang: Lang) {
    if lang.is_turkic() && c == 'i' {
        out.push('İ');
    } else {
        out.extend(c.to_uppercase());
    }
}

pub(crate) fn push_lower(out: &mut String, c: char, lang: Lang) {
    if lang.is_turkic() && c == 'I' {
        out.push('ı');
    } else if lang.is_turkic() && c == 'İ' {
        out.push('i');
    } else {
        out.extend(c.to_lowercase());
    }
}

/// Upper-cases the first character and leaves the rest alone.
pub(crate) fn upper_first(s: &str, lang: Lang) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(s.len());
    push_upper(&mut out, first, lang);
    out.push_str(chars.as_str());
    out
}

/// Upper-case first letter, lower-case rest ("engine" to "Engine").
pub(crate) fn capitalize_word(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(crate) fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Edit distance between two character sequences.
pub(crate) fn levenshtein(a: &[char], b: &[char]) -> usize {
    if a.is_empty() {
        return b.len();
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

pub(crate) fn levenshtein_str(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    levenshtein(&a, &b)
}

/// Finds `needle` in `haystack` as a whole phrase, ignoring case, and returns the byte ranges.
///
/// The needle is literal: no character in it is special (finding S3). A run of white space in
/// the needle matches any run of white space. A match must not start or end in the middle of
/// a word, judged only at the ends of the needle that are themselves word characters, so
/// "c++" and "(beta)" can be found.
pub(crate) fn find_phrase(haystack: &str, needle: &str, lang: Lang) -> Vec<Range<usize>> {
    // `None` stands for "one or more white-space characters".
    let mut pattern: Vec<Option<char>> = Vec::new();
    for c in needle.trim().chars() {
        if c.is_whitespace() {
            if pattern.last() != Some(&None) {
                pattern.push(None);
            }
        } else {
            pattern.push(Some(fold_char(c, lang)));
        }
    }
    let (Some(Some(first)), Some(Some(last))) = (pattern.first(), pattern.last()) else {
        return Vec::new();
    };
    let (first_is_word, last_is_word) = (is_word_char(*first), is_word_char(*last));

    let chars: Vec<(usize, char)> = haystack.char_indices().collect();
    let byte_at = |index: usize| chars.get(index).map_or(haystack.len(), |(byte, _)| *byte);
    let mut found = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        if let Some(end) = match_at(&chars, start, &pattern, lang) {
            let before_ok = !first_is_word || start == 0 || !is_word_char(chars[start - 1].1);
            let after_ok = !last_is_word || end == chars.len() || !is_word_char(chars[end].1);
            if before_ok && after_ok {
                found.push(byte_at(start)..byte_at(end));
                start = end;
                continue;
            }
        }
        start += 1;
    }
    found
}

fn match_at(
    chars: &[(usize, char)],
    start: usize,
    pattern: &[Option<char>],
    lang: Lang,
) -> Option<usize> {
    let mut at = start;
    for part in pattern {
        match part {
            Some(expected) => {
                let (_, actual) = chars.get(at)?;
                if fold_char(*actual, lang) != *expected {
                    return None;
                }
                at += 1;
            }
            None => {
                let run = chars[at..]
                    .iter()
                    .take_while(|(_, c)| c.is_whitespace())
                    .count();
                if run == 0 {
                    return None;
                }
                at += run;
            }
        }
    }
    Some(at)
}

/// Replaces every range with the string its closure returns. Ranges must be sorted and
/// must not overlap.
pub(crate) fn replace_ranges(
    text: &str,
    ranges: &[Range<usize>],
    mut replacement: impl FnMut(&str) -> String,
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for range in ranges {
        out.push_str(&text[last..range.start]);
        out.push_str(&replacement(&text[range.clone()]));
        last = range.end;
    }
    out.push_str(&text[last..]);
    out
}

const FIRST_TOKEN: u32 = 0xE000;
const LAST_TOKEN: u32 = 0xF8FF;

/// True for the private-use characters that stand in for protected text.
pub(crate) fn is_token(c: char) -> bool {
    (FIRST_TOKEN..=LAST_TOKEN).contains(&(c as u32))
}

/// Text the user wrote themselves (snippet expansions, replacements, dictionary terms).
///
/// Each piece is swapped for a single private-use character while the rules run and put back
/// at the end, so no later rule can read or change it (finding F4).
#[derive(Debug, Default)]
pub(crate) struct Protected {
    items: Vec<String>,
}

impl Protected {
    /// Returns the stand-in for `literal`. If the table is full the literal is returned
    /// as is; it is then ordinary text.
    pub(crate) fn hide(&mut self, literal: &str) -> String {
        let code = FIRST_TOKEN + self.items.len() as u32;
        match char::from_u32(code).filter(|_| code <= LAST_TOKEN) {
            Some(token) => {
                self.items.push(literal.to_owned());
                token.to_string()
            }
            None => literal.to_owned(),
        }
    }

    pub(crate) fn get(&self, token: char) -> Option<&str> {
        let index = (token as u32).checked_sub(FIRST_TOKEN)? as usize;
        self.items.get(index).map(String::as_str)
    }

    /// Puts every protected piece back.
    pub(crate) fn restore(&self, text: &str) -> String {
        if self.items.is_empty() {
            return text.to_owned();
        }
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            match self.get(c) {
                Some(literal) => out.push_str(literal),
                None => out.push(c),
            }
        }
        out
    }

    /// The last character a reader would see, looking through stand-ins.
    pub(crate) fn last_visible(&self, text: &str) -> Option<char> {
        for c in text.chars().rev() {
            match self.get(c) {
                Some(literal) => {
                    if let Some(last) = literal.chars().next_back() {
                        return Some(last);
                    }
                }
                None => return Some(c),
            }
        }
        None
    }
}

/// Collapses runs of spaces, removes spaces before closing punctuation and at line ends.
pub(crate) fn tidy(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    for (index, &c) in chars.iter().enumerate() {
        match c {
            ' ' | '\t' => {
                if !out.is_empty() && !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
            }
            '\r' => {}
            '\n' => {
                trim_spaces(&mut out);
                out.push('\n');
            }
            ',' | '.' | ';' | ':' | '!' | '?' => {
                let next = chars.get(index + 1).copied();
                let closes = next.is_none_or(|n| n.is_whitespace() || ".,;:!?".contains(n));
                if closes && out.ends_with(' ') {
                    let before = out.trim_end_matches(' ');
                    // Keep the space when the line would otherwise start with the mark.
                    if !before.is_empty() && !before.ends_with('\n') {
                        trim_spaces(&mut out);
                    }
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.trim().to_owned()
}

fn trim_spaces(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_tags_map_to_rule_tables() {
        assert_eq!(Lang::parse("en-GB"), Lang::En);
        assert_eq!(Lang::parse("DE_de"), Lang::De);
        assert_eq!(Lang::parse("tr-TR"), Lang::Turkic);
        assert_eq!(Lang::parse("ja"), Lang::Other);
        assert_eq!(Lang::parse(""), Lang::En);
    }

    #[test]
    fn folding_follows_the_language_not_the_machine() {
        assert_eq!(fold("INSERT", Lang::En), "insert");
        assert_eq!(fold("INSERT", Lang::Turkic), "ınsert");
        assert_eq!(fold("İSTANBUL", Lang::Turkic), "istanbul");
        assert_eq!(upper("istanbul", Lang::Turkic), "İSTANBUL");
        assert_eq!(upper("istanbul", Lang::En), "ISTANBUL");
    }

    #[test]
    fn levenshtein_counts_edits() {
        assert_eq!(levenshtein_str("", "abc"), 3);
        assert_eq!(levenshtein_str("reads", "redis"), 2);
        assert_eq!(levenshtein_str("snicket", "snippet"), 2);
        assert_eq!(levenshtein_str("same", "same"), 0);
    }

    #[test]
    fn phrases_are_literal_and_whole() {
        let hit = |hay: &str, needle: &str| find_phrase(hay, needle, Lang::En).len();
        assert_eq!(hit("concatenate the cat", "cat"), 1);
        assert_eq!(hit("a.b.c and axbxc", "a.b.c"), 1);
        assert_eq!(hit("the (beta) flag", "(beta)"), 1);
        assert_eq!(hit("Super  Base and super\nbase", "super base"), 2);
        assert_eq!(hit("anything", ""), 0);
        assert_eq!(hit("anything", "   "), 0);
        assert_eq!(hit("c++ and c++x", "c++"), 2);
    }

    #[test]
    fn protected_text_round_trips_and_is_opaque() {
        let mut protected = Protected::default();
        let token = protected.hide("Billing period: 30 days");
        assert_eq!(token.chars().count(), 1);
        assert!(token.chars().all(is_token));
        let text = format!("our {token} apply");
        assert_eq!(
            protected.restore(&text),
            "our Billing period: 30 days apply"
        );
        assert_eq!(protected.last_visible(&format!("see {token}")), Some('s'));
    }

    #[test]
    fn tidy_fixes_spacing_only() {
        assert_eq!(tidy("  a   b ,  c .  "), "a b, c.");
        assert_eq!(tidy("a \n b"), "a\nb");
        assert_eq!(tidy("use .NET and :)"), "use .NET and :)");
        assert_eq!(tidy("wait ..."), "wait...");
    }
}
