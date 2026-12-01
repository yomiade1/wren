//! Speech models Wren knows about, where their files live, and checking them before use.
//!
//! Every model file has a pinned size and SHA-256. A model is used only after all of its
//! files have been checked ([`verify`]), so a truncated download or a tampered file never
//! reaches the engine. Hashes were taken from the official sherpa-onnx release archives
//! (whose own hashes are in `docs/rewrite/decisions/engine.md`) on 2026-11-28.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use wren_core::{CancelToken, WrenError};

/// One file of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pub name: &'static str,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: &'static str,
}

/// Where a model can be downloaded from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelArchive {
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// A speech model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelSpec {
    /// Stable id, stored in `settings.speech.model` and used as the folder name.
    pub id: &'static str,
    /// Name for people.
    pub name: &'static str,
    /// Primary BCP 47 language subtags the model recognises.
    pub languages: &'static [&'static str],
    /// Installed with Wren rather than downloaded.
    pub bundled: bool,
    pub encoder: ModelFile,
    pub decoder: ModelFile,
    pub joiner: ModelFile,
    pub tokens: ModelFile,
    pub archive: ModelArchive,
    /// Credit required by the licence, for the About screen.
    pub attribution: &'static str,
}

impl ModelSpec {
    pub fn files(&self) -> [ModelFile; 4] {
        [self.encoder, self.decoder, self.joiner, self.tokens]
    }

    pub fn total_size(&self) -> u64 {
        self.files().iter().map(|f| f.size).sum()
    }

    /// Whether the model is meant for `language` (a BCP 47 tag; only the primary subtag
    /// is compared).
    pub fn supports(&self, language: &str) -> bool {
        let primary = language
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        self.languages.iter().any(|l| *l == primary)
    }
}

const NVIDIA_CREDIT: &str =
    "Parakeet speech model by NVIDIA, licensed under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/).";

/// Parakeet TDT 110M, int8, English. Installed with Wren (decision D2).
pub const BUNDLED_MODEL: ModelSpec = ModelSpec {
    id: "parakeet-tdt-110m-en",
    name: "Parakeet TDT 110M (English, built in)",
    languages: &["en"],
    bundled: true,
    encoder: ModelFile {
        name: "encoder.int8.onnx",
        size: 131_113_202,
        sha256: "0f35509ddeb9b39002fb077d979a9fe74f06eb0bc4dd5c34f512f82e5111d657",
    },
    decoder: ModelFile {
        name: "decoder.int8.onnx",
        size: 3_955_863,
        sha256: "f7c331c5504c2e593c76ed22b728e3f554af6c4a383dde862e719ced08b1da19",
    },
    joiner: ModelFile {
        name: "joiner.int8.onnx",
        size: 1_411_403,
        sha256: "bf7dff69e9f2cdbe9943d70da358f38b361c115ba0105bae7e908e0d6ec782f6",
    },
    tokens: ModelFile {
        name: "tokens.txt",
        size: 9_953,
        sha256: "450e56bd2f036fe5b6aa821865838cc5aa9d8b0106134ce9a9ba0664abe6cd10",
    },
    archive: ModelArchive {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8.tar.bz2",
        size: 108_035_095,
        sha256: "f628312e9fdf8686374cb01a69425c41732529d540860311f16f37cbc32cfe9b",
    },
    attribution: NVIDIA_CREDIT,
};

/// Parakeet TDT 0.6B v2, int8, English. Optional download: most accurate.
pub const PARAKEET_V2: ModelSpec = ModelSpec {
    id: "parakeet-tdt-0.6b-v2-en",
    name: "Parakeet TDT 0.6B v2 (English, most accurate)",
    languages: &["en"],
    bundled: false,
    encoder: ModelFile {
        name: "encoder.int8.onnx",
        size: 652_282_309,
        sha256: "92a10bd9c23936ea0566c29f963bc57c2a5df4261b6a8921c39abea66557ca8b",
    },
    decoder: ModelFile {
        name: "decoder.int8.onnx",
        size: 7_257_753,
        sha256: "4d097bae3bac5c96018d5293ba39f1b657296102b142affda40378f38b020f41",
    },
    joiner: ModelFile {
        name: "joiner.int8.onnx",
        size: 1_739_080,
        sha256: "77a29f3e5ac7d37074e0af465391b80f314015d5b97f0f90c6c7767f1d56f428",
    },
    tokens: ModelFile {
        name: "tokens.txt",
        size: 9_384,
        sha256: "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d",
    },
    archive: ModelArchive {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8.tar.bz2",
        size: 482_440_461,
        sha256: "6fc4426b54aa549a0019b8a75b8dea59164e71790a37ac56a045ad57f915f714",
    },
    attribution: NVIDIA_CREDIT,
};

