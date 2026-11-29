//! Recording devices by endpoint ID, with full friendly names (finding R13).

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, E_ACCESSDENIED};
use windows::Win32::Media::Audio::{
    eCapture, eConsole, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

use wren_core::WrenError;

use super::{hr_text, ComGuard};
use crate::capture::{DeviceInfo, MicrophoneChoice};

pub(crate) fn enumerator() -> Result<IMMDeviceEnumerator, WrenError> {
    // SAFETY: plain COM activation on a thread with COM initialised.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(|e| {
        WrenError::MicrophoneUnavailable {
            reason: format!("device enumerator: {}", hr_text(e.code())),
        }
    })
}

/// Takes ownership of a COM-allocated string.
fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: `p` is a valid NUL-terminated string allocated with CoTaskMemAlloc.
    let s = unsafe { p.to_string() }.unwrap_or_default();
    // SAFETY: freed exactly once, after the copy above.
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

pub(crate) fn device_id(device: &IMMDevice) -> String {
    // SAFETY: COM call on a live interface.
    unsafe { device.GetId() }
        .map(take_pwstr)
        .unwrap_or_default()
}

pub(crate) fn device_name(device: &IMMDevice) -> String {
    // SAFETY: COM calls on live interfaces; the PROPVARIANT is cleared after use.
    let name = unsafe {
        device.OpenPropertyStore(STGM_READ).and_then(|store| {
            let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
            let text = PropVariantToStringAlloc(&value).map(take_pwstr);
            let _ = PropVariantClear(&mut value);
            text
        })
    };
    match name {
        Ok(name) if !name.trim().is_empty() => name,
        _ => "Microphone".to_owned(),
    }
}

fn is_active(device: &IMMDevice) -> bool {
    // SAFETY: COM call on a live interface.
    unsafe { device.GetState() }.is_ok_and(|state: DEVICE_STATE| state == DEVICE_STATE_ACTIVE)
}

pub(crate) fn default_device(
    enumerator: &IMMDeviceEnumerator,
    flow: EDataFlow,
) -> Result<IMMDevice, WrenError> {
    // SAFETY: COM call on a live interface.
    unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(|e| {
        if e.code() == ERROR_NOT_FOUND.to_hresult() {
            WrenError::MicrophoneUnavailable {
                reason: "no default device".into(),
            }
        } else if e.code() == E_ACCESSDENIED {
            WrenError::MicrophoneBlocked
        } else {
            WrenError::MicrophoneUnavailable {
                reason: format!("default device: {}", hr_text(e.code())),
            }
        }
    })
}

/// The device for `choice`, which must be present and enabled.
pub(crate) fn resolve(
    enumerator: &IMMDeviceEnumerator,
    choice: &MicrophoneChoice,
) -> Result<IMMDevice, WrenError> {
    match choice {
        MicrophoneChoice::SystemDefault => default_device(enumerator, eCapture),
        MicrophoneChoice::Endpoint(id) => {
            // SAFETY: COM call with a valid wide string that outlives it.
            let device = unsafe { enumerator.GetDevice(&HSTRING::from(id.as_str())) }
                .map_err(|_| WrenError::MicrophoneMissing { id: id.clone() })?;
            if is_active(&device) {
                Ok(device)
            } else {
                Err(WrenError::MicrophoneMissing { id: id.clone() })
            }
        }
    }
}

/// Active recording devices, the Windows default first.
pub fn list() -> Result<Vec<DeviceInfo>, WrenError> {
    let _com = ComGuard::init().map_err(|hr| WrenError::MicrophoneUnavailable {
        reason: format!("COM: {}", hr_text(hr)),
    })?;
    let enumerator = enumerator()?;
    let default_id = default_device(&enumerator, eCapture)
        .ok()
        .map(|d| device_id(&d));
    // SAFETY: COM calls on live interfaces; indices are below GetCount.
    let devices = unsafe {
        let collection = enumerator
            .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
            .map_err(|e| WrenError::MicrophoneUnavailable {
                reason: format!("enumerate: {}", hr_text(e.code())),
            })?;
        let count = collection.GetCount().unwrap_or(0);
        let mut devices = Vec::with_capacity(count as usize);
        for i in 0..count {
            if let Ok(device) = collection.Item(i) {
                let id = device_id(&device);
                devices.push(DeviceInfo {
                    is_default: default_id.as_deref() == Some(id.as_str()),
                    name: device_name(&device),
                    id,
                });
            }
        }
        devices
    };
    let mut devices = devices;
    devices.sort_by_key(|d| !d.is_default);
    Ok(devices)
}
