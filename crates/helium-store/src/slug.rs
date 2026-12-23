use super::{RunStore, StoreError};
use helium_core::{ResolvedInputs, Workflow};
use std::{fs, io::ErrorKind, path::Path};

const MAX_TOPIC_LEN: usize = 48;

#[derive(Clone, Copy)]
pub enum RunKind {
    Workflow,
    Session,
}

impl RunStore {
    /// Reserve a directory atomically. Concurrent launches of the same task must
    /// never share a checkpoint, even before the initial state has been written.
    pub fn reserve_slug(
        root: &Path,
        wf: &Workflow,
        inputs: &ResolvedInputs,
        kind: RunKind,
    ) -> Result<String, StoreError> {
        let base = run_slug(wf, inputs, kind);
        let runs = Self::runs_root(root);
        fs::create_dir_all(&runs).map_err(|source| StoreError::Io {
            path: runs.display().to_string(),
            source,
        })?;
        let mut id = base.clone();
        for number in 2u64.. {
            let path = runs.join(&id);
            match fs::create_dir(&path) {
                Ok(()) => return Ok(id),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                    id = format!("{base}-{number}")
                }
                Err(source) => {
                    return Err(StoreError::Io {
                        path: path.display().to_string(),
                        source,
                    })
                }
            }
        }
        unreachable!()
    }
}

fn run_slug(wf: &Workflow, inputs: &ResolvedInputs, kind: RunKind) -> String {
    // Do not derive names from arbitrary variables, commands, paths or secrets.
    let topic = ["feature_brief", "bug_report", "title"]
        .into_iter()
        .filter(|key| wf.inputs.get(*key).is_some_and(|spec| !spec.secret))
        .filter_map(|key| inputs.values.get(key))
        .chain(std::iter::once(&wf.metadata.name))
        .filter(|text| !inputs.secret_literals.iter().any(|v| text.contains(v)))
        .map(|text| slugify(text))
        .find(|slug| !slug.is_empty() && !inputs.secret_literals.iter().any(|v| slug.contains(v)))
        .unwrap_or_else(|| "workflow".into());
    match kind {
        RunKind::Session => format!("session-{topic}"),
        RunKind::Workflow
            if topic == "session" || topic.starts_with("session-") || reserved_device(&topic) =>
        {
            format!("run-{topic}")
        }
        RunKind::Workflow => topic,
    }
}

fn reserved_device(value: &str) -> bool {
    matches!(value, "con" | "prn" | "aux" | "nul")
        || value
            .strip_prefix("com")
            .or_else(|| value.strip_prefix("lpt"))
            .is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}

fn slugify(text: &str) -> String {
    let mut result = String::new();
    let mut separator = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        let letter = match c {
            'a'..='z' | '0'..='9' => c,
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            '\u{0300}'..='\u{036f}' => continue,
            _ => {
                separator = !result.is_empty();
                continue;
            }
        };
        if separator {
            result.push('-');
            separator = false;
        }
        result.push(letter);
        if result.len() > MAX_TOPIC_LEN {
            result.truncate(result.rfind('-').unwrap_or(MAX_TOPIC_LEN));
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use helium_core::{parse_workflow_str, resolve_inputs};
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    fn workflow() -> Workflow {
        parse_workflow_str("apiVersion: helium.dev/v1alpha1\nkind: Workflow\nmetadata: {name: Revisão Geral}\ninputs:\n  feature_brief: {type: string}\n  bug_report: {type: string}\n  token: {type: string, secret: true}\nstages: []").unwrap()
    }

    #[test]
    fn public_topics_are_portable_and_never_switch_run_modes() {
        let wf = workflow();
        for (brief, expected) in [
            (
                "  Ação: revisão / estágio Nº 2!",
                "acao-revisao-estagio-n-2",
            ),
            ("session-alpha", "run-session-alpha"),
            ("session", "run-session"),
            ("..", "revisao-geral"),
            ("LPT1", "run-lpt1"),
            ("Café", "cafe"),
            ("Cafe\u{0301}", "cafe"),
        ] {
            let inputs = resolve_inputs(
                &wf,
                &BTreeMap::from([("feature_brief".into(), brief.into())]),
            )
            .unwrap();
            assert_eq!(run_slug(&wf, &inputs, RunKind::Workflow), expected);
        }
        assert_eq!(slugify(&"a".repeat(90)).len(), MAX_TOPIC_LEN);
        assert_eq!(slugify(&format!("corrigir {}", "b".repeat(70))), "corrigir");
    }

    #[test]
    fn secret_topics_and_copied_credentials_are_ignored() {
        let mut wf = workflow();
        wf.inputs.get_mut("feature_brief").unwrap().secret = true;
        let inputs = resolve_inputs(
            &wf,
            &BTreeMap::from([
                ("feature_brief".into(), "never publish".into()),
                ("token".into(), "private".into()),
                ("bug_report".into(), "fix private key".into()),
            ]),
        )
        .unwrap();
        assert_eq!(
            run_slug(&wf, &inputs, RunKind::Session),
            "session-revisao-geral"
        );
    }

    #[test]
    fn parallel_starts_reserve_distinct_slugs() {
        let tmp = tempdir().unwrap();
        let wf = workflow();
        let inputs = resolve_inputs(
            &wf,
            &BTreeMap::from([("bug_report".into(), "Corrigir busca".into())]),
        )
        .unwrap();
        let mut ids = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        RunStore::reserve_slug(tmp.path(), &wf, &inputs, RunKind::Workflow).unwrap()
                    })
                })
                .collect();
            jobs.into_iter()
                .map(|job| job.join().unwrap())
                .collect::<Vec<_>>()
        });
        ids.sort();
        assert_eq!(
            ids,
            [
                "corrigir-busca",
                "corrigir-busca-2",
                "corrigir-busca-3",
                "corrigir-busca-4"
            ]
        );
    }
}
