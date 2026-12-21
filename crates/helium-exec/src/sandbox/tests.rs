use super::*;
use tempfile::tempdir;

#[test]
fn portable_shell_handles_posix_vars_quotes_redirection_and_builtins_on_any_os() {
    let tmp = tempdir().unwrap();
    let mut env = BTreeMap::new();
    env.insert("HELIUM_TEST_VAL".to_string(), "cross-platform".to_string());

    let sandbox = LocalProcessSandbox;
    let out = sandbox
        .execute(&CommandRequest::portable_shell(
            r#"mkdir -p sub && echo "value=$HELIUM_TEST_VAL" > sub/out.txt && echo '{"status":"pass","summary":"portable ok"}'"#,
            tmp.path().to_path_buf(),
            env,
            None,
            Duration::from_secs(10),
        ))
        .expect("portable shell should succeed");

    assert_eq!(out.exit_code, 0);
    assert!(
        out.stdout
            .contains(r#"{"status":"pass","summary":"portable ok"}"#),
        "stdout was: {}",
        out.stdout
    );
    let written = std::fs::read_to_string(tmp.path().join("sub").join("out.txt")).unwrap();
    assert_eq!(written.trim(), "value=cross-platform");
}

#[test]
fn portable_shell_pipes_stdin_and_enforces_timeout() {
    let tmp = tempdir().unwrap();
    let sandbox = LocalProcessSandbox;

    // 1. Stdin piping works through built-in `cat`
    let cat_out = sandbox
        .execute(&CommandRequest::portable_shell(
            "cat",
            tmp.path().to_path_buf(),
            BTreeMap::new(),
            Some("hello-from-stdin".to_string()),
            Duration::from_secs(5),
        ))
        .expect("cat should read stdin");
    assert_eq!(cat_out.exit_code, 0);
    assert_eq!(cat_out.stdout, "hello-from-stdin");

    // 2. Timeout kills long-running portable command cleanly
    let err = sandbox
        .execute(&CommandRequest::portable_shell(
            "sleep 10",
            tmp.path().to_path_buf(),
            BTreeMap::new(),
            None,
            Duration::from_millis(150),
        ))
        .unwrap_err();
    assert!(matches!(err, SandboxError::Timeout { .. }), "got: {err:?}");
}

#[test]
fn direct_argv_executes_without_shell_escaping_issues() {
    let tmp = tempdir().unwrap();
    let sandbox = LocalProcessSandbox;
    let out = sandbox
        .execute(&CommandRequest::argv(
            "git",
            vec!["--version".to_string()],
            tmp.path().to_path_buf(),
            BTreeMap::new(),
            None,
            Duration::from_secs(10),
        ))
        .expect("git --version should execute via direct argv");
    assert_eq!(out.exit_code, 0);
    assert!(
        out.stdout.to_ascii_lowercase().contains("git version"),
        "stdout: {}",
        out.stdout
    );
}

#[test]
fn container_sandbox_builds_isolated_args_and_remaps_helium_paths() {
    let tmp = tempdir().unwrap();
    let artifacts = tmp
        .path()
        .join(".helium")
        .join("runs")
        .join("r1")
        .join("artifacts")
        .join("s1");
    std::fs::create_dir_all(&artifacts).unwrap();

    let cfg = ContainerSandboxConfig {
        runtime: helium_core::ContainerRuntime::Docker,
        binary: None,
        image: "alpine:3.20".to_string(),
        network: "none".to_string(),
        workdir: "/workspace".to_string(),
        mount_workspace: true,
        read_only_rootfs: true,
        user: Some("1000:1000".to_string()),
        extra_args: vec!["--cpus=1".to_string()],
    };
    let sbx = ContainerSandbox::new(cfg);

    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), "/host/bin".to_string());
    env.insert("HELIUM_BIN".to_string(), "/host/helium".to_string());
    env.insert("HELIUM_STAGE".to_string(), "s1".to_string());
    env.insert(
        "HELIUM_ARTIFACTS_DIR".to_string(),
        artifacts.to_string_lossy().to_string(),
    );

    let req = CommandRequest::portable_shell(
        "echo hi > $HELIUM_ARTIFACTS_DIR/out.txt",
        tmp.path().to_path_buf(),
        env,
        Some("stdin-data".to_string()),
        Duration::from_secs(10),
    );

    let args = sbx.build_runtime_args("helium-sbx-test", &req);
    assert!(args.starts_with(&[
        "run".to_string(),
        "--rm".to_string(),
        "--name".to_string(),
        "helium-sbx-test".to_string(),
        "-i".to_string(),
    ]));
    assert!(args.contains(&"--network".to_string()));
    assert!(args.contains(&"none".to_string()));
    assert!(args.contains(&"--read-only".to_string()));
    assert!(args.contains(&"1000:1000".to_string()));
    assert!(args.contains(&"--cpus=1".to_string()));
    assert!(args.contains(&"HELIUM_STAGE=s1".to_string()));
    assert!(
        args.contains(&"HELIUM_ARTIFACTS_DIR=/workspace/.helium/runs/r1/artifacts/s1".to_string())
    );
    // Host PATH and HELIUM_BIN must not leak into container
    assert!(!args.iter().any(|a| a.starts_with("PATH=")));
    assert!(!args.iter().any(|a| a.starts_with("HELIUM_BIN=")));
    // Ends with image + sh -c <script>
    let tail = &args[args.len() - 4..];
    assert_eq!(
        tail,
        &[
            "alpine:3.20",
            "sh",
            "-c",
            "echo hi > $HELIUM_ARTIFACTS_DIR/out.txt"
        ]
    );
}
