use super::{file_stem, load_refs_all, map_symbol_ref};
use crate::model::{EdgeKind, SymbolKind, SymbolRef, Visibility};
use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::{BTreeMap, BTreeSet};

const MAX_AMBIGUOUS_CANDIDATES: usize = 6;
const MAX_FALLBACK_TARGETS: usize = 2;

const NOISE_NAMES: &[&str] = &[
    "new",
    "default",
    "clone",
    "fmt",
    "to_string",
    "toString",
    "equals",
    "hashCode",
    "len",
    "is_empty",
    "push",
    "pop",
    "get",
    "set",
    "ok",
    "err",
    "unwrap",
    "expect",
    "map",
    "filter",
    "collect",
    "iter",
    "into",
    "from",
    "println",
    "print",
    "format",
    "log",
    "info",
    "warn",
    "error",
    "debug",
    "assert",
    "assert_eq",
];

#[derive(Debug, Clone)]
struct Candidate {
    id: String,
    file_path: String,
    kind: SymbolKind,
    visibility: Visibility,
    is_test: bool,
}

struct ResolutionIndex {
    by_name: BTreeMap<String, Vec<Candidate>>,
    file_by_stem: BTreeMap<String, Vec<Candidate>>,
    imports_by_file: BTreeMap<String, BTreeSet<String>>,
}

pub fn resolve_references(
    conn: &mut Connection,
    changed_files: &BTreeSet<String>,
    delta_names: &BTreeSet<String>,
    rebuild: bool,
) -> Result<()> {
    let index = build_resolution_index(conn)?;
    let refs_to_resolve = if rebuild {
        load_refs_all(conn)?
    } else {
        load_refs_for_scope(conn, changed_files, delta_names)?
    };

    let tx = conn.transaction()?;
    if rebuild {
        tx.execute("DELETE FROM edges WHERE resolution_kind = 'resolved'", [])?;
    } else {
        for path in changed_files {
            tx.execute(
                "DELETE FROM edges WHERE resolution_kind = 'resolved' AND source_file = ?1",
                params![path],
            )?;
        }
        for name in delta_names {
            tx.execute(
                "DELETE FROM edges WHERE resolution_kind = 'resolved' AND ref_target_name = ?1",
                params![name],
            )?;
        }
    }

    let mut insert_stmt = tx.prepare_cached(
        "INSERT OR IGNORE INTO edges (
            source_id, source_file, target_id, kind, line, resolution_kind, ref_target_name
         ) VALUES (?1, ?2, ?3, ?4, ?5, 'resolved', ?6)",
    )?;

    for sym_ref in &refs_to_resolve {
        let targets = pick_targets(sym_ref, &index);
        for target_id in targets {
            insert_stmt.execute(params![
                sym_ref.source_id,
                sym_ref.source_file,
                target_id,
                sym_ref.kind.as_str(),
                sym_ref.line,
                sym_ref.target_name,
            ])?;
        }
    }

    drop(insert_stmt);
    tx.commit()?;
    Ok(())
}

fn build_resolution_index(conn: &Connection) -> Result<ResolutionIndex> {
    let mut by_name: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
    let mut file_by_stem: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();

    let mut stmt = conn.prepare(
        "SELECT id, file_path, kind, name, visibility, is_test
         FROM nodes
         ORDER BY file_path ASC, start_line ASC, id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let kind_str: String = row.get(2)?;
        let vis_str: String = row.get(4)?;
        let is_test: i32 = row.get(5)?;
        Ok((
            row.get::<_, String>(3)?,
            Candidate {
                id: row.get(0)?,
                file_path: row.get(1)?,
                kind: SymbolKind::from_db_str(&kind_str).unwrap_or(SymbolKind::Function),
                visibility: Visibility::from_db_str(&vis_str),
                is_test: is_test != 0,
            },
        ))
    })?;

    for row in rows {
        let (name, cand) = row?;
        if cand.kind == SymbolKind::File {
            if let Some(stem) = file_stem(&cand.file_path) {
                file_by_stem.entry(stem).or_default().push(cand.clone());
            }
            continue;
        }
        by_name.entry(name).or_default().push(cand);
    }

    let mut imports_by_file: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut imp_stmt = conn.prepare(
        "SELECT source_file, target_name FROM symbol_refs WHERE kind = 'imports'
         ORDER BY source_file ASC, target_name ASC",
    )?;
    let imp_rows = imp_stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in imp_rows {
        let (file, target) = row?;
        imports_by_file.entry(file).or_default().insert(target);
    }

    Ok(ResolutionIndex {
        by_name,
        file_by_stem,
        imports_by_file,
    })
}

