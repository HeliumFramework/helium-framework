use anyhow::{bail, Result};
use clap::Subcommand;
use helium_graph::explore::format_explore_markdown;
use helium_graph::impact::ImpactQuery;
use helium_graph::{graph_status, index_workspace, query_explore, query_impact};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum GraphAction {
    /// Build or incrementally sync the deterministic AST code graph (.helium/context/codegraph.db)
    Index {
        /// Target workspace directory
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Force a full rebuild from scratch
        #[arg(long)]
        rebuild: bool,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Show AST code graph status, language coverage, and disk freshness
    Status {
        /// Target workspace directory
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Compute structural blast radius, dependents, risk level, and affected tests
    Impact {
        /// Target workspace directory
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Git revision/range to diff against (e.g. HEAD, main..HEAD)
        #[arg(long)]
        diff: Option<String>,
        /// Target workspace-relative file path (repeatable)
        #[arg(long = "file")]
        files: Vec<String>,
        /// Target symbol name or qualified name (repeatable)
        #[arg(long = "symbol")]
        symbols: Vec<String>,
        /// Maximum reverse dependency traversal depth (1-8)
        #[arg(long, default_value_t = 3)]
        depth: usize,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Explore matching symbols with verbatim line-numbered source, call paths, and blast radius
    Explore {
        /// Symbol name(s), file path, or keywords to explore
        query: String,
        /// Target workspace directory
        #[arg(long, default_value = ".")]
        workdir: PathBuf,
        /// Approximate token budget for source snippets
        #[arg(long, default_value_t = 6000)]
        budget: usize,
        /// Emit machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

pub fn run_graph_action(action: GraphAction) -> Result<()> {
    match action {
        GraphAction::Index {
            workdir,
            rebuild,
            json,
        } => {
            let summary = index_workspace(&workdir, rebuild)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "Indexed {} file(s) ({} added, {} updated, {} removed) -> {} nodes, {} edges [{}]",
                    summary.files_total,
                    summary.files_added,
                    summary.files_updated,
                    summary.files_removed,
                    summary.nodes_total,
                    summary.edges_total,
                    summary.db_path
                );
                if !summary.languages.is_empty() {
                    let langs: Vec<String> = summary
                        .languages
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    println!("Languages: {}", langs.join(", "));
                }
            }
            Ok(())
        }
        GraphAction::Status { workdir, json } => {
            let status = graph_status(&workdir)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else if !status.exists {
                println!(
                    "CodeGraph index not found at {}. Run `helium graph index`.",
                    status.db_path
                );
            } else {
                let state = if status.fresh { "FRESH" } else { "STALE" };
                println!(
                    "CodeGraph [{}]: {} files, {} nodes, {} edges ({})",
                    state,
                    status.files_indexed,
                    status.nodes_total,
                    status.edges_total,
                    status.db_path
                );
                if !status.languages.is_empty() {
                    let langs: Vec<String> = status
                        .languages
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    println!("Languages: {}", langs.join(", "));
                }
                if !status.fresh {
                    println!(
                        "Drift: {} modified, {} new, {} removed",
                        status.stale_files.len(),
                        status.new_files.len(),
                        status.removed_files.len()
                    );
                }
            }
            Ok(())
        }
        GraphAction::Impact {
            workdir,
            diff,
            files,
            symbols,
            depth,
            json,
        } => {
            if diff.is_none() && files.is_empty() && symbols.is_empty() {
                bail!("provide at least one of --diff <rev>, --file <path>, or --symbol <name>");
            }
            let report = query_impact(
                &workdir,
                &ImpactQuery {
                    symbols,
                    files,
                    diff_rev: diff,
                    depth,
                },
            )?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                println!(
                    "Structural Impact [risk={}]: {} seed(s), {} dependent(s), {} affected file(s), {} affected test(s)",
                    report.overall_risk.as_str(),
                    report.seeds.len(),
                    report.dependents.len(),
                    report.affected_files.len(),
                    report.affected_tests.len()
                );
                for seed in &report.seeds {
                    println!(
                        "  seed: {} ({}:{}) direct={} transitive={} risk={}",
                        seed.qualified_name,
                        seed.file_path,
                        seed.start_line,
                        seed.direct_dependents,
                        seed.transitive_dependents,
                        seed.risk.as_str()
                    );
                }
                for test_file in &report.affected_tests {
                    println!("  test: {test_file}");
                }
            }
            Ok(())
        }
        GraphAction::Explore {
            query,
            workdir,
            budget,
            json,
        } => {
            let report = query_explore(&workdir, &query, budget)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", format_explore_markdown(&report));
            }
            Ok(())
        }
    }
}
