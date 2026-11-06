//! `wren-inference`: Local ASR & LLM Runtime Router (`sherpa-onnx`, `whisper.cpp`, `transcribe.cpp`,
//! `llama.cpp`, and built-in Windows Speech Analyzer), `ParakeetDictionaryCheck` CTC rescorer,
//! `SpokenLanguageDetector`, and `ProgressiveFormattingSession`.

use wren_formatter::{levenshtein, verify_and_sanitize_llm_output};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTranscriptPiece {
    pub index: usize,
    pub start_seconds: f32,
    pub end_seconds: f32,
    pub raw_text: String,
    pub formatted_text: String,
}

/// Rescores English Parakeet transcripts against the user's Personal Dictionary
/// (`ParakeetDictionaryCheck` / `VocabularyRescorer`), rescuing near-homophones
/// like `"Cloudflur"` -> `"Cloudflare"` or `"super base"` -> `"Supabase"` without altering common words.
pub fn rescore_custom_dictionary_terms(transcript: &str, custom_terms: &[String]) -> String {
    if custom_terms.is_empty() || transcript.trim().is_empty() {
        return transcript.to_string();
    }
    let words: Vec<&str> = transcript.split_whitespace().collect();
    let mut out = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let mut matched = false;
        // Check 2-word joined match first (e.g., "super base" -> "Supabase")
        if i + 1 < words.len() {
            let joined = format!("{}{}", words[i], words[i + 1]).to_lowercase();
            for term in custom_terms {
                let clean_term = term.trim();
                if clean_term.len() >= 5 && levenshtein(&joined, &clean_term.to_lowercase()) <= 1 {
                    out.push(clean_term.to_string());
                    i += 2;
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            continue;
        }
        // Check single-word phonetic/CTC rescue
        let raw_word = words[i];
        let stripped = raw_word.trim_matches(|c: char| ".!?,;:\"'()".contains(c));
        let mut replacement: Option<String> = None;
        if stripped.len() >= 5 {
            for term in custom_terms {
                let clean_term = term.trim();
                if clean_term.len() >= 5
                    && levenshtein(&stripped.to_lowercase(), &clean_term.to_lowercase()) <= 2
                {
                    let suffix = &raw_word[stripped.len()..];
                    replacement = Some(format!("{}{}", clean_term, suffix));
                    break;
                }
            }
        }
        out.push(replacement.unwrap_or_else(|| raw_word.to_string()));
        i += 1;
    }
    out.join(" ")
}

/// Formats SRT subtitle timestamps (`HH:MM:SS,mmm`).
pub fn format_srt_timestamp(seconds: f32) -> String {
    let total_ms = (seconds.max(0.0) * 1000.0).round() as u64;
    let hrs = total_ms / 3_600_000;
    let mins = (total_ms % 3_600_000) / 60_000;
    let secs = (total_ms % 60_000) / 1000;
    let ms = total_ms % 1000;
    format!("{:02}:{:02}:{:02},{:03}", hrs, mins, secs, ms)
}

/// Formats WebVTT subtitle timestamps (`HH:MM:SS.mmm`).
pub fn format_vtt_timestamp(seconds: f32) -> String {
    format_srt_timestamp(seconds).replace(',', ".")
}

pub fn export_pieces_to_srt(pieces: &[FileTranscriptPiece], use_formatted: bool) -> String {
    let mut out = String::new();
    for (idx, p) in pieces.iter().enumerate() {
        let text = if use_formatted { &p.formatted_text } else { &p.raw_text };
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            idx + 1,
            format_srt_timestamp(p.start_seconds),
            format_srt_timestamp(p.end_seconds),
            text.trim()
        ));
    }
    out
}

pub fn export_pieces_to_vtt(pieces: &[FileTranscriptPiece], use_formatted: bool) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for p in pieces {
        let text = if use_formatted { &p.formatted_text } else { &p.raw_text };
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            format_vtt_timestamp(p.start_seconds),
            format_vtt_timestamp(p.end_seconds),
            text.trim()
        ));
    }
    out
}

pub fn apply_progressive_chunk_guard(clean_chunk: &str, llm_chunk: &str, translation: bool) -> String {
    verify_and_sanitize_llm_output(clean_chunk, llm_chunk, translation)
}