/// Parakeet TDT 0.6B v3, int8, 25 European languages. Optional download.
pub const PARAKEET_V3: ModelSpec = ModelSpec {
    id: "parakeet-tdt-0.6b-v3",
    name: "Parakeet TDT 0.6B v3 (25 European languages)",
    languages: &[
        "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hr", "hu", "it", "lt", "lv",
        "mt", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "uk",
    ],
    bundled: false,
    encoder: ModelFile {
        name: "encoder.int8.onnx",
        size: 652_282_294,
        sha256: "1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479",
    },
    decoder: ModelFile {
        name: "decoder.int8.onnx",
        size: 11_845_274,
        sha256: "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
    },
    joiner: ModelFile {
        name: "joiner.int8.onnx",
        size: 6_355_277,
        sha256: "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
    },
    tokens: ModelFile {
        name: "tokens.txt",
        size: 93_939,
        sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
    },
    archive: ModelArchive {
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2",
        size: 487_211_443,
        sha256: "1495e91b59d7fc53ddca91f3431758ec99f8fa253fdb0e1e851be0f72b14b0f9",
    },
    attribution: NVIDIA_CREDIT,
};

/// Every model Wren offers.
pub fn catalogue() -> &'static [ModelSpec] {
    &[BUNDLED_MODEL, PARAKEET_V2, PARAKEET_V3]
}

/// The model for `settings.speech.model`; `None` (or an unknown id) is the bundled model.
pub fn find(id: Option<&str>) -> &'static ModelSpec {
    id.and_then(|id| catalogue().iter().find(|m| m.id == id))
        .unwrap_or(&catalogue()[0])
}

/// A model whose files have all passed their size and SHA-256 checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedModel {
    pub spec: &'static ModelSpec,
    pub dir: PathBuf,
}

impl VerifiedModel {
    pub fn path(&self, file: &ModelFile) -> PathBuf {
        self.dir.join(file.name)
    }
}

/// Lowercase hex SHA-256 of a file, checking `cancel` as it goes.
pub fn sha256_file(path: &Path, cancel: &CancelToken) -> std::io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(Some(digest.iter().map(|b| format!("{b:02x}")).collect()))
}

/// Checks every file of `spec` in `dir`.
pub fn verify(
    spec: &'static ModelSpec,
    dir: &Path,
    cancel: &CancelToken,
) -> Result<VerifiedModel, WrenError> {
    let damaged = |file: &ModelFile, reason: String| WrenError::ModelDamaged {
        model: spec.id.to_owned(),
        file: file.name.to_owned(),
        reason,
    };
    // Sizes first: cheap, and catches a missing or partial download without hashing.
    for file in spec.files() {
        let path = dir.join(file.name);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() == file.size => {}
            Ok(meta) if meta.is_file() => {
                return Err(damaged(
                    &file,
                    format!("size {} instead of {}", meta.len(), file.size),
                ))
            }
            Ok(_) | Err(_) => {
                return Err(WrenError::ModelMissing {
                    model: spec.id.to_owned(),
                    path: path.clone(),
                })
            }
        }
    }
    for file in spec.files() {
        let path = dir.join(file.name);
        let hash = sha256_file(&path, cancel)
            .map_err(|e| damaged(&file, format!("read: {e}")))?
            .ok_or(WrenError::Cancelled)?;
        if hash != file.sha256 {
            return Err(damaged(&file, "SHA-256 does not match".into()));
        }
    }
    Ok(VerifiedModel {
        spec,
        dir: dir.to_owned(),
    })
}

/// Where models are looked for, in order: `models` beside the running program (the bundled
/// model, installed beside `wren.exe`), `models` one folder up when the program is in a
/// folder named `bin` (the installed `wren-cli.exe`, which sits in `<install>\bin`), `models`
/// in the data folder (downloads), and in development builds the repository's `.deps\models`.
pub fn search_roots(data_root: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(PathBuf::from))
    {
        dirs.push(dir.join("models"));
        if dir
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
        {
            if let Some(install) = dir.parent() {
                dirs.push(install.join("models"));
            }
        }
    }
    dirs.push(data_root.join("models"));
    if cfg!(debug_assertions) {
        dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.deps/models"));
    }
    dirs
}

