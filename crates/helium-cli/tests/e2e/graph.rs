use crate::helpers::helium_bin;
use serde_json::Value;
use std::fs;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn graph_cli_index_status_impact_and_explore_work_multi_language() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();

    fs::write(
        root.join("src/pricing.rs"),
        "pub fn compute_price(units: u32) -> u32 { units * 10 }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/checkout.rs"),
        "use crate::pricing::compute_price;\npub fn create_order(units: u32) -> u32 { compute_price(units) }\n#[test] fn test_order() { assert_eq!(create_order(2), 20); }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/OrderController.java"),
        "public class OrderController {\n    public void submitOrder() { validateOrder(); }\n    public void validateOrder() {}\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/InvoiceService.cs"),
        "namespace Billing;\npublic class InvoiceService {\n    public void EmitInvoice() { PersistInvoice(); }\n    private void PersistInvoice() {}\n}\n",
    )
    .unwrap();

    // 1. helium graph index --json
    let index_out = Command::new(helium_bin())
        .args(["graph", "index", "--workdir"])
        .arg(root)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        index_out.status.success(),
        "graph index failed: {}",
        String::from_utf8_lossy(&index_out.stderr)
    );
    let index_json: Value = serde_json::from_slice(&index_out.stdout).unwrap();
    assert_eq!(index_json["files_total"], 4);
    assert_eq!(index_json["languages"]["rust"], 2);
    assert_eq!(index_json["languages"]["java"], 1);
    assert_eq!(index_json["languages"]["c_sharp"], 1);

    // 2. helium graph status --json
    let status_out = Command::new(helium_bin())
        .args(["graph", "status", "--workdir"])
        .arg(root)
        .arg("--json")
        .output()
        .unwrap();
    assert!(status_out.status.success());
    let status_json: Value = serde_json::from_slice(&status_out.stdout).unwrap();
    assert_eq!(status_json["exists"], true);
    assert_eq!(status_json["fresh"], true);

    // 3. helium graph impact --symbol compute_price --json
    let impact_out = Command::new(helium_bin())
        .args(["graph", "impact", "--workdir"])
        .arg(root)
        .args(["--symbol", "compute_price", "--json"])
        .output()
        .unwrap();
    assert!(
        impact_out.status.success(),
        "graph impact failed: {}",
        String::from_utf8_lossy(&impact_out.stderr)
    );
    let impact_json: Value = serde_json::from_slice(&impact_out.stdout).unwrap();
    let dependents = impact_json["dependents"].as_array().unwrap();
    assert!(dependents.iter().any(|d| d["name"] == "create_order"));
    assert!(dependents.iter().any(|d| d["name"] == "test_order"));

    // 4. helium graph explore
    let explore_out = Command::new(helium_bin())
        .args(["graph", "explore", "EmitInvoice", "--workdir"])
        .arg(root)
        .output()
        .unwrap();
    assert!(explore_out.status.success());
    let explore_stdout = String::from_utf8_lossy(&explore_out.stdout);
    assert!(explore_stdout.contains("InvoiceService.EmitInvoice"));
    assert!(explore_stdout.contains("PersistInvoice"));
}

#[test]
fn context_refresh_enriches_repo_map_with_pagerank_and_sensor_impact_works() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();

    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/core.rs"),
        "pub fn calculate_discount(v: u32) -> u32 { v / 10 }\n",
    )
    .unwrap();
    fs::write(
        root.join("src/service.rs"),
        "use crate::core::calculate_discount;\npub fn apply_order(v: u32) -> u32 { v - calculate_discount(v) }\n#[test] fn test_apply_order() { assert_eq!(apply_order(100), 90); }\n",
    )
    .unwrap();

    // 1. helium context refresh --json populates PageRank AST section in repo-map.md
    let refresh_out = Command::new(helium_bin())
        .args(["context", "refresh", "--workdir"])
        .arg(root)
        .args(["--map-budget", "1200", "--json"])
        .output()
        .unwrap();
    assert!(
        refresh_out.status.success(),
        "context refresh failed: {}",
        String::from_utf8_lossy(&refresh_out.stderr)
    );
    let refresh_json: Value = serde_json::from_slice(&refresh_out.stdout).unwrap();
    assert_eq!(refresh_json["codegraph_files"], 2);
    assert!(refresh_json["codegraph_nodes"].as_u64().unwrap() >= 4);

    let repo_map = fs::read_to_string(root.join(".helium/context/repo-map.md")).unwrap();
    assert!(repo_map.contains("## Mapa Estrutural de Símbolos (PageRank AST)"));
    assert!(repo_map.contains("calculate_discount"));

    // 2. helium graph impact --sync --sensor-output passes without threshold
    let sensor_pass = Command::new(helium_bin())
        .args(["graph", "impact", "--workdir"])
        .arg(root)
        .args([
            "--sync",
            "--symbol",
            "calculate_discount",
            "--sensor-output",
        ])
        .output()
        .unwrap();
    assert!(sensor_pass.status.success());
    let pass_json: Value = serde_json::from_slice(&sensor_pass.stdout).unwrap();
    assert_eq!(pass_json["status"], "pass");
    assert_eq!(pass_json["metrics"]["seeds_count"], 1);
    assert!(pass_json["affected_tests"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "src/service.rs"));

    // 3. helium graph impact --sensor-output --fail-on-risk low fails cleanly with exit 1
    let sensor_fail = Command::new(helium_bin())
        .args(["graph", "impact", "--workdir"])
        .arg(root)
        .args([
            "--symbol",
            "calculate_discount",
            "--sensor-output",
            "--fail-on-risk",
            "low",
        ])
        .output()
        .unwrap();
    assert!(!sensor_fail.status.success());
    let fail_json: Value = serde_json::from_slice(&sensor_fail.stdout).unwrap();
    assert_eq!(fail_json["status"], "fail");
}

