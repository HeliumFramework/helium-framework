use crate::explore::format_explore_markdown;
use crate::extract::extract_file;
use crate::impact::ImpactQuery;
use crate::model::{EdgeKind, Language, SymbolKind};
use crate::store::GraphStore;
use crate::{
    build_pagerank_repo_map, graph_db_path, graph_status, index_workspace, query_explore,
    query_impact,
};
use std::collections::BTreeSet;
use std::fs;
use tempfile::TempDir;

#[test]
fn extracts_all_nine_language_variants() {
    let cases: &[(&str, Language, &str, &[&str])] = &[
        (
            "src/engine.rs",
            Language::Rust,
            "use crate::store::load;\npub struct Engine;\nimpl Engine { pub fn run(&self) { load(); } }\n#[test] fn test_run() { run(); }\n",
            &["Engine", "run", "test_run"],
        ),
        (
            "src/service.ts",
            Language::TypeScript,
            "import { helper } from './util';\nexport interface Runner { execute(): void; }\nexport class Service implements Runner { execute() { helper(); } }\nexport const build = () => helper();\n",
            &["Runner", "Service", "execute", "build"],
        ),
        (
            "src/Card.tsx",
            Language::Tsx,
            "export function CardView(props: { title: string }) { return <div>{props.title}</div>; }\n",
            &["CardView"],
        ),
        (
            "src/util.js",
            Language::JavaScript,
            "export function helper(x) { return x + 1; }\nconst inner = () => helper(2);\n",
            &["helper", "inner"],
        ),
        (
            "src/Badge.jsx",
            Language::Jsx,
            "export function Badge({ label }) { return <span>{label}</span>; }\n",
            &["Badge"],
        ),
        (
            "app/worker.py",
            Language::Python,
            "from core import compute\nclass Worker:\n    def execute(self):\n        return compute()\ndef test_worker():\n    Worker().execute()\n",
            &["Worker", "execute", "test_worker"],
        ),
        (
            "pkg/runner.go",
            Language::Go,
            "package pkg\nimport \"fmt\"\ntype Runner struct{}\nfunc (r *Runner) Start() { fmt.Println(\"ok\") }\nfunc TestStart() { Start() }\n",
            &["Runner", "Start", "TestStart"],
        ),
        (
            "src/OrderService.java",
            Language::Java,
            "import com.acme.Repo;\npublic class OrderService implements Runnable {\n    public OrderService() {}\n    public void process() { Repo.save(); }\n    @Test void shouldProcess() { process(); }\n}\n",
            &["OrderService", "process", "shouldProcess"],
        ),
        (
            "src/Billing.cs",
            Language::CSharp,
            "namespace Acme.Billing;\npublic interface IBilling { void Charge(); }\npublic class BillingService : IBilling {\n    public decimal Total { get; set; }\n    public void Charge() { Audit(); }\n    [Fact] public void ShouldCharge() { Charge(); }\n}\n",
            &["Acme.Billing", "IBilling", "BillingService", "Total", "Charge", "ShouldCharge"],
        ),
    ];

    for (path, lang, src, expected_names) in cases {
        let extracted = extract_file(path, *lang, src).expect("extract should succeed");
        let names: BTreeSet<&str> = extracted.nodes.iter().map(|n| n.name.as_str()).collect();
        for expected in *expected_names {
            assert!(
                names.contains(expected),
                "language {:?} ({path}) missing expected symbol `{expected}`; found: {names:?}",
                lang
            );
        }
    }
}

#[test]
fn detects_test_symbols_across_languages() {
    let rs = extract_file("src/a.rs", Language::Rust, "#[test]\nfn check_it() {}\n").unwrap();
    assert!(rs
        .nodes
        .iter()
        .any(|n| n.name == "check_it" && n.is_test && n.kind == SymbolKind::Function));

    let java = extract_file(
        "src/FooTest.java",
        Language::Java,
        "public class FooTest { @Test void verify() {} }\n",
    )
    .unwrap();
    assert!(java.nodes.iter().any(|n| n.name == "verify" && n.is_test));

    let cs = extract_file(
        "src/FooTests.cs",
        Language::CSharp,
        "public class FooTests { [Fact] public void Verify() {} }\n",
    )
    .unwrap();
    assert!(cs.nodes.iter().any(|n| n.name == "Verify" && n.is_test));
}

