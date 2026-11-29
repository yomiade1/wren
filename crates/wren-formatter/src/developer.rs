//! Developer substitutions for terminals and code editors: git commands heard as "get",
//! spoken flags, casing commands and spoken file names.
//!
//! The caller runs this only where [`crate::Category::is_code_context`] is true, so none of
//! it can touch prose (finding F5).

use regex::Captures;

use crate::text::{capitalize_word, levenshtein_str, re};

/// Words that end a spoken name: a file name or identifier never runs back across one of
/// these (finding F3: "edit the formatting engine dot cs" is not `EditTheFormattingEngine.cs`).
const STOP_WORDS: [&str; 78] = [
    "a", "an", "the", "this", "that", "my", "our", "your", "it", "its", "and", "or", "then", "to",
    "of", "for", "with", "in", "into", "on", "at", "from", "as", "is", "are", "was", "be",
    "please", "file", "files", "called", "named", "new", "edit", "open", "see", "show", "look",
    "check", "fix", "read", "save", "close", "delete", "remove", "create", "make", "rename",
    "move", "copy", "update", "run", "test", "build", "import", "export", "include", "source",
    "connect", "add", "commit", "diff", "checkout", "restore", "blame", "log", "git", "cat",
    "less", "vim", "nano", "code", "touch", "rm", "mv", "cp", "cd", "equals",
];

/// Flags said as several words.
const LONG_FLAGS: [&str; 10] = [
    "force with lease",
    "no edit",
    "no verify",
    "dry run",
    "no ff",
    "set upstream",
    "no cache",
    "save dev",
    "no commit",
    "all namespaces",
];

fn is_stop_word(word: &str) -> bool {
    STOP_WORDS.contains(&word.to_ascii_lowercase().as_str())
}

/// Applies developer substitutions. Returns `None` when nothing changed.
pub(crate) fn apply(text: &str, workspace_files: &[String]) -> Option<String> {
    let mut out = git_commands(text);
    out = flags(&out);
    out = casing_commands(&out);
    out = file_names(&out, workspace_files);
    (out != text).then_some(out)
}

fn git_commands(text: &str) -> String {
    let pattern = re!(
        r"(?i)\bget\s+(status|commit|checkout|branch|merge|rebase|push|pull|fetch|clone|diff|log|stash|init|add)\b"
    );
    pattern
        .replace_all(text, |found: &Captures<'_>| {
            let start = found.get(0).map_or(0, |m| m.start());
            if text[..start].ends_with('-') {
                // "apt-get add" is not git.
                found[0].to_owned()
            } else {
                format!("git {}", &found[1])
            }
        })
        .into_owned()
}

/// The plain lower-case words at the start of `text`, each with the byte offset where it ends.
fn leading_words(text: &str, limit: usize) -> Vec<(&str, usize)> {
    let mut words = Vec::new();
    let mut at = 0;
    while words.len() < limit {
        let rest = &text[at..];
        let len = rest.chars().take_while(char::is_ascii_alphanumeric).count();
        if len == 0 {
            break;
        }
        words.push((&rest[..len], at + len));
        // Exactly one space, then another word.
        if rest[len..].starts_with(' ') && !rest[len + 1..].starts_with(' ') {
            at += len + 1;
        } else {
            break;
        }
    }
    words
}

fn flags(text: &str) -> String {
    let pattern = re!(r"(?i)\bdash\s+dash\s+");
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for found in pattern.find_iter(text) {
        if found.start() < last {
            continue;
        }
        let words = leading_words(&text[found.end()..], 3);
        let Some(first) = words.first() else {
            continue;
        };
        // Longest known multi-word flag, else a single word.
        let long = (2..=words.len()).rev().find_map(|count| {
            let said: Vec<String> = words[..count]
                .iter()
                .map(|(word, _)| word.to_ascii_lowercase())
                .collect();
            LONG_FLAGS
                .contains(&said.join(" ").as_str())
                .then(|| (said.join("-"), words[count - 1].1))
        });
        let (flag, used) = long.unwrap_or_else(|| (first.0.to_owned(), first.1));
        out.push_str(&text[last..found.start()]);
        out.push_str("--");
        out.push_str(&flag);
        last = found.end() + used;
    }
    out.push_str(&text[last..]);
    out
}

