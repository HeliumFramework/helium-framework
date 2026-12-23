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
