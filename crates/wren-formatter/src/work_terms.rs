//! Work initialisms said letter by letter ("b to b", "a p i") and brand names with fixed
//! capitals ("github"). Initialisms are English; brand capitals apply in every language.

use regex::{Captures, Regex};

use crate::text::{collapse_whitespace, re, Lang};

/// (pattern, replacement). `$1` in a replacement is the pattern's first group; these are
/// built-in strings, never user text.
fn initialisms() -> [(&'static Regex, &'static str); 21] {
    [
        (re!(r"(?i)\bb\s+to\s+b\s+to\s+c\b"), "B2B2C"),
        (re!(r"(?i)\bb\s+to\s+b\b"), "B2B"),
        (re!(r"(?i)\bb\s+to\s+c\b"), "B2C"),
        (re!(r"(?i)\bd\s+to\s+c\b"), "D2C"),
        (re!(r"(?i)\bg\s+to\s+m\b"), "GTM"),
        (re!(r"(?i)\ba\s*[/ ]\s*b\s+test(s|ing)?\b"), "A/B test$1"),
        (re!(r"(?i)\b(?:24\s+7|twenty[- ]four\s+seven)\b"), "24/7"),
        (re!(r"(?i)\bone\s+on\s+one(s)?\b"), "one-on-one$1"),
        (re!(r"(?i)\bq\s*(?:1|one)\b"), "Q1"),
        (re!(r"(?i)\bq\s*(?:2|two)\b"), "Q2"),
        (re!(r"(?i)\bq\s*(?:3|three)\b"), "Q3"),
        (re!(r"(?i)\bq\s*(?:4|four)\b"), "Q4"),
        (re!(r"(?i)\byear\s+over\s+year\b"), "YoY"),
        (re!(r"(?i)\bu\s*i\s+u\s*x\b"), "UI/UX"),
        (re!(r"(?i)\bc\s*i\s+c\s*d\b"), "CI/CD"),
        (re!(r"(?i)\ba\s+p\s+i(s)?\b"), "API$1"),
        (re!(r"(?i)\bs\s+d\s+k(s)?\b"), "SDK$1"),
        (re!(r"(?i)\bj\s+s\s+o\s+n\b"), "JSON"),
        (re!(r"(?i)\bs\s+q\s+l\b"), "SQL"),
        (re!(r"(?i)\bm\s+r\s+r\b"), "MRR"),
        (re!(r"(?i)\ba\s+r\s+r\b"), "ARR"),
    ]
}

const BRANDS: [(&str, &str); 27] = [
    ("github", "GitHub"),
    ("gitlab", "GitLab"),
    ("linkedin", "LinkedIn"),
    ("youtube", "YouTube"),
    ("whatsapp", "WhatsApp"),
    ("chatgpt", "ChatGPT"),
    ("openai", "OpenAI"),
    ("postgresql", "PostgreSQL"),
    ("mysql", "MySQL"),
    ("mongodb", "MongoDB"),
    ("graphql", "GraphQL"),
    ("fastapi", "FastAPI"),
    ("pytorch", "PyTorch"),
    ("tensorflow", "TensorFlow"),
    ("typescript", "TypeScript"),
    ("javascript", "JavaScript"),
    ("vs code", "VS Code"),
    ("vscode", "VS Code"),
    ("cloudflare", "Cloudflare"),
    ("supabase", "Supabase"),
    ("wi-fi", "Wi-Fi"),
    ("wifi", "Wi-Fi"),
    ("1password", "1Password"),
    ("wordpress", "WordPress"),
    ("paypal", "PayPal"),
    ("tiktok", "TikTok"),
    ("iphone", "iPhone"),
];

fn brand_pattern() -> &'static Regex {
    static PATTERN: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        let names: Vec<String> = BRANDS
            .iter()
            .map(|(spoken, _)| regex::escape(spoken).replace(' ', r"\s+"))
            .collect();
        Regex::new(&format!(r"(?i)\b(?:{})\b", names.join("|")))
            .expect("brand table builds a valid pattern")
    });
    &PATTERN
}

/// Applies work terms. Returns `None` when nothing changed.
pub(crate) fn apply(text: &str, lang: Lang) -> Option<String> {
    let mut out = text.to_owned();

    if lang == Lang::En {
        for (pattern, replacement) in initialisms() {
            if pattern.is_match(&out) {
                out = pattern.replace_all(&out, replacement).into_owned();
            }
        }
        // "ten x" is "10x" unless it is a multiplication ("10 x 10").
        let ten_x = re!(r"(?i)\b(?:10|ten)\s+x\b");
        let source = out.clone();
        out = ten_x
            .replace_all(&source, |found: &Captures<'_>| {
                let end = found.get(0).map_or(0, |m| m.end());
                let multiplies = source[end..]
                    .trim_start()
                    .starts_with(|c: char| c.is_ascii_digit());
                if multiplies {
                    found[0].to_owned()
                } else {
                    "10x".to_owned()
                }
            })
            .into_owned();
        // The letter C heard for "see" at the start of a sentence.
        out = re!(r"(^|[.!?]\s+)C\s+(if|whether|what|how|why|when|where|who|you)\b")
            .replace_all(&out, "${1}See $2")
            .into_owned();
    }

    let source = out.clone();
    out = brand_pattern()
        .replace_all(&source, |found: &Captures<'_>| {
            let said = collapse_whitespace(&found[0].to_lowercase());
            BRANDS
                .iter()
                .find(|(spoken, _)| *spoken == said)
                .map_or_else(|| found[0].to_owned(), |(_, written)| (*written).to_owned())
        })
        .into_owned();

    (out != text).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str) -> String {
        apply(text, Lang::En).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn initialisms_and_brands() {
        assert_eq!(w("b to b to c and b to b"), "B2B2C and B2B");
        assert_eq!(w("a b testing on github"), "A/B testing on GitHub");
        assert_eq!(w("ten x"), "10x");
        assert_eq!(w("10 x 10"), "10 x 10");
        assert_eq!(w("VS  code and wifi"), "VS Code and Wi-Fi");
    }

    #[test]
    fn initialisms_are_english_only() {
        assert_eq!(apply("b to b", Lang::De), None);
        assert_eq!(apply("github", Lang::De).as_deref(), Some("GitHub"));
    }
}
