pub mod explore;
pub mod extract;
pub mod impact;
pub mod model;
pub mod pagerank;
pub mod store;
pub mod walker;

#[cfg(test)]
mod tests;

use anyhow::{bail, Result};
use chrono::Utc;
use model::{
    ExploreReport, FileExtraction, FileRecord, GraphEdge, GraphStatus, ImpactReport, IndexSummary,
    SymbolNode, GRAPH_DB_REL, GRAPH_SCHEMA_VERSION,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use store::GraphStore;

pub fn graph_db_path(workdir: &Path) -> PathBuf {
    workdir.join(GRAPH_DB_REL)
}

pub fn index_workspace(workdir: &Path, rebuild: bool) -> Result<IndexSummary> {
    let db_path = graph_db_path(workdir);
    let mut store = GraphStore::open(&db_path)?;

    if rebuild {
        store.clear_all()?;
    }

    let existing_hashes = if rebuild {
        BTreeMap::new()
    } else {
        store.load_file_hashes()?
    };

    let discovered = walker::discover_source_files(workdir)?;
    let discovered_set: BTreeSet<String> =
        discovered.iter().map(|(rel, _, _)| rel.clone()).collect();

    let removed_files: Vec<String> = existing_hashes
        .keys()
        .filter(|path| !discovered_set.contains(*path))
        .cloned()
        .collect();

    let mut files_added = 0usize;
    let mut files_updated = 0usize;
    let mut updates: Vec<(FileRecord, FileExtraction)> = Vec::new();

    for (rel_path, abs_path, language) in discovered {
        let Some(scanned) = walker::read_scanned_file(rel_path.clone(), abs_path, language)? else {
            continue;
        };
        let existing_sha = existing_hashes.get(&rel_path);
        if existing_sha.is_some_and(|sha| sha == &scanned.record.sha256) {
            continue;
        }
        if existing_sha.is_some() {
            files_updated += 1;
        } else {
            files_added += 1;
        }
        let extraction = extract::extract_file(&scanned.record.path, language, &scanned.content)?;
        updates.push((scanned.record, extraction));
    }

    if rebuild || !removed_files.is_empty() || !updates.is_empty() {
        store.apply_file_updates(&removed_files, &updates, rebuild)?;
    }

    let indexed_at = Utc::now().to_rfc3339();
    store.set_meta("indexed_at", &indexed_at)?;

    let (files_total, nodes_total, edges_total) = store.counts()?;
    let languages = store.load_file_languages()?;

    Ok(IndexSummary {
        db_path: GRAPH_DB_REL.to_string(),
        indexed_at,
        rebuild,
        files_total,
        files_added,
        files_updated,
        files_removed: removed_files.len(),
        nodes_total,
        edges_total,
        languages,
    })
}

pub fn graph_status(workdir: &Path) -> Result<GraphStatus> {
    let db_path = graph_db_path(workdir);
    if !db_path.is_file() {
        return Ok(GraphStatus {
            exists: false,
            db_path: GRAPH_DB_REL.to_string(),
            indexed_at: None,
            schema_version: GRAPH_SCHEMA_VERSION,
            files_indexed: 0,
            nodes_total: 0,
            edges_total: 0,
            languages: BTreeMap::new(),
            stale_files: Vec::new(),
            new_files: Vec::new(),
            removed_files: Vec::new(),
            fresh: false,
        });
    }

    let store = GraphStore::open_readonly(&db_path)?;
    let (files_indexed, nodes_total, edges_total) = store.counts()?;
    let languages = store.load_file_languages()?;
    let indexed_at = store.get_meta("indexed_at")?;
    let indexed_hashes = store.load_file_hashes()?;

    let (stale_files, new_files, removed_files) = compute_freshness(workdir, &indexed_hashes)?;
    let fresh = stale_files.is_empty() && new_files.is_empty() && removed_files.is_empty();

    Ok(GraphStatus {
        exists: true,
        db_path: GRAPH_DB_REL.to_string(),
        indexed_at,
        schema_version: GRAPH_SCHEMA_VERSION,
        files_indexed,
        nodes_total,
        edges_total,
        languages,
        stale_files,
        new_files,
        removed_files,
        fresh,
    })
}

pub fn query_impact(workdir: &Path, query: &impact::ImpactQuery) -> Result<ImpactReport> {
    let snap = load_graph_snapshot(workdir)?;
    let (stale_files, _, _) = compute_freshness(workdir, &snap.hashes)?;
    impact::analyze_impact(workdir, &snap.nodes, &snap.edges, stale_files, query)
}

pub fn query_explore(workdir: &Path, query: &str, budget_tokens: usize) -> Result<ExploreReport> {
    let snap = load_graph_snapshot(workdir)?;
    Ok(explore::explore_codebase(
        workdir,
        &snap.nodes,
        &snap.edges,
        &snap.hashes,
        query,
        budget_tokens,
    ))
}

pub fn build_pagerank_repo_map(workdir: &Path, budget_tokens: usize) -> Result<String> {
    let snap = load_graph_snapshot(workdir)?;
    Ok(pagerank::render_pagerank_repo_map(
        &snap.nodes,
        &snap.edges,
        budget_tokens,
    ))
}

struct GraphSnapshot {
    nodes: Vec<SymbolNode>,
    edges: Vec<GraphEdge>,
    hashes: BTreeMap<String, String>,
}

fn load_graph_snapshot(workdir: &Path) -> Result<GraphSnapshot> {
    let db_path = graph_db_path(workdir);
    if !db_path.is_file() {
        bail!(
            "codegraph index not found at {}; run `helium graph index` first",
            db_path.display()
        );
    }
    let store = GraphStore::open_readonly(&db_path)?;
    Ok(GraphSnapshot {
        nodes: store.load_all_nodes()?,
        edges: store.load_all_edges()?,
        hashes: store.load_file_hashes()?,
    })
}

fn compute_freshness(
    workdir: &Path,
    indexed_hashes: &BTreeMap<String, String>,
) -> Result<(Vec<String>, Vec<String>, Vec<String>)> {
    let discovered = walker::discover_source_files(workdir)?;
    let mut discovered_paths = BTreeSet::new();
    let mut stale_files = Vec::new();
    let mut new_files = Vec::new();

    for (rel_path, abs_path, _) in discovered {
        discovered_paths.insert(rel_path.clone());
        match indexed_hashes.get(&rel_path) {
            None => new_files.push(rel_path),
            Some(old_sha) => {
                let current_sha = walker::hash_file_on_disk(&abs_path);
                if current_sha.as_deref() != Some(old_sha.as_str()) {
                    stale_files.push(rel_path);
                }
            }
        }
    }

    let removed_files: Vec<String> = indexed_hashes
        .keys()
        .filter(|path| !discovered_paths.contains(*path))
        .cloned()
        .collect();

    Ok((stale_files, new_files, removed_files))
}