/// Finds and verifies `spec` in the first of `roots` that has a folder named after it.
/// Typical roots: `<install dir>\models` (bundled) and `<data dir>\models` (downloads).
pub fn locate(
    spec: &'static ModelSpec,
    roots: &[PathBuf],
    cancel: &CancelToken,
) -> Result<VerifiedModel, WrenError> {
    let mut first_error = None;
    for root in roots {
        let dir = root.join(spec.id);
        if !dir.is_dir() {
            continue;
        }
        match verify(spec, &dir, cancel) {
            Ok(model) => return Ok(model),
            Err(WrenError::Cancelled) => return Err(WrenError::Cancelled),
            Err(e) => {
                tracing::warn!(code = e.code(), "model folder rejected: {e}");
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| WrenError::ModelMissing {
        model: spec.id.to_owned(),
        path: roots.first().map(|r| r.join(spec.id)).unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny fake model whose files are written by the test.
    fn tiny() -> &'static ModelSpec {
        const fn f(name: &'static str, size: u64, sha256: &'static str) -> ModelFile {
            ModelFile { name, size, sha256 }
        }
        // SHA-256 of "a", "b", "c" and "d".
        static SPEC: ModelSpec = ModelSpec {
            id: "tiny",
            name: "Tiny",
            languages: &["en"],
            bundled: false,
            encoder: f(
                "encoder.onnx",
                1,
                "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb",
            ),
            decoder: f(
                "decoder.onnx",
                1,
                "3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d",
            ),
            joiner: f(
                "joiner.onnx",
                1,
                "2e7d2c03a9507ae265ecf5b5356885a53393a2029d241394997265a1a25aefc6",
            ),
            tokens: f(
                "tokens.txt",
                1,
                "18ac3e7343f016890c510e93f935261169d9e3f565436429830faf0934f4f8e4",
            ),
            archive: ModelArchive {
                url: "",
                size: 0,
                sha256: "",
            },
            attribution: "",
        };
        &SPEC
    }

    fn write_tiny(dir: &Path) {
        for (name, body) in [
            ("encoder.onnx", "a"),
            ("decoder.onnx", "b"),
            ("joiner.onnx", "c"),
            ("tokens.txt", "d"),
        ] {
            std::fs::write(dir.join(name), body).expect("write");
        }
    }

    #[test]
    fn a_complete_model_verifies() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("tiny");
        std::fs::create_dir(&dir).expect("mkdir");
        write_tiny(&dir);
        let model = locate(tiny(), &[root.path().to_owned()], &CancelToken::new()).expect("ok");
        assert_eq!(model.dir, dir);
        assert_eq!(model.path(&tiny().tokens), dir.join("tokens.txt"));
    }

    #[test]
    fn missing_short_and_altered_files_are_refused() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir = root.path().join("tiny");
        std::fs::create_dir(&dir).expect("mkdir");
        let cancel = CancelToken::new();
        assert!(matches!(
            verify(tiny(), &dir, &cancel),
            Err(WrenError::ModelMissing { .. })
        ));
        write_tiny(&dir);
        std::fs::write(dir.join("joiner.onnx"), "").expect("truncate");
        assert!(matches!(
            verify(tiny(), &dir, &cancel),
            Err(WrenError::ModelDamaged { file, .. }) if file == "joiner.onnx"
        ));
        std::fs::write(dir.join("joiner.onnx"), "x").expect("tamper");
        assert!(matches!(
            verify(tiny(), &dir, &cancel),
            Err(WrenError::ModelDamaged { reason, .. }) if reason.contains("SHA-256")
        ));
        cancel.cancel();
        write_tiny(&dir);
        assert!(matches!(
            verify(tiny(), &dir, &cancel),
            Err(WrenError::Cancelled)
        ));
    }

    #[test]
    fn locate_tries_each_root_and_reports_the_first_problem() {
        let bad = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(bad.path().join("tiny")).expect("mkdir");
        let good = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(good.path().join("tiny")).expect("mkdir");
        write_tiny(&good.path().join("tiny"));
        let cancel = CancelToken::new();
        let roots = [bad.path().to_owned(), good.path().to_owned()];
        assert_eq!(
            locate(tiny(), &roots, &cancel).expect("ok").dir,
            good.path().join("tiny")
        );
        assert!(matches!(
            locate(tiny(), &roots[..1], &cancel),
            Err(WrenError::ModelMissing { .. })
        ));
        assert!(matches!(
            locate(tiny(), &[], &cancel),
            Err(WrenError::ModelMissing { .. })
        ));
    }

    #[test]
    fn catalogue_is_consistent() {
        let ids: Vec<_> = catalogue().iter().map(|m| m.id).collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(catalogue().iter().filter(|m| m.bundled).count(), 1);
        assert_eq!(find(None).id, BUNDLED_MODEL.id);
        assert_eq!(find(Some("nope")).id, BUNDLED_MODEL.id);
        assert_eq!(find(Some("parakeet-tdt-0.6b-v3")).id, PARAKEET_V3.id);
        for m in catalogue() {
            for f in m.files() {
                assert_eq!(f.sha256.len(), 64);
                assert!(f
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
            }
            assert!(m
                .archive
                .url
                .starts_with("https://github.com/k2-fsa/sherpa-onnx/"));
            assert!(m.supports("en-GB"));
        }
        assert!(PARAKEET_V3.supports("de-DE"));
        assert!(!BUNDLED_MODEL.supports("de"));
        assert!(BUNDLED_MODEL.total_size() > 130_000_000);
    }
}
