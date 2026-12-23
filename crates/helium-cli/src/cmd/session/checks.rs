use super::*;
use crate::cmd::check::{run_check_action, CheckAction};
use helium_tools::sandbox::{CommandRequest, LocalProcessSandbox, SandboxProvider};
use std::time::Duration;

pub(super) fn prepare(root: &Path, store: &RunStore, stage: &StageSpec) -> Result<()> {
    let workdir = root.to_path_buf();
    let dest =
        |p: &str| std::path::absolute(store.run_dir().join(p)).map(|v| v.display().to_string());
    match stage.id.as_str() {
        "discovery" => run_check_action(CheckAction::RepoSnapshot {
            workdir,
            out: dest("artifacts/discovery/repo-snapshot.txt")?,
        })?,
        "code-review" => run_check_action(CheckAction::GitDiff {
            workdir,
            out: dest("artifacts/code-review/changes.patch")?,
        })?,
        _ => {}
    }
    Ok(())
}

fn artifact(store: &RunStore, rel: &str) -> Result<PathBuf> {
    let root = store.run_dir().canonicalize()?;
    let rel = Path::new(rel);
    ensure!(
        rel.starts_with("artifacts")
            && rel
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
        "invalid artifact path"
    );
    let file = root.join(rel);
    if file.exists() {
        ensure!(
            file.is_file() && file.canonicalize()? == file,
            "unsafe artifact {}",
            rel.display()
        );
    }
    Ok(file)
}

pub(super) fn digest_inputs(store: &RunStore, step: &StepSpec) -> Result<BTreeMap<String, String>> {
    use sha2::{Digest, Sha256};
    step.inputs
        .iter()
        .map(|rel| {
            let path = artifact(store, rel)?;
            let digest = Sha256::digest(fs::read(path)?);
            Ok((rel.clone(), hex::encode(digest)))
        })
        .collect()
}

// A second review must supply a fresh verdict, even if the previous one passed.
pub(super) fn begin_review(store: &RunStore, step: &StepSpec, cursor: &mut Cursor) -> Result<()> {
    cursor.review_inputs = digest_inputs(store, step)?;
    for output in &step.outputs {
        let file = artifact(store, &output.path)?;
        if file.is_file() {
            ensure!(
                cursor.stage == "tech-spec" || cursor.stage == "code-review",
                "invalid review stage"
            );
            ensure!(
                output
                    .name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_'),
                "invalid output name"
            );
            let dir = store.stage_runtime_dir(&cursor.stage);
            fs::create_dir_all(&dir)?;
            fs::rename(
                file,
                dir.join(format!(
                    "prior-{}-{}-{}",
                    cursor.attempt, cursor.iteration, output.name
                )),
            )?;
        }
    }
    Ok(())
}

pub(super) fn outputs(store: &RunStore, step: &StepSpec) -> Result<Vec<PathBuf>> {
    step.outputs
        .iter()
        .map(|output| {
            let file = artifact(store, &output.path)?;
            ensure!(file.is_file(), "missing artifact {}", output.path);
            let raw = fs::read_to_string(&file)?;
            ensure!(!raw.trim().is_empty(), "empty artifact {}", output.path);
            if output.path.ends_with(".json") {
                serde_json::from_str::<Value>(&raw)
                    .with_context(|| format!("invalid JSON in {}", output.path))?;
            }
            Ok(file)
        })
        .collect()
}

fn report(id: &str, passed: bool, summary: &str) -> SensorReport {
    SensorReport {
        sensor_id: id.into(),
        passed,
        exit_code: None,
        summary: summary.into(),
        findings: vec![],
        duration_ms: 0,
    }
}

pub(super) fn verify(
    root: &Path,
    state: &RunState,
    step: &StepSpec,
    paths: &[PathBuf],
    snapshot: &ImmutableSnapshot,
    patterns: &[String],
) -> Result<Vec<SensorReport>> {
    let mut reports = vec![report(&step.id, true, "Artefatos verificados")];
    match step.id.as_str() {
        "spec-critic" => {
            let audit: Value = serde_json::from_slice(&fs::read(&paths[0])?)?;
            ensure!(
                matches!(audit["verdict"].as_str(), Some("pass" | "fail")),
                "spec audit requires verdict pass or fail"
            );
            let blockers = audit["issues"]
                .as_array()
                .is_some_and(|issues| issues.iter().any(|i| i["severity"] == "blocker"));
            reports[0] = report(
                &step.id,
                audit["verdict"] == "pass" && !blockers,
                "Parecer da especificação",
            );
        }
        "independent-code-review" => {
            let md = fs::read_to_string(&paths[0])?;
            let verdict = md
                .split_once("## Veredito")
                .context("missing verdict heading")?
                .1
                .trim_start()
                .trim_start_matches('*');
            ensure!(
                verdict.starts_with("APPROVE") || verdict.starts_with("REQUEST_CHANGES"),
                "missing review verdict"
            );
            reports[0] = report(
                &step.id,
                verdict.starts_with("APPROVE"),
                "Parecer do código",
            );
        }
        "implement-changes" => {
            let run_dir = root.join(".helium/runs").join(&state.run_id);
            let mut env = BTreeMap::new();
            env.insert("HELIUM_RUN_DIR".to_string(), run_dir.display().to_string());
            for (name, kind) in [("lint_cmd", "lint"), ("test_cmd", "test")] {
                if let Err(violations) = snapshot.verify(root, patterns) {
                    reports.push(report("immutable_paths", false, &violations.join(", ")));
                    return Ok(reports);
                }
                let fallback = format!("helium check auto-verify --kind {kind}");
                let script = state
                    .inputs_masked
                    .get(name)
                    .map(String::as_str)
                    .filter(|c| !c.trim().is_empty() && !c.trim().eq_ignore_ascii_case("auto"))
                    .unwrap_or(&fallback);
                ensure!(real_check(script), "invalid command for {name}");
                let req = CommandRequest::portable_shell(
                    script,
                    root.into(),
                    env.clone(),
                    None,
                    Duration::from_secs(600),
                );
                let out = match LocalProcessSandbox.execute(&req) {
                    Ok(output) => output,
                    Err(err) => {
                        eprintln!("{err}");
                        reports.push(report(name, false, "Não foi possível executar o comando"));
                        continue;
                    }
                };
                let mut result = report(
                    name,
                    out.exit_code == 0,
                    &format!("{name} (exit {})", out.exit_code),
                );
                result.exit_code = Some(out.exit_code);
                result.duration_ms = out.duration_ms;
                if !result.passed {
                    eprintln!("{}\n{}", out.stdout, out.stderr);
                }
                reports.push(result);
            }
            if let Err(violations) = snapshot.verify(root, patterns) {
                reports.push(report("immutable_paths", false, &violations.join(", ")));
            }
        }
        _ => {}
    }
    Ok(reports)
}
