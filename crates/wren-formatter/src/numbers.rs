//! Spoken numbers, money, percentages, times, years, ordinals, dimensions and ratios.
//!
//! English only: the words are English. The style follows common editorial practice: one to
//! nine stay as words unless a unit follows; ten and above become digits.
//!
//! A run of separate numbers ("one two three", "nine forty five" with no sign that it is a
//! time) is left exactly as spoken, because any grouping would be a guess.

use crate::text::re;

struct Tok<'a> {
    start: usize,
    end: usize,
    lower: String,
    text: &'a str,
}

fn tokenize(text: &str) -> Vec<Tok<'_>> {
    re!(r"[\p{L}\p{N}]+(?:['’.][\p{L}\p{N}]+)*")
        .find_iter(text)
        .map(|m| Tok {
            start: m.start(),
            end: m.end(),
            lower: m.as_str().to_lowercase(),
            text: m.as_str(),
        })
        .collect()
}

fn ones(word: &str) -> Option<u64> {
    Some(match word {
        "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        _ => return None,
    })
}

fn teens(word: &str) -> Option<u64> {
    Some(match word {
        "ten" => 10,
        "eleven" => 11,
        "twelve" => 12,
        "thirteen" => 13,
        "fourteen" => 14,
        "fifteen" => 15,
        "sixteen" => 16,
        "seventeen" => 17,
        "eighteen" => 18,
        "nineteen" => 19,
        _ => return None,
    })
}

fn tens(word: &str) -> Option<u64> {
    Some(match word {
        "twenty" => 20,
        "thirty" => 30,
        "forty" => 40,
        "fifty" => 50,
        "sixty" => 60,
        "seventy" => 70,
        "eighty" => 80,
        "ninety" => 90,
        _ => return None,
    })
}

fn scale(word: &str) -> Option<u64> {
    Some(match word {
        "thousand" => 1_000,
        "million" => 1_000_000,
        "billion" => 1_000_000_000,
        "trillion" => 1_000_000_000_000,
        _ => return None,
    })
}

fn ordinal_ones(word: &str) -> Option<u64> {
    Some(match word {
        "first" => 1,
        "second" => 2,
        "third" => 3,
        "fourth" => 4,
        "fifth" => 5,
        "sixth" => 6,
        "seventh" => 7,
        "eighth" => 8,
        "ninth" => 9,
        _ => return None,
    })
}

fn ordinal_whole(word: &str) -> Option<u64> {
    Some(match word {
        "tenth" => 10,
        "eleventh" => 11,
        "twelfth" => 12,
        "thirteenth" => 13,
        "fourteenth" => 14,
        "fifteenth" => 15,
        "sixteenth" => 16,
        "seventeenth" => 17,
        "eighteenth" => 18,
        "nineteenth" => 19,
        "twentieth" => 20,
        "thirtieth" => 30,
        "fortieth" => 40,
        "fiftieth" => 50,
        "sixtieth" => 60,
        "seventieth" => 70,
        "eightieth" => 80,
        "ninetieth" => 90,
        _ => return None,
    })
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];
const TIME_CUES: [&str; 9] = [
    "at", "by", "to", "until", "till", "from", "before", "after", "around",
];
const LENGTH_UNITS: [&str; 14] = [
    "inch",
    "inches",
    "ft",
    "feet",
    "foot",
    "cm",
    "mm",
    "m",
    "px",
    "pixels",
    "meters",
    "metres",
    "centimeters",
    "millimeters",
];

/// True for a word that is part of a spoken number. Used by the self-correction rule.
pub(crate) fn is_number_word(lower: &str) -> bool {
    ones(lower).is_some()
        || teens(lower).is_some()
        || tens(lower).is_some()
        || scale(lower).is_some()
        || matches!(lower, "zero" | "hundred")
}

/// A parsed number.
#[derive(Debug, Clone, PartialEq)]
struct Num {
    /// Tokens consumed.
    len: usize,
    int: u64,
    /// Digits after the decimal point.
    frac: Option<String>,
    /// "million" and above when the number was said as "<n> million": kept as a word.
    scale_word: Option<&'static str>,
    /// Said as "two thousand twenty six": reads as a year, so no thousands separator.
    year_like: bool,
    from_digits: bool,
    /// Used "hundred", a scale or a decimal point: always written as digits.
    compound: bool,
}

impl Num {
    fn is_plain_int(&self) -> bool {
        self.frac.is_none() && self.scale_word.is_none()
    }

