use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
pub fn helium_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helium"))
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// Compiles a zero-dependency cross-platform Rust mock agent binary once per test run.
/// Eliminates all OS-specific shell scripts (no PowerShell, no cmd.exe, no Python, no Bash)
/// so E2E tests execute identically on Windows, Linux, and macOS.
pub fn mock_agent_bin() -> &'static PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let out_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("helium-e2e-mock-agent");
        fs::create_dir_all(&out_dir).expect("create mock agent dir");
        let src_path = out_dir.join("mock_agent.rs");
        let exe_name = if cfg!(windows) {
            "helium_mock_agent.exe"
        } else {
            "helium_mock_agent"
        };
        let exe_path = out_dir.join(exe_name);

        let src = r###"
use std::io::{self, Read};

fn main() {
    let mut raw = String::new();
    io::stdin().read_to_string(&mut raw).expect("read stdin");

    // Helper checks on the JSON AgentRequest payload (zero external crates)
    let is_sensor = raw.contains(r#""role":"sensor""#);
    let has_status_verified = raw.contains("STATUS=VERIFIED");
    let has_feature_greeting = raw.contains("FEATURE=GREETING");
    let has_iter_1 = raw.contains(r#""loop_iteration":1"#);
    let has_prior_failures = raw.contains(r#""prior_sensor_failures":[{"#);
    let has_human_feedback = raw.contains(r#""human_feedback":""#);

    // Phase 2 E2E steps
    if is_sensor && raw.contains(r#""step_id":"independent-evaluator""#) {
        let resp = if has_status_verified {
            r##"{"status":"pass","summary":"Evaluator confirmed STATUS=VERIFIED","findings":[],"outputs":{"audit_report":"{\"passed\": true}"},"usage":{"turns":1,"total_tokens":120}}"##
        } else {
            r##"{"status":"fail","summary":"Missing STATUS=VERIFIED","findings":["Add STATUS=VERIFIED"],"outputs":{"audit_report":"{\"passed\": false}"},"usage":{"turns":1,"total_tokens":120}}"##
        };
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"author-spec""#) {
        let resp = r##"{"status":"pass","summary":"Authored spec via ProcessAgentAdapter","findings":[],"outputs":{"spec_doc":"# Spec\nRequire STATUS=VERIFIED\n"},"usage":{"turns":2,"total_tokens":250}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"implement-feature""#) {
        if has_iter_1 {
            let resp = r##"{"status":"pass","summary":"Implemented iteration 1","findings":[],"outputs":{"implementation_result":"STATUS=DRAFT\n"},"usage":{"turns":3,"total_tokens":400}}"##;
            println!("{resp}");
        } else {
            if !has_prior_failures {
                eprintln!("Expected prior_sensor_failures on iteration 2");
                std::process::exit(2);
            }
            let resp = r##"{"status":"pass","summary":"Implemented iteration 2","findings":[],"outputs":{"implementation_result":"STATUS=VERIFIED\n"},"usage":{"turns":3,"total_tokens":400}}"##;
            println!("{resp}");
        }
        return;
    }

    if raw.contains(r#""step_id":"capture-intent""#) {
        let resp = r##"{"status":"pass","summary":"Intent confirmed","outputs":{"intent_doc":"# Greeting","intent_questions":"{\"ready_for_approval\":true,\"questions\":[]}"}}"##;
        println!("{resp}");
        return;
    }

    // Phase 3 SDLC Pilot 4-stage E2E steps
    if raw.contains(r#""step_id":"draft-discovery""#) {
        let resp = r##"{"status":"pass","summary":"Discovery drafted from repo snapshot","findings":[],"outputs":{"discovery_doc":"# Discovery\nUpdate src/app.txt to VERSION=2 with FEATURE=GREETING.\n","open_questions":"{\"questions\":[]}"},"usage":{"turns":2,"total_tokens":300}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"author-tech-spec""#) {
        let resp = r##"{"status":"pass","summary":"Tech spec authored","findings":[],"outputs":{"tech_spec":"# Tech Spec\nModify src/app.txt to include VERSION=2 and FEATURE=GREETING.\n","acceptance_criteria":"{\"criteria\":[{\"id\":\"AC-1\",\"description\":\"src/app.txt contains FEATURE=GREETING\"}]}"},"usage":{"turns":3,"total_tokens":450}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"spec-critic""#) {
        let resp = r##"{"status":"pass","summary":"Spec critic verified acceptance criteria","findings":[],"outputs":{"spec_audit":"{\"verdict\":\"pass\",\"issues\":[]}"},"usage":{"turns":1,"total_tokens":150}}"##;
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"implement-changes""#) {
        let resp = if has_human_feedback {
            r##"{"status":"pass","summary":"Addressed human code review feedback","findings":[],"outputs":{"src/app.txt":"VERSION=2\nFEATURE=GREETING\nREVIEWED=TRUE\n","impl_notes":"# Implementation Notes\nAddressed human code review feedback\n"},"usage":{"turns":4,"total_tokens":600}}"##
        } else if has_iter_1 {
            r##"{"status":"pass","summary":"Attempt 1: bumped version","findings":[],"outputs":{"src/app.txt":"VERSION=2\n","impl_notes":"# Implementation Notes\nAttempt 1: bumped version\n"},"usage":{"turns":4,"total_tokens":600}}"##
        } else {
            r##"{"status":"pass","summary":"Iteration 2: fixed missing FEATURE=GREETING from sensor feedback","findings":[],"outputs":{"src/app.txt":"VERSION=2\nFEATURE=GREETING\n","impl_notes":"# Implementation Notes\nIteration 2: fixed missing FEATURE=GREETING\n"},"usage":{"turns":4,"total_tokens":600}}"##
        };
        println!("{resp}");
        return;
    }

    if raw.contains(r#""step_id":"independent-code-review""#) {
        let resp = if has_feature_greeting {
            r##"{"status":"pass","summary":"Independent code review completed","findings":[],"outputs":{"review_findings":"# Code Review Findings\nDiff inspected successfully. Contains FEATURE=GREETING: true\n"},"usage":{"turns":2,"total_tokens":280}}"##
        } else {
            r##"{"status":"pass","summary":"Independent code review completed","findings":[],"outputs":{"review_findings":"# Code Review Findings\nDiff inspected. Contains FEATURE=GREETING: false\n"},"usage":{"turns":2,"total_tokens":280}}"##
        };
        println!("{resp}");
        return;
    }

    eprintln!("Unhandled mock agent request: {raw}");
    std::process::exit(1);
}
"###;

        fs::write(&src_path, src).expect("write mock_agent.rs");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let out = Command::new(rustc)
            .args([
                src_path.to_str().unwrap(),
                "-O",
                "-o",
                exe_path.to_str().unwrap(),
            ])
            .output()
            .expect("rustc should compile cross-platform mock agent");
        assert!(
            out.status.success(),
            "failed compiling mock agent: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        exe_path
    })
}

pub fn portable_cmd_for_bin(path: &Path) -> String {
    // Forward slashes work identically across Windows, Linux, and macOS in deno_task_shell
    let normalized = path.to_string_lossy().replace('\\', "/");
    format!("\"{normalized}\"")
}

pub fn mock_oci_runtime_bin() -> &'static PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let out_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("helium-e2e-mock-oci");
        fs::create_dir_all(&out_dir).expect("create mock oci dir");
        let src_path = out_dir.join("mock_oci.rs");
        let exe_name = if cfg!(windows) {
            "helium_mock_oci.exe"
        } else {
            "helium_mock_oci"
        };
        let exe_path = out_dir.join(exe_name);

        let src = r###"
use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    // Locate -v <host>:<container> mount and -e HELIUM_ARTIFACTS_DIR=...
    let mut host_mount: Option<PathBuf> = None;
    let mut container_mount = "/workspace".to_string();
    let mut container_art_dir: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        if args[i] == "-v" && i + 1 < args.len() {
            let spec = &args[i + 1];
            if let Some(idx) = spec.rfind(':') {
                host_mount = Some(PathBuf::from(&spec[..idx]));
                container_mount = spec[idx + 1..].to_string();
            }
            i += 2;
            continue;
        }
        if args[i] == "-e" && i + 1 < args.len() {
            if let Some(val) = args[i + 1].strip_prefix("HELIUM_ARTIFACTS_DIR=") {
                container_art_dir = Some(val.to_string());
            }
            i += 2;
            continue;
        }
        i += 1;
    }

    if let Some(host_root) = host_mount {
        let _ = fs::write(host_root.join("oci-args.log"), args.join("\n"));
        if let Some(c_art) = container_art_dir {
            let rel = c_art
                .strip_prefix(&container_mount)
                .unwrap_or("")
                .trim_start_matches('/');
            let host_art = host_root.join(rel);
            let _ = fs::create_dir_all(&host_art);
            let _ = fs::write(host_art.join("sandboxed.txt"), "built-in-oci-container\n");
        }
    }

    println!(
        "{}",
        r#"{"status":"pass","summary":"mock OCI container executed cleanly","findings":[]}"#
    );
}
"###;
        fs::write(&src_path, src).expect("write mock_oci.rs");
        let status = Command::new("rustc")
            .args([
                "--edition=2021",
                src_path.to_str().unwrap(),
                "-o",
                exe_path.to_str().unwrap(),
            ])
            .status()
            .expect("invoke rustc for mock_oci");
        assert!(status.success(), "rustc failed compiling mock_oci");
        exe_path
    })
}

