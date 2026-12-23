use super::init::write_if_allowed;
use super::init_templates::render_context_refresh_docs_workflow;
use crate::context::{
    self, ContextDriftState, DEFAULT_MAP_BUDGET_TOKENS, DRIFT_DIFF_REL, REPO_MAP_REL,
    STACK_INVENTORY_REL,
};
use anyhow::Result;
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum ContextAction {
    /// Compare repository manifests and Git state against .helium/context/stack-inventory.json
    Status {
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
    /// Deterministically re-index stack-inventory.json and repo-map.md (0 LLM tokens); optionally prepare --docs refresh
    Refresh {
        /// Target working directory (defaults to current directory)
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Generate a surgical drift-diff.md packet and refresh workflow for curated context guides
        #[arg(long)]
        docs: bool,
        /// Overwrite existing refresh workflow file when --docs is set
        #[arg(long)]
        force: bool,
        /// Approximate token budget for the PageRank AST symbol map in repo-map.md
        #[arg(long = "map-budget", default_value_t = DEFAULT_MAP_BUDGET_TOKENS)]
        map_budget: usize,
        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },
}

pub fn run_context_action(action: ContextAction) -> Result<()> {
    match action {
        ContextAction::Status { workdir, json } => {
            let report = context::check_context_drift(&workdir)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }

            let label = match report.status {
                ContextDriftState::Fresh => "FRESH",
                ContextDriftState::Stale => "STALE (drift detected)",
                ContextDriftState::Missing => "MISSING",
            };
            println!("Context status: {label}");
            if let Some(ts) = &report.indexed_at {
                println!("  Indexed at:   {ts}");
            }
            if let Some(prev) = &report.indexed_git_head {
                println!("  Indexed HEAD: {}", context::short_sha(Some(prev)));
            }
            if let Some(curr) = &report.current_git_head {
                println!("  Current HEAD: {}", context::short_sha(Some(curr)));
            }
            if !report.curated_docs_present.is_empty() {
                println!("  Curated docs: {}", report.curated_docs_present.join(", "));
            }
            if !report.reasons.is_empty() {
                println!("  Findings:");
                for r in &report.reasons {
                    println!("    - {r}");
                }
            }
            for m in &report.added_manifests {
                println!("    + manifest: {m}");
            }
            for m in &report.modified_manifests {
                println!("    ~ manifest: {m}");
            }
            for m in &report.removed_manifests {
                println!("    - manifest: {m}");
            }
            if report.status != ContextDriftState::Fresh {
                println!("  Next: run 'helium context refresh' (or 'helium context refresh --docs' to update curated guides).");
            }
        }
        ContextAction::Refresh {
            workdir,
            docs,
            force,
            map_budget,
            json,
        } => {
            let previous = context::load_inventory(&workdir)?;
            let current = context::scan_workspace(&workdir)?;
            let (inv_path, map_path, graph_summary) =
                context::write_context_index_with_budget(&workdir, &current, map_budget)?;

            let mut diff_path: Option<PathBuf> = None;
            let mut workflow_path: Option<PathBuf> = None;
            if docs {
                let dp = context::write_drift_diff_packet(&workdir, previous.as_ref(), &current)?;
                diff_path = Some(dp);

                let wf_rel = ".helium/workflows/context-refresh-docs.yaml";
                let wf_full = workdir.join(wf_rel);
                let yaml = render_context_refresh_docs_workflow(".agents/skills");
                let _ = write_if_allowed(&wf_full, &yaml, force)?;
                workflow_path = Some(wf_full);
            }

            if json {
                let payload = serde_json::json!({
                    "status": "refreshed",
                    "inventory_path": STACK_INVENTORY_REL,
                    "repo_map_path": REPO_MAP_REL,
                    "languages": current.languages,
                    "manifests_count": current.manifests.len(),
                    "infrastructure_count": current.infrastructure.len(),
                    "codegraph_files": graph_summary.as_ref().map(|g| g.files_total).unwrap_or(0),
                    "codegraph_nodes": graph_summary.as_ref().map(|g| g.nodes_total).unwrap_or(0),
                    "codegraph_edges": graph_summary.as_ref().map(|g| g.edges_total).unwrap_or(0),
                    "map_budget_tokens": map_budget,
                    "drift_diff_path": diff_path.as_ref().map(|_| DRIFT_DIFF_REL),
                    "refresh_workflow_path": workflow_path.as_ref().map(|_| ".helium/workflows/context-refresh-docs.yaml"),
                });
                println!("{}", serde_json::to_string_pretty(&payload)?);
                return Ok(());
            }

            println!(
                "Refreshed deterministic context (0 tokens): {} and {}",
                inv_path.display(),
                map_path.display()
            );
            println!(
                "  Indexed {} manifest(s), {} infrastructure file(s), {} language(s).",
                current.manifests.len(),
                current.infrastructure.len(),
                current.languages.len()
            );
            if let Some(g) = &graph_summary {
                if g.files_total > 0 {
                    println!(
                        "  AST CodeGraph: {} file(s), {} nodes, {} edges (PageRank budget: {} tokens).",
                        g.files_total, g.nodes_total, g.edges_total, map_budget
                    );
                }
            }
            if let Some(dp) = diff_path {
                println!("  Drift diff packet: {}", dp.display());
            }
            if let Some(wp) = workflow_path {
                println!("  Refresh workflow:  {}", wp.display());
                println!("  Next: helium run .helium/workflows/context-refresh-docs.yaml");
            }
        }
    }
    Ok(())
}