    fn render(&self, separators: bool) -> String {
        let mut out = if separators && !self.year_like {
            group_thousands(self.int)
        } else {
            self.int.to_string()
        };
        if let Some(frac) = &self.frac {
            out.push('.');
            out.push_str(frac);
        }
        if let Some(word) = self.scale_word {
            out.push(' ');
            out.push_str(word);
        }
        out
    }
}

fn group_thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn ordinal_suffix(value: u64) -> &'static str {
    match (value % 10, value % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

fn scale_name(value: u64) -> &'static str {
    match value {
        1_000_000 => "million",
        1_000_000_000 => "billion",
        _ => "trillion",
    }
}

struct Parser<'a> {
    text: &'a str,
    toks: Vec<Tok<'a>>,
}

impl<'a> Parser<'a> {
    fn word(&self, index: usize) -> Option<&str> {
        self.toks.get(index).map(|tok| tok.lower.as_str())
    }

    fn gap(&self, index: usize) -> &str {
        match (self.toks.get(index), self.toks.get(index + 1)) {
            (Some(a), Some(b)) => &self.text[a.end..b.start],
            _ => "",
        }
    }

    /// Token `index + 1` follows token `index` with only spaces between.
    fn spaced(&self, index: usize) -> bool {
        let gap = self.gap(index);
        !gap.is_empty() && gap.chars().all(|c| c == ' ' || c == '\t')
    }

    /// The word after token `index`, if only spaces separate them.
    fn next_word(&self, index: usize) -> Option<&str> {
        self.spaced(index).then(|| self.word(index + 1)).flatten()
    }

    /// The word before token `index`, if only spaces separate them.
    fn previous_word(&self, index: usize) -> Option<&str> {
        let before = index.checked_sub(1)?;
        self.spaced(before).then(|| self.word(before)).flatten()
    }

    /// One to ninety-nine in words: (value, tokens).
    fn below_hundred(&self, at: usize) -> Option<(u64, usize)> {
        let word = self.word(at)?;
        if let Some(t) = tens(word) {
            let joined = self.spaced(at) || self.gap(at) == "-";
            if let Some(o) = self.word(at + 1).and_then(ones).filter(|_| joined) {
                return Some((t + o, 2));
            }
            return Some((t, 1));
        }
        teens(word).or_else(|| ones(word)).map(|value| (value, 1))
    }

    /// Up to 9,999 in words without a scale word: "three hundred and fifty", "twelve hundred".
    fn group(&self, at: usize) -> Option<(u64, usize, bool)> {
        let (first, mut len) = self.below_hundred(at)?;
        if self.next_word(at + len - 1) != Some("hundred") {
            return Some((first, len, false));
        }
        len += 1;
        let mut value = first * 100;
        let mut tail = at + len;
        if self.next_word(tail - 1) == Some("and") && self.spaced(tail) {
            if let Some((rest, used)) = self.below_hundred(tail + 1) {
                return Some((value + rest, len + 1 + used, true));
            }
        }
        if self.spaced(tail - 1) {
            if let Some((rest, used)) = self.below_hundred(tail) {
                value += rest;
                tail += used;
            }
        }
        Some((value, tail - at, true))
    }

    /// Digits said one at a time after "point": "one four" to "14".
    fn fraction(&self, at: usize) -> Option<(String, usize)> {
        let mut digits = String::new();
        let mut used = 0;
        loop {
            let digit = match self.word(at + used) {
                Some("zero") | Some("oh") => 0,
                Some(word) => match ones(word) {
                    Some(value) => value,
                    None => break,
                },
                None => break,
            };
            digits.push_str(&digit.to_string());
            used += 1;
            if !self.spaced(at + used - 1) {
                break;
            }
        }
        (used > 0).then_some((digits, used))
    }

