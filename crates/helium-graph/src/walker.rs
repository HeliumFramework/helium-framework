use crate::model::{FileRecord, Language};
use anyhow::{Context, Result};
use ignore::WalkBuilder;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 1_500_000;

const SKIPPED_DIRS: &[&str] = &[
    ".git",
    ".helium",
    ".codegraph",
    ".nuxt",
    ".output",
    ".next",
    ".venv",
    "venv",
    "__pycache__",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "bin",
    "obj",
    "vendor",
    ".gradle",
    ".idea",
    ".vs",
];

#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub record: FileRecord,
    pub abs_path: PathBuf,
    pub content: String,
}

pub fn normalize_rel_path(root: &Path, path: &Path) -> Result<String> {
    let rel = path
        .strip_prefix(root)
        .with_context(|| format!("path {} is not under {}", path.display(), root.display()))?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        parts.push(comp.as_os_str().to_string_lossy().into_owned());
    }
    Ok(parts.join("/"))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn is_skipped_dir_name(name: &str) -> bool {
    SKIPPED_DIRS.contains(&name)
}

pub fn discover_source_files(root: &Path) -> Result<Vec<(String, PathBuf, Language)>> {
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut files = Vec::new();

    let walker = WalkBuilder::new(&canonical_root)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .filter_entry(|entry| {
            let Some(name) = entry.file_name().to_str() else {
                return true;
            };
            if entry.depth() > 0 && entry.file_type().is_some_and(|ft| ft.is_dir()) {
                return !is_skipped_dir_name(name);
            }
            true
        })
        .build();

    for entry in walker {
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        let Some(language) = Language::from_path(path) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let Ok(rel_path) = normalize_rel_path(&canonical_root, path) else {
            continue;
        };
        files.push((rel_path, path.to_path_buf(), language));
    }

    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

pub fn read_scanned_file(
    rel_path: String,
    abs_path: PathBuf,
    language: Language,
) -> Result<Option<ScannedFile>> {
    let bytes = match fs::read(&abs_path) {
        Ok(b) => b,
        Err(_) => return Ok(None),
    };
    if bytes.len() as u64 > MAX_FILE_BYTES || bytes.contains(&0) {
        return Ok(None);
    }
    let Ok(content) = String::from_utf8(bytes) else {
        return Ok(None);
    };
    let sha256 = sha256_bytes(content.as_bytes());
    let line_count = content.lines().count() as u32;
    let size_bytes = content.len() as u64;
    Ok(Some(ScannedFile {
        record: FileRecord {
            path: rel_path,
            language,
            sha256,
            line_count,
            size_bytes,
        },
        abs_path,
        content,
    }))
}

pub fn hash_file_on_disk(abs_path: &Path) -> Option<String> {
    let bytes = fs::read(abs_path).ok()?;
    Some(sha256_bytes(&bytes))
}

pub fn is_test_file_path(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    let file_name = lower.rsplit('/').next().unwrap_or(&lower);
    lower.contains("/tests/")
        || lower.starts_with("tests/")
        || lower.contains("/__tests__/")
        || lower.contains("/test/")
        || lower.starts_with("test/")
        || file_name.ends_with("_test.go")
        || file_name.ends_with("_test.rs")
        || file_name.ends_with("_test.py")
        || file_name.starts_with("test_")
        || file_name.contains(".test.")
        || file_name.contains(".spec.")
        || file_name.ends_with("test.java")
        || file_name.ends_with("tests.java")
        || file_name.ends_with("test.cs")
        || file_name.ends_with("tests.cs")
        || file_name == "tests.rs"
}
