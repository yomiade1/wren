//! The last pass: spacing, capitals, closing punctuation, per-app options and the
//! "Polished" layout refinements.

use crate::text::{is_token, push_lower, push_upper, re, tidy, Lang, Protected};
use crate::types::{Category, FormatOptions, Tone};

/// Abbreviations whose full stop does not end a sentence.
const ABBREVIATIONS: [&str; 16] = [
    "e.g", "i.e", "vs", "etc", "approx", "a.m", "p.m", "mr", "mrs", "ms", "dr", "st", "inc", "ltd",
    "jr", "sr",
];

/// True when `preceding` (the text before the cursor) leaves us in the middle of a sentence.
fn mid_sentence(preceding: Option<&str>) -> bool {
    let Some(preceding) = preceding else {
        return false;
    };
    // A line break before the cursor starts a new sentence whatever came before it.
    let tail = preceding.trim_end_matches([' ', '\t']);
    if tail.is_empty() || tail.ends_with(['\n', '\r']) {
        return false;
    }
    !tail.ends_with(['.', '!', '?'])
}

/// Capitalises "i", "i'm", "i'll" and so on.
fn fix_pronoun_i(text: &str) -> String {
    let pattern = re!(r"\bi\b");
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for found in pattern.find_iter(text) {
        let before = text[..found.start()].chars().next_back();
        let after = text[found.end()..].chars().next();
        // Not "i.e.", "wi-fi", "x-i" or a letter in a formula.
        let glued = matches!(before, Some('-' | '\'' | '’' | '.' | '/'))
            || matches!(after, Some('-' | '.' | '/'));
        if glued {
            continue;
        }
        out.push_str(&text[last..found.start()]);
        out.push('I');
        last = found.end();
    }
    out.push_str(&text[last..]);
    out
}

/// Upper-cases the first letter of each sentence.
fn capitalize_sentences(text: &str, start_capital: bool, lang: Lang) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut capital_next = start_capital;
    for (index, &c) in chars.iter().enumerate() {
        if capital_next && !c.is_whitespace() {
            capital_next = false;
            if c.is_lowercase() && !is_token(c) {
                push_upper(&mut out, c, lang);
                continue;
            }
        }
        out.push(c);
        match c {
            '\n' => capital_next = true,
            '!' | '?' => capital_next = chars.get(index + 1).is_some_and(|n| n.is_whitespace()),
            '.' => {
                let followed_by_space = chars.get(index + 1).is_some_and(|n| n.is_whitespace());
                let in_ellipsis = index > 0 && chars[index - 1] == '.';
                let word_start = chars[..index]
                    .iter()
                    .rposition(|p| p.is_whitespace())
                    .map_or(0, |space| space + 1);
                let word: String = chars[word_start..index]
                    .iter()
                    .flat_map(|c| c.to_lowercase())
                    .collect();
                capital_next =
                    followed_by_space && !in_ellipsis && !ABBREVIATIONS.contains(&word.as_str());
            }
            _ => {}
        }
    }
    out
}

/// Scripts that do not use a Latin full stop.
fn closes_without_full_stop(c: char) -> bool {
    matches!(c as u32,
        0x0E00..=0x0E7F     // Thai
        | 0x3000..=0x30FF   // CJK punctuation, Hiragana, Katakana
        | 0x3400..=0x4DBF   // CJK extension A
        | 0x4E00..=0x9FFF   // CJK unified ideographs
        | 0xFF00..=0xFFEF   // full-width forms
    )
}

fn needs_full_stop(last: char) -> bool {
    !(last.is_whitespace()
        || closes_without_full_stop(last)
        || ".!?:;…\"'”’)]}*-—–~".contains(last))
}

fn ends_with_ellipsis(text: &str) -> bool {
    text.ends_with("..") || text.ends_with('…')
}

fn close_sentence(text: &mut String, options: &FormatOptions, protected: &Protected) {
    // Closing punctuation is only ever stripped from real text, never from protected text.
    if options.category == Category::Search {
        while text.ends_with(['.', '!', '?']) {
            text.pop();
        }
        return;
    }
    if options.tone == Tone::VeryCasual && !text.contains('\n') {
        if text.ends_with('.') && !ends_with_ellipsis(text) {
            text.pop();
        }
        return;
    }
    if text.ends_with(',') {
        text.pop();
    }
    let Some(last) = protected.last_visible(text) else {
        return;
    };
    if options.tone == Tone::Enthusiastic {
        if text.ends_with('.') && !ends_with_ellipsis(text) {
            text.pop();
            text.push('!');
        } else if needs_full_stop(last) {
            text.push('!');
        }
    } else if needs_full_stop(last) {
        text.push('.');
    }
}

