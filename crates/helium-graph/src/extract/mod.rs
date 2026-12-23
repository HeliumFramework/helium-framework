mod csharp;
mod go;
mod java;
mod python;
mod rust;
mod typescript;

use crate::model::{
    EdgeKind, FileExtraction, GraphEdge, Language, SymbolKind, SymbolNode, SymbolRef, Visibility,
};
use crate::walker::is_test_file_path;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use tree_sitter::{Node, Parser};

const MAX_SIGNATURE_CHARS: usize = 160;

pub trait LanguageExtractor {
    fn extract(&self, root: Node<'_>, ctx: &mut ExtractContext<'_>);
}

pub struct ExtractContext<'a> {
    pub file_path: &'a str,
    pub language: Language,
    pub source: &'a str,
    pub bytes: &'a [u8],
    pub file_node_id: String,
    pub file_is_test: bool,
    pub nodes: Vec<SymbolNode>,
    pub local_edges: Vec<GraphEdge>,
    pub refs: Vec<SymbolRef>,
    id_counts: HashMap<String, usize>,
}

impl<'a> ExtractContext<'a> {
    pub fn new(file_path: &'a str, language: Language, source: &'a str) -> Self {
        let file_is_test = is_test_file_path(file_path);
        let file_node_id = format!("file::{file_path}");
        let line_count = source.lines().count().max(1) as u32;
        let file_name = file_path.rsplit('/').next().unwrap_or(file_path);

        let file_node = SymbolNode {
            id: file_node_id.clone(),
            file_path: file_path.to_string(),
            language,
            kind: SymbolKind::File,
            name: file_name.to_string(),
            qualified_name: file_path.to_string(),
            signature: file_path.to_string(),
            start_line: 1,
            end_line: line_count,
            parent_id: None,
            visibility: Visibility::Public,
            is_test: file_is_test,
        };

        Self {
            file_path,
            language,
            source,
            bytes: source.as_bytes(),
            file_node_id,
            file_is_test,
            nodes: vec![file_node],
            local_edges: Vec::new(),
            refs: Vec::new(),
            id_counts: HashMap::new(),
        }
    }

    pub fn text(&self, node: Node<'_>) -> &'a str {
        node.utf8_text(self.bytes).unwrap_or("")
    }

    pub fn first_line_signature(&self, node: Node<'_>) -> String {
        let raw = self.text(node);
        let first = raw.lines().next().unwrap_or("").trim();
        let compact: String = first.split_whitespace().collect::<Vec<_>>().join(" ");
        truncate_chars(&compact, MAX_SIGNATURE_CHARS)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_symbol(
        &mut self,
        node: Node<'_>,
        kind: SymbolKind,
        name: &str,
        container: Option<&str>,
        parent_id: Option<&str>,
        visibility: Visibility,
        is_test: bool,
    ) -> String {
        let start_line = node.start_position().row as u32 + 1;
        let end_line = node.end_position().row as u32 + 1;
        let qualified_name = match container {
            Some(prefix) if !prefix.is_empty() => format!("{prefix}.{name}"),
            _ => name.to_string(),
        };
        let base_id = format!("{}::{}::{}", self.file_path, qualified_name, start_line);
        let count = self.id_counts.entry(base_id.clone()).or_insert(0);
        *count += 1;
        let id = if *count == 1 {
            base_id
        } else {
            format!("{base_id}#{count}")
        };

        let resolved_parent = parent_id
            .map(str::to_string)
            .unwrap_or_else(|| self.file_node_id.clone());

        self.local_edges.push(GraphEdge {
            source_id: resolved_parent.clone(),
            target_id: id.clone(),
            kind: EdgeKind::Contains,
            line: start_line,
        });

        self.nodes.push(SymbolNode {
            id: id.clone(),
            file_path: self.file_path.to_string(),
            language: self.language,
            kind,
            name: name.to_string(),
            qualified_name,
            signature: self.first_line_signature(node),
            start_line,
            end_line,
            parent_id: Some(resolved_parent),
            visibility,
            is_test: is_test || self.file_is_test,
        });

        id
    }

    pub fn push_ref(&mut self, source_id: &str, target_name: &str, kind: EdgeKind, line: u32) {
        let trimmed = target_name.trim();
        if trimmed.is_empty() || trimmed.len() > 160 {
            return;
        }
        self.refs.push(SymbolRef {
            source_id: source_id.to_string(),
            source_file: self.file_path.to_string(),
            target_name: trimmed.to_string(),
            kind,
            line,
        });
    }

    pub fn finish(self) -> FileExtraction {
        FileExtraction {
            nodes: self.nodes,
            local_edges: self.local_edges,
            refs: self.refs,
        }
    }
}

pub fn extract_file(file_path: &str, language: Language, source: &str) -> Result<FileExtraction> {
    let mut parser = Parser::new();
    parser
        .set_language(&ts_language(language))
        .map_err(|err| anyhow!("failed to set tree-sitter language {:?}: {err}", language))?;

    let Some(tree) = parser.parse(source, None) else {
        return Ok(ExtractContext::new(file_path, language, source).finish());
    };

    let mut ctx = ExtractContext::new(file_path, language, source);
    match language {
        Language::Rust => rust::RustExtractor.extract(tree.root_node(), &mut ctx),
        Language::TypeScript | Language::Tsx | Language::JavaScript | Language::Jsx => {
            typescript::TypeScriptExtractor.extract(tree.root_node(), &mut ctx)
        }
        Language::Python => python::PythonExtractor.extract(tree.root_node(), &mut ctx),
        Language::Go => go::GoExtractor.extract(tree.root_node(), &mut ctx),
        Language::Java => java::JavaExtractor.extract(tree.root_node(), &mut ctx),
        Language::CSharp => csharp::CSharpExtractor.extract(tree.root_node(), &mut ctx),
    }

    Ok(ctx.finish())
}

fn ts_language(language: Language) -> tree_sitter::Language {
    match language {
        Language::Rust => tree_sitter_rust::LANGUAGE.into(),
        Language::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
        Language::JavaScript | Language::Jsx => tree_sitter_javascript::LANGUAGE.into(),
        Language::Python => tree_sitter_python::LANGUAGE.into(),
        Language::Go => tree_sitter_go::LANGUAGE.into(),
        Language::Java => tree_sitter_java::LANGUAGE.into(),
        Language::CSharp => tree_sitter_c_sharp::LANGUAGE.into(),
    }
}

pub fn child_text<'a>(node: Node<'_>, field: &str, ctx: &ExtractContext<'a>) -> Option<&'a str> {
    node.child_by_field_name(field)
        .map(|n| ctx.text(n).trim())
        .filter(|s| !s.is_empty())
}

pub fn last_ident_segment(raw: &str) -> &str {
    let trimmed = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == ';');
    let without_generics = trimmed.split('<').next().unwrap_or(trimmed).trim();
    without_generics
        .rsplit(['.', ':', '/'])
        .find(|seg| !seg.is_empty())
        .unwrap_or(without_generics)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let prefix: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{prefix}…")
}
