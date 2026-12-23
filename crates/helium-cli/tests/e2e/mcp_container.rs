use super::helpers::{helium_bin, mock_oci_runtime_bin};
use std::fs;
use std::process::Command;
use tempfile::tempdir;
#[test]
fn e2e_mcp_client_and_server_roundtrip() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    let tmp = tempdir().unwrap();
    let wf_path = tmp.path().join("mcp-roundtrip.yaml");
    let target_wf = tmp.path().join("other.yaml");
    fs::write(
        &target_wf,
        r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: target-wf
stages:
  - id: only
    name: Only Stage
    steps:
      - id: noop
        kind: command
        run: "echo ok"
"#,
    )
    .unwrap();

    fs::write(
        &wf_path,
        r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: mcp-roundtrip-demo
mcp_servers:
  helium_self:
    transport: stdio
    command: helium
    args: ["mcp", "serve", "--workdir", "."]
stages:
  - id: verify
    name: MCP Verification Stage
    steps:
      - id: make-file
        kind: command
        run: "echo ready > $HELIUM_ARTIFACTS_DIR/ready.txt"
        outputs:
          - name: ready
            path: artifacts/verify/ready.txt
      - id: mcp-validate-other
        kind: mcp
        server: helium_self
        tool: helium_validate
        arguments:
          workflow: "other.yaml"
    sensors:
      - id: mcp-exists-check
        kind: mcp
        server: helium_self
        tool: helium_check_exists
        arguments:
          paths:
            - "artifacts/verify/ready.txt"
    human_gate:
      enabled: true
      summary: "Approve MCP verification"
      review_artifacts:
        - artifacts/verify/ready.txt
"#,
    )
    .unwrap();

    // 1. Run workflow using real MCP client -> `helium mcp serve`
    let run_out = Command::new(helium_bin())
        .args([
            "run",
            wf_path.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "MCP workflow run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("WaitingHuman"), "stdout:\n{stdout}");
    let run_id = stdout
        .lines()
        .find_map(|l| l.strip_prefix("Run ID:"))
        .map(str::trim)
        .expect("Run ID should exist")
        .to_string();

    // 2. Connect directly to `helium mcp serve` over stdio JSON-RPC 2.0 and approve the gate
    let mut child = Command::new(helium_bin())
        .args(["mcp", "serve", "--workdir", tmp.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let stdout_pipe = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout_pipe);

    fn rpc_call(
        stdin: &mut std::process::ChildStdin,
        reader: &mut BufReader<std::process::ChildStdout>,
        msg: &str,
    ) -> String {
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        line
    }

    let init_resp = rpc_call(
        &mut stdin,
        &mut reader,
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1.0"}}}"#,
    );
    assert!(
        init_resp.contains(r#""name":"helium""#),
        "init: {init_resp}"
    );

    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized","params":{{}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();

    let list_resp = rpc_call(
        &mut stdin,
        &mut reader,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
    );
    assert!(
        list_resp.contains("helium_review_decision"),
        "tools/list: {list_resp}"
    );

    let bundle_resp = rpc_call(
        &mut stdin,
        &mut reader,
        &format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"helium_get_review_bundle","arguments":{{"run_id":"{run_id}"}}}}}}"#
        ),
    );
    assert!(
        bundle_resp.contains("mcp-exists-check"),
        "bundle: {bundle_resp}"
    );

    let approve_resp = rpc_call(
        &mut stdin,
        &mut reader,
        &format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"helium_review_decision","arguments":{{"run_id":"{run_id}","decision":"approve","comment":"Approved via MCP"}}}}}}"#
        ),
    );
    assert!(
        approve_resp.contains("completed"),
        "approve_resp: {approve_resp}"
    );

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
}

