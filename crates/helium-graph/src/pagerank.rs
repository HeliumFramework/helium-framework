use crate::model::{EdgeKind, GraphEdge, RankedSymbol, SymbolKind, SymbolNode, Visibility};
use std::collections::{BTreeMap, HashMap};

const DAMPING: f64 = 0.85;
const ITERATIONS: usize = 20;

pub fn compute_symbol_pagerank(nodes: &[SymbolNode], edges: &[GraphEdge]) -> HashMap<String, f64> {
    let eligible: Vec<&SymbolNode> = nodes
        .iter()
        .filter(|n| n.kind != SymbolKind::File && !n.is_test)
        .collect();
    if eligible.is_empty() {
        return HashMap::new();
    }

    let n = eligible.len();
    let idx_by_id: HashMap<&str, usize> = eligible
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();

    let mut outgoing: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for edge in edges {
        if edge.kind == EdgeKind::Contains {
            continue;
        }
        let Some(&src) = idx_by_id.get(edge.source_id.as_str()) else {
            continue;
        };
        let Some(&dst) = idx_by_id.get(edge.target_id.as_str()) else {
            continue;
        };
        if src == dst {
            continue;
        }
        let weight = match edge.kind {
            EdgeKind::Calls => 1.5,
            EdgeKind::Implements | EdgeKind::Extends => 1.3,
            EdgeKind::Imports | EdgeKind::References => 1.0,
            EdgeKind::Contains => 0.0,
        };
        outgoing[src].push((dst, weight));
    }

    let mut base_prior = vec![1.0_f64; n];
    for (i, node) in eligible.iter().enumerate() {
        if node.visibility == Visibility::Public {
            base_prior[i] *= 1.4;
        }
        if matches!(
            node.kind,
            SymbolKind::Struct | SymbolKind::Class | SymbolKind::Interface | SymbolKind::Trait
        ) {
            base_prior[i] *= 1.25;
        }
    }
    let prior_sum: f64 = base_prior.iter().sum();
    for p in &mut base_prior {
        *p /= prior_sum;
    }

    let mut rank = base_prior.clone();
    let mut next = vec![0.0_f64; n];

    for _ in 0..ITERATIONS {
        for (i, slot) in next.iter_mut().enumerate() {
            *slot = (1.0 - DAMPING) * base_prior[i];
        }
        let mut dangling_mass = 0.0_f64;
        for (src, targets) in outgoing.iter().enumerate() {
            if targets.is_empty() {
                dangling_mass += rank[src];
                continue;
            }
            let total_w: f64 = targets.iter().map(|(_, w)| *w).sum();
            for &(dst, w) in targets {
                next[dst] += DAMPING * rank[src] * (w / total_w);
            }
        }
        if dangling_mass > 0.0 {
            for (i, slot) in next.iter_mut().enumerate() {
                *slot += DAMPING * dangling_mass * base_prior[i];
            }
        }
        std::mem::swap(&mut rank, &mut next);
    }

    eligible
        .into_iter()
        .enumerate()
        .map(|(i, node)| (node.id.clone(), rank[i]))
        .collect()
}

pub fn top_ranked_symbols(
    nodes: &[SymbolNode],
    edges: &[GraphEdge],
    limit: usize,
) -> Vec<RankedSymbol> {
    let scores = compute_symbol_pagerank(nodes, edges);
    let mut ranked: Vec<RankedSymbol> = nodes
        .iter()
        .filter(|n| n.kind != SymbolKind::File && !n.is_test)
        .map(|n| RankedSymbol {
            id: n.id.clone(),
            file_path: n.file_path.clone(),
            name: n.name.clone(),
            qualified_name: n.qualified_name.clone(),
            kind: n.kind,
            signature: n.signature.clone(),
            start_line: n.start_line,
            score: scores.get(&n.id).copied().unwrap_or(0.0),
        })
        .collect();

    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.file_path.cmp(&b.file_path))
            .then_with(|| a.start_line.cmp(&b.start_line))
            .then_with(|| a.id.cmp(&b.id))
    });
    ranked.truncate(limit);
    ranked
}

pub fn render_pagerank_repo_map(
    nodes: &[SymbolNode],
    edges: &[GraphEdge],
    budget_tokens: usize,
) -> String {
    let ranked = top_ranked_symbols(nodes, edges, 240);
    if ranked.is_empty() {
        return String::new();
    }

    let char_budget = budget_tokens.saturating_mul(4);
    let mut grouped: BTreeMap<String, Vec<&RankedSymbol>> = BTreeMap::new();
    let mut used_chars = 0usize;

    for sym in &ranked {
        let entry_cost = sym.signature.len() + sym.file_path.len() + 24;
        if used_chars + entry_cost > char_budget && !grouped.is_empty() {
            break;
        }
        used_chars += entry_cost;
        grouped.entry(sym.file_path.clone()).or_default().push(sym);
    }

    let mut out = String::new();
    for (file_path, mut syms) in grouped {
        syms.sort_by_key(|s| s.start_line);
        out.push_str(&format!("- `{file_path}`\n"));
        for sym in syms {
            out.push_str(&format!(
                "  - L{}: `{}` ({})\n",
                sym.start_line,
                sym.signature.replace('`', "'"),
                sym.kind.as_str()
            ));
        }
    }
    out
}
