//! Optional encryption of history text and recordings (finding S4).
//!
//! The data is encrypted with a random key that lives in the data folder, itself protected
//! by a [`KeyProtector`]. On Windows the protector is DPAPI, which ties the key to the
//! signed-in account: another account, or a copy of the disk, cannot read it. The Windows
//! implementation lives in `wren-app`; this crate only knows the trait, so it builds and is
//! tested on any platform.

use std::path::{Path, PathBuf};

use chacha20poly1305::aead::Aead;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use wren_core::WrenError;

use crate::files::{atomic_write, read_limited, Backup};

/// Protects a small secret for the current user. Implemented with DPAPI on Windows.
pub trait KeyProtector {
    /// Wraps `secret` so that only the same user can unwrap it.
    fn protect(&self, secret: &[u8]) -> Result<Vec<u8>, String>;
    /// Reverses [`KeyProtector::protect`]. Fails for a different user or tampered data.
    fn unprotect(&self, wrapped: &[u8]) -> Result<Vec<u8>, String>;
}

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
/// First byte of every sealed blob, so the layout can change later.
const BLOB_VERSION: u8 = 1;
/// A wrapped key is small; anything larger is not a key file.
const MAX_KEY_FILE_BYTES: u64 = 64 * 1024;

/// Encrypts and decrypts with the data key. Cheap to clone.
#[derive(Clone)]
pub struct Cipher {
    key: [u8; KEY_LEN],
    key_path: PathBuf,
}

impl std::fmt::Debug for Cipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the key.
        f.debug_struct("Cipher")
            .field("key_path", &self.key_path)
            .finish_non_exhaustive()
    }
}

impl Cipher {
    /// Loads the data key from `key_path`, creating a new one if there is none.
    ///
    /// An existing key that cannot be unwrapped is an error and is left untouched: replacing
    /// it would make everything encrypted with it unreadable for good.
    pub fn load_or_create(
        key_path: &Path,
        protector: &dyn KeyProtector,
    ) -> Result<Self, WrenError> {
        let locked = |reason: String| WrenError::DataLocked {
            path: key_path.to_path_buf(),
            reason,
        };
        match read_limited(key_path, MAX_KEY_FILE_BYTES) {
            Ok(wrapped) => {
                let key = protector.unprotect(&wrapped).map_err(locked)?;
                let key: [u8; KEY_LEN] = key
                    .try_into()
                    .map_err(|_| locked("the stored key has the wrong length".to_owned()))?;
                Ok(Self {
                    key,
                    key_path: key_path.to_path_buf(),
                })
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut key = [0u8; KEY_LEN];
                getrandom::fill(&mut key)
                    .map_err(|error| locked(format!("no random numbers available: {error}")))?;
                let wrapped = protector.protect(&key).map_err(locked)?;
                atomic_write(key_path, &wrapped, Backup::None).map_err(|source| WrenError::Io {
                    context: "write encryption key",
                    path: key_path.to_path_buf(),
                    source,
                })?;
                Ok(Self {
                    key,
                    key_path: key_path.to_path_buf(),
                })
            }
            Err(source) => Err(WrenError::Io {
                context: "read encryption key",
                path: key_path.to_path_buf(),
                source,
            }),
        }
    }

    fn locked(&self, reason: &str) -> WrenError {
        WrenError::DataLocked {
            path: self.key_path.clone(),
            reason: reason.to_owned(),
        }
    }

    fn engine(&self) -> Result<XChaCha20Poly1305, WrenError> {
        XChaCha20Poly1305::new_from_slice(&self.key).map_err(|_| self.locked("invalid key"))
    }

    /// Encrypts `plain`. The result carries its own random nonce and an integrity tag.
    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, WrenError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| self.locked("no random numbers available"))?;
        let sealed = self
            .engine()?
            .encrypt(&XNonce::from(nonce), plain)
            .map_err(|_| self.locked("encryption failed"))?;
        let mut blob = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        blob.push(BLOB_VERSION);
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&sealed);
        Ok(blob)
    }

    /// Decrypts a blob made by [`Cipher::seal`]. Fails if it was made with another key or
    /// has been altered.
    pub fn open(&self, blob: &[u8]) -> Result<Vec<u8>, WrenError> {
        let (version, rest) = blob
            .split_first()
            .ok_or_else(|| self.locked("empty data"))?;
        if *version != BLOB_VERSION || rest.len() < NONCE_LEN {
            return Err(self.locked("unrecognised encrypted data"));
        }
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce
            .try_into()
            .map_err(|_| self.locked("unrecognised encrypted data"))?;
        self.engine()?
            .decrypt(&XNonce::from(nonce), sealed)
            .map_err(|_| self.locked("the data does not match the key"))
    }
}

