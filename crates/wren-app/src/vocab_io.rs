//! Vocabulary import and export (gap 4).
//!
//! Export writes one CSV file with a header, `type,from,to`, where `type` is `term`,
//! `replacement` or `snippet`. Import reads that file back, or a plain list: one entry per
//! line, with `from` and `to` separated by a tab or a comma for replacements and snippets.
//! Imported entries never replace ones already in the list.

use std::collections::HashSet;

use wren_formatter::{Replacement, Snippet, Term, Vocabulary};
use wren_store::settings::{
    MAX_VOCABULARY_ENTRIES, MAX_VOCABULARY_KEY_CHARS, MAX_VOCABULARY_VALUE_CHARS,
};

pub const HEADER: &str = "type,from,to";

/// Which list a plain (headerless) import goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Terms,
    Replacements,
    Snippets,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Imported {
    pub added: usize,
    /// Already in the list (compared without case).
    pub duplicates: usize,
    /// Line numbers (1-based) that could not be read (or whose text is longer than Wren
    /// keeps). At most [`MAX_BAD_LINES`] are listed.
    pub bad_lines: Vec<usize>,
    /// Entries left out because the list is full (`MAX_VOCABULARY_ENTRIES`).
    pub over_limit: usize,
}

/// Most line numbers reported back.
const MAX_BAD_LINES: usize = 100;

/// Renders the whole vocabulary as CSV (CRLF line ends, so Excel and Notepad agree).
pub fn export(vocabulary: &Vocabulary) -> String {
    let mut out = String::from(HEADER);
    out.push_str("\r\n");
    let mut row = |kind: &str, from: &str, to: &str| {
        out.push_str(&[kind, &quote(from), &quote(to)].join(","));
        out.push_str("\r\n");
    };
    for term in &vocabulary.terms {
        row("term", &term.text, "");
    }
    for r in &vocabulary.replacements {
        row("replacement", &r.heard, &r.written);
    }
    for s in &vocabulary.snippets {
        row("snippet", &s.trigger, &s.expansion);
    }
    out
}

/// Adds the entries in `text` to `vocabulary`.
pub fn import(text: &str, plain_kind: Kind, vocabulary: &mut Vocabulary) -> Imported {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rows = parse_csv(text);
    let lines: Vec<&str> = text.lines().collect();
    let mut result = Imported::default();
    // What is already there, compared without case; a set, so a long file stays quick.
    let fold = |s: &str| s.to_lowercase();
    let mut terms: HashSet<String> = vocabulary.terms.iter().map(|t| fold(&t.text)).collect();
    let mut replacements: HashSet<String> = vocabulary
        .replacements
        .iter()
        .map(|r| fold(&r.heard))
        .collect();
    let mut snippets: HashSet<String> = vocabulary
        .snippets
        .iter()
        .map(|s| fold(&s.trigger))
        .collect();
    let with_header = rows.first().is_some_and(|(_, row)| {
        row.first()
            .map(|c| c.trim().to_ascii_lowercase())
            .as_deref()
            == Some("type")
    });
    for (line, row) in rows.iter().skip(usize::from(with_header)) {
        let cells: Vec<&str> = row.iter().map(|c| c.trim()).collect();
        if cells.iter().all(|c| c.is_empty()) {
            continue;
        }
        let (kind, from, to) = if with_header {
            let kind = match cells.first().map(|c| c.to_ascii_lowercase()).as_deref() {
                Some("term") => Kind::Terms,
                Some("replacement") => Kind::Replacements,
                Some("snippet") => Kind::Snippets,
                _ => {
                    result.bad_lines.push(*line);
                    continue;
                }
            };
            let cell = |i: usize| unguard(cells.get(i).copied().unwrap_or(""));
            (kind, cell(1), cell(2))
        } else if plain_kind == Kind::Terms {
            // A term list may contain commas inside terms; take the whole line.
            (Kind::Terms, raw_line(&lines, *line).trim(), "")
        } else {
            let line_text = raw_line(&lines, *line);
            match line_text.split_once('\t') {
                Some((a, b)) => (plain_kind, a.trim(), b.trim()),
                None => (
                    plain_kind,
                    cells.first().copied().unwrap_or(""),
                    cells.get(1).copied().unwrap_or(""),
                ),
            }
        };
        let too_long = from.chars().count() > MAX_VOCABULARY_KEY_CHARS
            || to.chars().count() > MAX_VOCABULARY_VALUE_CHARS;
        if from.is_empty() || (kind != Kind::Terms && to.is_empty()) || too_long {
            if result.bad_lines.len() < MAX_BAD_LINES {
                result.bad_lines.push(*line);
            }
            continue;
        }
        let (seen, len) = match kind {
            Kind::Terms => (&mut terms, vocabulary.terms.len()),
            Kind::Replacements => (&mut replacements, vocabulary.replacements.len()),
            Kind::Snippets => (&mut snippets, vocabulary.snippets.len()),
        };
        if seen.contains(&fold(from)) {
            result.duplicates += 1;
            continue;
        }
        if len >= MAX_VOCABULARY_ENTRIES {
            result.over_limit += 1;
            continue;
        }
        seen.insert(fold(from));
        match kind {
            Kind::Terms => vocabulary.terms.push(Term::new(from)),
            Kind::Replacements => vocabulary.replacements.push(Replacement::new(from, to)),
            Kind::Snippets => vocabulary
                .snippets
                .push(Snippet::new(from, to.replace("\r\n", "\n"))),
        }
        result.added += 1;
    }
    result
}

