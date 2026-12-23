pub mod resolve;

use crate::model::{
    EdgeKind, FileExtraction, FileRecord, GraphEdge, Language, SymbolKind, SymbolNode, SymbolRef,
    Visibility, GRAPH_SCHEMA_VERSION,
};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS files (
    path TEXT PRIMARY KEY,
    language TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    line_count INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS nodes (
    id TEXT PRIMARY KEY,
    file_path TEXT NOT NULL,
    language TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    qualified_name TEXT NOT NULL,
    signature TEXT NOT NULL,
    start_line INTEGER NOT NULL,
    end_line INTEGER NOT NULL,
    parent_id TEXT,
    visibility TEXT NOT NULL,
    is_test INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS symbol_refs (
    source_id TEXT NOT NULL,
    source_file TEXT NOT NULL,
    target_name TEXT NOT NULL,
    kind TEXT NOT NULL,
    line INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS edges (
    source_id TEXT NOT NULL,
    source_file TEXT NOT NULL,
    target_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    line INTEGER NOT NULL,
    resolution_kind TEXT NOT NULL,
    ref_target_name TEXT NOT NULL,
    PRIMARY KEY (source_id, target_id, kind, line)
);

CREATE INDEX IF NOT EXISTS idx_nodes_file ON nodes(file_path, start_line, id);
CREATE INDEX IF NOT EXISTS idx_nodes_name ON nodes(name, file_path, start_line, id);
CREATE INDEX IF NOT EXISTS idx_refs_source_file ON symbol_refs(source_file);
CREATE INDEX IF NOT EXISTS idx_refs_target_name ON symbol_refs(target_name);
CREATE INDEX IF NOT EXISTS idx_edges_source ON edges(source_id);
CREATE INDEX IF NOT EXISTS idx_edges_target ON edges(target_id);
CREATE INDEX IF NOT EXISTS idx_edges_ref_name ON edges(ref_target_name);
"#;

pub struct GraphStore {
    conn: Connection,
}

impl GraphStore {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let conn = Connection::open(db_path)
            .with_context(|| format!("failed to open SQLite graph DB {}", db_path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;

        let store = Self { conn };
        store.ensure_schema()?;
        Ok(store)
    }

    pub fn open_readonly(db_path: &Path) -> Result<Self> {
        let conn = Connection::open(db_path)
            .with_context(|| format!("failed to open SQLite graph DB {}", db_path.display()))?;
        Ok(Self { conn })
    }

    fn ensure_schema(&self) -> Result<()> {
        let existing_version = self.schema_version_raw()?;
        if existing_version.is_some_and(|v| v != GRAPH_SCHEMA_VERSION) {
            self.conn.execute_batch(
                "DROP TABLE IF EXISTS edges;
                 DROP TABLE IF EXISTS symbol_refs;
                 DROP TABLE IF EXISTS nodes;
                 DROP TABLE IF EXISTS files;
                 DROP TABLE IF EXISTS meta;",
            )?;
        }
        self.conn.execute_batch(SCHEMA_SQL)?;
        self.set_meta("schema_version", &GRAPH_SCHEMA_VERSION.to_string())?;
        Ok(())
    }

    fn schema_version_raw(&self) -> Result<Option<u32>> {
        let table_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='meta')",
            [],
            |row| row.get(0),
        )?;
        if !table_exists {
            return Ok(None);
        }
        let val: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val.and_then(|s| s.parse::<u32>().ok()))
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        let val = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn clear_all(&mut self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM edges;
             DELETE FROM symbol_refs;
             DELETE FROM nodes;
             DELETE FROM files;",
        )?;
        Ok(())
    }

    pub fn load_file_hashes(&self) -> Result<BTreeMap<String, String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, sha256 FROM files ORDER BY path ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (path, sha) = row?;
            out.insert(path, sha);
        }
        Ok(out)
    }

    pub fn load_file_languages(&self) -> Result<BTreeMap<String, usize>> {
        let mut stmt = self.conn.prepare(
            "SELECT language, COUNT(*) FROM files GROUP BY language ORDER BY language ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, usize>(1)?))
        })?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (lang, count) = row?;
            out.insert(lang, count);
        }
        Ok(out)
    }

    pub fn counts(&self) -> Result<(usize, usize, usize)> {
        let files: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))?;
        let nodes: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM nodes", [], |r| r.get(0))?;
        let edges: usize = self
            .conn
            .query_row("SELECT COUNT(*) FROM edges", [], |r| r.get(0))?;
        Ok((files, nodes, edges))
    }

    pub fn apply_file_updates(
        &mut self,
        removed_files: &[String],
        updated_files: &[(FileRecord, FileExtraction)],
        rebuild: bool,
    ) -> Result<()> {
        let affected_paths: BTreeSet<String> = removed_files
            .iter()
            .cloned()
            .chain(updated_files.iter().map(|(f, _)| f.path.clone()))
            .collect();

        let before_defs = if rebuild {
            BTreeSet::new()
        } else {
            self.load_def_pairs_for_files(&affected_paths)?
        };

        let tx = self.conn.transaction()?;
        for path in &affected_paths {
            delete_file_data(&tx, path)?;
        }
        for (file, extraction) in updated_files {
            insert_file_data(&tx, file, extraction)?;
        }
        tx.commit()?;

        let after_defs = if rebuild {
            BTreeSet::new()
        } else {
            self.load_def_pairs_for_files(&affected_paths)?
        };

        let delta_names = compute_definition_delta(&before_defs, &after_defs, &affected_paths);
        resolve::resolve_references(&mut self.conn, &affected_paths, &delta_names, rebuild)?;
        Ok(())
    }

    fn load_def_pairs_for_files(
        &self,
        paths: &BTreeSet<String>,
    ) -> Result<BTreeSet<(String, String)>> {
        let mut out = BTreeSet::new();
        let mut stmt = self
            .conn
            .prepare("SELECT file_path, name FROM nodes WHERE file_path = ?1")?;
        for path in paths {
            let rows = stmt.query_map(params![path], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (fp, name) = row?;
                out.insert((fp, name));
            }
            if let Some(stem) = file_stem(path) {
                out.insert((path.clone(), stem));
            }
        }
        Ok(out)
    }

    pub fn load_all_nodes(&self) -> Result<Vec<SymbolNode>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, file_path, language, kind, name, qualified_name, signature,
                    start_line, end_line, parent_id, visibility, is_test
             FROM nodes
             ORDER BY file_path ASC, start_line ASC, id ASC",
        )?;
        let rows = stmt.query_map([], map_symbol_node)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn load_all_edges(&self) -> Result<Vec<GraphEdge>> {
        let mut stmt = self.conn.prepare(
            "SELECT source_id, target_id, kind, line
             FROM edges
             ORDER BY source_id ASC, target_id ASC, kind ASC, line ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let kind_str: String = row.get(2)?;
            let kind = EdgeKind::from_db_str(&kind_str).unwrap_or(EdgeKind::References);
            Ok(GraphEdge {
                source_id: row.get(0)?,
                target_id: row.get(1)?,
                kind,
                line: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

fn delete_file_data(tx: &rusqlite::Transaction<'_>, path: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM symbol_refs WHERE source_file = ?1",
        params![path],
    )?;
    tx.execute("DELETE FROM edges WHERE source_file = ?1", params![path])?;
    tx.execute(
        "DELETE FROM edges WHERE target_id IN (SELECT id FROM nodes WHERE file_path = ?1)",
        params![path],
    )?;
    tx.execute("DELETE FROM nodes WHERE file_path = ?1", params![path])?;
    tx.execute("DELETE FROM files WHERE path = ?1", params![path])?;
    Ok(())
}

fn insert_file_data(
    tx: &rusqlite::Transaction<'_>,
    file: &FileRecord,
    extraction: &FileExtraction,
) -> Result<()> {
    tx.execute(
        "INSERT INTO files (path, language, sha256, line_count, size_bytes)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            file.path,
            file.language.as_str(),
            file.sha256,
            file.line_count,
            file.size_bytes as i64
        ],
    )?;

    let mut node_stmt = tx.prepare_cached(
        "INSERT INTO nodes (
            id, file_path, language, kind, name, qualified_name, signature,
            start_line, end_line, parent_id, visibility, is_test
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    for n in &extraction.nodes {
        node_stmt.execute(params![
            n.id,
            n.file_path,
            n.language.as_str(),
            n.kind.as_str(),
            n.name,
            n.qualified_name,
            n.signature,
            n.start_line,
            n.end_line,
            n.parent_id,
            n.visibility.as_str(),
            i32::from(n.is_test),
        ])?;
    }

    let mut edge_stmt = tx.prepare_cached(
        "INSERT OR IGNORE INTO edges (
            source_id, source_file, target_id, kind, line, resolution_kind, ref_target_name
         ) VALUES (?1, ?2, ?3, ?4, ?5, 'local', '')",
    )?;
    for e in &extraction.local_edges {
        edge_stmt.execute(params![
            e.source_id,
            file.path,
            e.target_id,
            e.kind.as_str(),
            e.line,
        ])?;
    }

    let mut ref_stmt = tx.prepare_cached(
        "INSERT INTO symbol_refs (source_id, source_file, target_name, kind, line)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for r in &extraction.refs {
        ref_stmt.execute(params![
            r.source_id,
            r.source_file,
            r.target_name,
            r.kind.as_str(),
            r.line,
        ])?;
    }

    Ok(())
}

fn compute_definition_delta(
    before: &BTreeSet<(String, String)>,
    after: &BTreeSet<(String, String)>,
    affected_paths: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut delta: BTreeSet<String> = before.union(after).map(|(_, name)| name.clone()).collect();
    for path in affected_paths {
        if let Some(stem) = file_stem(path) {
            delta.insert(stem);
        }
    }
    delta
}

pub fn file_stem(rel_path: &str) -> Option<String> {
    let file_name = rel_path.rsplit('/').next()?;
    let stem = file_name.split('.').next()?;
    if stem.is_empty() {
        None
    } else {
        Some(stem.to_string())
    }
}

fn map_symbol_node(row: &rusqlite::Row<'_>) -> rusqlite::Result<SymbolNode> {
    let lang_str: String = row.get(2)?;
    let kind_str: String = row.get(3)?;
    let vis_str: String = row.get(10)?;
    let is_test: i32 = row.get(11)?;
    Ok(SymbolNode {
        id: row.get(0)?,
        file_path: row.get(1)?,
        language: Language::from_db_str(&lang_str).unwrap_or(Language::Rust),
        kind: SymbolKind::from_db_str(&kind_str).unwrap_or(SymbolKind::Function),
        name: row.get(4)?,
        qualified_name: row.get(5)?,
        signature: row.get(6)?,
        start_line: row.get(7)?,
        end_line: row.get(8)?,
        parent_id: row.get(9)?,
        visibility: Visibility::from_db_str(&vis_str),
        is_test: is_test != 0,
    })
}

pub fn load_refs_all(conn: &Connection) -> Result<Vec<SymbolRef>> {
    let mut stmt = conn.prepare(
        "SELECT source_id, source_file, target_name, kind, line
         FROM symbol_refs
         ORDER BY source_file ASC, line ASC, source_id ASC, target_name ASC",
    )?;
    let rows = stmt.query_map([], map_symbol_ref)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn map_symbol_ref(row: &rusqlite::Row<'_>) -> rusqlite::Result<SymbolRef> {
    let kind_str: String = row.get(3)?;
    Ok(SymbolRef {
        source_id: row.get(0)?,
        source_file: row.get(1)?,
        target_name: row.get(2)?,
        kind: EdgeKind::from_db_str(&kind_str).unwrap_or(EdgeKind::References),
        line: row.get(4)?,
    })
}
