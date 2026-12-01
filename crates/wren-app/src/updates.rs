//! In-app updates (D4): a signed update check that policy can turn off.
//!
//! Wren asks `latest.json` on GitHub Releases (`tauri.conf.json`, `plugins.updater`) whether
//! a newer version is out. The installer it downloads is checked against the minisign public
//! key built into this copy, and the signature must name the version announced
//! (`requireSignedVersion`), so a replayed older release cannot pose as a new one. The NSIS
//! installer then runs in passive mode (`/P /UPDATE`), replaces the files and starts Wren again.
//!
//! No request is made unless the person presses "Check for updates" or turns on the daily
//! check (`general.check_for_updates`, off by default). Checking is not offered at all when:
//! - policy turns it off: `DisableUpdates` = 1 (DWORD) under
//!   `HKLM\SOFTWARE\Policies\Wren` or `HKCU\SOFTWARE\Policies\Wren`;
//! - Wren was installed from the MSI (administrators deploy updates the same way);
//! - this copy was not installed by an installer (a development build or a copied folder).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::System::Registry::{
    RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD,
};

use crate::state::lock;

const POLICY_KEY: &str = r"SOFTWARE\Policies\Wren";
const POLICY_VALUE: &str = "DisableUpdates";
/// First automatic check after start, then once a day.
const FIRST_CHECK: Duration = Duration::from_secs(120);
const INTERVAL: Duration = Duration::from_secs(24 * 3600);
/// Longest wait for the answer to "is there an update?".
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest download of the installer (over 100 MB with the speech model).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How much of the release notes is shown.
const MAX_NOTES_CHARS: usize = 600;

/// What the Settings page shows. Every state is something that happened, never assumed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdateState {
    /// This copy does not update itself; `reason` says why and what to do instead.
    Unavailable {
        reason: String,
    },
    /// Not checked since Wren started.
    NotChecked,
    Checking,
    UpToDate,
    Available {
        version: String,
        notes: Option<String>,
    },
    Downloading {
        version: String,
        /// None until the server says how big the installer is.
        percent: Option<u8>,
    },
    /// The installer is starting; Wren closes now.
    Installing {
        version: String,
    },
    Failed {
        message: String,
    },
}

pub struct Updates {
    state: Mutex<UpdateState>,
    pending: Mutex<Option<Update>>,
    busy: AtomicBool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledBy {
    /// The per-user NSIS installer: can update itself.
    PerUserInstaller,
    /// The MSI, normally deployed by an administrator.
    Msi,
    /// Not installed by either (a development build, a copied folder).
    Nothing,
}

pub fn installed_by() -> InstalledBy {
    use tauri::utils::config::BundleType;
    match tauri::utils::platform::bundle_type() {
        Some(BundleType::Nsis) => InstalledBy::PerUserInstaller,
        Some(BundleType::Msi) => InstalledBy::Msi,
        _ => InstalledBy::Nothing,
    }
}

fn policy_value(root: HKEY) -> Option<u32> {
    let key = HSTRING::from(POLICY_KEY);
    let value = HSTRING::from(POLICY_VALUE);
    let mut data = 0u32;
    let mut size = 4u32;
    // SAFETY: valid strings and a 4-byte buffer for a DWORD.
    let status = unsafe {
        RegGetValueW(
            root,
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
    };
    (status == WIN32_ERROR(0)).then_some(data)
}

fn turned_off_by_policy() -> bool {
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .any(|root| policy_value(root).is_some_and(|v| v != 0))
}

/// Why this copy cannot update itself, if it cannot. Read once at start.
fn unavailable_reason(
    installed: InstalledBy,
    policy_off: bool,
    configured: bool,
) -> Option<String> {
    if policy_off {
        return Some("Your organisation has turned off update checks for Wren.".to_owned());
    }
    match installed {
        InstalledBy::Msi => Some(
            "Wren was installed for everyone on this PC (MSI), so updates come from whoever installed it.".to_owned(),
        ),
        InstalledBy::Nothing => Some(
            "This copy of Wren was not installed with the Wren installer, so it cannot update itself. Install Wren to get updates.".to_owned(),
        ),
        InstalledBy::PerUserInstaller if !configured => {
            Some("This build of Wren has no update key, so it cannot check for updates.".to_owned())
        }
        InstalledBy::PerUserInstaller => None,
    }
}

/// Development builds can test checking against another server and key:
/// `WREN_UPDATE_ENDPOINT` and `WREN_UPDATE_PUBKEY`. Release builds ignore both.
fn test_override() -> Option<(String, Option<String>)> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let endpoint = std::env::var("WREN_UPDATE_ENDPOINT").ok()?;
    Some((endpoint, std::env::var("WREN_UPDATE_PUBKEY").ok()))
}

impl Updates {
    pub fn new(handle: &AppHandle) -> Self {
        let configured = handle
            .config()
            .plugins
            .0
            .get("updater")
            .and_then(|u| u.get("pubkey"))
            .and_then(|k| k.as_str())
            .is_some_and(|k| !k.is_empty());
        let state = if test_override().is_some() {
            UpdateState::NotChecked
        } else {
            match unavailable_reason(installed_by(), turned_off_by_policy(), configured) {
                Some(reason) => UpdateState::Unavailable { reason },
                None => UpdateState::NotChecked,
            }
        };
        tracing::info!(?state, "updates");
        Self {
            state: Mutex::new(state),
            pending: Mutex::new(None),
            busy: AtomicBool::new(false),
        }
    }