#[test]
fn incremental_sync_converges_exactly_to_full_rebuild() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();

    fs::write(
        root.join("src/core.rs"),
        "pub fn compute_total(v: i32) -> i32 { v * 2 }\npub fn legacy_helper() -> i32 { 1 }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/caller.rs"),
        "use crate::core::compute_total;\npub fn run_invoice() -> i32 { compute_total(21) }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/unused.rs"),
        "pub fn stale_fn() -> i32 { 0 }\n",
    )
    .unwrap();

    // Initial build
    let first = index_workspace(root, false).unwrap();
    assert_eq!(first.files_added, 3);

    // Mutate workspace: shift lines in core.rs, remove legacy_helper, delete unused.rs, add new.rs
    fs::write(
        root.join("src/core.rs"),
        "// added header comment\n// shifting line numbers\npub fn compute_total(v: i32) -> i32 { v * 3 }\n",
    )
    .unwrap();
    fs::remove_file(root.join("src/unused.rs")).unwrap();
    fs::write(
        root.join("src/report.rs"),
        "use crate::caller::run_invoice;\npub fn build_report() -> i32 { run_invoice() }\n",
    )
    .unwrap();

    // Incremental sync
    let inc = index_workspace(root, false).unwrap();
    assert_eq!(inc.files_updated, 1);
    assert_eq!(inc.files_added, 1);
    assert_eq!(inc.files_removed, 1);

    let store_inc = GraphStore::open_readonly(&graph_db_path(root)).unwrap();
    let inc_nodes = store_inc.load_all_nodes().unwrap();
    let inc_edges = store_inc.load_all_edges().unwrap();
    drop(store_inc);

    // Full rebuild on identical tree
    index_workspace(root, true).unwrap();
    let store_full = GraphStore::open_readonly(&graph_db_path(root)).unwrap();
    let full_nodes = store_full.load_all_nodes().unwrap();
    let full_edges = store_full.load_all_edges().unwrap();

    assert_eq!(
        inc_nodes, full_nodes,
        "incremental nodes drifted from rebuild"
    );
    assert_eq!(
        inc_edges, full_edges,
        "incremental edges drifted from rebuild"
    );
    assert!(
        full_edges
            .iter()
            .any(|e| e.kind == EdgeKind::Calls && e.target_id.contains("compute_total")),
        "caller -> compute_total call edge must be preserved after line shift"
    );
}

#[test]
fn impact_pagerank_and_explore_with_staleness_work_end_to_end() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();

    fs::write(
        root.join("src/core.ts"),
        "export function calculateTax(amount: number): number {\n  return amount * 0.15;\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/checkout.ts"),
        "import { calculateTax } from './core';\nexport function processCheckout(total: number): number {\n  return total + calculateTax(total);\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/api.ts"),
        "import { processCheckout } from './checkout';\nexport function handleOrder(total: number): number {\n  return processCheckout(total);\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("tests/checkout.test.ts"),
        "import { processCheckout } from '../src/checkout';\nexport function testCheckout() {\n  return processCheckout(100);\n}\n",
    )
    .unwrap();

    index_workspace(root, false).unwrap();

    let status = graph_status(root).unwrap();
    assert!(status.exists);
    assert!(status.fresh);
    assert_eq!(status.files_indexed, 4);

    // Impact analysis from calculateTax -> processCheckout -> handleOrder + checkout.test.ts
    let impact = query_impact(
        root,
        &ImpactQuery {
            symbols: vec!["calculateTax".to_string()],
            files: vec![],
            diff_rev: None,
            depth: 3,
        },
    )
    .unwrap();
    assert_eq!(impact.seeds.len(), 1);
    assert!(impact
        .dependents
        .iter()
        .any(|d| d.name == "processCheckout"));
    assert!(impact.dependents.iter().any(|d| d.name == "handleOrder"));
    assert!(impact
        .affected_tests
        .iter()
        .any(|t| t == "tests/checkout.test.ts"));

    // PageRank repo map
    let repo_map = build_pagerank_repo_map(root, 1200).unwrap();
    assert!(repo_map.contains("calculateTax"));
    assert!(repo_map.contains("src/core.ts"));

    // Explore with call path + verbatim line-numbered source
    let report = query_explore(root, "handleOrder calculateTax", 4000).unwrap();
    assert!(report.stale_files.is_empty());
    assert!(!report.snippets.is_empty());
    assert!(report.snippets.iter().any(|s| s
        .source
        .as_deref()
        .is_some_and(|src| src.contains("1\texport function calculateTax"))));
    let md = format_explore_markdown(&report);
    assert!(md.contains("## Symbols & Source"));

    // Modify file on disk without re-indexing -> staleness detection must omit shifted source
    fs::write(
        root.join("src/core.ts"),
        "// changed on disk\nexport function calculateTax(amount: number): number { return amount * 0.2; }\n",
    )
    .unwrap();
    let stale_status = graph_status(root).unwrap();
    assert!(!stale_status.fresh);
    assert_eq!(stale_status.stale_files, vec!["src/core.ts".to_string()]);

    let stale_explore = query_explore(root, "calculateTax", 4000).unwrap();
    assert!(stale_explore
        .stale_files
        .contains(&"src/core.ts".to_string()));
    let tax_snip = stale_explore
        .snippets
        .iter()
        .find(|s| s.name == "calculateTax")
        .unwrap();
    assert!(tax_snip.stale);
    assert!(tax_snip.source.is_none());
}