#[test]
fn review_bundle_includes_structural_blast_radius_from_git_diff() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();

    fs::write(
        root.join("src/pricing.rs"),
        "pub fn compute_tax(amount: u32) -> u32 {\n    amount * 10 / 100\n}\n",
    )
    .unwrap();
    fs::write(
        root.join("src/checkout.rs"),
        "use crate::pricing::compute_tax;\npub fn finalize_cart(amount: u32) -> u32 {\n    amount + compute_tax(amount)\n}\n#[test]\nfn test_finalize_cart() {\n    assert_eq!(finalize_cart(100), 110);\n}\n",
    )
    .unwrap();

    // Initialize local git repo and commit baseline
    for args in [
        &["init"][..],
        &["config", "user.email", "helium@test.local"],
        &["config", "user.name", "Helium Test"],
        &["add", "."],
        &["commit", "-m", "baseline"],
    ] {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Modify tracked symbol before running workflow with human_gate
    fs::write(
        root.join("src/pricing.rs"),
        "pub fn compute_tax(amount: u32) -> u32 {\n    amount * 15 / 100\n}\n",
    )
    .unwrap();

    let wf_path = root.join("wf.yaml");
    fs::write(
        &wf_path,
        r#"apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: impact-review-demo
stages:
  - id: review
    name: Revisão de Código
    steps:
      - id: noop
        kind: command
        run: echo ok
    human_gate:
      enabled: true
      summary: Validar impacto estrutural da alteração de imposto
"#,
    )
    .unwrap();

    let run_out = Command::new(helium_bin())
        .arg("run")
        .arg(&wf_path)
        .arg("--workdir")
        .arg(root)
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "helium run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );

    let runs_dir = root.join(".helium/runs");
    let run_entry = fs::read_dir(&runs_dir)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let bundle_path = run_entry.join("reviews/review/review-bundle.md");
    let bundle = fs::read_to_string(&bundle_path).unwrap();

    assert!(
        bundle.contains("## Análise de Impacto Estrutural (Blast Radius)"),
        "expected blast radius section in review-bundle.md:\n{bundle}"
    );
    assert!(bundle.contains("compute_tax"));
    assert!(bundle.contains("src/checkout.rs"));
}

#[test]
fn mcp_server_exposes_code_explore_and_code_impact_with_instructions() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();

    fs::write(
        root.join("src/math.py"),
        "def compute_fee(value):\n    return value * 0.05\n",
    )
    .unwrap();
    fs::write(
        root.join("src/billing.py"),
        "from math import compute_fee\ndef charge_customer(value):\n    return value + compute_fee(value)\ndef test_charge():\n    assert charge_customer(100) == 105\n",
    )
    .unwrap();

    let mut child = Command::new(helium_bin())
        .args(["mcp", "serve", "--workdir"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());

    let mut send = |msg: &str| -> Value {
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };

    // 1. initialize returns server instructions referencing helium_code_explore
    let init_resp = send(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#,
    );
    let instructions = init_resp["result"]["instructions"].as_str().unwrap_or("");
    assert!(instructions.contains("helium_code_explore"));
    assert!(instructions.contains("helium_code_impact"));

    // 2. tools/list exposes both graph tools
    let list_resp = send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#);
    let tool_names: Vec<&str> = list_resp["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(tool_names.contains(&"helium_code_explore"));
    assert!(tool_names.contains(&"helium_code_impact"));

    // 3. helium_code_explore auto-indexes and returns verbatim numbered source
    let explore_resp = send(
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"helium_code_explore","arguments":{"query":"compute_fee","budget_tokens":4000}}}"#,
    );
    assert_eq!(explore_resp["result"]["isError"], false);
    let explore_text = explore_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    assert!(explore_text.contains("1\tdef compute_fee(value):"));
    assert!(explore_text.contains("src/billing.py"));

    // 4. helium_code_impact returns structured dependents and affected tests
    let impact_resp = send(
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"helium_code_impact","arguments":{"symbols":["compute_fee"],"depth":3}}}"#,
    );
    assert_eq!(impact_resp["result"]["isError"], false);
    let impact_text = impact_resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap();
    let impact_json: Value = serde_json::from_str(impact_text).unwrap();
    assert!(impact_json["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["name"] == "charge_customer"));
    assert!(impact_json["affected_tests"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "src/billing.py"));

    drop(stdin);
    let _ = child.wait();
}
