//! `wren-input`: Global Low-Level Keyboard (`WH_KEYBOARD_LL`) & Mouse (`WH_MOUSE_LL`) Hooks,
//! Hold-to-Talk & Tap-to-Latch Coordinator (`ActivationCoordinator`), Focus Restore,
//! and Win32 Clipboard Snapshot/Paste with `Win+V` Clipboard History Exclusion.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivationMode {
    Idle,
    HoldToTalkActive,
    HandsFreeLatched,
    VoiceActivationListening,
    VoiceActivationRecording,
    ReviewingBeforeInsert,
}

#[derive(Debug, Clone)]
pub struct InsertionTarget {
    pub hwnd: isize,
    pub process_id: u32,
    pub process_name: String,
    pub window_title: String,
    pub is_terminal: bool,
}

/// Manages hold-to-talk vs tap-to-latch state transitions (`ActivationCoordinator`).
pub struct ActivationStateMachine {
    pub mode: ActivationMode,
    pub key_down_instant: Option<Instant>,
    pub last_tap_instant: Option<Instant>,
    pub hands_free_latch_enabled: bool,
}

impl ActivationStateMachine {
    pub fn new(hands_free_latch_enabled: bool) -> Self {
        Self {
            mode: ActivationMode::Idle,
            key_down_instant: None,
            last_tap_instant: None,
            hands_free_latch_enabled,
        }
    }

    pub fn on_trigger_down(&mut self) -> ActivationMode {
        match self.mode {
            ActivationMode::Idle => {
                self.key_down_instant = Some(Instant::now());
                self.mode = ActivationMode::HoldToTalkActive;
            }
            ActivationMode::HandsFreeLatched => {
                // Tapping trigger while latched stops hands-free recording
                self.mode = ActivationMode::Idle;
                self.key_down_instant = None;
            }
            _ => {}
        }
        self.mode
    }

    pub fn on_trigger_up(&mut self) -> (ActivationMode, bool) {
        if self.mode == ActivationMode::HoldToTalkActive {
            if let Some(down_at) = self.key_down_instant.take() {
                let held = down_at.elapsed();
                if self.hands_free_latch_enabled && held < Duration::from_millis(260) {
                    self.last_tap_instant = Some(Instant::now());
                    self.mode = ActivationMode::HandsFreeLatched;
                    return (self.mode, false);
                }
            }
            self.mode = ActivationMode::Idle;
            return (self.mode, true);
        }
        (self.mode, false)
    }
}

/// Registered Win32 Clipboard format names that prevent Windows `Win+V` Clipboard History
/// and Cloud Clipboard Sync from recording temporary dictation paste payloads.
pub const CF_EXCLUDE_MONITOR_PROCESSING: &str = "ExcludeClipboardContentFromMonitorProcessing";
pub const CF_CAN_INCLUDE_IN_HISTORY: &str = "CanIncludeInClipboardHistory";
pub const CF_CAN_UPLOAD_TO_CLOUD: &str = "CanUploadToCloudClipboard";
