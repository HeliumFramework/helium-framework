use crate::{handle_jsonrpc_message, DecisionHandler, MCP_PROTOCOL_VERSION};
use helium_core::{HumanDecisionKind, RunState, RunStatus};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use tempfile::TempDir;

struct MockDecisionHandler {
    recorded: Mutex<Vec<(String, HumanDecisionKind, Option<String>)>>,
}

impl MockDecisionHandler {
    fn new() -> Self {
        Self {
            recorded: Mutex::new(Vec::new()),
        }
    }
}

impl DecisionHandler for MockDecisionHandler {
    fn record_human_decision(
        &self,
        _workdir: &Path,
        run_id: &str,
        decision: HumanDecisionKind,
        comment: Option<String>,
    ) -> Result<RunState, String> {
        self.recorded
            .lock()
            .unwrap()
            .push((run_id.to_string(), decision, comment));
        let now = chrono::Utc::now();
        Ok(RunState {
            run_id: run_id.to_string(),
            workflow_name: "mock".to_string(),
            workflow_file: "mock.yaml".to_string(),
            status: RunStatus::Completed,
            current_stage_index: 1,
            current_stage_id: None,
            stage_attempts: BTreeMap::new(),
            completed_stages: vec!["s1".to_string()],
            inputs_masked: BTreeMap::new(),
            pending_human_gate: None,
            last_feedback: BTreeMap::new(),
            last_error: None,
            created_at: now,
            updated_at: now,
        })
    }
}

#[test]
fn initialize_and_tools_list_expose_protocol_instructions_and_graph_tools() {
    let dir = TempDir::new().unwrap();
    let handler = MockDecisionHandler::new();

    let init = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }),
        dir.path(),
        &handler,
    )
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);
    let instr = init["result"]["instructions"].as_str().unwrap();
    assert!(instr.contains("helium_code_explore"));
    assert!(instr.contains("helium_code_impact"));

    let list = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list",
            "params": {}
        }),
        dir.path(),
        &handler,
    )
    .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(names.contains(&"helium_validate"));
    assert!(names.contains(&"helium_review_decision"));
    assert!(names.contains(&"helium_code_explore"));
    assert!(names.contains(&"helium_code_impact"));
}

#[test]
fn decision_handler_hook_and_codegraph_tools_work_in_process() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/calc.rs"),
        "pub fn double_val(v: i32) -> i32 { v * 2 }\npub fn use_double() -> i32 { double_val(5) }\n",
    )
    .unwrap();

    let handler = MockDecisionHandler::new();

    // 1. Decision handler invoked via JSON-RPC without needing helium-exec Engine
    let dec = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "helium_review_decision",
                "arguments": {
                    "run_id": "run-123",
                    "decision": "approve",
                    "comment": "LGTM"
                }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert_eq!(dec["result"]["isError"], false);
    assert_eq!(handler.recorded.lock().unwrap().len(), 1);

    // 2. CodeGraph explore & impact directly in-process
    let exp = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "helium_code_explore",
                "arguments": { "query": "double_val" }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert_eq!(exp["result"]["isError"], false);
    let exp_txt = exp["result"]["content"][0]["text"].as_str().unwrap();
    assert!(exp_txt.contains("1\tpub fn double_val"));

    let imp = handle_jsonrpc_message(
        &json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": {
                "name": "helium_code_impact",
                "arguments": { "symbols": ["double_val"] }
            }
        }),
        root,
        &handler,
    )
    .unwrap();
    assert_eq!(imp["result"]["isError"], false);
    let imp_json: Value =
        serde_json::from_str(imp["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(imp_json["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["name"] == "use_double"));
}
