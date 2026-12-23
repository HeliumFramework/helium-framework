use crate::model::{
    EdgeKind, ExploreCallPath, ExploreReport, ExploreSnippet, GraphEdge, SymbolKind, SymbolNode,
};
use crate::pagerank::compute_symbol_pagerank;
use crate::walker::hash_file_on_disk;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::Path;

const MAX_SNIPPET_LINES: usize = 120;
const MAX_RESULTS: usize = 16;

pub fn explore_codebase(
    workdir: &Path,
    nodes: &[SymbolNode],
    edges: &[GraphEdge],
    indexed_hashes: &BTreeMap<String, String>,
    query: &str,
    budget_tokens: usize,
) -> ExploreReport {
    let budget = budget_tokens.max(500);
    let terms = tokenize_query(query);
    let pagerank = compute_symbol_pagerank(nodes, edges);
    let (callers_map, callees_map) = build_adjacency(edges);

    let mut scored: Vec<(&SymbolNode, f64)> = nodes
        .iter()
        .filter(|n| n.kind != SymbolKind::File)
        .filter_map(|node| {
            let lexical = score_node(node, query, &terms);
            if lexical <= 0.0 {
                return None;
            }
            let pr_boost = pagerank.get(&node.id).copied().unwrap_or(0.0) * 10.0;
            Some((node, lexical + pr_boost))
        })
        .collect();

    scored.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.file_path.cmp(&b.0.file_path))
            .then_with(|| a.0.start_line.cmp(&b.0.start_line))
    });
    scored.truncate(MAX_RESULTS);

    let char_budget = budget.saturating_mul(4);
    let mut used_chars = 0usize;
    let mut truncated = false;
    let mut stale_files = BTreeSet::new();
    let mut blast_files = BTreeSet::new();
    let mut snippets = Vec::new();
    let mut file_cache: HashMap<String, (bool, Option<Vec<String>>)> = HashMap::new();

    for (node, score) in &scored {
        let (is_stale, lines_opt) = file_cache
            .entry(node.file_path.clone())
            .or_insert_with(|| load_checked_file(workdir, &node.file_path, indexed_hashes));

        if *is_stale {
            stale_files.insert(node.file_path.clone());
        }

        let callers = callers_map.get(node.id.as_str()).map_or(0, Vec::len);
        let callees = callees_map.get(node.id.as_str()).map_or(0, Vec::len);
        if let Some(caller_ids) = callers_map.get(node.id.as_str()) {
            for cid in caller_ids {
                if let Some(caller) = nodes.iter().find(|n| n.id == *cid) {
                    blast_files.insert(caller.file_path.clone());
                }
            }
        }

        let source = if *is_stale {
            None
        } else {
            lines_opt
                .as_ref()
                .map(|lines| slice_numbered(lines, node.start_line, node.end_line))
        };

        let chunk_chars = source.as_ref().map_or(120, |s| s.len() + 80);
        if used_chars + chunk_chars > char_budget && !snippets.is_empty() {
            truncated = true;
            break;
        }
        used_chars += chunk_chars;

        snippets.push(ExploreSnippet {
            symbol_id: node.id.clone(),
            name: node.name.clone(),
            qualified_name: node.qualified_name.clone(),
            kind: node.kind,
            file_path: node.file_path.clone(),
            start_line: node.start_line,
            end_line: node.end_line,
            score: (*score * 1000.0).round() / 1000.0,
            callers_count: callers,
            callees_count: callees,
            stale: *is_stale,
            source,
        });
    }

    let call_paths = find_seed_call_paths(&snippets, nodes, &callees_map);

    ExploreReport {
        query: query.to_string(),
        budget_tokens: budget,
        estimated_tokens: used_chars / 4,
        truncated,
        stale_files: stale_files.into_iter().collect(),
        snippets,
        call_paths,
        blast_radius_files: blast_files.into_iter().collect(),
    }
}

pub fn format_explore_markdown(report: &ExploreReport) -> String {
    let mut out = String::new();
    if !report.stale_files.is_empty() {
        out.push_str("⚠️ Some files referenced below changed on disk since the last index sync (source omitted to avoid shifted line numbers):\n");
        for f in &report.stale_files {
            out.push_str(&format!("- `{f}`\n"));
        }
        out.push('\n');
    }

    if report.snippets.is_empty() {
        out.push_str(&format!("No indexed symbols matched `{}`.\n", report.query));
        return out;
    }

    out.push_str(&format!(
        "# CodeGraph Explore: `{}` (~{} / {} tokens)\n\n",
        report.query, report.estimated_tokens, report.budget_tokens
    ));

    if !report.call_paths.is_empty() {
        out.push_str("## Call Paths\n");
        for path in &report.call_paths {
            out.push_str(&format!("- {}\n", path.hops.join(" -> ")));
        }
        out.push('\n');
    }

    if !report.blast_radius_files.is_empty() {
        out.push_str("## Blast Radius (Dependent Files)\n");
        for f in &report.blast_radius_files {
            out.push_str(&format!("- `{f}`\n"));
        }
        out.push('\n');
    }

    out.push_str("## Symbols & Source\n");
    for s in &report.snippets {
        out.push_str(&format!(
            "\n### `{}` ({}) — `{}:{}-{}` (callers: {}, callees: {})\n",
            s.qualified_name,
            s.kind.as_str(),
            s.file_path,
            s.start_line,
            s.end_line,
            s.callers_count,
            s.callees_count
        ));
        if s.stale {
            out.push_str("_⚠️ File changed on disk after last sync; run `helium graph index` or Read directly._\n");
        } else if let Some(src) = &s.source {
            out.push_str("```\n");
            out.push_str(src);
            if !src.ends_with('\n') {
                out.push('\n');
            }
            out.push_str("```\n");
        }
    }

    out
}

