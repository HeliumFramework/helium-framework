use anyhow::Result;
use clap::Subcommand;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
#[derive(Debug, Subcommand)]
pub enum CheckAction {
    /// Verify one or more files exist (resolving HELIUM_RUN_DIR and workdir) and emit structured sensor JSON
    Exists {
        /// Paths to verify
        paths: Vec<String>,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Verify one or more files exist and contain valid JSON, emitting structured sensor JSON
    Json {
        /// JSON file paths to validate
        paths: Vec<String>,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Verify a file contains an exact substring pattern, emitting structured sensor JSON
    Contains {
        /// File path to inspect (resolves HELIUM_RUN_DIR and workdir)
        path: String,
        /// Required substring to search for
        #[arg(long)]
        pattern: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Export repository status and git diff cleanly to an artifact file (portable across OSes)
    GitDiff {
        /// Destination artifact path (e.g. artifacts/code-review/changes.patch)
        #[arg(long)]
        out: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
    /// Export a lightweight repository snapshot (file listing + git log/status if available) to an artifact file
    RepoSnapshot {
        /// Destination artifact path (e.g. artifacts/discovery/repo-snapshot.txt)
        #[arg(long)]
        out: String,
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
    },
}

pub fn run_check_action(action: CheckAction) -> Result<()> {
    match action {
        CheckAction::Exists { paths, workdir } => {
            let mut missing = Vec::new();
            for raw in &paths {
                let resolved = resolve_check_read_path(&workdir, raw);
                if !resolved.exists() {
                    missing.push(format!("missing file: {raw}"));
                }
            }
            let passed = missing.is_empty();
            let report = serde_json::json!({
                "status": if passed { "pass" } else { "fail" },
                "summary": if passed {
                    format!("All {} declared file(s) exist", paths.len())
                } else {
                    format!("{} missing file(s)", missing.len())
                },
                "findings": missing
            });
            println!("{}", serde_json::to_string(&report)?);
            if !passed {
                std::process::exit(1);
            }
        }
        CheckAction::Json { paths, workdir } => {
            let mut findings = Vec::new();
            for raw in &paths {
                let resolved = resolve_check_read_path(&workdir, raw);
                if !resolved.exists() {
                    findings.push(format!("missing JSON file: {raw}"));
                    continue;
                }
                match fs::read_to_string(&resolved) {
                    Ok(content) => {
                        if let Err(err) = serde_json::from_str::<serde_json::Value>(&content) {
                            findings.push(format!("invalid JSON in {raw}: {err}"));
                        }
                    }
                    Err(err) => findings.push(format!("failed to read {raw}: {err}")),
                }
            }
            let passed = findings.is_empty();
            let report = serde_json::json!({
                "status": if passed { "pass" } else { "fail" },
                "summary": if passed {
                    format!("All {} JSON file(s) are valid", paths.len())
                } else {
                    format!("{} JSON validation issue(s)", findings.len())
                },
                "findings": findings
            });
            println!("{}", serde_json::to_string(&report)?);
            if !passed {
                std::process::exit(1);
            }
        }
        CheckAction::Contains {
            path,
            pattern,
            workdir,
        } => {
            let resolved = resolve_check_read_path(&workdir, &path);
            let mut findings = Vec::new();
            let mut passed = false;
            if !resolved.exists() {
                findings.push(format!("missing file: {path}"));
            } else {
                match fs::read_to_string(&resolved) {
                    Ok(content) => {
                        if content.contains(&pattern) {
                            passed = true;
                        } else {
                            findings.push(format!("{path} must contain '{pattern}'"));
                        }
                    }
                    Err(err) => findings.push(format!("failed to read {path}: {err}")),
                }
            }
            let report = serde_json::json!({
                "status": if passed { "pass" } else { "fail" },
                "summary": if passed {
                    format!("{path} contains '{pattern}'")
                } else {
                    format!("{path} is missing required pattern '{pattern}'")
                },
                "findings": findings
            });
            println!("{}", serde_json::to_string(&report)?);
            if !passed {
                std::process::exit(1);
            }
        }
        CheckAction::GitDiff { out, workdir } => {
            let target = resolve_check_write_path(&workdir, &out);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            let status_out = Command::new("git")
                .args(["status", "--short"])
                .current_dir(&workdir)
                .output();
            let diff_out = Command::new("git")
                .args(["diff"])
                .current_dir(&workdir)
                .output();

            let mut body = String::new();
            match (status_out, diff_out) {
                (Ok(st), Ok(df)) if st.status.success() && df.status.success() => {
                    body.push_str("# git status --short\n");
                    let st_txt = String::from_utf8_lossy(&st.stdout);
                    if st_txt.trim().is_empty() {
                        body.push_str("(working tree clean)\n");
                    } else {
                        body.push_str(&st_txt);
                    }
                    body.push_str("\n# git diff\n");
                    let df_txt = String::from_utf8_lossy(&df.stdout);
                    if df_txt.trim().is_empty() {
                        body.push_str("(no unstaged diff)\n");
                    } else {
                        body.push_str(&df_txt);
                    }
                }
                _ => {
                    body.push_str("# git diff unavailable (directory is not a git repository)\n");
                }
            }
            fs::write(&target, body)?;
            println!("Wrote diff snapshot to {}", target.display());
        }
        CheckAction::RepoSnapshot { out, workdir } => {
            let target = resolve_check_write_path(&workdir, &out);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }

            let mut body = String::new();
            body.push_str(&format!("# Repository Snapshot: {}\n\n", workdir.display()));

            if let Ok(st) = Command::new("git")
                .args(["status", "--short"])
                .current_dir(&workdir)
                .output()
            {
                if st.status.success() {
                    body.push_str("## git status --short\n");
                    body.push_str(&String::from_utf8_lossy(&st.stdout));
                    body.push('\n');
                }
            }
            if let Ok(log) = Command::new("git")
                .args(["log", "-n", "10", "--oneline"])
                .current_dir(&workdir)
                .output()
            {
                if log.status.success() {
                    body.push_str("## git log -n 10 --oneline\n");
                    body.push_str(&String::from_utf8_lossy(&log.stdout));
                    body.push('\n');
                }
            }

            body.push_str("## Top-Level Files\n");
            let mut entries = Vec::new();
            if let Ok(rd) = fs::read_dir(&workdir) {
                for entry in rd.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name == ".git" || name == ".helium" || name == "target" {
                        continue;
                    }
                    let suffix = if entry.path().is_dir() { "/" } else { "" };
                    entries.push(format!("- {name}{suffix}"));
                }
            }
            entries.sort();
            for e in entries {
                body.push_str(&e);
                body.push('\n');
            }

            fs::write(&target, body)?;
            println!("Wrote repo snapshot to {}", target.display());
        }
    }
    Ok(())
}

fn resolve_check_read_path(workdir: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    if let Ok(run_dir) = std::env::var("HELIUM_RUN_DIR") {
        let candidate = PathBuf::from(run_dir).join(p);
        if candidate.exists() {
            return candidate;
        }
    }
    workdir.join(p)
}

fn resolve_check_write_path(workdir: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        return p.to_path_buf();
    }
    let normalized = raw.replace('\\', "/");
    if (normalized.starts_with("artifacts/") || normalized.starts_with("reviews/"))
        && std::env::var("HELIUM_RUN_DIR").is_ok()
    {
        return PathBuf::from(std::env::var("HELIUM_RUN_DIR").unwrap()).join(p);
    }
    workdir.join(p)
}