    fn number(&self, at: usize) -> Option<Num> {
        let tok = self.toks.get(at)?;
        if tok.lower.starts_with(|c: char| c.is_ascii_digit()) {
            return self.number_from_digits(at);
        }
        if tok.lower == "zero" {
            let mut num = Num {
                len: 1,
                int: 0,
                frac: None,
                scale_word: None,
                year_like: false,
                from_digits: false,
                compound: false,
            };
            self.take_fraction(&mut num, at);
            return Some(num);
        }

        let mut total: u64 = 0;
        let mut len = 0;
        let mut last_scale = u64::MAX;
        let mut groups = 0;
        let mut compound = false;
        let mut first_group = 0;
        let mut first_scale = None;
        loop {
            let mut at_group = at + len;
            if groups > 0 {
                if !self.spaced(at_group - 1) {
                    break;
                }
                // "two thousand and six"
                if self.word(at_group) == Some("and") && self.spaced(at_group) {
                    if self.group(at_group + 1).is_none() {
                        break;
                    }
                    at_group += 1;
                }
            }
            let Some((value, used, hundred)) = self.group(at_group) else {
                break;
            };
            let after = at_group + used;
            let scale_here = self
                .next_word(after - 1)
                .and_then(scale)
                .filter(|s| *s < last_scale);
            // After a scale, the next group must be smaller than that scale.
            if groups > 0 && value >= last_scale {
                break;
            }
            compound |= hundred;
            groups += 1;
            if groups == 1 {
                first_group = value;
            }
            match scale_here {
                Some(s) => {
                    total = total.checked_add(value.checked_mul(s)?)?;
                    len = after + 1 - at;
                    last_scale = s;
                    compound = true;
                    first_scale.get_or_insert(s);
                }
                None => {
                    total = total.checked_add(value)?;
                    len = after - at;
                    break;
                }
            }
        }
        if groups == 0 {
            return None;
        }

        let mut num = Num {
            len,
            int: total,
            frac: None,
            scale_word: None,
            year_like: first_scale == Some(1_000) && (2_001..=2_099).contains(&total),
            from_digits: false,
            compound,
        };
        if groups == 1 {
            match first_scale {
                // "three million" stays "3 million".
                Some(s) if s >= 1_000_000 && first_group < 1_000 => {
                    num.int = first_group;
                    num.scale_word = Some(scale_name(s));
                }
                None => self.take_fraction(&mut num, at),
                _ => {}
            }
        }
        Some(num)
    }

    /// "three point five", then optionally "million".
    fn take_fraction(&self, num: &mut Num, at: usize) {
        let point = at + num.len;
        if self.next_word(point - 1) != Some("point") || !self.spaced(point) {
            return;
        }
        let Some((digits, used)) = self.fraction(point + 1) else {
            return;
        };
        num.frac = Some(digits);
        num.len += 1 + used;
        num.compound = true;
        let after = at + num.len;
        if let Some(s) = self
            .next_word(after - 1)
            .and_then(scale)
            .filter(|s| *s >= 1_000_000)
        {
            num.scale_word = Some(scale_name(s));
            num.len += 1;
        }
    }

    fn number_from_digits(&self, at: usize) -> Option<Num> {
        let tok = self.toks.get(at)?;
        let (int_part, frac) = match tok.lower.split_once('.') {
            Some((int_part, frac)) => (int_part, Some(frac)),
            None => (tok.lower.as_str(), None),
        };
        let all_digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
        if !all_digits(int_part) || !frac.is_none_or(all_digits) {
            return None;
        }
        let mut num = Num {
            len: 1,
            int: int_part.parse().ok()?,
            frac: frac.map(str::to_owned),
            scale_word: None,
            year_like: false,
            from_digits: true,
            compound: false,
        };
        match self.next_word(at).and_then(scale) {
            Some(s) if s >= 1_000_000 => {
                num.scale_word = Some(scale_name(s));
                num.len = 2;
            }
            Some(s) if num.frac.is_none() => {
                num.int = num.int.checked_mul(s)?;
                num.len = 2;
                num.compound = true;
            }
            _ => {}
        }
        Some(num)
    }

    /// "twenty first", "fifteenth": (value, tokens). One to nine stay as words.
    fn ordinal(&self, at: usize) -> Option<(u64, usize)> {
        let word = self.word(at)?;
        if let Some(value) = ordinal_whole(word) {
            return Some((value, 1));
        }
        let t = tens(word)?;
        let joined = self.spaced(at) || self.gap(at) == "-";
        let o = self
            .word(at + 1)
            .and_then(ordinal_ones)
            .filter(|_| joined)?;
        if o == 2 {
            // "twenty second" is a date only next to "the", a month or "of"; otherwise it
            // is a duration ("a twenty second delay").
            let dated = self
                .previous_word(at)
                .is_some_and(|w| w == "the" || MONTHS.contains(&w))
                || self.next_word(at + 1) == Some("of");
            if !dated {
                return None;
            }
        }
        Some((t + o, 2))
    }

    /// "am", "pm", "a m", "p m" at `at`: (label, tokens). Dotted forms are left as written.
    fn meridiem(&self, at: usize) -> Option<(&'static str, usize)> {
        match self.word(at)? {
            "am" => Some(("AM", 1)),
            "pm" => Some(("PM", 1)),
            half @ ("a" | "p") if self.next_word(at) == Some("m") => {
                Some((if half == "a" { "AM" } else { "PM" }, 2))
            }
            _ => None,
        }
    }