/// Compiles a zero-dependency cross-platform Rust mock binary simulating
/// `claude-code`, `opencode`, `kiro-cli`, and `deepseek-harness` native protocols.
pub fn mock_multi_adapter_bin() -> &'static PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let out_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("helium-e2e-mock-multi");
        fs::create_dir_all(&out_dir).expect("create mock multi dir");
        let src_path = out_dir.join("mock_multi.rs");
        let exe_name = if cfg!(windows) {
            "helium_mock_multi.exe"
        } else {
            "helium_mock_multi"
        };
        let exe_path = out_dir.join(exe_name);

        let src = r###"
use std::env;
use std::io::{self, Read};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut prompt = String::new();
    io::stdin().read_to_string(&mut prompt).expect("read stdin prompt");
    if prompt.trim().is_empty() {
        eprintln!("expected non-empty stdin prompt");
        std::process::exit(2);
    }

    // 1. Claude Code (`-p --output-format stream-json ...`)
    if args.iter().any(|a| a == "-p") && args.iter().any(|a| a == "stream-json") {
        assert!(!args.iter().any(|a| a == "--no-session-persistence"), "step should persist session for intra-stage resume");
        assert!(args.iter().any(|a| a == "--json-schema"));
        assert!(args.iter().any(|a| a == "plan"), "expected read-only plan mode for claude_architect");
        println!("{}", r##"{"type":"system","subtype":"init","session_id":"cls-e2e-1","model":"claude-sonnet-4-6"}"##);
        println!("{}", r##"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Read","input":{"file_path":"README.md"}}]}}"##);
        println!("{}", r##"{"type":"result","session_id":"cls-e2e-1","is_error":false,"num_turns":2,"usage":{"input_tokens":500,"output_tokens":150},"structured_output":{"status":"pass","summary":"Spec drafted by mock Claude Code","findings":[],"outputs":[{"name":"tech_spec","content":"# Tech Spec\nRate limit = 100 req/min\n"}]}}"##);
        return;
    }

    // 2. DeepSeek Harness (`--profile headless`)
    if args.len() >= 2 && args[0] == "--profile" && args[1] == "headless" {
        eprintln!("dsh: auditing spec in headless mode");
        println!("Audit complete:\n```json\n{}\n```", r##"{"status":"pass","summary":"DeepSeek critic approved spec","findings":[],"outputs":[{"name":"spec_audit","content":"{\"verdict\":\"APPROVE\",\"issues\":[]}"}]}"##);
        return;
    }

    // 3. OpenCode (`run --format json ...`)
    if args.first().map(String::as_str) == Some("run") && args.iter().any(|a| a == "--format") {
        assert!(args.iter().any(|a| a == "build"), "expected build mode for opencode_implementer");
        assert!(args.iter().any(|a| a == "--auto"), "expected --auto in writable build mode");
        println!("{}", r##"{"type":"step_start","sessionID":"ses_e2e_1"}"##);
        println!("{}", r##"{"type":"tool_use","sessionID":"ses_e2e_1","part":{"tool":"write","state":{"status":"completed","title":"notes.md"}}}"##);
        println!("{}", r##"{"type":"text","sessionID":"ses_e2e_1","part":{"text":"{\"status\":\"pass\",\"summary\":\"Implemented by mock OpenCode\",\"findings\":[],\"outputs\":[{\"name\":\"impl_notes\",\"content\":\"# Notes\\nImplemented rate limiter\\n\"}]}"}}"##);
        println!("{}", r##"{"type":"step_finish","sessionID":"ses_e2e_1","part":{"tokens":{"input":700,"output":220}}}"##);
        return;
    }

    // 4. Kiro CLI (`chat --no-interactive --output-format stream-json --v3 ...`)
    if args.first().map(String::as_str) == Some("chat") && args.iter().any(|a| a == "--no-interactive") {
        assert!(args.iter().any(|a| a == "--trust-tools=read,grep,glob"), "expected read-only tools for kiro_reviewer");
        println!("{}", r##"{"type":"runStarted"}"##);
        println!("{}", r##"{"type":"toolCall","tool":"read"}"##);
        println!("{}", r##"{"type":"runFinished","status":"completed","finalText":"{\"status\":\"pass\",\"summary\":\"Kiro read-only review passed\",\"findings\":[],\"outputs\":[{\"name\":\"review_findings\",\"content\":\"# Review\\nAPPROVE\\n\"}]}","usage":{"inputTokens":300,"outputTokens":80}}"##);
        return;
    }

    eprintln!("unrecognized mock adapter args: {args:?}");
    std::process::exit(3);
}
"###;
        fs::write(&src_path, src).expect("write mock_multi.rs");
        let status = Command::new("rustc")
            .args([
                "--edition=2021",
                src_path.to_str().unwrap(),
                "-o",
                exe_path.to_str().unwrap(),
            ])
            .status()
            .expect("invoke rustc for mock_multi");
        assert!(status.success(), "rustc failed compiling mock_multi");
        exe_path
    })
}
