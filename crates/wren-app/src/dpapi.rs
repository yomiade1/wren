//! Key protection with the Windows Data Protection API (finding S4).
//!
//! DPAPI ties a secret to the signed-in Windows account: another account on the same PC, or
//! anyone reading a copy of the disk, cannot unwrap it. `wren-store` uses this to protect the
//! key that encrypts history text and recordings.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use wren_store::KeyProtector;

/// Mixed into the protection so that a blob made for another purpose is not accepted here.
/// Not a secret.
const PURPOSE: &[u8] = b"Wren data key v1";

/// Protects secrets for the current Windows user. Never shows a prompt.
#[derive(Debug, Clone, Copy, Default)]
pub struct Dpapi;

fn blob(bytes: &[u8]) -> Result<CRYPT_INTEGER_BLOB, String> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| "data too large for DPAPI".to_owned())?,
        // DPAPI only reads its input buffers.
        pbData: bytes.as_ptr().cast_mut(),
    })
}

/// Copies a DPAPI output buffer, wipes it and frees it.
fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if out.pbData.is_null() {
        return Vec::new();
    }
    let len = out.cbData as usize;
    // SAFETY: on success DPAPI returns a buffer of `cbData` bytes allocated with LocalAlloc,
    // which we own until we free it. It is read, zeroed and freed exactly once, here.
    unsafe {
        let bytes = std::slice::from_raw_parts(out.pbData, len).to_vec();
        std::ptr::write_bytes(out.pbData, 0, len);
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        bytes
    }
}

impl KeyProtector for Dpapi {
    fn protect(&self, secret: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(secret)?;
        let purpose = blob(PURPOSE)?;
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` and `purpose` point at live slices for the duration of the call,
        // and `out` is a valid place for DPAPI to write its result.
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&purpose),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|error| format!("CryptProtectData failed: {error}"))?;
        Ok(take(out))
    }

    fn unprotect(&self, wrapped: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(wrapped)?;
        let purpose = blob(PURPOSE)?;
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in `protect`.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                Some(&purpose),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|error| format!("CryptUnprotectData failed: {error}"))?;
        Ok(take(out))
    }
}

#[cfg(test)]
mod tests {
    use wren_store::{Limits, NewEntry, Outcome, Store};

    use super::*;

    #[test]
    fn round_trip_for_the_current_user() {
        let secret = [7u8; 32];
        let wrapped = Dpapi.protect(&secret).expect("protect");
        assert_ne!(wrapped, secret);
        assert!(wrapped.len() > secret.len());
        assert!(
            !wrapped.windows(8).any(|w| w == [7u8; 8]),
            "secret visible in the blob"
        );
        assert_eq!(Dpapi.unprotect(&wrapped).expect("unprotect"), secret);
        assert_eq!(
            Dpapi
                .unprotect(&Dpapi.protect(&[]).expect("protect"))
                .expect("unprotect"),
            b""
        );
    }

    #[test]
    fn tampered_or_foreign_data_is_rejected() {
        let mut wrapped = Dpapi.protect(b"secret key material").expect("protect");
        let last = wrapped.len() - 1;
        wrapped[last] ^= 0xFF;
        assert!(Dpapi.unprotect(&wrapped).is_err());
        assert!(Dpapi.unprotect(b"never protected").is_err());
        assert!(Dpapi.unprotect(&[]).is_err());
    }

    /// The store, encrypted with the real protector, end to end.
    #[test]
    fn store_encrypts_with_dpapi() {
        let dir = tempfile::tempdir().expect("tempdir");
        let entry = NewEntry {
            created_at_ms: 1_800_000_000_000,
            raw_text: "the zebracrossing plan".to_owned(),
            text: "The zebracrossing plan.".to_owned(),
            app_name: "Notes".to_owned(),
            app_process: "notes.exe".to_owned(),
            category: wren_store::Formatting::default()
                .options_for(None, "en")
                .category,
            polish: wren_store::Formatting::default().polish,
            model: "test".to_owned(),
            duration_ms: 1_000,
            trace: Vec::new(),
            outcome: Outcome::Inserted,
        };
        let id = {
            let mut store = Store::open(dir.path(), Some(&Dpapi), Limits::default()).expect("open");
            store
                .add(&entry, Some(b"RIFF zebracrossing"))
                .expect("add")
                .id
        };
        for item in std::fs::read_dir(dir.path())
            .expect("list")
            .filter_map(Result::ok)
        {
            if item.path().is_file() {
                let bytes = std::fs::read(item.path()).expect("read");
                assert!(
                    !bytes.windows(13).any(|w| w == b"zebracrossing"),
                    "plain text in {:?}",
                    item.path()
                );
            }
        }
        let store = Store::open(dir.path(), Some(&Dpapi), Limits::default()).expect("reopen");
        assert_eq!(
            store.history().get(id).expect("get").expect("entry").text,
            entry.text
        );
        assert_eq!(
            store.recording(id).expect("recording").as_deref(),
            Some(&b"RIFF zebracrossing"[..])
        );
    }
}
