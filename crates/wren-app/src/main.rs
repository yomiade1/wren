//! `wren-app`: Tauri v2 Desktop Host & Command Dispatcher for Wren 1.7.5 Windows Clone.

use wren_core::{llm_model_catalog, voice_model_catalog, AppSettings, DictationStatsSummary, TranscriptHistoryItem};
use wren_formatter::{format_transcript_deterministic, FormattingContext, FormattingResult};
use std::sync::Mutex;

pub struct AppState {
    pub settings: Mutex<AppSettings>,
    pub history: Mutex<Vec<TranscriptHistoryItem>>,
    pub stats: Mutex<DictationStatsSummary>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            settings: Mutex::new(AppSettings::default()),
            history: Mutex::new(Vec::new()),
            stats: Mutex::new(DictationStatsSummary::default()),
        }
    }
}

pub fn handle_format_preview(raw_text: &str, settings: &AppSettings) -> FormattingResult {
    let mut ctx = FormattingContext::default();
    ctx.polish_level = settings.polish_level;
    ctx.tone = settings.default_tone;
    ctx.language = settings.spoken_language.clone();
    ctx.spoken_punctuation_enabled = settings.spoken_punctuation_enabled;
    ctx.developer_mode_enabled = settings.developer_mode_enabled;
    ctx.custom_dictionary = settings.dictionary_terms.iter().map(|t| t.term.clone()).collect();
    ctx.replacements = settings.dictionary_replacements.clone();
    ctx.snippets = settings.voice_snippets.clone();
    if settings.translation_enabled {
        ctx.translation_target_language = Some(settings.translation_target_language.clone());
    }
    format_transcript_deterministic(raw_text, &ctx)
}

fn main() {
    let state = AppState::default();
    let settings = state.settings.lock().unwrap();
    let voice_models = voice_model_catalog();
    let llm_models = llm_model_catalog();
    println!(
        "Wren 1.7.5 Desktop Host initialized ({} voice models, {} formatting LLMs, hold-to-talk: {})",
        voice_models.len(),
        llm_models.len(),
        settings.hold_to_talk_key
    );
}
