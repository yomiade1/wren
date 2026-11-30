//! Vocabulary import and export (gap 4).
//!
//! Export writes one CSV file with a header, `type,from,to`, where `type` is `term`,
//! `replacement` or `snippet`. Import reads that file back, or a plain list: one entry per
//! line, with `from` and `to` separated by a tab or a comma for replacements and snippets.
//! Imported entries never replace ones already in the list.

use wren_formatter::{Replacement, Snippet, Term, Vocabulary};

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
    /// Line numbers (1-based) that could not be read.
    pub bad_lines: Vec<usize>,
}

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
    let mut result = Imported::default();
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
            (Kind::Terms, raw_line(text, *line).trim(), "")
        } else {
            let line_text = raw_line(text, *line);
            match line_text.split_once('\t') {
                Some((a, b)) => (plain_kind, a.trim(), b.trim()),
                None => (
                    plain_kind,
                    cells.first().copied().unwrap_or(""),
                    cells.get(1).copied().unwrap_or(""),
                ),
            }
        };
        if from.is_empty() || (kind != Kind::Terms && to.is_empty()) {
            result.bad_lines.push(*line);
            continue;
        }
        let folded = from.to_lowercase();
        let exists = match kind {
            Kind::Terms => vocabulary
                .terms
                .iter()
                .any(|t| t.text.to_lowercase() == folded),
            Kind::Replacements => vocabulary
                .replacements
                .iter()
                .any(|r| r.heard.to_lowercase() == folded),
            Kind::Snippets => vocabulary
                .snippets
                .iter()
                .any(|s| s.trigger.to_lowercase() == folded),
        };
        if exists {
            result.duplicates += 1;
            continue;
        }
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

fn raw_line(text: &str, line: usize) -> &str {
    text.lines().nth(line.saturating_sub(1)).unwrap_or("")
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