fn casing_commands(text: &str) -> String {
    let pattern = re!(r"(?i)\b(camel|pascal|snake|kebab)\s+case\s+");
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for found in pattern.captures_iter(text) {
        let Some(whole) = found.get(0) else {
            continue;
        };
        if whole.start() < last {
            continue;
        }
        let words: Vec<(&str, usize)> = leading_words(&text[whole.end()..], 5)
            .into_iter()
            .take_while(|(word, _)| !is_stop_word(word))
            .collect();
        let Some((_, used)) = words.last().filter(|_| words.len() >= 2) else {
            continue;
        };
        let parts: Vec<&str> = words.iter().map(|(word, _)| *word).collect();
        out.push_str(&text[last..whole.start()]);
        out.push_str(&join_as(&found[1].to_ascii_lowercase(), &parts));
        last = whole.end() + used;
    }
    out.push_str(&text[last..]);
    out
}

fn join_as(style: &str, parts: &[&str]) -> String {
    let lower = |part: &&str| part.to_lowercase();
    match style {
        "camel" => {
            let mut out = parts.first().map(lower).unwrap_or_default();
            for part in parts.iter().skip(1) {
                out.push_str(&capitalize_word(part));
            }
            out
        }
        "pascal" => parts.iter().map(|part| capitalize_word(part)).collect(),
        "snake" => parts.iter().map(lower).collect::<Vec<_>>().join("_"),
        _ => parts.iter().map(lower).collect::<Vec<_>>().join("-"),
    }
}

/// How a file of this type is usually named when the project gives no better answer.
fn default_style(extension: &str) -> &'static str {
    match extension {
        "cs" | "tsx" | "jsx" => "pascal",
        "ts" | "js" => "camel",
        "rs" | "py" | "go" | "sh" | "sql" | "c" | "cpp" | "h" => "snake",
        _ => "kebab",
    }
}

struct WorkspaceFile<'a> {
    name: &'a str,
    extension: String,
    /// Letters and digits of the stem, lower-case.
    stem: String,
}

fn index_workspace(files: &[String]) -> Vec<WorkspaceFile<'_>> {
    files
        .iter()
        .filter_map(|path| {
            let name = path.rsplit(['/', '\\']).next()?;
            let (stem, extension) = name.rsplit_once('.')?;
            Some(WorkspaceFile {
                name,
                extension: extension.to_ascii_lowercase(),
                stem: stem
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .flat_map(char::to_lowercase)
                    .collect(),
            })
        })
        .collect()
}

