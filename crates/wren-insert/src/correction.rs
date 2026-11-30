//! Spotting a word the person fixed by hand right after Wren inserted text, so Wren can offer
//! to remember the spelling.
//!
//! The legacy observer compared the whole field with the pasted text, so it only worked in
//! empty fields (finding R22). Here the field is read once just after pasting (the
//! baseline). Later readings must keep everything outside the pasted text unchanged; only the
//! pasted span is compared, word by word.

/// "Wren heard `heard`; the person wrote `corrected`."
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correction {
    pub heard: String,
    pub corrected: String,
}

/// Compares the field now with the field just after pasting `pasted`.
pub fn detect(baseline: &str, now: &str, pasted: &str) -> Option<Correction> {
    if pasted.trim().is_empty() || baseline == now {
        return None;
    }
    for (start, _) in baseline.match_indices(pasted) {
        let prefix = &baseline[..start];
        let suffix = &baseline[start + pasted.len()..];
        if now.len() >= prefix.len() + suffix.len()
            && now.starts_with(prefix)
            && now.ends_with(suffix)
        {
            let edited = &now[prefix.len()..now.len() - suffix.len()];
            if let Some(found) = word_correction(pasted, edited) {
                return Some(found);
            }
        }
    }
    None
}

fn words(text: &str) -> Vec<&str> {
    const TRIM: [char; 10] = ['.', ',', '!', '?', ';', ':', '"', '\'', '(', ')'];
    text.split_whitespace()
        .map(|w| w.trim_matches(TRIM))
        .filter(|w| !w.is_empty())
        .collect()
}

/// One word changed into a similar one ("superbase" to "Supabase"), or two words joined into
/// one ("git hub" to "GitHub").
pub fn word_correction(pasted: &str, edited: &str) -> Option<Correction> {
    let before = words(pasted);
    let after = words(edited);
    if before.len() == after.len() {
        let mut changed = before.iter().zip(&after).filter(|(b, a)| b != a);
        let (heard, corrected) = changed.next()?;
        if changed.next().is_some() {
            return None;
        }
        let longest = heard.chars().count().max(corrected.chars().count());
        // Relative to length, as for fuzzy terms (F4): "superbase" to "Supabase" is a
        // misheard word, "Bob" to "Robert" is a rewrite.
        let allowed = (longest / 3).clamp(1, 4);
        let similar = heard.chars().count() >= 3
            && corrected.chars().count() >= 3
            && levenshtein(&heard.to_lowercase(), &corrected.to_lowercase()) <= allowed;
        return similar.then(|| Correction {
            heard: (*heard).to_owned(),
            corrected: (*corrected).to_owned(),
        });
    }
    if before.len() == after.len() + 1 && !after.is_empty() {
        for i in 0..after.len() {
            let joined = format!("{}{}", before[i], before[i + 1]);
            let rest_same = before[..i] == after[..i] && before[i + 2..] == after[i + 1..];
            if rest_same && joined.to_lowercase() == after[i].to_lowercase() {
                return Some(Correction {
                    heard: format!("{} {}", before[i], before[i + 1]),
                    corrected: after[i].to_owned(),
                });
            }
        }
    }
    None
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            let next = (row[j + 1] + 1).min(row[j] + 1).min(prev + cost);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(heard: &str, corrected: &str) -> Option<Correction> {
        Some(Correction {
            heard: heard.into(),
            corrected: corrected.into(),
        })
    }

    #[test]
    fn works_in_a_field_that_already_had_text() {
        // R22: the legacy observer only worked in empty fields.
        let pasted = "Deploy it to superbase today.";
        let baseline = format!("Notes from Monday.\n{pasted}\nMore below.");
        let now = "Notes from Monday.\nDeploy it to Supabase today.\nMore below.";
        assert_eq!(detect(&baseline, now, pasted), c("superbase", "Supabase"));
    }

    #[test]
    fn edits_outside_the_pasted_text_are_ignored() {
        let pasted = "Deploy it to superbase today.";
        let baseline = format!("Intro. {pasted}");
        let now = "Changed intro. Deploy it to Supabase today.";
        assert_eq!(detect(&baseline, now, pasted), None);
    }

    #[test]
    fn joined_words_are_found() {
        assert_eq!(
            word_correction("push it to git hub now", "push it to GitHub now"),
            c("git hub", "GitHub")
        );
    }

    #[test]
    fn rewrites_and_unrelated_words_are_not_suggestions() {
        assert_eq!(word_correction("send the notes", "send the notes"), None);
        assert_eq!(word_correction("send the notes", "mail the files"), None);
        assert_eq!(
            word_correction("call Bob", "call Robert"),
            None,
            "too short"
        );
        assert_eq!(word_correction("meet at noon", "meet at midnight"), None);
        assert_eq!(word_correction("ask Jon", "ask John"), c("Jon", "John"));
        assert_eq!(word_correction("a b c", "a b"), None);
    }

    #[test]
    fn unchanged_field_or_missing_text_gives_nothing() {
        assert_eq!(detect("abc", "abc", "abc"), None);
        assert_eq!(detect("something else", "something other", "pasted"), None);
        assert_eq!(detect("x", "y", "  "), None);
    }

    #[test]
    fn levenshtein_distances() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("supabase", "superbase"), 2);
    }
}
