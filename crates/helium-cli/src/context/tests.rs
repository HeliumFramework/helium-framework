use super::*;
use std::fs;
use tempfile::tempdir;

#[test]
fn scans_polyglot_repo_detects_manifests_infra_and_commands() {
    let tmp = tempdir().unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("package.json"),
        r#"{"name":"web","scripts":{"build":"vite build","test":"vitest","lint":"eslint ."}}"#,
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join(".github/workflows")).unwrap();
    fs::write(
        tmp.path().join(".github/workflows/ci.yml"),
        "name: CI\non: [push]\n",
    )
    .unwrap();
    fs::write(tmp.path().join("Dockerfile"), "FROM rust:1.80\n").unwrap();

    let inv = scan_workspace(tmp.path()).unwrap();
    assert_eq!(inv.schema_version, CONTEXT_SCHEMA_VERSION);
    assert!(inv.languages.contains(&"Rust".to_string()));
    assert!(inv.languages.contains(&"JavaScript/TypeScript".to_string()));
    assert!(inv.manifests.iter().any(|m| m.path == "Cargo.toml"));
    assert!(inv.manifests.iter().any(|m| m.path == "package.json"));
    assert!(inv
        .infrastructure
        .iter()
        .any(|i| i.path == "Dockerfile" && i.kind == "container"));
    assert!(inv
        .infrastructure
        .iter()
        .any(|i| i.path == ".github/workflows/ci.yml" && i.kind == "ci-github-actions"));
    assert!(inv.commands.test.contains(&"cargo test".to_string()));
    assert!(inv.commands.test.contains(&"npm test".to_string()));

    let (inv_path, map_path) = write_context_index(tmp.path(), &inv).unwrap();
    assert!(inv_path.is_file());
    assert!(map_path.is_file());
    let map_text = fs::read_to_string(&map_path).unwrap();
    assert!(map_text.contains("Mapa do Repositório"));
    assert!(map_text.contains("Cargo.toml"));
    assert!(map_text.lines().count() <= 120);
}

#[test]
fn drift_detector_reports_missing_fresh_and_stale_states() {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();

    let missing = check_context_drift(tmp.path()).unwrap();
    assert_eq!(missing.status, ContextDriftState::Missing);

    let inv = scan_workspace(tmp.path()).unwrap();
    write_context_index(tmp.path(), &inv).unwrap();

    let fresh = check_context_drift(tmp.path()).unwrap();
    assert_eq!(fresh.status, ContextDriftState::Fresh);
    assert!(fresh.reasons.is_empty());

    // Modify an existing manifest and add a new one -> must report stale
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"0.2.0\"\n",
    )
    .unwrap();
    fs::write(tmp.path().join("go.mod"), "module example.com/demo\n").unwrap();

    let stale = check_context_drift(tmp.path()).unwrap();
    assert_eq!(stale.status, ContextDriftState::Stale);
    assert_eq!(stale.modified_manifests, vec!["Cargo.toml"]);
    assert_eq!(stale.added_manifests, vec!["go.mod"]);
    assert!(!stale.reasons.is_empty());

    let updated = scan_workspace(tmp.path()).unwrap();
    let diff_path = write_drift_diff_packet(tmp.path(), Some(&inv), &updated).unwrap();
    let diff_body = fs::read_to_string(&diff_path).unwrap();
    assert!(diff_body.contains("MODIFICADO `Cargo.toml`"));
    assert!(diff_body.contains("ADICIONADO `go.mod`"));
}
