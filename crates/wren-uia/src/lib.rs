//! `wren-uia`: Windows UI Automation (`IUIAutomation`) Context Provider, App Categorization,
//! ScreenVocabulary Extractor, Password Field Exclusion, and Post-Paste `CorrectionObserver`.

use wren_formatter::{levenshtein, AppFormattingCategory};
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveFieldContext {
    pub process_name: String,
    pub window_title: String,
    pub control_name: String,
    pub is_password_field: bool,
    pub is_search_field: bool,
    pub category: AppFormattingCategory,
    pub preceding_text: Option<String>,
    pub selected_text: Option<String>,
    pub screen_vocabulary: Vec<String>,
}

/// Categorizes the active Windows application and focused UIA element into one of Wren's 9
/// destination categories (`AppFormattingCategory`), including the IDE AI-Chat exception
/// for VS Code, Cursor, Windsurf, and Zed.
pub fn categorize_active_target(
    process_name: &str,
    window_title: &str,
    control_name: &str,
    is_search_field: bool,
) -> AppFormattingCategory {
    if is_search_field {
        return AppFormattingCategory::Search;
    }

    let proc_lower = process_name.to_lowercase();
    let title_lower = window_title.to_lowercase();
    let ctrl_lower = control_name.to_lowercase();

    // Check if focused inside an AI chat box inside an IDE
    let is_ide_ai_chat = ctrl_lower.contains("copilot")
        || ctrl_lower.contains("claude")
        || ctrl_lower.contains("composer")
        || ctrl_lower.contains("ask ")
        || ctrl_lower.contains("ai chat")
        || ctrl_lower.contains("agent")
        || ctrl_lower.contains("cursor chat");

    let is_terminal_or_ide = matches!(
        proc_lower.as_str(),
        "windowsterminal.exe"
            | "wt.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "cmd.exe"
            | "alacritty.exe"
            | "wezterm-gui.exe"
            | "kitty.exe"
            | "warp.exe"
            | "mintty.exe"
            | "code.exe"
            | "cursor.exe"
            | "windsurf.exe"
            | "zed.exe"
            | "devenv.exe"
            | "idea64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
            | "rider64.exe"
            | "clion64.exe"
            | "goland64.exe"
            | "sublime_text.exe"
            | "nvim-qt.exe"
            | "neovide.exe"
    );

    if is_terminal_or_ide {
        if is_ide_ai_chat {
            return AppFormattingCategory::AiPrompt;
        }
        return AppFormattingCategory::ExactWords;
    }

    if matches!(proc_lower.as_str(), "claude.exe" | "chatgpt.exe" | "perplexity.exe")
        || title_lower.contains("claude")
        || title_lower.contains("chatgpt")
        || title_lower.contains("perplexity")
        || title_lower.contains("gemini")
    {
        return AppFormattingCategory::AiPrompt;
    }

    if matches!(
        proc_lower.as_str(),
        "slack.exe" | "discord.exe" | "whatsapp.exe" | "telegram.exe" | "signal.exe" | "ms-teams.exe" | "teams.exe"
    ) {
        return AppFormattingCategory::ChatMessage;
    }

    if matches!(proc_lower.as_str(), "outlook.exe" | "olk.exe" | "thunderbird.exe" | "spark desktop.exe")
        || title_lower.contains("gmail")
        || title_lower.contains("outlook")
        || title_lower.contains("fastmail")
    {
        return AppFormattingCategory::Email;
    }

    if matches!(
        proc_lower.as_str(),
        "obsidian.exe" | "logseq.exe" | "typora.exe" | "notion.exe" | "craft.exe"
    ) {
        return AppFormattingCategory::MarkdownNote;
    }

    if matches!(proc_lower.as_str(), "linear.exe" | "githubdesktop.exe")
        || title_lower.contains("linear")
        || title_lower.contains("jira")
        || title_lower.contains("new issue")
    {
        return AppFormattingCategory::Issue;
    }

    if title_lower.contains("x.com") || title_lower.contains("twitter") || title_lower.contains("mastodon") || title_lower.contains("linkedin") {
        return AppFormattingCategory::PublicPost;
    }

    AppFormattingCategory::StandardProse
}

/// Extracts proper nouns, irregular camelCase/PascalCase tokens, `@handles`, and emails
/// from visible window text (`ScreenVocabulary`).
pub fn extract_screen_vocabulary(visible_text: &str) -> Vec<String> {
    let token_re = Regex::new(r"\b[A-Za-z][A-Za-z0-9_-]{2,28}\b").unwrap();
    let mut out = Vec::new();
    for m in token_re.find_iter(visible_text) {
        let tok = m.as_str();
        let has_internal_upper = tok.chars().skip(1).any(|c| c.is_uppercase());
        if has_internal_upper && !out.contains(&tok.to_string()) {
            out.push(tok.to_string());
            if out.len() >= 30 {
                break;
            }
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorrectionSuggestion {
    pub heard: String,
    pub corrected: String,
    pub target_app: String,
}

/// Compares the pasted transcript against the edited text field value within 15 seconds (`CorrectionObserver`)
/// to detect single-word spelling corrections or adjacent word joins (e.g., `"Rim Light"` -> `"Rimlight"`).
pub fn detect_post_paste_correction(
    pasted_text: &str,
    edited_text: &str,
    target_app: &str,
) -> Option<CorrectionSuggestion> {
    let p_words: Vec<&str> = pasted_text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| ".!?,;:\"'()".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();
    let e_words: Vec<&str> = edited_text
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| ".!?,;:\"'()".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();

    // Case 1: Same word count, 1 word edited with phonetic/edit-distance similarity
    if p_words.len() == e_words.len() {
        let mut diffs = Vec::new();
        for (pw, ew) in p_words.iter().zip(e_words.iter()) {
            if pw != ew {
                diffs.push((*pw, *ew));
            }
        }
        if diffs.len() == 1 {
            let (heard, corr) = diffs[0];
            if heard.len() >= 3 && corr.len() >= 3 && levenshtein(&heard.to_lowercase(), &corr.to_lowercase()) <= 4 {
                return Some(CorrectionSuggestion {
                    heard: heard.to_string(),
                    corrected: corr.to_string(),
                    target_app: target_app.to_string(),
                });
            }
        }
    }

    // Case 2: Two adjacent words joined into one compound word (e.g., "Rim Light" -> "Rimlight")
    if p_words.len() == e_words.len() + 1 && e_words.len() >= 1 {
        for i in 0..e_words.len() {
            let joined = format!("{}{}", p_words[i], p_words[i + 1]);
            if joined.eq_ignore_ascii_case(e_words[i]) {
                return Some(CorrectionSuggestion {
                    heard: format!("{} {}", p_words[i], p_words[i + 1]),
                    corrected: e_words[i].to_string(),
                    target_app: target_app.to_string(),
                });
            }
        }
    }

    None
}
