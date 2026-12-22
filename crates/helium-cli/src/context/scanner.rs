use super::{
    DetectedCommands, InfraEntry, ManifestEntry, StackInventory, CONTEXT_SCHEMA_VERSION,
    CURATED_CONTEXT_DOCS,
};
use anyhow::Result;
use chrono::Utc;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;

const MAX_SCAN_DEPTH: usize = 4;
const MAX_VISITED_ENTRIES: usize = 4000;
const IGNORED_DIRS: &[&str] = &[
    ".git",
    ".helium",
    ".agents",
    "target",
    "node_modules",
    ".venv",
    "venv",
    "__pycache__",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".turbo",
    "vendor",
    ".idea",
    ".vscode",
    "coverage",
];

pub fn scan_workspace_deterministic(workdir: &Path) -> Result<StackInventory> {
    let mut languages = BTreeSet::new();
    let mut manifests = Vec::new();
    let mut infrastructure = Vec::new();
    let mut top_level_entries = Vec::new();

    if let Ok(rd) = fs::read_dir(workdir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            let suffix = if entry.path().is_dir() { "/" } else { "" };
            top_level_entries.push(format!("{name}{suffix}"));
        }
    }
    top_level_entries.sort();

    let mut visited = 0usize;
    walk_dir(
        workdir,
        workdir,
        0,
        &mut visited,
        &mut languages,
        &mut manifests,
        &mut infrastructure,
    );

    manifests.sort_by(|a, b| a.path.cmp(&b.path));
    infrastructure.sort_by(|a, b| a.path.cmp(&b.path));

    let commands = detect_commands(workdir, &manifests);
    let curated_docs = CURATED_CONTEXT_DOCS
        .iter()
        .filter(|rel| workdir.join(rel).is_file())
        .map(|s| (*s).to_string())
        .collect();

    Ok(StackInventory {
        schema_version: CONTEXT_SCHEMA_VERSION.to_string(),
        generated_at: Utc::now().to_rfc3339(),
        git_head: git_cmd(workdir, &["rev-parse", "HEAD"]),
        git_branch: git_cmd(workdir, &["rev-parse", "--abbrev-ref", "HEAD"]),
        languages: languages.into_iter().collect(),
        manifests,
        infrastructure,
        commands,
        top_level_entries,
        curated_docs,
    })
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    languages: &mut BTreeSet<String>,
    manifests: &mut Vec<ManifestEntry>,
    infrastructure: &mut Vec<InfraEntry>,
) {
    if depth > MAX_SCAN_DEPTH || *visited >= MAX_VISITED_ENTRIES {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        if *visited >= MAX_VISITED_ENTRIES {
            break;
        }
        *visited += 1;

        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();

        if path.is_dir() {
            if IGNORED_DIRS.contains(&name.as_str()) {
                continue;
            }
            walk_dir(
                root,
                &path,
                depth + 1,
                visited,
                languages,
                manifests,
                infrastructure,
            );
            continue;
        }

        if !path.is_file() {
            continue;
        }

        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");

        if let Some((kind, lang)) = classify_manifest(&name) {
            if let Some(l) = lang {
                languages.insert(l.to_string());
            }
            if let Ok(sha256) = sha256_file(&path) {
                manifests.push(ManifestEntry {
                    path: rel.clone(),
                    kind: kind.to_string(),
                    sha256,
                });
            }
        }

        if let Some(infra_kind) = classify_infrastructure(&rel, &name) {
            infrastructure.push(InfraEntry {
                path: rel,
                kind: infra_kind.to_string(),
            });
        }
    }
}

fn classify_manifest(file_name: &str) -> Option<(&'static str, Option<&'static str>)> {
    match file_name {
        "Cargo.toml" => Some(("rust-cargo", Some("Rust"))),
        "package.json" => Some(("node-package", Some("JavaScript/TypeScript"))),
        "tsconfig.json" => Some(("typescript-config", Some("TypeScript"))),
        "pnpm-workspace.yaml" => Some(("pnpm-workspace", Some("JavaScript/TypeScript"))),
        "pyproject.toml" => Some(("python-pyproject", Some("Python"))),
        "requirements.txt" => Some(("python-requirements", Some("Python"))),
        "setup.py" => Some(("python-setup", Some("Python"))),
        "go.mod" => Some(("go-module", Some("Go"))),
        "pom.xml" => Some(("java-maven", Some("Java"))),
        "build.gradle" | "build.gradle.kts" => Some(("java-gradle", Some("Java/Kotlin"))),
        "Gemfile" => Some(("ruby-bundler", Some("Ruby"))),
        "composer.json" => Some(("php-composer", Some("PHP"))),
        "Makefile" => Some(("make", None)),
        "Justfile" | "justfile" => Some(("just", None)),
        other if other.ends_with(".csproj") || other.ends_with(".sln") => {
            Some(("dotnet-project", Some("C#/.NET")))
        }
        _ => None,
    }
}