    pub fn state(&self) -> UpdateState {
        lock(&self.state).clone()
    }

    pub fn allowed(&self) -> bool {
        !matches!(self.state(), UpdateState::Unavailable { .. })
    }

    fn set(&self, handle: &AppHandle, state: UpdateState) {
        *lock(&self.state) = state;
        let _ = handle.emit("wren:changed", "updates");
    }

    fn updater(handle: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
        let mut builder = handle
            .updater_builder()
            .timeout(CHECK_TIMEOUT)
            .on_before_exit({
                let handle = handle.clone();
                // The installer is starting and the process exits next: remove the tray
                // icon so no stale icon is left behind.
                move || {
                    tracing::info!("closing for the update");
                    handle.cleanup_before_exit();
                }
            });
        if let Some((endpoint, pubkey)) = test_override() {
            let url = endpoint.parse().map_err(|e| format!("{e}"))?;
            builder = builder.endpoints(vec![url]).map_err(|e| e.to_string())?;
            if let Some(key) = pubkey {
                builder = builder.pubkey(key);
            }
        }
        builder.build().map_err(|e| e.to_string())
    }

    /// Asks whether a newer version is out. Returns the new state.
    pub async fn check(&self, handle: &AppHandle) -> UpdateState {
        if !self.allowed() {
            return self.state();
        }
        if self.busy.swap(true, Ordering::SeqCst) {
            return self.state();
        }
        self.set(handle, UpdateState::Checking);
        let result = match Self::updater(handle) {
            Ok(updater) => updater.check().await.map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        let state = match result {
            Ok(Some(update)) => {
                let state = UpdateState::Available {
                    version: update.version.clone(),
                    // The notes come from the update server, not from the signed installer:
                    // shown as plain text, and only the first few lines' worth.
                    notes: update
                        .body
                        .as_deref()
                        .map(str::trim)
                        .filter(|b| !b.is_empty())
                        .map(|b| b.chars().take(MAX_NOTES_CHARS).collect()),
                };
                *lock(&self.pending) = Some(update);
                state
            }
            Ok(None) => UpdateState::UpToDate,
            Err(reason) => {
                tracing::warn!(%reason, "update check failed");
                UpdateState::Failed {
                    message: format!(
                        "Wren could not check for updates ({reason}). Check the internet connection and try again."
                    ),
                }
            }
        };
        self.busy.store(false, Ordering::SeqCst);
        self.set(handle, state.clone());
        state
    }

    /// Downloads the update found by the last check, verifies its signature and starts the
    /// installer; on success the process exits inside this call. `may_close` is asked again
    /// when the download has finished (it can take minutes, and a dictation may have started
    /// meanwhile); when it gives a reason, nothing is installed and the update stays on offer.
    pub async fn install(
        &self,
        handle: &AppHandle,
        may_close: impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(mut update) = lock(&self.pending).clone() else {
            return Err("Check for updates first.".to_owned());
        };
        // The check's short limit would otherwise apply to the whole download, and the
        // installer (with the speech model) is over 100 MB.
        update.timeout = Some(DOWNLOAD_TIMEOUT);
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err("Wren is already checking for or downloading an update.".to_owned());
        }
        let version = update.version.clone();
        self.set(
            handle,
            UpdateState::Downloading {
                version: version.clone(),
                percent: None,
            },
        );
        let mut received = 0u64;
        let mut shown = None;
        let result = update
            .download(
                |chunk, total| {
                    received += chunk as u64;
                    let percent = total
                        .filter(|t| *t > 0)
                        .map(|t| u8::try_from((received * 100 / t).min(100)).unwrap_or(100));
                    if percent != shown {
                        shown = percent;
                        self.set(
                            handle,
                            UpdateState::Downloading {
                                version: version.clone(),
                                percent,
                            },
                        );
                    }
                },
                || {},
            )
            .await;
        if result.is_ok() {
            if let Err(reason) = may_close() {
                self.busy.store(false, Ordering::SeqCst);
                self.set(
                    handle,
                    UpdateState::Available {
                        version,
                        notes: None,
                    },
                );
                return Err(reason);
            }
        }
        // `download` verifies the minisign signature before returning the bytes.
        let installed = result.and_then(|bytes| {
            self.set(
                handle,
                UpdateState::Installing {
                    version: version.clone(),
                },
            );
            tracing::info!(%version, "starting the update installer");
            update.install(bytes)
        });
        self.busy.store(false, Ordering::SeqCst);
        match installed {
            // Not reached on Windows: `install` exits the process once the installer runs.
            Ok(()) => Ok(()),
            Err(error) => {
                tracing::warn!(%error, "update failed");
                let message = format!(
                    "The update to Wren {version} could not be installed ({error}). Nothing was changed."
                );
                self.set(
                    handle,
                    UpdateState::Failed {
                        message: message.clone(),
                    },
                );
                Err(message)
            }
        }
    }
}

/// Checks two minutes after start and then once a day while `general.check_for_updates` is
/// on. A found update becomes a notice on Home and Settings.
pub fn start_daily_check(app: Arc<crate::state::App>) {
    let handle = app.handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            let updates = handle.state::<Updates>();
            if !updates.allowed() {
                break;
            }
            if app.config().settings.general.check_for_updates {
                let state = tauri::async_runtime::block_on(updates.check(&handle));
                if let UpdateState::Available { version, .. } = state {
                    app.add_notice(crate::state::Notice {
                        id: "update_available".into(),
                        message: format!("Wren {version} is available."),
                        actions: vec![
                            ("update_install", "Install and restart"),
                            ("dismiss", "Later"),
                        ],
                    });
                }
            }
            std::thread::sleep(INTERVAL);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_per_user_install_with_a_key_and_no_policy_updates_itself() {
        assert_eq!(
            unavailable_reason(InstalledBy::PerUserInstaller, false, true),
            None
        );
        for (installed, policy, configured) in [
            (InstalledBy::PerUserInstaller, true, true),
            (InstalledBy::PerUserInstaller, false, false),
            (InstalledBy::Msi, false, true),
            (InstalledBy::Nothing, false, true),
            (InstalledBy::Msi, true, true),
        ] {
            assert!(
                unavailable_reason(installed, policy, configured).is_some(),
                "{installed:?} policy={policy} configured={configured}"
            );
        }
        // Policy wins over every other reason.
        assert!(unavailable_reason(InstalledBy::Msi, true, true)
            .is_some_and(|r| r.contains("organisation")));
    }

    #[test]
    fn states_serialise_for_the_page() {
        let json = serde_json::to_value(UpdateState::Downloading {
            version: "2.0.1".into(),
            percent: Some(40),
        })
        .unwrap_or_default();
        assert_eq!(json["state"], "downloading");
        assert_eq!(json["percent"], 40);
        assert_eq!(
            serde_json::to_value(UpdateState::UpToDate).unwrap_or_default()["state"],
            "up_to_date"
        );
    }
}
