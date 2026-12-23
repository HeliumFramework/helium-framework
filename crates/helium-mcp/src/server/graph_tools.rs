use helium_graph::explore::format_explore_markdown;
use helium_graph::impact::ImpactQuery;
use helium_graph::{graph_db_path, index_workspace, query_explore, query_impact};
use serde_json::{json, Value};
use std::path::Path;

pub const MCP_SERVER_INSTRUCTIONS: &str = r#"# Helium MCP Server — Deterministic Harness & AST CodeGraph

Use these tools directly instead of running redundant multi-step Read/Grep loops:

- `helium_code_explore`: Primary structural navigation tool (Rust, TypeScript/TSX, JavaScript/JSX, Python, Go, Java, C#). Pass a symbol name, file path, or keywords to get verbatim line-numbered source (`<n>\t<line>`, ready for direct edits), call paths between matched symbols, and blast-radius files within a token budget.
- `helium_code_impact`: Reverse dependency / blast-radius analysis from `symbols`, `files`, or a git `diff` revision (e.g. `HEAD`). Returns risk level (`low`/`medium`/`high`), direct/transitive dependents, affected files, and affected test suites.
- Freshness rule: If `helium_code_explore` displays a `⚠️` staleness banner for modified files, either pass `sync: true` or read those specific files directly; unflagged files remain fresh.
"#;

pub fn graph_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "helium_code_explore",
            "description": "Explore indexed AST symbols (Rust, TS/TSX, JS/JSX, Python, Go, Java, C#) returning verbatim line-numbered source ready to edit, call paths, blast-radius files, and freshness warnings within a token budget.",
            "inputSchema": {
                "type": "object",
                "required": ["query"],
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Symbol name(s), file path, or keywords to explore."
                    },
                    "budget_tokens": {
                        "type": "integer",
                        "description": "Approximate token budget for returned source snippets (default: 6000)."
                    },
                    "sync": {
                        "type": "boolean",
                        "description": "Incrementally sync .helium/context/codegraph.db before exploring (default: false; auto-indexes if DB is missing)."
                    },
                    "format": {
                        "type": "string",
                        "enum": ["markdown", "json"],
                        "description": "Response format: 'markdown' (default, compact verbatim source) or 'json'."
                    },
                    "workdir": {
                        "type": "string",
                        "description": "Optional workspace directory."
                    }
                }
            }
        }),
        json!({
            "name": "helium_code_impact",
            "description": "Compute deterministic structural blast radius (callers, transitive dependents, risk level, and affected test suites) from symbols, files, or a git diff revision.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "symbols": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Target symbol names or qualified names."
                    },
                    "files": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Target workspace-relative file paths."
                    },
                    "diff": {
                        "type": "string",
                        "description": "Git revision/range to diff against (e.g. 'HEAD' or 'main..HEAD')."
                    },
                    "depth": {
                        "type": "integer",
                        "description": "Maximum reverse traversal depth 1-8 (default: 3)."
                    },
                    "sync": {
                        "type": "boolean",
                        "description": "Incrementally sync .helium/context/codegraph.db before analyzing (default: true)."
                    },
                    "workdir": {
                        "type": "string",
                        "description": "Optional workspace directory."
                    }
                }
            }
        }),
    ]
}

pub fn dispatch_graph_tool(name: &str, args: &Value, workdir: &Path) -> Option<(String, bool)> {
    match name {
        "helium_code_explore" => Some(handle_code_explore(args, workdir)),
        "helium_code_impact" => Some(handle_code_impact(args, workdir)),
        _ => None,
    }
}

fn handle_code_explore(args: &Value, workdir: &Path) -> (String, bool) {
    let Some(query) = args.get("query").and_then(|v| v.as_str()) else {
        return ("missing required argument 'query'".to_string(), true);
    };
    let budget = args
        .get("budget_tokens")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(6_000);
    let sync = args.get("sync").and_then(|v| v.as_bool()).unwrap_or(false);
    let format = args
        .get("format")
        .and_then(|v| v.as_str())
        .unwrap_or("markdown");

    if sync || !graph_db_path(workdir).is_file() {
        if let Err(err) = index_workspace(workdir, false) {
            return (format!("failed to index workspace codegraph: {err}"), true);
        }
    }

    match query_explore(workdir, query, budget) {
        Ok(report) => {
            if format == "json" {
                (
                    serde_json::to_string_pretty(&report).unwrap_or_default(),
                    false,
                )
            } else {
                (format_explore_markdown(&report), false)
            }
        }
        Err(err) => (format!("failed to explore codegraph: {err}"), true),
    }
}

fn handle_code_impact(args: &Value, workdir: &Path) -> (String, bool) {
    let symbols = string_array_arg(args, "symbols");
    let files = string_array_arg(args, "files");
    let diff_rev = args
        .get("diff")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    if symbols.is_empty() && files.is_empty() && diff_rev.is_none() {
        return (
            "provide at least one of 'symbols', 'files', or 'diff'".to_string(),
            true,
        );
    }

    let depth = args
        .get("depth")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .unwrap_or(3);
    let sync = args.get("sync").and_then(|v| v.as_bool()).unwrap_or(true);

    if sync || !graph_db_path(workdir).is_file() {
        if let Err(err) = index_workspace(workdir, false) {
            return (format!("failed to index workspace codegraph: {err}"), true);
        }
    }

    let query = ImpactQuery {
        symbols,
        files,
        diff_rev,
        depth,
    };
    match query_impact(workdir, &query) {
        Ok(report) => (
            serde_json::to_string_pretty(&report).unwrap_or_default(),
            false,
        ),
        Err(err) => (format!("failed to compute structural impact: {err}"), true),
    }
}

fn string_array_arg(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default()
}
