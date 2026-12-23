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
    /// Automatically resolve and run lint or test verification (override -> agent-discovered JSON -> repo scan)
    AutoVerify {
        /// Verification kind ('lint' or 'test')
        #[arg(long)]
        kind: String,
        /// Optional explicit command override (ignored when empty or 'auto')
        #[arg(long = "override")]
        override_cmd: Option<String>,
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
                .args([
                    "diff",
                    "--no-ext-diff",
                    "--",
                    ".",
                    ":(exclude).helium/runs/**",
                ])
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
                    append_staged_and_new(&workdir, &mut body)?;
                }
                _ => {
                    body.push_str("# git diff unavailable (directory is not a git repository)\n");
                }
            }
            fs::write(&target, body)?;
            eprintln!("Wrote diff snapshot to {}", target.display());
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
            eprintln!("Wrote repo snapshot to {}", target.display());
        }
        CheckAction::AutoVerify {
            kind,
            override_cmd,
            workdir,
        } => {
            run_auto_verify(&workdir, &kind, override_cmd.as_deref())?;
        }
    }
    Ok(())
}

fn run_auto_verify(workdir: &Path, kind: &str, override_cmd: Option<&str>) -> Result<()> {
    let normalized = kind.trim().to_ascii_lowercase();
    if normalized != "lint" && normalized != "test" {
        anyhow::bail!("unsupported auto-verify kind '{kind}'; expected 'lint' or 'test'");
    }

    let resolved = resolve_auto_verify_command(workdir, &normalized, override_cmd)?;
    let Some((command, source)) = resolved else {
        let report = serde_json::json!({
            "status": "pass",
            "source": "none",
            "summary": format!("Nenhum comando de {normalized} detectado no repositório ou nos artefatos; verificação ignorada."),
            "findings": []
        });
        println!("{}", serde_json::to_string(&report)?);
        return Ok(());
    };

    use helium_tools::sandbox::{CommandRequest, LocalProcessSandbox, SandboxProvider};
    use std::collections::BTreeMap;
    use std::time::Duration;

    eprintln!("[helium auto-verify:{normalized}] ({source}) running: {command}");
    let req = CommandRequest::portable_shell(
        &command,
        workdir.to_path_buf(),
        BTreeMap::new(),
        None,
        Duration::from_secs(600),
    );
    let out = LocalProcessSandbox.execute(&req)?;
    if !out.stdout.trim().is_empty() {
        eprintln!("{}", out.stdout.trim_end());
    }
    if !out.stderr.trim().is_empty() {
        eprintln!("{}", out.stderr.trim_end());
    }

    let passed = out.exit_code == 0;
    let mut findings = Vec::new();
    if !passed {
        let combined = format!("{}\n{}", out.stdout, out.stderr);
        let excerpt: String = combined.trim().chars().take(1200).collect();
        findings.push(if excerpt.is_empty() {
            format!("Comando '{command}' falhou com código {}", out.exit_code)
        } else {
            format!(
                "Comando '{command}' falhou (exit {}): {excerpt}",
                out.exit_code
            )
        });
    }
    let report = serde_json::json!({
        "status": if passed { "pass" } else { "fail" },
        "source": source,
        "resolved_command": command,
        "exit_code": out.exit_code,
        "summary": if passed {
            format!("Verificação '{normalized}' aprovada ({command}, via {source})")
        } else {
            format!("Verificação '{normalized}' falhou (exit {}, comando: {command})", out.exit_code)
        },
        "findings": findings
    });
    println!("{}", serde_json::to_string(&report)?);
    if !passed {
        std::process::exit(out.exit_code.max(1));
    }
    Ok(())
}

fn resolve_auto_verify_command(
    workdir: &Path,
    kind: &str,
    override_cmd: Option<&str>,
) -> Result<Option<(String, &'static str)>> {
    if let Some(raw) = override_cmd.map(str::trim).filter(|s| !s.is_empty()) {
        if !raw.eq_ignore_ascii_case("auto") {
            anyhow::ensure!(
                crate::cmd::session::real_check(raw),
                "invalid no-op verification command '{raw}'"
            );
            return Ok(Some((raw.to_string(), "explicit_override")));
        }
    }

    // 2. Agent-discovered commands written during Discovery or Tech Spec (reviewed at human gate)
    for rel in [
        "artifacts/tech-spec/verification-commands.json",
        "artifacts/discovery/verification-commands.json",
    ] {
        let candidate = resolve_check_read_path(workdir, rel);
        if let Some(cmd) = read_verification_json_command(&candidate, kind) {
            return Ok(Some((cmd, "agent_discovered")));
        }
    }

    // 3. Fresh deterministic repository scan (works even if repo was scaffolded during implementation)
    let inventory = crate::context::scan_workspace(workdir)?;
    let detected = match kind {
        "lint" => inventory.commands.lint.first().cloned(),
        "test" => inventory
            .commands
            .test
            .first()
            .cloned()
            .or_else(|| inventory.commands.build.first().cloned()),
        _ => None,
    };
    Ok(detected
        .filter(|c| crate::cmd::session::real_check(c))
        .map(|c| (c, "repo_scan")))
}

fn read_verification_json_command(path: &Path, kind: &str) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let keys: &[&str] = if kind == "lint" {
        &["lint_cmd", "lint"]
    } else {
        &["test_cmd", "test"]
    };
    for key in keys {
        if let Some(cmd) = val.get(*key).and_then(|v| v.as_str()).map(str::trim) {
            if !cmd.is_empty()
                && !cmd.eq_ignore_ascii_case("auto")
                && crate::cmd::session::real_check(cmd)
            {
                return Some(cmd.to_string());
            }
        }
    }
    None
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

// Never add files to the index just to obtain review evidence.
fn append_staged_and_new(root: &Path, body: &mut String) -> Result<()> {
    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let out = Command::new("git").current_dir(root).args(args).output()?;
        anyhow::ensure!(
            out.status.success(),
            "git failed to collect review evidence"
        );
        Ok(out.stdout)
    };
    let staged = git(&[
        "diff",
        "--cached",
        "--no-ext-diff",
        "--",
        ".",
        ":(exclude).helium/runs/**",
    ])?;
    body.push_str("\n# git diff --cached\n");
    body.push_str(&String::from_utf8_lossy(&staged));
    let new = git(&[
        "ls-files",
        "-z",
        "--others",
        "--exclude-standard",
        "--",
        ".",
        ":(exclude).helium/**",
    ])?;
    body.push_str("\n# Untracked source files\n");
    let mut remaining = 1024 * 1024;
    for raw in new.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let Ok(rel) = std::str::from_utf8(raw) else {
            continue;
        };
        let path = root.join(rel);
        // Avoid copying arbitrary untracked credentials, binary data or links into a bundle.
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if !matches!(
            ext,
            "rs" | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "vue"
                | "go"
                | "py"
                | "java"
                | "cs"
                | "css"
                | "html"
                | "md"
                | "txt"
                | "c"
                | "cpp"
                | "h"
                | "rb"
                | "php"
                | "kt"
                | "swift"
        ) {
            continue;
        }
        let meta = path.symlink_metadata()?;
        if !meta.is_file() || meta.len() > remaining.min(256 * 1024) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        remaining = remaining.saturating_sub(meta.len());
        body.push_str(&format!(
            "\ndiff --git a/{rel} b/{rel}\n--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1,{} @@\n",
            text.lines().count()
        ));
        for line in text.lines() {
            body.push('+');
            body.push_str(line);
            body.push('\n');
        }
    }
    Ok(())
}