/// Line `line` (1-based) of the file as written. `lines` is split once by the caller:
/// finding each line from the start of the text again made a long file take minutes.
fn raw_line<'a>(lines: &[&'a str], line: usize) -> &'a str {
    lines.get(line.saturating_sub(1)).copied().unwrap_or("")
}

fn quote(cell: &str) -> String {
    // A leading = + - @ would run as a formula when the file is opened in a spreadsheet.
    let guarded = if cell.starts_with(['=', '+', '-', '@']) {
        format!("'{cell}")
    } else {
        cell.to_owned()
    };
    if guarded.contains([',', '"', '\n', '\r']) || guarded != guarded.trim() {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

/// Minimal RFC 4180 reader: quoted cells may hold commas, quotes ("") and line breaks.
/// Returns each record with the line it started on.
fn parse_csv(text: &str) -> Vec<(usize, Vec<String>)> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut line = 1;
    let mut start = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            (true, '"') => quoted = false,
            (true, c) => {
                if c == '\n' {
                    line += 1;
                }
                cell.push(c);
            }
            (false, '"') if cell.is_empty() => quoted = true,
            (false, ',') => record.push(std::mem::take(&mut cell)),
            (false, '\r') => {}
            (false, '\n') => {
                record.push(std::mem::take(&mut cell));
                records.push((start, std::mem::take(&mut record)));
                line += 1;
                start = line;
            }
            (false, c) => cell.push(c),
        }
    }
    if !cell.is_empty() || !record.is_empty() {
        record.push(cell);
        records.push((start, record));
    }
    records
}

/// Undoes the formula guard added by [`export`] when reading a cell back.
fn unguard(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
        _ => cell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vocabulary {
        Vocabulary {
            terms: vec![Term::new("Supabase"), Term::new("Wren, Inc.")],
            replacements: vec![Replacement::new("kube control", "kubectl")],
            snippets: vec![
                Snippet::new("sign off", "Thanks,\n\"Sam\""),
                Snippet::new("minus", "-1"),
            ],
        }
    }

    #[test]
    fn a_huge_or_hostile_list_is_bounded_and_quick() {
        // 200,000 lines with repeats, one over-long term, into a list that is nearly full.
        let mut text = String::new();
        for i in 0..200_000 {
            text.push_str(&format!("word {}\n", i % 150_000));
        }
        text.push_str(&"k".repeat(MAX_VOCABULARY_KEY_CHARS + 1));
        text.push('\n');
        let mut vocabulary = Vocabulary {
            terms: (0..MAX_VOCABULARY_ENTRIES - 10)
                .map(|i| Term::new(format!("have {i}")))
                .collect(),
            ..Vocabulary::default()
        };
        let started = std::time::Instant::now();
        let got = import(&text, Kind::Terms, &mut vocabulary);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(got.added, 10);
        assert_eq!(vocabulary.terms.len(), MAX_VOCABULARY_ENTRIES);
        // Repeats of the ten that were added are duplicates; the rest did not fit.
        assert_eq!(got.duplicates, 10);
        assert_eq!(got.over_limit, 200_000 - 20);
        assert_eq!(got.bad_lines, vec![200_001]);
    }

    #[test]
    fn export_then_import_round_trips() {
        let csv = export(&sample());
        assert!(csv.starts_with("type,from,to\r\n"));
        assert!(csv.contains("\"Wren, Inc.\""));
        assert!(csv.contains("'-1"), "formula guard");
        let mut fresh = Vocabulary::default();
        let got = import(&csv, Kind::Terms, &mut fresh);
        assert_eq!(got.added, 5);
        assert!(got.bad_lines.is_empty(), "{:?}", got.bad_lines);
        assert_eq!(fresh.terms, sample().terms);
        assert_eq!(fresh.replacements, sample().replacements);
        assert_eq!(fresh.snippets[0], sample().snippets[0]);
        assert_eq!(fresh.snippets[1].expansion, "-1");
    }

    #[test]
    fn importing_twice_adds_nothing_new() {
        let mut v = sample();
        let got = import(&export(&sample()), Kind::Terms, &mut v);
        assert_eq!(got.added, 0);
        assert_eq!(got.duplicates, 5);
    }

    #[test]
    fn plain_lists_go_to_the_chosen_kind() {
        let mut v = Vocabulary::default();
        let got = import(
            "\u{feff}Cloudflare\r\n\r\nPriya, PhD\n",
            Kind::Terms,
            &mut v,
        );
        assert_eq!(got.added, 2);
        assert_eq!(v.terms[1].text, "Priya, PhD");

        let got = import(
            "super base\tSupabase\ncloud flur,Cloudflare\nno pair here\n",
            Kind::Replacements,
            &mut v,
        );
        assert_eq!(got.added, 2);
        assert_eq!(got.bad_lines, vec![3]);
        assert_eq!(v.replacements[0].written, "Supabase");
        assert_eq!(v.replacements[1].heard, "cloud flur");
    }

    #[test]
    fn unknown_types_and_missing_cells_are_reported_by_line() {
        let mut v = Vocabulary::default();
        let csv = "type,from,to\nterm,Wren,\nwidget,a,b\nreplacement,only heard,\n\"snippet\",\"a\nb\",c\nterm,After,\n";
        let got = import(csv, Kind::Terms, &mut v);
        assert_eq!(got.bad_lines, vec![3, 4]);
        assert_eq!(v.snippets[0].trigger, "a\nb");
        assert_eq!(v.terms.len(), 2);
    }
}
