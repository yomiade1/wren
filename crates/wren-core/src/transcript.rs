/// One stretch of recognised speech with its position in the audio.
///
/// Produced by file transcription and consumed by the export writers. Times are measured
/// from the start of the audio and come from the speech engine, never from estimates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptSegment {
    /// Start, in milliseconds.
    pub start_ms: u64,
    /// End, in milliseconds.
    pub end_ms: u64,
    /// The words as the engine heard them.
    pub raw_text: String,
    /// The words after formatting.
    pub text: String,
}

impl TranscriptSegment {
    pub fn new(start_ms: u64, end_ms: u64, text: impl Into<String>) -> Self {
        let text = text.into();
        Self {
            start_ms,
            end_ms,
            raw_text: text.clone(),
            text,
        }
    }
}
