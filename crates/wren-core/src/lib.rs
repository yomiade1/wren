//! `wren-core`: State Machine, Model Catalog, Settings, History, Analytics & Licensing for Wren 1.7.5 Windows Clone.

use chrono::{DateTime, Datelike, Timelike, Utc};
use wren_formatter::{
    default_seed_snippets, AppFormattingCategory, DictionaryReplacement, FormattingTone, PolishLevel,
    VoiceSnippet,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudStyle {
    TopEdgeStage,
    Floating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FloatingPosition {
    TopLeft,
    TopCenter,
    TopRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TopEdgeStageSizeOption {
    Compact,
    Regular,
    Large,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackWhileRecording {
    DoNothing,
    PauseMedia,
    LowerVolume,
    MuteAudio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioAutoDeletePolicy {
    Never,
    After24Hours,
    After7Days,
    After30Days,
    KeepLast50,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictionaryTerm {
    pub id: String,
    pub term: String,
    pub language: Option<String>,
    pub usage_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStyleRule {
    pub app_id: String,
    pub app_name: String,
    pub category: AppFormattingCategory,
    pub tone: FormattingTone,
    pub lowercase_start: bool,
    pub drop_trailing_period: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    // General
    pub launch_at_login: bool,
    pub hud_style: HudStyle,
    pub floating_position: FloatingPosition,
    pub hud_size: TopEdgeStageSizeOption,
    pub top_edge_stage_peek_enabled: bool,
    pub review_before_insert: bool,
    pub ui_language: String,
    pub onboarding_completed: bool,

    // Models & Language
    pub active_voice_model_id: String,
    pub parakeet_word_check_enabled: bool,
    pub active_llm_model_id: String,
    pub spoken_language: String,
    pub preferred_languages: Vec<String>,
    pub auto_detect_language: bool,

    // Formatting
    pub polish_level: PolishLevel,
    pub default_tone: FormattingTone,
    pub context_awareness_enabled: bool,
    pub voice_transform_enabled: bool,
    pub developer_mode_enabled: bool,
    pub spoken_punctuation_enabled: bool,
    pub translation_enabled: bool,
    pub translation_target_language: String,
    pub app_style_rules: Vec<AppStyleRule>,

    // Dictionary & Snippets
    pub dictionary_terms: Vec<DictionaryTerm>,
    pub dictionary_replacements: Vec<DictionaryReplacement>,
    pub learn_from_corrections: bool,
    pub voice_snippets: Vec<VoiceSnippet>,

    // Keyboard, Mouse & Voice Activation
    pub hold_to_talk_key: String,
    pub mouse_button_trigger: Option<u8>,
    pub hands_free_latch_enabled: bool,
    pub next_language_shortcut: String,
    pub voice_activation_armed: bool,
    pub wake_word_enabled: bool,
    pub wake_word_phrase: String,
    pub vad_silence_stop_seconds: f32,
    pub hands_free_idle_timeout_seconds: u32,

    // Insertion
    pub copy_only_mode: bool,
    pub restore_clipboard_after_paste: bool,

    // Sound & Media
    pub selected_microphone_id: String,
    pub sound_cues_enabled: bool,
    pub playback_while_recording: PlaybackWhileRecording,

    // History
    pub save_history: bool,
    pub save_audio_recordings: bool,
    pub audio_auto_delete_policy: AudioAutoDeletePolicy,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            hud_style: HudStyle::TopEdgeStage,
            floating_position: FloatingPosition::TopCenter,
            hud_size: TopEdgeStageSizeOption::Regular,
            top_edge_stage_peek_enabled: true,
            review_before_insert: false,
            ui_language: "en".to_string(),
            onboarding_completed: false,
            active_voice_model_id: "parakeet-tdt-0.6b-v3".to_string(),
            parakeet_word_check_enabled: true,
            active_llm_model_id: "qwen3.5-2b-q4".to_string(),
            spoken_language: "en".to_string(),
            preferred_languages: vec!["en".to_string()],
            auto_detect_language: false,
            polish_level: PolishLevel::Polished,
            default_tone: FormattingTone::Auto,
            context_awareness_enabled: true,
            voice_transform_enabled: true,
            developer_mode_enabled: true,
            spoken_punctuation_enabled: true,
            translation_enabled: false,
            translation_target_language: "en".to_string(),
            app_style_rules: Vec::new(),
            dictionary_terms: vec![
                DictionaryTerm {
                    id: "term-wren".to_string(),
                    term: "Wren".to_string(),
                    language: None,
                    usage_count: 5,
                },
                DictionaryTerm {
                    id: "term-cloudflare".to_string(),
                    term: "Cloudflare".to_string(),
                    language: None,
                    usage_count: 2,
                },
                DictionaryTerm {
                    id: "term-supabase".to_string(),
                    term: "Supabase".to_string(),
                    language: None,
                    usage_count: 2,
                },
            ],
            dictionary_replacements: vec![DictionaryReplacement {
                id: "rep-1".to_string(),
                heard: "super base".to_string(),
                written: "Supabase".to_string(),
                enabled: true,
            }],
            learn_from_corrections: true,
            voice_snippets: default_seed_snippets(),
            hold_to_talk_key: "RightAlt".to_string(),
            mouse_button_trigger: None,
            hands_free_latch_enabled: true,
            next_language_shortcut: "Ctrl+Shift+L".to_string(),
            voice_activation_armed: false,
            wake_word_enabled: false,
            wake_word_phrase: "Hey Wren".to_string(),
            vad_silence_stop_seconds: 1.8,
            hands_free_idle_timeout_seconds: 180,
            copy_only_mode: false,
            restore_clipboard_after_paste: true,
            selected_microphone_id: "default".to_string(),
            sound_cues_enabled: true,
            playback_while_recording: PlaybackWhileRecording::LowerVolume,
            save_history: true,
            save_audio_recordings: true,
            audio_auto_delete_policy: AudioAutoDeletePolicy::After7Days,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogEntry {
    pub id: String,
    pub name: String,
    pub family: String,
    pub hf_repo: String,
    pub runtime: String,
    pub size_mb: u32,
    pub min_ram_gb: u8,
    pub is_streaming: bool,
    pub is_recommended: bool,
    pub is_builtin: bool,
    pub languages_label: String,
    pub description: String,
}

pub fn voice_model_catalog() -> Vec<ModelCatalogEntry> {
    vec![
        ModelCatalogEntry {
            id: "windows-speech-builtin".to_string(),
            name: "Windows Speech Analyzer (Built-in)".to_string(),
            family: "Microsoft".to_string(),
            hf_repo: "builtin://windows-speech".to_string(),
            runtime: "WinRT / System.Speech".to_string(),
            size_mb: 0,
            min_ram_gb: 4,
            is_streaming: true,
            is_recommended: false,
            is_builtin: true,
            languages_label: "System Languages".to_string(),
            description: "Zero-download built-in Windows recognizer. Ready immediately before downloading larger local models.".to_string(),
        },
        ModelCatalogEntry {
            id: "parakeet-tdt-0.6b-v3".to_string(),
            name: "Parakeet Ultra 0.6B (v3)".to_string(),
            family: "NVIDIA".to_string(),
            hf_repo: "FluidInference/parakeet-tdt-0.6b-v3-DirectML".to_string(),
            runtime: "sherpa-onnx (DirectML / CPU)".to_string(),
            size_mb: 410,
            min_ram_gb: 8,
            is_streaming: true,
            is_recommended: true,
            is_builtin: false,
            languages_label: "English + 24 European languages".to_string(),
            description: "Fastest live streaming recognizer with automatic punctuation and capitalization.".to_string(),
        },
        ModelCatalogEntry {
            id: "parakeet-eou-120m".to_string(),
            name: "NVIDIA Parakeet EOU 120M".to_string(),
            family: "NVIDIA".to_string(),
            hf_repo: "FluidInference/parakeet-realtime-eou-120m-DirectML".to_string(),
            runtime: "sherpa-onnx (DirectML / CPU)".to_string(),
            size_mb: 120,
            min_ram_gb: 4,
            is_streaming: true,
            is_recommended: false,
            is_builtin: false,
            languages_label: "English".to_string(),
            description: "Ultra-low-latency ~320ms streaming with acoustic End-of-Utterance detection.".to_string(),
        },
        ModelCatalogEntry {
            id: "parakeet-unified-0.6b".to_string(),
            name: "Parakeet Unified 0.6B".to_string(),
            family: "NVIDIA".to_string(),
            hf_repo: "FluidInference/parakeet-unified-en-0.6b-DirectML".to_string(),
            runtime: "sherpa-onnx (DirectML / CPU)".to_string(),
            size_mb: 680,
            min_ram_gb: 8,
            is_streaming: true,
            is_recommended: false,
            is_builtin: false,
            languages_label: "English".to_string(),
            description: "Hybrid live streaming + 15-second context window rescoring.".to_string(),
        },
        ModelCatalogEntry {
            id: "nemotron-3.5-multilingual-0.6b".to_string(),
            name: "NVIDIA Nemotron 3.5 Multilingual 0.6B".to_string(),
            family: "NVIDIA".to_string(),
            hf_repo: "FluidInference/Nemotron-3.5-ASR-Streaming-Multilingual-0.6b-DirectML".to_string(),
            runtime: "sherpa-onnx (DirectML / CPU)".to_string(),
            size_mb: 600,
            min_ram_gb: 8,
            is_streaming: true,
            is_recommended: false,
            is_builtin: false,
            languages_label: "8 European languages".to_string(),
            description: "Streaming multilingual ASR with custom vocabulary trie biasing.".to_string(),
        },
        ModelCatalogEntry {
            id: "voxtral-realtime-4b".to_string(),
            name: "Voxtral Realtime 4B".to_string(),
            family: "Mistral".to_string(),
            hf_repo: "handy-computer/Voxtral-Mini-4B-Realtime-2602-gguf".to_string(),
            runtime: "transcribe.cpp (Vulkan / CUDA / CPU)".to_string(),
            size_mb: 2900,
            min_ram_gb: 16,
            is_streaming: true,
            is_recommended: false,
            is_builtin: false,
            languages_label: "13 languages (incl. HI, AR, JA, KO, ZH)".to_string(),
            description: "Mistral's real-time multimodal audio model for global languages.".to_string(),
        },
        ModelCatalogEntry {
            id: "cohere-transcribe-2b".to_string(),
            name: "Cohere Transcribe 2B".to_string(),
            family: "Cohere".to_string(),
            hf_repo: "aufklarer/Cohere-Transcribe-2B-ONNX-5bit".to_string(),
            runtime: "ONNX Runtime GenAI".to_string(),
            size_mb: 1600,
            min_ram_gb: 8,
            is_streaming: false,
            is_recommended: false,
            is_builtin: false,
            languages_label: "14 languages".to_string(),
            description: "Highest offline batch accuracy across European and Asian languages.".to_string(),
        },
        ModelCatalogEntry {
            id: "qwen3-asr-1.7b".to_string(),
            name: "Qwen3-ASR 1.7B".to_string(),
            family: "Qwen".to_string(),
            hf_repo: "aufklarer/Qwen3-ASR-1.7B-ONNX-5bit".to_string(),
            runtime: "GGUF / ONNX".to_string(),
            size_mb: 1500,
            min_ram_gb: 8,
            is_streaming: false,
            is_recommended: false,
            is_builtin: false,
            languages_label: "30 languages + Auto-detect".to_string(),
            description: "Strong multilingual recognition with built-in spoken language identification.".to_string(),
        },
        ModelCatalogEntry {
            id: "qwen3-asr-0.6b".to_string(),
            name: "Qwen3-ASR 0.6B".to_string(),
            family: "Qwen".to_string(),
            hf_repo: "aufklarer/Qwen3-ASR-0.6B-ONNX-4bit".to_string(),
            runtime: "GGUF / ONNX".to_string(),
            size_mb: 466,
            min_ram_gb: 8,
            is_streaming: false,
            is_recommended: false,
            is_builtin: false,
            languages_label: "30 languages + Auto-detect".to_string(),
            description: "Compact 30-language recognizer with fast turnaround.".to_string(),
        },
        ModelCatalogEntry {
            id: "omnilingual-asr-3b".to_string(),
            name: "Meta Omnilingual ASR 3B".to_string(),
            family: "Meta".to_string(),
            hf_repo: "aufklarer/Omnilingual-ASR-CTC-3B-ONNX-4bit".to_string(),
            runtime: "ONNX CTC".to_string(),
            size_mb: 1800,
            min_ram_gb: 16,
            is_streaming: false,
            is_recommended: false,
            is_builtin: false,
            languages_label: "1,600+ languages".to_string(),
            description: "Covers South Asian, African, and regional languages (Tamil, Bengali, Swahili, Urdu, etc.).".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-large-v3-turbo-q5".to_string(),
            name: "Whisper Large v3 Turbo (Quantized)".to_string(),
            family: "OpenAI".to_string(),
            hf_repo: "ggerganov/whisper.cpp (ggml-large-v3-turbo-q5_0.bin)".to_string(),
            runtime: "whisper.cpp".to_string(),
            size_mb: 547,
            min_ram_gb: 8,
            is_streaming: false,
            is_recommended: false,
            is_builtin: false,
            languages_label: "99 languages".to_string(),
            description: "Quantized Whisper Large v3 Turbo for fast 99-language offline transcription.".to_string(),
        },
        ModelCatalogEntry {
            id: "whisper-tiny-en".to_string(),
            name: "Whisper Tiny (English)".to_string(),
            family: "OpenAI".to_string(),
            hf_repo: "ggerganov/whisper.cpp (ggml-tiny.en.bin)".to_string(),
            runtime: "whisper.cpp".to_string(),
            size_mb: 75,
            min_ram_gb: 4,
            is_streaming: false,
            is_recommended: false,
            is_builtin: false,
            languages_label: "English".to_string(),
            description: "Lightweight 75 MB English model for older laptops.".to_string(),
        },
    ]
}

pub fn llm_model_catalog() -> Vec<ModelCatalogEntry> {
    vec![
        ModelCatalogEntry {
            id: "qwen3.5-2b-q4".to_string(),
            name: "Qwen3.5 2B (Recommended)".to_string(),
            family: "Qwen".to_string(),
            hf_repo: "ONNX-community/Qwen3.5-2B-4bit (GGUF Q4_K_M)".to_string(),
            runtime: "llama.cpp (Vulkan / CUDA / CPU)".to_string(),
            size_mb: 1200,
            min_ram_gb: 8,
            is_streaming: true,
            is_recommended: true,
            is_builtin: false,
            languages_label: "Multilingual".to_string(),
            description: "Fast local LLM for Polished formatting, progressive sentence cleanup, and translation.".to_string(),
        },
        ModelCatalogEntry {
            id: "qwen3.5-9b-q4".to_string(),
            name: "Qwen3.5 9B".to_string(),
            family: "Qwen".to_string(),
            hf_repo: "ONNX-community/Qwen3.5-9B-4bit (GGUF Q4_K_M)".to_string(),
            runtime: "llama.cpp (Vulkan / CUDA / CPU)".to_string(),
            size_mb: 5800,
            min_ram_gb: 16,
            is_streaming: true,
            is_recommended: false,
            is_builtin: false,
            languages_label: "Multilingual".to_string(),
            description: "Higher nuance on long dictations and complex voice selection transforms.".to_string(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptHistoryItem {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub raw_text: String,
    pub formatted_text: String,
    pub duration_seconds: f32,
    pub word_count: usize,
    pub wpm: u32,
    pub model_id: String,
    pub polish_level: PolishLevel,
    pub target_app_name: String,
    pub category: AppFormattingCategory,
    pub trace_steps: Vec<String>,
    pub audio_wav_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DictationStatsSummary {
    pub total_words: u64,
    pub total_dictations: u64,
    pub total_speaking_seconds: f64,
    pub average_wpm: u32,
    pub time_saved_minutes: u32,
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub daily_word_counts: HashMap<String, u32>,
    pub hourly_counts: [u32; 24],
    pub top_apps: HashMap<String, u32>,
}

impl DictationStatsSummary {
    pub fn record_item(&mut self, item: &TranscriptHistoryItem) {
        self.total_words += item.word_count as u64;
        self.total_dictations += 1;
        self.total_speaking_seconds += item.duration_seconds as f64;
        if self.total_speaking_seconds > 1.0 {
            self.average_wpm = ((self.total_words as f64 / (self.total_speaking_seconds / 60.0)).round() as u32).clamp(40, 320);
        }
        // Time saved vs 42 WPM manual typing
        let typing_minutes = self.total_words as f64 / 42.0;
        let speaking_minutes = self.total_speaking_seconds / 60.0;
        self.time_saved_minutes = (typing_minutes - speaking_minutes).max(0.0).round() as u32;

        let day_key = format!(
            "{:04}-{:02}-{:02}",
            item.timestamp.year(),
            item.timestamp.month(),
            item.timestamp.day()
        );
        *self.daily_word_counts.entry(day_key).or_insert(0) += item.word_count as u32;
        let hr = (item.timestamp.hour() as usize) % 24;
        self.hourly_counts[hr] += 1;
        *self.top_apps.entry(item.target_app_name.clone()).or_insert(0) += item.word_count as u32;
    }
}