    /// Minutes after an hour: "thirty", "forty five", "oh five", "30".
    fn minutes(&self, at: usize) -> Option<(u64, usize)> {
        if self.word(at) == Some("oh") && self.spaced(at) {
            return self.word(at + 1).and_then(ones).map(|m| (m, 2));
        }
        let tok = self.toks.get(at)?;
        if tok.lower.len() == 2 && tok.lower.chars().all(|c| c.is_ascii_digit()) {
            return tok.lower.parse().ok().filter(|m| *m < 60).map(|m| (m, 1));
        }
        self.below_hundred(at).filter(|(m, _)| (10..60).contains(m))
    }

    fn starts_number(&self, at: usize) -> bool {
        self.word(at) == Some("oh") || self.number(at).is_some()
    }

    fn step(&self, at: usize) -> Step {
        if let Some((value, used)) = self.ordinal(at) {
            return Step::Replace(format!("{value}{}", ordinal_suffix(value)), used);
        }
        let Some(num) = self.number(at) else {
            return Step::Keep;
        };
        let after = at + num.len;
        let next = self.next_word(after - 1);

        // Money.
        let currency = match next {
            Some("dollars" | "dollar") => Some('$'),
            Some("euros" | "euro") => Some('€'),
            _ => None,
        };
        if let Some(symbol) = currency {
            let mut used = num.len + 1;
            let mut amount = num.render(true);
            if num.is_plain_int() && self.next_word(after) == Some("and") && self.spaced(after + 1)
            {
                let cents = self.below_hundred(after + 2).filter(|(_, n)| {
                    matches!(self.next_word(after + 1 + n), Some("cents" | "cent"))
                });
                if let Some((cents, n)) = cents {
                    amount = format!("{amount}.{cents:02}");
                    used += 2 + n;
                }
            }
            return Step::Replace(format!("{symbol}{amount}"), used);
        }

        // Percentages.
        if next == Some("percent") {
            return Step::Replace(format!("{}%", num.render(true)), num.len + 1);
        }
        if next == Some("per") && self.next_word(after) == Some("cent") {
            return Step::Replace(format!("{}%", num.render(true)), num.len + 2);
        }

        let single_token = num.len == 1 && num.is_plain_int();

        // Times: "three thirty p m", "three pm", "at five thirty".
        if single_token && (1..=12).contains(&num.int) {
            let hour = num.int;
            if let Some((label, used)) = self.spaced(at).then(|| self.meridiem(after)).flatten() {
                return Step::Replace(format!("{hour} {label}"), 1 + used);
            }
            if let Some((minute, used)) = self.spaced(at).then(|| self.minutes(after)).flatten() {
                let end = after + used;
                let meridiem = self.spaced(end - 1).then(|| self.meridiem(end)).flatten();
                if let Some((label, m_used)) = meridiem {
                    return Step::Replace(format!("{hour}:{minute:02} {label}"), 1 + used + m_used);
                }
                let cued = self
                    .previous_word(at)
                    .is_some_and(|w| TIME_CUES.contains(&w));
                let runs_on = self.spaced(end - 1) && self.starts_number(end);
                if cued && !runs_on {
                    return Step::Replace(format!("{hour}:{minute:02}"), 1 + used);
                }
            }
        }

        // Years: "nineteen ninety nine", "twenty twenty six", "twenty oh six".
        if single_token && !num.from_digits && matches!(num.int, 18..=20) && self.spaced(at) {
            if self.word(after) == Some("oh") && self.spaced(after) {
                if let Some(digit) = self.word(after + 1).and_then(ones) {
                    return Step::Replace(format!("{}0{digit}", num.int), 3);
                }
            }
            if let Some((rest, used)) = self.below_hundred(after).filter(|(v, _)| *v >= 10) {
                let end = after + used;
                if !(self.spaced(end - 1) && self.starts_number(end)) {
                    return Step::Replace(format!("{}{rest}", num.int), 1 + used);
                }
            }
        }

        // Dimensions and ratios.
        if num.is_plain_int() && self.spaced(after) {
            if next == Some("by") {
                if let Some(other) = self.number(after + 1).filter(Num::is_plain_int) {
                    let unit_at = after + 1 + other.len;
                    let has_unit = self
                        .next_word(unit_at - 1)
                        .is_some_and(|unit| LENGTH_UNITS.contains(&unit));
                    if has_unit {
                        let unit_text = self.toks[unit_at].text;
                        return Step::Replace(
                            format!("{}×{} {unit_text}", num.int, other.int),
                            num.len + 1 + other.len + 1,
                        );
                    }
                }
            }
            if next == Some("over") {
                if let Some(other) = self.number(after + 1).filter(Num::is_plain_int) {
                    return Step::Replace(
                        format!("{}/{}", num.int, other.int),
                        num.len + 1 + other.len,
                    );
                }
            }
            if next == Some("out") && self.next_word(after) == Some("of") && self.spaced(after + 1)
            {
                if let Some(other) = self.number(after + 2).filter(Num::is_plain_int) {
                    return Step::Replace(
                        format!("{} out of {}", num.int, other.int),
                        num.len + 2 + other.len,
                    );
                }
            }
        }

        // A run of separate numbers is left as spoken.
        if self.spaced(after - 1) && self.starts_number(after) {
            let mut end = after;
            while self.spaced(end - 1) {
                let used = match self.number(end) {
                    Some(next_num) => next_num.len,
                    None if self.word(end) == Some("oh") => 1,
                    None => break,
                };
                end += used;
            }
            return Step::Skip(end - at);
        }

        if num.from_digits {
            // Already digits; only "25 thousand" changes.
            return if num.compound {
                Step::Replace(num.render(true), num.len)
            } else {
                Step::Skip(num.len)
            };
        }
        if num.int >= 10 || num.compound || num.frac.is_some() || num.scale_word.is_some() {
            return Step::Replace(num.render(true), num.len);
        }
        Step::Skip(num.len)
    }
}