#[test]
fn e2e_container_sandbox_with_mock_oci_runtime() {
    let tmp = tempdir().unwrap();
    let mock_bin = mock_oci_runtime_bin().to_string_lossy().replace('\\', "/");

    let wf_path = tmp.path().join("container-demo.yaml");
    fs::write(
        &wf_path,
        format!(
            r#"
apiVersion: helium.dev/v1alpha1
kind: Workflow
metadata:
  name: container-sandbox-demo
defaults:
  sandbox:
    provider: container
    timeout: 1m
    container:
      runtime: docker
      binary: "{mock_bin}"
      image: alpine:3.20
      network: none
      workdir: /workspace
      mount_workspace: true
      read_only_rootfs: true
stages:
  - id: build
    name: Sandboxed Build
    steps:
      - id: build-in-container
        kind: command
        run: "echo building"
        outputs:
          - name: sandboxed
            path: artifacts/build/sandboxed.txt
    sensors:
      - id: verify-in-container
        kind: command
        argv: ["sh", "-c", "true"]
"#
        ),
    )
    .unwrap();

    let run_out = Command::new(helium_bin())
        .args([
            "run",
            wf_path.to_str().unwrap(),
            "--workdir",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "Container sandbox run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("Completed"), "stdout:\n{stdout}");

    let logged_args = fs::read_to_string(tmp.path().join("oci-args.log")).unwrap();
    assert!(logged_args.contains("--rm"), "args:\n{logged_args}");
    assert!(
        logged_args.contains("--network\nnone"),
        "args:\n{logged_args}"
    );
    assert!(logged_args.contains("--read-only"), "args:\n{logged_args}");
    assert!(logged_args.contains("alpine:3.20"), "args:\n{logged_args}");
    assert!(
        logged_args.contains("HELIUM_ARTIFACTS_DIR=/workspace/.helium/runs/"),
        "args:\n{logged_args}"
    );
}

#[test]
fn e2e_mcp_streamable_http_workflow_roundtrip() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/lib.rs"),
        "pub fn greet_http(name: &str) -> String { format!(\"hi {name}\") }\n",
    )
    .unwrap();

    fs::write(root.join("AGENTS.md"), "# Test workspace").unwrap();
    let mut server = Command::new(helium_bin())
        .args([
            "mcp",
            "serve",
            "--transport",
            "http",
            "--host",
            "127.0.0.1",
            "--port",
            "0",
            "--path",
            "/test/mcp",
            "--workdir",
        ])
        .arg(root)
        .env("HELIUM_MCP_TOKEN", "e2e-http-secret")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // The server announces the OS-assigned port only after binding the listener.
    let mut line = String::new();
    BufReader::new(server.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = line.split_whitespace().last().unwrap();
    assert!(
        url.starts_with("http://127.0.0.1:") && url.ends_with("/test/mcp"),
        "{line}"
    );
    let wf_path = root.join("http-mcp.yaml");
    fs::write(
        &wf_path,
        include_str!("../../../../docs/examples/mcp-http-workflow.yaml"),
    )
    .unwrap();

    let run_out = Command::new(helium_bin())
        .args(["run", wf_path.to_str().unwrap(), "--workdir"])
        .arg(root)
        .args([
            "--var",
            "mcp_token=e2e-http-secret",
            "--var",
            &format!("mcp_url={url}"),
            "--var",
            "query=greet_http",
        ])
        .output()
        .unwrap();

    let _ = server.kill();
    let _ = server.wait();

    assert!(
        run_out.status.success(),
        "HTTP MCP workflow failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(stdout.contains("Completed"), "stdout:\n{stdout}");
    assert!(!stdout.contains("e2e-http-secret"));
    assert!(!String::from_utf8_lossy(&run_out.stderr).contains("e2e-http-secret"));
    let run = fs::read_dir(root.join(".helium/runs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    for name in ["events.jsonl", "state.json", "workflow.snapshot.yaml"] {
        let contents = fs::read_to_string(run.join(name)).unwrap();
        assert!(
            !contents.contains("e2e-http-secret"),
            "token leaked into {name}"
        );
        if name == "state.json" {
            assert!(contents.contains("***REDACTED***"));
        }
    }
}