fn tokenize_query(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.' && c != '/')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect()
}

fn score_node(node: &SymbolNode, raw_query: &str, terms: &[String]) -> f64 {
    let q_lower = raw_query.trim().to_ascii_lowercase();
    let name_lower = node.name.to_ascii_lowercase();
    let qual_lower = node.qualified_name.to_ascii_lowercase();
    let file_lower = node.file_path.to_ascii_lowercase();
    let sig_lower = node.signature.to_ascii_lowercase();

    let mut score = 0.0_f64;
    if name_lower == q_lower || qual_lower == q_lower {
        score += 100.0;
    } else if file_lower == q_lower || file_lower.ends_with(&format!("/{q_lower}")) {
        score += 70.0;
    }

    for term in terms {
        if name_lower == *term {
            score += 45.0;
        } else if qual_lower == *term {
            score += 40.0;
        } else if name_lower.starts_with(term) {
            score += 22.0;
        } else if name_lower.contains(term) || qual_lower.contains(term) {
            score += 14.0;
        } else if file_lower.contains(term) {
            score += 10.0;
        } else if sig_lower.contains(term) {
            score += 6.0;
        }
    }

    if node.is_test && score > 0.0 {
        score *= 0.65;
    }
    score
}

type AdjacencyMap<'a> = HashMap<&'a str, Vec<&'a str>>;

fn build_adjacency<'a>(edges: &'a [GraphEdge]) -> (AdjacencyMap<'a>, AdjacencyMap<'a>) {
    let mut callers: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    let mut callees: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    for edge in edges {
        if edge.kind == EdgeKind::Contains {
            continue;
        }
        callers
            .entry(edge.target_id.as_str())
            .or_default()
            .push(edge.source_id.as_str());
        callees
            .entry(edge.source_id.as_str())
            .or_default()
            .push(edge.target_id.as_str());
    }
    (callers, callees)
}

fn load_checked_file(
    workdir: &Path,
    rel_path: &str,
    indexed_hashes: &BTreeMap<String, String>,
) -> (bool, Option<Vec<String>>) {
    let abs = workdir.join(rel_path);
    let current_hash = hash_file_on_disk(&abs);
    let expected_hash = indexed_hashes.get(rel_path);
    let is_stale = current_hash.as_ref() != expected_hash;
    if is_stale {
        return (true, None);
    }
    let lines = fs::read_to_string(&abs)
        .ok()
        .map(|raw| raw.lines().map(str::to_string).collect());
    (false, lines)
}

fn slice_numbered(lines: &[String], start_line: u32, end_line: u32) -> String {
    let start_idx = start_line.saturating_sub(1) as usize;
    let raw_end = (end_line as usize).min(lines.len());
    let capped_end = raw_end.min(start_idx.saturating_add(MAX_SNIPPET_LINES));

    let mut out = String::new();
    for (offset, line) in lines
        .get(start_idx..capped_end)
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let line_no = start_idx + offset + 1;
        out.push_str(&format!("{line_no}\t{line}\n"));
    }
    if capped_end < raw_end {
        out.push_str(&format!(
            "... ({} more lines omitted)\n",
            raw_end - capped_end
        ));
    }
    out
}

fn find_seed_call_paths(
    snippets: &[ExploreSnippet],
    nodes: &[SymbolNode],
    callees_map: &HashMap<&str, Vec<&str>>,
) -> Vec<ExploreCallPath> {
    if snippets.len() < 2 {
        return Vec::new();
    }
    let label_by_id: HashMap<&str, String> = nodes
        .iter()
        .map(|n| {
            (
                n.id.as_str(),
                format!("{} ({})", n.qualified_name, n.file_path),
            )
        })
        .collect();

    let seeds: Vec<&str> = snippets
        .iter()
        .take(5)
        .map(|s| s.symbol_id.as_str())
        .collect();
    let mut paths = Vec::new();

    for (i, &from) in seeds.iter().enumerate() {
        for &to in seeds.iter().skip(i + 1) {
            if let Some(hops) = shortest_path(from, to, 4, callees_map) {
                paths.push(build_path(from, to, hops, &label_by_id));
            } else if let Some(hops) = shortest_path(to, from, 4, callees_map) {
                paths.push(build_path(to, from, hops, &label_by_id));
            }
            if paths.len() >= 5 {
                return paths;
            }
        }
    }
    paths
}

fn build_path(
    from: &str,
    to: &str,
    hops: Vec<&str>,
    labels: &HashMap<&str, String>,
) -> ExploreCallPath {
    let lookup = |id: &str| labels.get(id).cloned().unwrap_or_else(|| id.to_string());
    ExploreCallPath {
        from: lookup(from),
        to: lookup(to),
        hops: hops.into_iter().map(lookup).collect(),
    }
}

fn shortest_path<'a>(
    start: &'a str,
    goal: &'a str,
    max_depth: usize,
    adj: &HashMap<&'a str, Vec<&'a str>>,
) -> Option<Vec<&'a str>> {
    let mut visited = BTreeSet::new();
    visited.insert(start);
    let mut queue: VecDeque<Vec<&'a str>> = VecDeque::new();
    queue.push_back(vec![start]);

    while let Some(path) = queue.pop_front() {
        if path.len() > max_depth {
            continue;
        }
        let last = *path.last()?;
        let Some(nexts) = adj.get(last) else {
            continue;
        };
        for &next in nexts {
            if next == goal {
                let mut found = path.clone();
                found.push(next);
                return Some(found);
            }
            if visited.insert(next) {
                let mut next_path = path.clone();
                next_path.push(next);
                queue.push_back(next_path);
            }
        }
    }
    None
}
