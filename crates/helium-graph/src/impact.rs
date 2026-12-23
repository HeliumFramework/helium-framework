use crate::model::{
    EdgeKind, GraphEdge, ImpactDependent, ImpactReport, ImpactSeed, RiskLevel, SymbolKind,
    SymbolNode,
};
use crate::walker::is_test_file_path;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct ImpactQuery {
    pub symbols: Vec<String>,
    pub files: Vec<String>,
    pub diff_rev: Option<String>,
    pub depth: usize,
}

pub fn analyze_impact(
    workdir: &Path,
    nodes: &[SymbolNode],
    edges: &[GraphEdge],
    stale_files: Vec<String>,
    query: &ImpactQuery,
) -> Result<ImpactReport> {
    let depth = query.depth.clamp(1, 8);
    let node_by_id: HashMap<&str, &SymbolNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let mut incoming: HashMap<&str, Vec<(&str, EdgeKind)>> = HashMap::new();
    for edge in edges {
        if edge.kind == EdgeKind::Contains {
            continue;
        }
        incoming
            .entry(edge.target_id.as_str())
            .or_default()
            .push((edge.source_id.as_str(), edge.kind));
    }

    let seed_ids = resolve_seed_ids(workdir, nodes, query)?;

    let mut seeds = Vec::new();
    let mut all_dependents: BTreeMap<String, ImpactDependent> = BTreeMap::new();
    let mut affected_files: BTreeSet<String> = BTreeSet::new();
    let mut affected_tests: BTreeSet<String> = BTreeSet::new();

    for seed_id in &seed_ids {
        let Some(seed_node) = node_by_id.get(seed_id.as_str()).copied() else {
            continue;
        };
        affected_files.insert(seed_node.file_path.clone());
        if seed_node.is_test || is_test_file_path(&seed_node.file_path) {
            affected_tests.insert(seed_node.file_path.clone());
        }

        let traversed = reverse_bfs(seed_id, depth, &incoming, &node_by_id);
        let direct = traversed.iter().filter(|d| d.depth == 1).count();
        let transitive = traversed.len();
        let risk = classify_risk(direct, transitive);

        seeds.push(ImpactSeed {
            id: seed_node.id.clone(),
            name: seed_node.name.clone(),
            qualified_name: seed_node.qualified_name.clone(),
            kind: seed_node.kind,
            file_path: seed_node.file_path.clone(),
            start_line: seed_node.start_line,
            direct_dependents: direct,
            transitive_dependents: transitive,
            risk,
        });

        for dep in traversed {
            affected_files.insert(dep.file_path.clone());
            if dep.is_test || is_test_file_path(&dep.file_path) {
                affected_tests.insert(dep.file_path.clone());
            }
            all_dependents
                .entry(dep.id.clone())
                .and_modify(|existing| {
                    if dep.depth < existing.depth {
                        existing.depth = dep.depth;
                        existing.edge_kind = dep.edge_kind;
                    }
                })
                .or_insert(dep);
        }
    }

    seeds.sort_by(|a, b| {
        b.transitive_dependents
            .cmp(&a.transitive_dependents)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.start_line.cmp(&b.start_line))
    });

    let mut dependents: Vec<ImpactDependent> = all_dependents.into_values().collect();
    dependents.sort_by(|a, b| {
        a.depth
            .cmp(&b.depth)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.start_line.cmp(&b.start_line))
    });

    let overall_risk = compute_overall_risk(&seeds, affected_files.len());

    Ok(ImpactReport {
        depth,
        overall_risk,
        seeds,
        dependents,
        affected_files: affected_files.into_iter().collect(),
        affected_tests: affected_tests.into_iter().collect(),
        stale_files,
    })
}

fn resolve_seed_ids(
    workdir: &Path,
    nodes: &[SymbolNode],
    query: &ImpactQuery,
) -> Result<BTreeSet<String>> {
    let mut seeds = BTreeSet::new();

    for sym in &query.symbols {
        let needle = sym.trim();
        for node in nodes {
            if node.kind == SymbolKind::File {
                continue;
            }
            if node.name == needle || node.qualified_name == needle || node.id == needle {
                seeds.insert(node.id.clone());
            }
        }
    }

    for file in &query.files {
        let norm = file.replace('\\', "/");
        for node in nodes {
            if node.file_path == norm || node.file_path.ends_with(&format!("/{norm}")) {
                seeds.insert(node.id.clone());
            }
        }
    }

    if let Some(rev) = query.diff_rev.as_deref() {
        let diff_ranges = collect_git_diff_ranges(workdir, rev);
        for (file_path, ranges) in diff_ranges {
            let mut matched_symbol = false;
            for node in nodes {
                if node.file_path != file_path || node.kind == SymbolKind::File {
                    continue;
                }
                if ranges.is_empty()
                    || ranges
                        .iter()
                        .any(|&(s, e)| node.start_line <= e && node.end_line >= s)
                {
                    seeds.insert(node.id.clone());
                    matched_symbol = true;
                }
            }
            if !matched_symbol {
                let file_id = format!("file::{file_path}");
                if nodes.iter().any(|n| n.id == file_id) {
                    seeds.insert(file_id);
                }
            }
        }
    }

    Ok(seeds)
}