enum Step {
    /// Replace this many tokens with the text.
    Replace(String, usize),
    /// Leave this many tokens as they are.
    Skip(usize),
    /// Not a number.
    Keep,
}

/// Converts spoken numbers. Returns `None` when nothing changed.
pub(crate) fn convert(text: &str) -> Option<String> {
    let parser = Parser {
        text,
        toks: tokenize(text),
    };
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut at = 0;
    let mut changed = false;
    while at < parser.toks.len() {
        match parser.step(at) {
            Step::Replace(replacement, used) => {
                let used = used.max(1);
                let end = parser.toks[(at + used - 1).min(parser.toks.len() - 1)].end;
                let original = &text[parser.toks[at].start..end];
                out.push_str(&text[last..parser.toks[at].start]);
                out.push_str(&replacement);
                changed |= original != replacement;
                last = end;
                at += used;
            }
            Step::Skip(used) => at += used.max(1),
            Step::Keep => at += 1,
        }
    }
    if !changed {
        return None;
    }
    out.push_str(&text[last..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(text: &str) -> String {
        convert(text).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn cardinals() {
        assert_eq!(n("two"), "two");
        assert_eq!(n("twelve"), "12");
        assert_eq!(n("twelve hundred"), "1,200");
        assert_eq!(n("one million two hundred thousand and five"), "1,200,005");
        assert_eq!(n("two thousand twenty six"), "2026");
        assert_eq!(n("three million"), "3 million");
        assert_eq!(n("two point five million"), "2.5 million");
        assert_eq!(n("25 thousand"), "25,000");
    }

    #[test]
    fn units() {
        assert_eq!(n("five percent"), "5%");
        assert_eq!(n("twenty five dollars and fifty cents"), "$25.50");
        assert_eq!(n("twelve hundred dollars"), "$1,200");
        assert_eq!(n("at three thirty p m"), "at 3:30 PM");
        assert_eq!(n("eleven oh five am"), "11:05 AM");
        assert_eq!(n("3 p.m. sharp"), "3 p.m. sharp");
    }

    #[test]
    fn runs_are_left_as_spoken() {
        assert_eq!(n("one two three"), "one two three");
        assert_eq!(
            n("nine forty five main street"),
            "nine forty five main street"
        );
        assert_eq!(n("twenty four seven"), "twenty four seven");
    }

    #[test]
    fn ordinals_and_years() {
        assert_eq!(n("the twenty first"), "the 21st");
        assert_eq!(n("a twenty second delay"), "a 20 second delay");
        assert_eq!(n("the twelfth"), "the 12th");
        assert_eq!(n("nineteen ninety nine"), "1999");
        assert_eq!(n("twenty oh six"), "2006");
    }

    #[test]
    fn huge_values_do_not_overflow() {
        let _ = n("nine hundred ninety nine trillion nine hundred ninety nine trillion");
        let _ = n("99999999999999999999 thousand");
    }
}