fn file_names(text: &str, workspace_files: &[String]) -> String {
    let pattern = re!(
        r"(?i) dot (cs|rs|ts|tsx|js|jsx|py|go|cpp|c|h|json|md|yaml|yml|toml|html|css|sql|sh)\b"
    );
    let workspace = index_workspace(workspace_files);
    let mut out = text.to_owned();
    let mut from = 0;
    // Each pass rewrites one name and continues after it; the cap is a guard.
    for _ in 0..256 {
        let Some(found) = pattern.captures_at(&out, from) else {
            break;
        };
        let (Some(whole), Some(ext)) = (found.get(0), found.get(1)) else {
            break;
        };
        let extension = ext.as_str().to_ascii_lowercase();
        let (start, end) = (whole.start(), whole.end());

        // Plain words directly before " dot", nearest last, at most five.
        let head = &out[..start];
        let mut words: Vec<(usize, &str)> = Vec::new();
        let mut cursor = head.len();
        while words.len() < 5 {
            let word_start = head[..cursor]
                .char_indices()
                .rev()
                .take_while(|(_, c)| c.is_ascii_alphanumeric())
                .last()
                .map(|(index, _)| index);
            let Some(word_start) = word_start else {
                break;
            };
            let before = &head[..word_start];
            // A word glued to other characters ("--amend", "main.c") is not part of the name.
            if !(before.is_empty() || before.ends_with(' ')) {
                break;
            }
            words.push((word_start, &head[word_start..cursor]));
            // Exactly one space, then perhaps another word.
            if before.is_empty() || before[..before.len() - 1].ends_with(' ') {
                break;
            }
            cursor = word_start - 1;
        }
        if words.is_empty() {
            from = end;
            continue;
        }

        let replacement = match_workspace(&words, &extension, &workspace).or_else(|| {
            let stem: Vec<&str> = words
                .iter()
                .take(4)
                .take_while(|(_, word)| !is_stop_word(word))
                .map(|(_, word)| *word)
                .collect();
            let name_start = words.get(stem.len().checked_sub(1)?)?.0;
            let ordered: Vec<&str> = stem.into_iter().rev().collect();
            Some((
                name_start,
                format!(
                    "{}.{extension}",
                    join_as(default_style(&extension), &ordered)
                ),
            ))
        });
        match replacement {
            Some((name_start, name)) => {
                let next = name_start + name.len();
                out = format!("{}{}{}", &out[..name_start], name, &out[end..]);
                from = next;
            }
            None => from = end,
        }
    }
    out
}

/// The workspace file the spoken words name, if any: (where the name starts, file name).
/// `words` are nearest-first. A longer run of words wins over a shorter one when both match
/// equally well, and the tolerance for mishearing grows with the length of the name.
fn match_workspace(
    words: &[(usize, &str)],
    extension: &str,
    workspace: &[WorkspaceFile<'_>],
) -> Option<(usize, String)> {
    let mut best: Option<(usize, usize, usize, &str)> = None;
    for count in 1..=words.len() {
        let spoken: String = words[..count]
            .iter()
            .rev()
            .map(|(_, word)| word.to_lowercase())
            .collect();
        for file in workspace.iter().filter(|file| file.extension == extension) {
            let distance = levenshtein_str(&spoken, &file.stem);
            if distance > file.stem.chars().count().max(spoken.chars().count()) / 8 {
                continue;
            }
            let better = best.is_none_or(|(best_distance, best_count, _, _)| {
                distance < best_distance || (distance == best_distance && count > best_count)
            });
            if better {
                best = Some((distance, count, words[count - 1].0, file.name));
            }
        }
    }
    best.map(|(_, _, start, name)| (start, name.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(text: &str) -> String {
        apply(text, &[]).unwrap_or_else(|| text.to_owned())
    }

    #[test]
    fn commands_and_flags() {
        assert_eq!(dev("get status"), "git status");
        assert_eq!(dev("apt-get add"), "apt-get add");
        assert_eq!(
            dev("get commit dash dash amend dash dash no edit"),
            "git commit --amend --no-edit"
        );
        assert_eq!(dev("dash dash"), "dash dash");
    }

    #[test]
    fn names_stop_at_stop_words() {
        assert_eq!(
            dev("edit the formatting engine dot cs"),
            "edit the FormattingEngine.cs"
        );
        assert_eq!(dev("the dot cs"), "the dot cs");
        assert_eq!(
            dev("snake case max retry count equals 3"),
            "max_retry_count equals 3"
        );
        assert_eq!(dev("snake case one"), "snake case one");
    }

    #[test]
    fn workspace_names_win() {
        let files = vec![
            "src/VoiceSnippetStore.cs".to_owned(),
            "the_thing.rs".to_owned(),
        ];
        let run = |text: &str| apply(text, &files).unwrap_or_else(|| text.to_owned());
        assert_eq!(run("voice snicket store dot cs"), "VoiceSnippetStore.cs");
        assert_eq!(run("open the thing dot rs"), "open the_thing.rs");
        assert_eq!(run("voice snippet store dot rs"), "voice_snippet_store.rs");
    }
}
