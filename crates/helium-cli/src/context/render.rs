use super::{short_sha, StackInventory};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

const MAX_LIST_ITEMS: usize = 25;
const MAX_DIFF_LINES: usize = 300;

pub struct StructuralMapSection<'a> {
    pub files_total: usize,
    pub nodes_total: usize,
    pub edges_total: usize,
    pub budget_tokens: usize,
    pub body: &'a str,
}

/// Render a compact, token-efficient repository map for on-demand consultation (pt-BR artifact).
pub fn render_repo_map(
    workdir: &Path,
    inv: &StackInventory,
    structural_map: Option<&StructuralMapSection<'_>>,
) -> String {
    let repo_name = workdir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace");

    let mut out = String::new();
    out.push_str(&format!("# Mapa do Repositório: {repo_name}\n\n"));
    out.push_str("> Índice determinístico gerado pelo Helium (0 tokens de LLM). Consulte sob demanda; não injete cegamente em prompts globais.\n\n");

    out.push_str("## Metadados\n");
    out.push_str(&format!("- Gerado em: `{}`\n", inv.generated_at));
    if let Some(branch) = &inv.git_branch {
        out.push_str(&format!(
            "- Git: `{branch}` @ `{}`\n",
            short_sha(inv.git_head.as_deref())
        ));
    }
    let langs = if inv.languages.is_empty() {
        "nenhuma detectada".to_string()
    } else {
        inv.languages.join(", ")
    };
    out.push_str(&format!("- Linguagens: {langs}\n\n"));

    out.push_str("## Comandos Detectados\n");
    if inv.commands.build.is_empty() && inv.commands.test.is_empty() && inv.commands.lint.is_empty()
    {
        out.push_str("- (nenhum detectado automaticamente; configure explicitamente nos inputs do workflow)\n\n");
    } else {
        for c in &inv.commands.build {
            out.push_str(&format!("- Build: `{c}`\n"));
        }
        for c in &inv.commands.lint {
            out.push_str(&format!("- Lint: `{c}`\n"));
        }
        for c in &inv.commands.test {
            out.push_str(&format!("- Testes: `{c}`\n"));
        }
        out.push('\n');
    }

    out.push_str("## Estrutura de Primeiro Nível\n");
    if inv.top_level_entries.is_empty() {
        out.push_str("- (vazio)\n");
    } else {
        for entry in inv.top_level_entries.iter().take(MAX_LIST_ITEMS) {
            out.push_str(&format!("- `{entry}`\n"));
        }
        if inv.top_level_entries.len() > MAX_LIST_ITEMS {
            out.push_str(&format!(
                "- ... e mais {}\n",
                inv.top_level_entries.len() - MAX_LIST_ITEMS
            ));
        }
    }
    out.push('\n');

    out.push_str("## Manifestos\n");
    if inv.manifests.is_empty() {
        out.push_str("- (nenhum detectado)\n");
    } else {
        for m in inv.manifests.iter().take(MAX_LIST_ITEMS) {
            out.push_str(&format!("- `{}` ({})\n", m.path, m.kind));
        }
        if inv.manifests.len() > MAX_LIST_ITEMS {
            out.push_str(&format!(
                "- ... e mais {}\n",
                inv.manifests.len() - MAX_LIST_ITEMS
            ));
        }
    }
    out.push('\n');

    out.push_str("## Infraestrutura Declarada\n");
    if inv.infrastructure.is_empty() {
        out.push_str("- (nenhuma detectada)\n");
    } else {
        for item in inv.infrastructure.iter().take(MAX_LIST_ITEMS) {
            out.push_str(&format!("- `{}` ({})\n", item.path, item.kind));
        }
        if inv.infrastructure.len() > MAX_LIST_ITEMS {
            out.push_str(&format!(
                "- ... e mais {}\n",
                inv.infrastructure.len() - MAX_LIST_ITEMS
            ));
        }
    }

    if let Some(graph) = structural_map.filter(|g| !g.body.trim().is_empty()) {
        out.push_str("\n## Mapa Estrutural de Símbolos (PageRank AST)\n\n");
        out.push_str(&format!(
            "> Índice determinístico via `helium-graph`: {} arquivo(s), {} nós, {} arestas (orçamento ~{} tokens).\n\n",
            graph.files_total, graph.nodes_total, graph.edges_total, graph.budget_tokens
        ));
        out.push_str(graph.body);
    }

    out
}