fn load_refs_for_scope(
    conn: &Connection,
    changed_files: &BTreeSet<String>,
    delta_names: &BTreeSet<String>,
) -> Result<Vec<SymbolRef>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();

    let mut by_file = conn.prepare(
        "SELECT source_id, source_file, target_name, kind, line
         FROM symbol_refs WHERE source_file = ?1
         ORDER BY line ASC, source_id ASC, target_name ASC",
    )?;
    for path in changed_files {
        let rows = by_file.query_map(params![path], map_symbol_ref)?;
        for row in rows {
            let item = row?;
            let key = ref_dedup_key(&item);
            if seen.insert(key) {
                out.push(item);
            }
        }
    }

    let mut by_name = conn.prepare(
        "SELECT source_id, source_file, target_name, kind, line
         FROM symbol_refs WHERE target_name = ?1
         ORDER BY source_file ASC, line ASC, source_id ASC",
    )?;
    for name in delta_names {
        let rows = by_name.query_map(params![name], map_symbol_ref)?;
        for row in rows {
            let item = row?;
            let key = ref_dedup_key(&item);
            if seen.insert(key) {
                out.push(item);
            }
        }
    }

    Ok(out)
}

fn ref_dedup_key(r: &SymbolRef) -> (String, String, String, u32) {
    (
        r.source_id.clone(),
        r.target_name.clone(),
        r.kind.as_str().to_string(),
        r.line,
    )
}

fn pick_targets(sym_ref: &SymbolRef, index: &ResolutionIndex) -> Vec<String> {
    if sym_ref.kind == EdgeKind::Calls && NOISE_NAMES.contains(&sym_ref.target_name.as_str()) {
        return Vec::new();
    }

    let mut candidates: Vec<&Candidate> = Vec::new();
    if let Some(list) = index.by_name.get(&sym_ref.target_name) {
        candidates.extend(list.iter().filter(|c| c.id != sym_ref.source_id));
    }
    if sym_ref.kind == EdgeKind::Imports {
        if let Some(files) = index.file_by_stem.get(&sym_ref.target_name) {
            candidates.extend(files.iter().filter(|c| c.file_path != sym_ref.source_file));
        }
    }
    if candidates.is_empty() {
        return Vec::new();
    }

    // Tier 1: exact same file (unless it's an import)
    if sym_ref.kind != EdgeKind::Imports {
        let same_file: Vec<String> = candidates
            .iter()
            .filter(|c| c.file_path == sym_ref.source_file)
            .map(|c| c.id.clone())
            .collect();
        if !same_file.is_empty() {
            return same_file;
        }
    }

    // Tier 2: candidate lives in a file whose stem or symbol name is explicitly imported
    let imported_names = index.imports_by_file.get(&sym_ref.source_file);
    if let Some(imports) = imported_names {
        let imported_hits: Vec<String> = candidates
            .iter()
            .filter(|c| {
                let stem_hit = file_stem(&c.file_path).is_some_and(|s| imports.contains(&s));
                stem_hit || imports.contains(&sym_ref.target_name)
            })
            .filter(|c| !c.is_test || sym_ref.source_file.contains("test"))
            .take(MAX_FALLBACK_TARGETS)
            .map(|c| c.id.clone())
            .collect();
        if !imported_hits.is_empty() {
            return imported_hits;
        }
    }

    // Tier 3: same directory / sibling module
    let src_dir = parent_dir(&sym_ref.source_file);
    let same_dir: Vec<String> = candidates
        .iter()
        .filter(|c| parent_dir(&c.file_path) == src_dir)
        .filter(|c| !c.is_test)
        .take(MAX_FALLBACK_TARGETS)
        .map(|c| c.id.clone())
        .collect();
    if !same_dir.is_empty() {
        return same_dir;
    }

    // Tier 4: workspace-wide deterministic fallback when name is not overly ambiguous
    let non_test: Vec<&Candidate> = candidates.iter().copied().filter(|c| !c.is_test).collect();
    if non_test.is_empty() || non_test.len() > MAX_AMBIGUOUS_CANDIDATES {
        return Vec::new();
    }
    let public_only: Vec<String> = non_test
        .iter()
        .filter(|c| c.visibility == Visibility::Public)
        .take(MAX_FALLBACK_TARGETS)
        .map(|c| c.id.clone())
        .collect();
    if !public_only.is_empty() {
        return public_only;
    }

    non_test
        .into_iter()
        .take(MAX_FALLBACK_TARGETS)
        .map(|c| c.id.clone())
        .collect()
}

fn parent_dir(rel_path: &str) -> &str {
    rel_path.rsplit_once('/').map_or("", |(dir, _)| dir)
}
