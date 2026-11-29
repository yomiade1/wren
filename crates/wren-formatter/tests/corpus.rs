//! Runs every case in `corpus.json` through the formatter.
//!
//! All failures are reported together, so one run shows the whole picture.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;
use wren_formatter::{
    format, Category, FormatInput, FormatOptions, OutputKind, PolishLevel, Replacement, Rule,
    Snippet, Term, Tone, Vocabulary, PAUSE_MARKER,
};

#[derive(Deserialize)]
struct Corpus {
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    group: String,
    finding: Option<String>,
    #[serde(default)]
    with: BTreeMap<String, Value>,
    cases: Vec<BTreeMap<String, Value>>,
}

/// One case after its group's defaults are applied.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    #[serde(rename = "in")]
    input: String,
    out: String,
    #[serde(default)]
    opt: BTreeMap<String, Value>,
    #[serde(default)]
    vocab: Vocab,
    selected: Option<String>,
    preceding: Option<String>,
    #[serde(default)]
    files: Vec<String>,
    kind: Option<OutputKind>,
    #[serde(default)]
    trace: Vec<String>,
    #[serde(default)]
    no_trace: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Vocab {
    #[serde(default)]
    terms: Vec<String>,
    #[serde(default)]
    replacements: Vec<Entry>,
    #[serde(default)]
    snippets: Vec<Entry>,
}

/// `[first, second]` or `[first, second, enabled]`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Pair(String, String),
    Switched(String, String, bool),
}

impl Entry {
    fn parts(&self) -> (&str, &str, bool) {
        match self {
            Self::Pair(a, b) => (a, b, true),
            Self::Switched(a, b, enabled) => (a, b, *enabled),
        }
    }
}

fn options(overrides: &BTreeMap<String, Value>) -> Result<FormatOptions, String> {
    let mut options = FormatOptions::default();
    for (key, value) in overrides {
        let flag = || {
            value
                .as_bool()
                .ok_or(format!("{key} must be true or false"))
        };
        let parsed = |what: &str| format!("{key}: unknown {what} {value}");
        match key.as_str() {
            "polish" => {
                options.polish = PolishLevel::deserialize(value).map_err(|_| parsed("level"))?
            }
            "category" => {
                options.category = Category::deserialize(value).map_err(|_| parsed("category"))?
            }
            "tone" => options.tone = Tone::deserialize(value).map_err(|_| parsed("tone"))?,
            "language" => options.language = value.as_str().ok_or(parsed("language"))?.to_owned(),
            "spoken_punctuation" => options.spoken_punctuation = flag()?,
            "self_corrections" => options.self_corrections = flag()?,
            "developer_terms" => options.developer_terms = flag()?,
            "selection_commands" => options.selection_commands = flag()?,
            "fuzzy_terms" => options.fuzzy_terms = flag()?,
            "lowercase_start" => options.lowercase_start = flag()?,
            "drop_trailing_period" => options.drop_trailing_period = flag()?,
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

fn vocabulary(vocab: &Vocab) -> Vocabulary {
    Vocabulary {
        terms: vocab.terms.iter().map(Term::new).collect(),
        replacements: vocab
            .replacements
            .iter()
            .map(|entry| {
                let (heard, written, enabled) = entry.parts();
                Replacement {
                    enabled,
                    ..Replacement::new(heard, written)
                }
            })
            .collect(),
        snippets: vocab
            .snippets
            .iter()
            .map(|entry| {
                let (trigger, expansion, enabled) = entry.parts();
                Snippet {
                    enabled,
                    ..Snippet::new(trigger, expansion)
                }
            })
            .collect(),
    }
}

/// Group defaults first, then the case. `opt` merges key by key; everything else replaces.
fn merge(
    defaults: &BTreeMap<String, Value>,
    case: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    let mut merged = defaults.clone();
    for (key, value) in case {
        match (key.as_str(), merged.get_mut(key), value) {
            ("opt", Some(Value::Object(base)), Value::Object(extra)) => {
                base.extend(extra.clone());
            }
            _ => {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    merged
}

fn check(case: &Case) -> Result<(), String> {
    let options = options(&case.opt)?;
    let vocabulary = vocabulary(&case.vocab);
    let text = case.input.replace("{pause}", &PAUSE_MARKER.to_string());
    let input = FormatInput {
        text: &text,
        selected_text: case.selected.as_deref(),
        preceding_text: case.preceding.as_deref(),
        workspace_files: &case.files,
    };
    let result = format(&input, &options, &vocabulary);

    if result.text != case.out {
        return Err(format!(
            "expected {:?}\n       got {:?}",
            case.out, result.text
        ));
    }
    if let Some(kind) = case.kind {
        if result.kind != kind {
            return Err(format!("expected kind {kind:?}, got {:?}", result.kind));
        }
    }
    let ids: Vec<&str> = result.trace.iter().map(|rule| rule.id()).collect();
    for id in case.trace.iter().chain(&case.no_trace) {
        if Rule::from_id(id).is_none() {
            return Err(format!("unknown rule id {id:?}"));
        }
    }
    if let Some(missing) = case.trace.iter().find(|id| !ids.contains(&id.as_str())) {
        return Err(format!("expected {missing} in the trace, got {ids:?}"));
    }
    if let Some(present) = case.no_trace.iter().find(|id| ids.contains(&id.as_str())) {
        return Err(format!("{present} must not be in the trace, got {ids:?}"));
    }
    if result.original != text {
        return Err("the original transcript was not kept".to_owned());
    }
    Ok(())
}

#[test]
fn corpus() {
    let corpus: Corpus =
        serde_json::from_str(include_str!("corpus.json")).expect("corpus.json is valid");

    let mut total = 0;
    let mut by_finding: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures = Vec::new();
    for group in &corpus.groups {
        for (index, raw) in group.cases.iter().enumerate() {
            total += 1;
            if let Some(finding) = &group.finding {
                *by_finding.entry(finding.clone()).or_default() += 1;
            }
            let merged = merge(&group.with, raw);
            let outcome =
                serde_json::from_value::<Case>(Value::Object(merged.into_iter().collect()))
                    .map_err(|error| format!("bad case: {error}"))
                    .and_then(|case| {
                        check(&case).map_err(|why| format!("in {:?}\n  {why}", case.input))
                    });
            if let Err(why) = outcome {
                failures.push(format!("[{} #{}] {why}", group.group, index + 1));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {total} corpus cases failed:\n\n{}\n",
        failures.len(),
        failures.join("\n\n")
    );
    // The plan asks for at least 300 cases and for every formatter finding to be covered.
    assert!(total >= 300, "only {total} cases in the corpus");
    for finding in ["F1", "F2", "F3", "F4", "F5", "F6", "S3"] {
        let count = by_finding.get(finding).copied().unwrap_or(0);
        assert!(count >= 10, "finding {finding} has only {count} cases");
    }
    println!("{total} corpus cases passed; by finding: {by_finding:?}");
}