/// Lower-cases the first letter unless the first word is "I" or has capitals of its own
/// ("GitHub", "API").
fn lowercase_start(text: &str, lang: Lang) -> String {
    let first_word: String = text.chars().take_while(|c| !c.is_whitespace()).collect();
    let mut chars = first_word.chars();
    let Some(first) = chars.next().filter(|c| c.is_uppercase()) else {
        return text.to_owned();
    };
    let rest = chars.as_str();
    let is_i = rest.is_empty() || rest.starts_with(['\'', '’']);
    if (lang == Lang::En && first == 'I' && is_i) || rest.chars().any(char::is_uppercase) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    push_lower(&mut out, first, lang);
    out.push_str(&text[first.len_utf8()..]);
    out
}

pub(crate) fn finalize(
    text: &str,
    options: &FormatOptions,
    lang: Lang,
    preceding: Option<&str>,
    protected: &Protected,
) -> String {
    let mut out = tidy(text);
    if out.is_empty() {
        return out;
    }
    if lang == Lang::En {
        out = fix_pronoun_i(&out);
    }
    if options.tone != Tone::VeryCasual {
        out = capitalize_sentences(&out, !mid_sentence(preceding), lang);
    }
    close_sentence(&mut out, options, protected);
    if options.lowercase_start {
        out = lowercase_start(&out, lang);
    }
    if options.drop_trailing_period && out.ends_with('.') && !ends_with_ellipsis(&out) {
        out.pop();
    }
    out
}

/// Layout refinements for the "Polished" level. Returns `None` when nothing changed.
pub(crate) fn polish(text: &str, category: Category, lang: Lang) -> Option<String> {
    match category {
        Category::MarkdownNote => {
            // "Todo buy milk." becomes a task item.
            if text.contains('\n') {
                return None;
            }
            let found = re!(r"(?i)^todo\b\s*[:,-]?\s*(\S.*)$").captures(text)?;
            let body = found.get(1)?.as_str();
            let body = body
                .strip_suffix('.')
                .filter(|b| !b.ends_with('.'))
                .unwrap_or(body);
            Some(format!("- [ ] {}", crate::text::upper_first(body, lang)))
        }
        Category::Email => {
            // "Hi Dana, thanks ..." puts the greeting on its own line.
            let found = re!(
                r"^((?:Hi|Hello|Hey|Dear)\s+[\p{L}][\p{L}'’.-]*(?:\s+[\p{L}][\p{L}'’.-]*)?),[ \t]+(\S)"
            )
            .captures(text)?;
            let (greeting, first) = (found.get(1)?, found.get(2)?);
            let mut out = format!("{},\n\n", greeting.as_str());
            match first.as_str().chars().next() {
                Some(c) if !is_token(c) => push_upper(&mut out, c, lang),
                _ => out.push_str(first.as_str()),
            }
            out.push_str(&text[first.end()..]);
            Some(out)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, options: &FormatOptions, preceding: Option<&str>) -> String {
        finalize(text, options, Lang::En, preceding, &Protected::default())
    }

    #[test]
    fn sentences_get_capitals_and_a_full_stop() {
        let options = FormatOptions::default();
        assert_eq!(
            run("it works. we tested it", &options, None),
            "It works. We tested it."
        );
        assert_eq!(
            run("see e.g. the docs", &options, None),
            "See e.g. the docs."
        );
        assert_eq!(run("wait... what", &options, None), "Wait... what.");
        assert_eq!(
            run("i think i'm in, i.e. yes", &options, None),
            "I think I'm in, i.e. yes."
        );
        assert_eq!(run("well,", &options, None), "Well.");
    }

    #[test]
    fn preceding_text_decides_the_first_capital() {
        let options = FormatOptions::default();
        assert_eq!(run("world", &options, Some("Hello")), "world.");
        assert_eq!(run("world", &options, Some("Hello. ")), "World.");
        assert_eq!(run("world", &options, Some("Hello\n")), "World.");
        assert_eq!(run("world", &options, Some("")), "World.");
    }

    #[test]
    fn protected_text_is_never_recased_or_trimmed() {
        let mut protected = Protected::default();
        let token = protected.hide("kubectl get pods.");
        let options = FormatOptions {
            category: Category::Search,
            ..FormatOptions::default()
        };
        let out = finalize(&token, &options, Lang::En, None, &protected);
        assert_eq!(protected.restore(&out), "kubectl get pods.");
    }

    #[test]
    fn polish_layouts() {
        assert_eq!(
            polish("Todo buy milk.", Category::MarkdownNote, Lang::En).as_deref(),
            Some("- [ ] Buy milk")
        );
        assert_eq!(
            polish("Hi Dana, thanks.", Category::Email, Lang::En).as_deref(),
            Some("Hi Dana,\n\nThanks.")
        );
        assert_eq!(polish("Hi, thanks.", Category::Email, Lang::En), None);
        assert_eq!(polish("Hello.", Category::StandardProse, Lang::En), None);
    }
}