/// Stand-in protectors for tests in this crate and in crates that use the store.
pub mod testing {
    use super::KeyProtector;

    /// Reversible, keyed scrambling. Not security: it only makes "wrong user" testable.
    #[derive(Debug, Clone, Copy)]
    pub struct FakeProtector {
        pub user: u8,
    }

    impl KeyProtector for FakeProtector {
        fn protect(&self, secret: &[u8]) -> Result<Vec<u8>, String> {
            let mut out = vec![self.user];
            out.extend(secret.iter().map(|byte| byte ^ self.user));
            Ok(out)
        }

        fn unprotect(&self, wrapped: &[u8]) -> Result<Vec<u8>, String> {
            match wrapped.split_first() {
                Some((user, rest)) if *user == self.user => {
                    Ok(rest.iter().map(|byte| byte ^ self.user).collect())
                }
                _ => Err("protected for a different user".to_owned()),
            }
        }
    }

    /// A protector that always fails, as DPAPI does when the profile is unavailable.
    #[derive(Debug, Clone, Copy)]
    pub struct BrokenProtector;

    impl KeyProtector for BrokenProtector {
        fn protect(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("protection unavailable".to_owned())
        }

        fn unprotect(&self, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("protection unavailable".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{BrokenProtector, FakeProtector};
    use super::*;

    #[test]
    fn seal_and_open_round_trip_and_hide_the_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cipher =
            Cipher::load_or_create(&dir.path().join("history.key"), &FakeProtector { user: 7 })
                .expect("cipher");
        let secret = "Let's move the launch review to Thursday.";
        let sealed = cipher.seal(secret.as_bytes()).expect("seal");
        assert!(
            !sealed.windows(6).any(|w| w == b"launch"),
            "plain text visible in the blob"
        );
        assert_eq!(cipher.open(&sealed).expect("open"), secret.as_bytes());
        // A fresh nonce every time.
        assert_ne!(sealed, cipher.seal(secret.as_bytes()).expect("seal again"));
        assert_eq!(
            cipher.open(&cipher.seal(b"").expect("seal")).expect("open"),
            b""
        );
    }

    #[test]
    fn key_is_stored_wrapped_and_reused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.key");
        let protector = FakeProtector { user: 7 };
        let first = Cipher::load_or_create(&path, &protector).expect("create");
        let sealed = first.seal(b"hello").expect("seal");
        let second = Cipher::load_or_create(&path, &protector).expect("load");
        assert_eq!(second.open(&sealed).expect("open"), b"hello");
        let on_disk = std::fs::read(&path).expect("read");
        assert_ne!(
            &on_disk[1..],
            first.key.as_slice(),
            "the key must not be stored bare"
        );
        assert!(!format!("{first:?}").contains(&format!("{:?}", first.key)));
    }

    #[test]
    fn another_user_cannot_unlock_and_the_key_file_survives() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.key");
        Cipher::load_or_create(&path, &FakeProtector { user: 7 }).expect("create");
        let before = std::fs::read(&path).expect("read");
        let error = Cipher::load_or_create(&path, &FakeProtector { user: 8 }).expect_err("locked");
        assert_eq!(error.code(), "data_locked");
        assert_eq!(
            std::fs::read(&path).expect("read"),
            before,
            "the key file was replaced"
        );
    }

    #[test]
    fn tampering_and_garbage_are_detected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cipher = Cipher::load_or_create(&dir.path().join("k"), &FakeProtector { user: 1 })
            .expect("cipher");
        let mut sealed = cipher.seal(b"important").expect("seal");
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert_eq!(
            cipher.open(&sealed).expect_err("tampered").code(),
            "data_locked"
        );
        for garbage in [
            &b""[..],
            &[1u8][..],
            &[9u8; 40][..],
            b"plain text that was never sealed",
        ] {
            assert!(cipher.open(garbage).is_err());
        }
    }

    #[test]
    fn unavailable_protection_is_an_error_and_creates_no_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.key");
        let error = Cipher::load_or_create(&path, &BrokenProtector).expect_err("must fail");
        assert_eq!(error.code(), "data_locked");
        assert!(!path.exists());
    }
}
