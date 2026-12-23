use glob::{MatchOptions, Pattern};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IntegrityError {
    #[error("invalid glob pattern '{pattern}': {message}")]
    InvalidGlob { pattern: String, message: String },
    #[error("I/O error while hashing {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ImmutableSnapshot {
    hashes: BTreeMap<String, String>,
}

impl ImmutableSnapshot {
    pub fn capture(workdir: &Path, patterns: &[String]) -> Result<Self, IntegrityError> {
        let hashes = collect_hashes(workdir, patterns)?;
        Ok(Self { hashes })
    }

    pub fn file_count(&self) -> usize {
        self.hashes.len()
    }

    pub fn verify(&self, workdir: &Path, patterns: &[String]) -> Result<(), Vec<String>> {
        let current = match collect_hashes(workdir, patterns) {
            Ok(map) => map,
            Err(err) => return Err(vec![err.to_string()]),
        };

        let mut violations = Vec::new();

        for (path, old_hash) in &self.hashes {
            match current.get(path) {
                None => violations.push(format!("deleted: {path}")),
                Some(new_hash) if new_hash != old_hash => {
                    violations.push(format!("modified: {path}"));
                }
                Some(_) => {}
            }
        }

        for path in current.keys() {
            if !self.hashes.contains_key(path) {
                violations.push(format!("added: {path}"));
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(violations)
        }
    }
}

fn collect_hashes(
    workdir: &Path,
    patterns: &[String],
) -> Result<BTreeMap<String, String>, IntegrityError> {
    if patterns.is_empty() {
        return Ok(BTreeMap::new());
    }

    let mut compiled = Vec::with_capacity(patterns.len());
    let mut include_helium = false;
    let mut include_target = false;

    for raw in patterns {
        let normalized = raw.replace('\\', "/");
        let normalized = normalized.trim_start_matches("./");
        if normalized.starts_with(".helium") {
            include_helium = true;
        }
        if normalized.starts_with("target") {
            include_target = true;
        }
        let pat = Pattern::new(normalized).map_err(|e| IntegrityError::InvalidGlob {
            pattern: raw.clone(),
            message: e.to_string(),
        })?;
        compiled.push(pat);
    }

    let match_opts = MatchOptions {
        case_sensitive: true,
        require_literal_separator: false,
        require_literal_leading_dot: false,
    };

    let mut files = Vec::new();
    walk_files(workdir, workdir, include_helium, include_target, &mut files)?;

    let mut map = BTreeMap::new();
    for file in files {
        let rel = normalize_relative(workdir, &file);
        if compiled.iter().any(|p| p.matches_with(&rel, match_opts)) {
            let digest = hash_file(&file)?;
            map.insert(rel, digest);
        }
    }
    Ok(map)
}

fn walk_files(
    root: &Path,
    dir: &Path,
    include_helium: bool,
    include_target: bool,
    out: &mut Vec<PathBuf>,
) -> Result<(), IntegrityError> {
    let entries = fs::read_dir(dir).map_err(|source| IntegrityError::Io {
        path: dir.display().to_string(),
        source,
    })?;

    for entry in entries {
        let entry = entry.map_err(|source| IntegrityError::Io {
            path: dir.display().to_string(),
            source,
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| IntegrityError::Io {
            path: path.display().to_string(),
            source,
        })?;

        if file_type.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                let is_top_level = dir == root;
                if name == ".git"
                    || (is_top_level && name == ".helium" && !include_helium)
                    || (is_top_level && name == "target" && !include_target)
                {
                    continue;
                }
            }
            walk_files(root, &path, include_helium, include_target, out)?;
        } else if file_type.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn normalize_relative(workdir: &Path, file: &Path) -> String {
    let rel: PathBuf = file
        .strip_prefix(workdir)
        .map(Path::to_path_buf)
        .unwrap_or_else(|_| file.to_path_buf());
    rel.to_string_lossy().replace('\\', "/")
}

fn hash_file(path: &Path) -> Result<String, IntegrityError> {
    let bytes = fs::read(path).map_err(|source| IntegrityError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn detects_modification_addition_and_deletion() {
        let tmp = tempdir().unwrap();
        let tests_dir = tmp.path().join("tests").join("contracts");
        fs::create_dir_all(&tests_dir).unwrap();
        let file_a = tests_dir.join("a.txt");
        fs::write(&file_a, "original").unwrap();

        let patterns = vec!["tests/contracts/**".to_string()];
        let snap = ImmutableSnapshot::capture(tmp.path(), &patterns).unwrap();
        assert_eq!(snap.file_count(), 1);
        assert!(snap.verify(tmp.path(), &patterns).is_ok());

        // Modify existing file
        fs::write(&file_a, "tampered").unwrap();
        let errs = snap.verify(tmp.path(), &patterns).unwrap_err();
        assert_eq!(errs, vec!["modified: tests/contracts/a.txt"]);

        // Restore and add unexpected file
        fs::write(&file_a, "original").unwrap();
        let file_b = tests_dir.join("b.txt");
        fs::write(&file_b, "extra").unwrap();
        let errs = snap.verify(tmp.path(), &patterns).unwrap_err();
        assert_eq!(errs, vec!["added: tests/contracts/b.txt"]);

        // Remove both
        fs::remove_file(&file_b).unwrap();
        fs::remove_file(&file_a).unwrap();
        let errs = snap.verify(tmp.path(), &patterns).unwrap_err();
        assert_eq!(errs, vec!["deleted: tests/contracts/a.txt"]);
    }
}