/// Render a surgical diff packet for `helium context refresh --docs` (pt-BR artifact) so an agent
/// only inspects what changed since the last indexed state instead of re-reading the whole repository.
pub fn render_drift_diff(
    workdir: &Path,
    previous: Option<&StackInventory>,
    current: &StackInventory,
) -> String {
    let mut out = String::new();
    out.push_str("# Pacote de Drift de Contexto\n\n");
    out.push_str(&format!("- Gerado em: `{}`\n", current.generated_at));
    out.push_str(&format!(
        "- Git HEAD anterior: `{}`\n",
        short_sha(previous.and_then(|p| p.git_head.as_deref()))
    ));
    out.push_str(&format!(
        "- Git HEAD atual: `{}`\n\n",
        short_sha(current.git_head.as_deref())
    ));

    out.push_str("## Guias Curados de Contexto Presentes\n");
    if current.curated_docs.is_empty() {
        out.push_str("- (nenhum ainda; crie guias enxutos em `.helium/context/`)\n\n");
    } else {
        for doc in &current.curated_docs {
            out.push_str(&format!("- `{doc}`\n"));
        }
        out.push('\n');
    }

    out.push_str("## Alterações em Manifestos\n");
    if let Some(prev) = previous {
        let prev_map: BTreeMap<&str, &str> = prev
            .manifests
            .iter()
            .map(|m| (m.path.as_str(), m.sha256.as_str()))
            .collect();
        let curr_map: BTreeMap<&str, &str> = current
            .manifests
            .iter()
            .map(|m| (m.path.as_str(), m.sha256.as_str()))
            .collect();
        let mut any = false;
        for (p, h) in &curr_map {
            match prev_map.get(p) {
                None => {
                    out.push_str(&format!("- ADICIONADO `{p}`\n"));
                    any = true;
                }
                Some(old) if old != h => {
                    out.push_str(&format!("- MODIFICADO `{p}`\n"));
                    any = true;
                }
                Some(_) => {}
            }
        }
        for p in prev_map.keys() {
            if !curr_map.contains_key(p) {
                out.push_str(&format!("- REMOVIDO `{p}`\n"));
                any = true;
            }
        }
        if !any {
            out.push_str("- (nenhuma alteração em manifestos detectada)\n");
        }
    } else {
        out.push_str("- (índice inicial; sem linha de base anterior)\n");
    }
    out.push('\n');

    out.push_str("## Git Diff Relevante\n");
    let git_diff = collect_bounded_git_diff(
        workdir,
        previous.and_then(|p| p.git_head.as_deref()),
        current.git_head.as_deref(),
    );
    if git_diff.trim().is_empty() {
        out.push_str("(nenhum git diff disponível ou árvore de trabalho inalterada)\n");
    } else {
        out.push_str("```diff\n");
        out.push_str(&git_diff);
        if !git_diff.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("```\n");
    }

    out
}

fn collect_bounded_git_diff(
    workdir: &Path,
    prev_head: Option<&str>,
    curr_head: Option<&str>,
) -> String {
    let rev_range = match (prev_head, curr_head) {
        (Some(prev), Some(curr)) if prev != curr => Some(format!("{prev}..{curr}")),
        _ => None,
    };

    let mut stat_args = vec!["diff", "--stat"];
    if let Some(range) = rev_range.as_deref() {
        stat_args.push(range);
    }
    let mut combined = run_git_stdout(workdir, &stat_args).unwrap_or_default();

    let mut patch_args = vec!["diff"];
    if let Some(range) = rev_range.as_deref() {
        patch_args.push(range);
    }
    let Some(patch_text) = run_git_stdout(workdir, &patch_args) else {
        return combined;
    };

    let lines: Vec<&str> = patch_text.lines().collect();
    if lines.is_empty() {
        return combined;
    }
    if !combined.is_empty() {
        combined.push('\n');
    }
    for line in lines.iter().take(MAX_DIFF_LINES) {
        combined.push_str(line);
        combined.push('\n');
    }
    if lines.len() > MAX_DIFF_LINES {
        combined.push_str(&format!(
            "... ({} linhas adicionais do diff truncadas)\n",
            lines.len() - MAX_DIFF_LINES
        ));
    }

    combined
}

fn run_git_stdout(workdir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(workdir)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