fn classify_infrastructure(rel: &str, file_name: &str) -> Option<&'static str> {
    let lower = file_name.to_ascii_lowercase();
    if lower == "dockerfile" || lower.starts_with("dockerfile.") {
        return Some("container");
    }
    if matches!(
        lower.as_str(),
        "docker-compose.yml" | "docker-compose.yaml" | "compose.yml" | "compose.yaml"
    ) {
        return Some("container-compose");
    }
    if rel.starts_with(".github/workflows/")
        && (lower.ends_with(".yml") || lower.ends_with(".yaml"))
    {
        return Some("ci-github-actions");
    }
    if matches!(lower.as_str(), ".gitlab-ci.yml" | "jenkinsfile")
        || rel == ".circleci/config.yml"
        || rel == "azure-pipelines.yml"
    {
        return Some("ci");
    }
    if lower.ends_with(".tf") || lower == "terragrunt.hcl" || lower == "pulumi.yaml" {
        return Some("iac");
    }
    if matches!(
        lower.as_str(),
        "chart.yaml" | "kustomization.yaml" | "helmfile.yaml"
    ) {
        return Some("kubernetes");
    }
    if matches!(
        lower.as_str(),
        ".env.example" | ".env.sample" | ".env.template"
    ) {
        return Some("env-template");
    }
    None
}

fn detect_commands(workdir: &Path, manifests: &[ManifestEntry]) -> DetectedCommands {
    let mut cmds = DetectedCommands::default();

    let has_root = |name: &str| manifests.iter().any(|m| m.path == name);

    if has_root("Cargo.toml") {
        push_unique(&mut cmds.build, "cargo build");
        push_unique(&mut cmds.test, "cargo test");
        push_unique(
            &mut cmds.lint,
            "cargo fmt --check && cargo clippy --all-targets -- -D warnings",
        );
    }

    if has_root("package.json") {
        detect_node_commands(workdir, &mut cmds);
    }

    if has_root("pyproject.toml") || has_root("requirements.txt") {
        push_unique(&mut cmds.test, "pytest");
        if fs::read_to_string(workdir.join("pyproject.toml")).is_ok_and(|raw| raw.contains("ruff"))
        {
            push_unique(&mut cmds.lint, "ruff check .");
        }
    }

    if has_root("go.mod") {
        push_unique(&mut cmds.build, "go build ./...");
        push_unique(&mut cmds.test, "go test ./...");
        push_unique(&mut cmds.lint, "go vet ./...");
    }

    cmds
}

fn detect_node_commands(workdir: &Path, cmds: &mut DetectedCommands) {
    let pm = if workdir.join("pnpm-lock.yaml").is_file() {
        "pnpm"
    } else if workdir.join("yarn.lock").is_file() {
        "yarn"
    } else if workdir.join("bun.lockb").is_file() || workdir.join("bun.lock").is_file() {
        "bun"
    } else {
        "npm"
    };

    let Ok(raw) = fs::read_to_string(workdir.join("package.json")) else {
        return;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return;
    };
    let Some(scripts) = val.get("scripts").and_then(|s| s.as_object()) else {
        return;
    };

    if scripts.contains_key("build") {
        push_unique(&mut cmds.build, &format!("{pm} run build"));
    }
    if scripts.contains_key("test") {
        let cmd = if pm == "npm" {
            "npm test".to_string()
        } else {
            format!("{pm} test")
        };
        push_unique(&mut cmds.test, &cmd);
    }
    if scripts.contains_key("lint") {
        push_unique(&mut cmds.lint, &format!("{pm} run lint"));
    }
    if scripts.contains_key("typecheck") {
        push_unique(&mut cmds.lint, &format!("{pm} run typecheck"));
    }
}

fn sha256_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex::encode(hasher.finalize()))
}

fn git_cmd(workdir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(workdir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if val.is_empty() {
        None
    } else {
        Some(val)
    }
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing == item) {
        list.push(item.to_string());
    }
}
