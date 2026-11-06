//! `wren-workspace`: Developer Mode (`WorkspaceContextProvider`) for Windows Terminals & IDEs.
//! Discovers project roots (`.git`, `Cargo.toml`, `package.json`, `pyproject.toml`, `.sln`, etc.)
//! and indexes workspace filenames in memory for `SpokenNameMatcher`.

use std::path::{Path, PathBuf};

pub const PROJECT_ROOT_MARKERS: &[&str] = &[
    ".git",
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "go.mod",
    "Package.cs",
    "CMakeLists.txt",
];

pub fn find_project_root(start_dir: &Path) -> Option<PathBuf> {
    let mut cur = Some(start_dir);
    while let Some(dir) = cur {
        for marker in PROJECT_ROOT_MARKERS {
            if dir.join(marker).exists() {
                return Some(dir.to_path_buf());
            }
        }
        cur = dir.parent();
    }
    None
}

pub fn index_workspace_files(root: &Path, max_files: usize) -> Vec<String> {
    let mut out = Vec::new();
    collect_files_bounded(root, root, &mut out, max_files, 0);
    out
}

fn collect_files_bounded(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
    max_files: usize,
    depth: usize,
) {
    if depth > 6 || out.len() >= max_files {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        if out.len() >= max_files {
            break;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "dist" | "build" | "bin" | "obj") {
            continue;
        }
        if path.is_dir() {
            collect_files_bounded(root, &path, out, max_files, depth + 1);
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}