fn reverse_bfs(
    seed_id: &str,
    max_depth: usize,
    incoming: &HashMap<&str, Vec<(&str, EdgeKind)>>,
    node_by_id: &HashMap<&str, &SymbolNode>,
) -> Vec<ImpactDependent> {
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    visited.insert(seed_id);
    let mut queue: VecDeque<(&str, usize)> = VecDeque::new();
    queue.push_back((seed_id, 0));

    let mut out = Vec::new();
    while let Some((curr, dist)) = queue.pop_front() {
        if dist >= max_depth {
            continue;
        }
        let Some(callers) = incoming.get(curr) else {
            continue;
        };
        for &(caller_id, edge_kind) in callers {
            if !visited.insert(caller_id) {
                continue;
            }
            let Some(node) = node_by_id.get(caller_id).copied() else {
                continue;
            };
            out.push(ImpactDependent {
                id: node.id.clone(),
                name: node.name.clone(),
                qualified_name: node.qualified_name.clone(),
                kind: node.kind,
                file_path: node.file_path.clone(),
                start_line: node.start_line,
                depth: dist + 1,
                edge_kind,
                is_test: node.is_test,
            });
            queue.push_back((caller_id, dist + 1));
        }
    }
    out
}

fn classify_risk(direct: usize, transitive: usize) -> RiskLevel {
    if direct >= 8 || transitive >= 20 {
        RiskLevel::High
    } else if direct >= 3 || transitive >= 6 {
        RiskLevel::Medium
    } else {
        RiskLevel::Low
    }
}

fn compute_overall_risk(seeds: &[ImpactSeed], affected_files: usize) -> RiskLevel {
    if seeds.iter().any(|s| s.risk == RiskLevel::High) || affected_files >= 15 {
        return RiskLevel::High;
    }
    if seeds.iter().any(|s| s.risk == RiskLevel::Medium) || affected_files >= 5 {
        return RiskLevel::Medium;
    }
    RiskLevel::Low
}

pub fn collect_git_diff_ranges(workdir: &Path, rev: &str) -> BTreeMap<String, Vec<(u32, u32)>> {
    let mut ranges: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
    let output = Command::new("git")
        .arg("diff")
        .arg("--unified=0")
        .arg("--no-color")
        .arg(rev)
        .current_dir(workdir)
        .output();

    let Ok(out) = output else {
        return ranges;
    };
    if !out.status.success() {
        return ranges;
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut current_file: Option<String> = None;

    for line in stdout.lines() {
        if let Some(path) = line.strip_prefix("+++ b/") {
            let norm = path.trim().replace('\\', "/");
            ranges.entry(norm.clone()).or_default();
            current_file = Some(norm);
            continue;
        }
        if !line.starts_with("@@ ") {
            continue;
        }
        let Some(file) = current_file.as_deref() else {
            continue;
        };
        if let Some(range) = parse_hunk_new_range(line) {
            ranges.entry(file.to_string()).or_default().push(range);
        }
    }

    ranges
}

fn parse_hunk_new_range(hunk_header: &str) -> Option<(u32, u32)> {
    let plus_part = hunk_header
        .split_whitespace()
        .find(|tok| tok.starts_with('+'))?;
    let trimmed = plus_part.trim_start_matches('+');
    let (start_str, count_str) = match trimmed.split_once(',') {
        Some((s, c)) => (s, c),
        None => (trimmed, "1"),
    };
    let start: u32 = start_str.parse().ok()?;
    let count: u32 = count_str.parse().ok()?;
    let end = if count == 0 {
        start
    } else {
        start.saturating_add(count.saturating_sub(1))
    };
    Some((start.max(1), end.max(1)))
}

/// Render a human-facing Portuguese (pt-BR) Markdown summary for `review-bundle.md` (ADR-010/011).
pub fn render_impact_markdown_pt_br(report: &ImpactReport) -> String {
    const MAX_TABLE_SEEDS: usize = 20;
    const MAX_LIST_ENTRIES: usize = 25;

    let mut md = String::new();
    md.push_str(&format!(
        "- **Risco estrutural geral:** **{}**\n",
        report.overall_risk.label_pt_br()
    ));
    md.push_str(&format!(
        "- **Resumo:** {} símbolo(s) alterado(s), {} dependente(s) (profundidade ≤ {}), {} arquivo(s) afetado(s), {} suíte(s) de teste relacionada(s)\n\n",
        report.seeds.len(),
        report.dependents.len(),
        report.depth,
        report.affected_files.len(),
        report.affected_tests.len()
    ));

    if !report.seeds.is_empty() {
        md.push_str(
            "| Símbolo Alterado | Arquivo | Callers Diretos | Dependentes Transitivos | Risco |\n",
        );
        md.push_str("| :--- | :--- | :---: | :---: | :---: |\n");
        for seed in report.seeds.iter().take(MAX_TABLE_SEEDS) {
            md.push_str(&format!(
                "| `{}` ({}) | `{}:{}` | {} | {} | **{}** |\n",
                seed.qualified_name,
                seed.kind.as_str(),
                seed.file_path,
                seed.start_line,
                seed.direct_dependents,
                seed.transitive_dependents,
                seed.risk.label_pt_br()
            ));
        }
        if report.seeds.len() > MAX_TABLE_SEEDS {
            md.push_str(&format!(
                "\n_... e mais {} símbolo(s) alterado(s)._\n",
                report.seeds.len() - MAX_TABLE_SEEDS
            ));
        }
        md.push('\n');
    }

    if !report.affected_tests.is_empty() {
        md.push_str("### Testes Relacionados (Blast Radius)\n\n");
        for test_file in report.affected_tests.iter().take(MAX_LIST_ENTRIES) {
            md.push_str(&format!("- `{test_file}`\n"));
        }
        md.push('\n');
    }

    if !report.affected_files.is_empty() {
        md.push_str("### Arquivos Impactados\n\n");
        for file in report.affected_files.iter().take(MAX_LIST_ENTRIES) {
            md.push_str(&format!("- `{file}`\n"));
        }
        if report.affected_files.len() > MAX_LIST_ENTRIES {
            md.push_str(&format!(
                "- _... e mais {} arquivo(s)_\n",
                report.affected_files.len() - MAX_LIST_ENTRIES
            ));
        }
        md.push('\n');
    }

    md
}
