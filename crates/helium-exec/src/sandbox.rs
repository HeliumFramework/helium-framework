use deno_task_shell::{KillSignal, ShellState, SignalKind};
use helium_core::{ContainerSandboxConfig, ShellMode};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;

static CONTAINER_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("failed to parse portable shell command '{command}': {message}")]
    ShellParse { command: String, message: String },
    #[error("failed to initialize async runtime for portable shell: {0}")]
    Runtime(String),
    #[error("failed to spawn command '{command}': {source}")]
    Spawn {
        command: String,
        #[source]
        source: std::io::Error,
    },
    #[error("command '{command}' timed out after {timeout_ms} ms")]
    Timeout { command: String, timeout_ms: u64 },
    #[error("failed waiting for command '{command}': {source}")]
    Wait {
        command: String,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone)]
pub enum CommandSpec {
    /// Execute a command script using either the built-in cross-platform portable shell
    /// (`ShellMode::Portable`, default) or an explicitly selected host shell.
    Shell { script: String, shell: ShellMode },
    /// Execute a binary directly with an explicit argument vector (zero shell involvement).
    Argv { program: String, args: Vec<String> },
}

impl CommandSpec {
    pub fn display_command(&self) -> String {
        match self {
            CommandSpec::Shell { script, .. } => script.clone(),
            CommandSpec::Argv { program, args } => {
                if args.is_empty() {
                    program.clone()
                } else {
                    format!("{program} {}", args.join(" "))
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandRequest {
    pub spec: CommandSpec,
    pub working_dir: PathBuf,
    pub env: BTreeMap<String, String>,
    pub stdin: Option<String>,
    pub timeout: Duration,
}

impl CommandRequest {
    pub fn portable_shell(
        script: impl Into<String>,
        working_dir: PathBuf,
        env: BTreeMap<String, String>,
        stdin: Option<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            spec: CommandSpec::Shell {
                script: script.into(),
                shell: ShellMode::Portable,
            },
            working_dir,
            env,
            stdin,
            timeout,
        }
    }

    pub fn shell(
        script: impl Into<String>,
        shell: ShellMode,
        working_dir: PathBuf,
        env: BTreeMap<String, String>,
        stdin: Option<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            spec: CommandSpec::Shell {
                script: script.into(),
                shell,
            },
            working_dir,
            env,
            stdin,
            timeout,
        }
    }

    pub fn argv(
        program: impl Into<String>,
        args: Vec<String>,
        working_dir: PathBuf,
        env: BTreeMap<String, String>,
        stdin: Option<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            spec: CommandSpec::Argv {
                program: program.into(),
                args,
            },
            working_dir,
            env,
            stdin,
            timeout,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

pub trait SandboxProvider: Send + Sync {
    fn execute(&self, req: &CommandRequest) -> Result<CommandOutput, SandboxError>;
}

#[derive(Debug, Default, Clone)]
pub struct LocalProcessSandbox;

impl SandboxProvider for LocalProcessSandbox {
    fn execute(&self, req: &CommandRequest) -> Result<CommandOutput, SandboxError> {
        match &req.spec {
            CommandSpec::Shell {
                script,
                shell: ShellMode::Portable,
            } => execute_portable_shell(script, req),
            CommandSpec::Shell { script, shell } => {
                let cmd = build_explicit_host_shell_command(script, *shell);
                execute_os_command(cmd, &req.spec.display_command(), req)
            }
            CommandSpec::Argv { program, args } => {
                let resolved = resolve_program_in_env_path(program, &req.working_dir, &req.env);
                let mut cmd = Command::new(resolved);
                cmd.args(args);
                execute_os_command(cmd, &req.spec.display_command(), req)
            }
        }
    }
}

/// OCI container sandbox (`docker` / `podman`) implementing `SandboxProvider` without host shells.
#[derive(Debug, Clone)]
pub struct ContainerSandbox {
    config: ContainerSandboxConfig,
}

impl ContainerSandbox {
    pub fn new(config: ContainerSandboxConfig) -> Self {
        Self { config }
    }

    pub fn runtime_binary(&self) -> &str {
        self.config
            .binary
            .as_deref()
            .unwrap_or_else(|| self.config.runtime.binary_name())
    }

    /// Builds the direct argument vector passed to `docker` / `podman`.
    pub fn build_runtime_args(&self, container_name: &str, req: &CommandRequest) -> Vec<String> {
        let mut args = vec![
            "run".to_string(),
            "--rm".to_string(),
            "--name".to_string(),
            container_name.to_string(),
        ];

        if req.stdin.is_some() {
            args.push("-i".to_string());
        }

        if !self.config.network.trim().is_empty() {
            args.push("--network".to_string());
            args.push(self.config.network.clone());
        }

        if self.config.read_only_rootfs {
            args.push("--read-only".to_string());
        }

        if let Some(user) = &self.config.user {
            if !user.trim().is_empty() {
                args.push("--user".to_string());
                args.push(user.clone());
            }
        }

        let abs_workdir = strip_extended_win_prefix(absolutize_dir(&req.working_dir));
        if self.config.mount_workspace {
            let host_mount = abs_workdir.to_string_lossy().to_string();
            args.push("-v".to_string());
            args.push(format!("{host_mount}:{}", self.config.workdir));
            args.push("-w".to_string());
            args.push(self.config.workdir.clone());
        }

        for (k, v) in &req.env {
            // Host PATH / PATHEXT / HELIUM_BIN do not apply inside an isolated container image.
            if k.eq_ignore_ascii_case("PATH")
                || k.eq_ignore_ascii_case("PATHEXT")
                || k == "HELIUM_BIN"
            {
                continue;
            }
            let mapped = if self.config.mount_workspace
                && matches!(
                    k.as_str(),
                    "HELIUM_RUN_DIR" | "HELIUM_ARTIFACTS_DIR" | "HELIUM_FEEDBACK_FILE"
                ) {
                remap_host_path_to_container(Path::new(v), &abs_workdir, &self.config.workdir)
            } else {
                v.clone()
            };
            args.push("-e".to_string());
            args.push(format!("{k}={mapped}"));
        }

        for extra in &self.config.extra_args {
            args.push(extra.clone());
        }

        args.push(self.config.image.clone());

        match &req.spec {
            CommandSpec::Argv {
                program,
                args: prog_args,
            } => {
                args.push(program.clone());
                args.extend(prog_args.iter().cloned());
            }
            CommandSpec::Shell { script, shell } => match shell {
                ShellMode::Bash => {
                    args.push("bash".to_string());
                    args.push("-c".to_string());
                    args.push(script.clone());
                }
                ShellMode::Pwsh => {
                    args.push("pwsh".to_string());
                    args.push("-NoProfile".to_string());
                    args.push("-Command".to_string());
                    args.push(script.clone());
                }
                ShellMode::Powershell => {
                    args.push("powershell".to_string());
                    args.push("-NoProfile".to_string());
                    args.push("-Command".to_string());
                    args.push(script.clone());
                }
                ShellMode::Cmd => {
                    args.push("cmd".to_string());
                    args.push("/C".to_string());
                    args.push(script.clone());
                }
                ShellMode::Portable | ShellMode::System | ShellMode::Sh => {
                    args.push("sh".to_string());
                    args.push("-c".to_string());
                    args.push(script.clone());
                }
            },
        }

        args
    }
}

impl SandboxProvider for ContainerSandbox {
    fn execute(&self, req: &CommandRequest) -> Result<CommandOutput, SandboxError> {
        let seq = CONTAINER_COUNTER.fetch_add(1, Ordering::Relaxed);
        let container_name = format!("helium-sbx-{}-{seq}", std::process::id());
        let binary = self.runtime_binary();
        let resolved = resolve_program_in_env_path(binary, &req.working_dir, &req.env);
        let args = self.build_runtime_args(&container_name, req);

        let mut cmd = Command::new(&resolved);
        cmd.args(&args);

        // Execute runtime directly without leaking step env into the host runtime process;
        // step env vars were already forwarded via `-e KEY=VAL`.
        let host_req = CommandRequest {
            spec: req.spec.clone(),
            working_dir: req.working_dir.clone(),
            env: BTreeMap::new(),
            stdin: req.stdin.clone(),
            timeout: req.timeout,
        };

        let display = format!("{binary} {}", args.join(" "));
        match execute_os_command(cmd, &display, &host_req) {
            Ok(out) => Ok(out),
            Err(SandboxError::Timeout {
                command,
                timeout_ms,
            }) => {
                // Best-effort cleanup of timed-out container so no orphan container keeps running
                let _ = Command::new(&resolved)
                    .args(["rm", "-f", &container_name])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                Err(SandboxError::Timeout {
                    command,
                    timeout_ms,
                })
            }
            Err(other) => Err(other),
        }
    }
}

fn strip_extended_win_prefix(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path
    }
}

fn remap_host_path_to_container(
    host_path: &Path,
    host_workdir: &Path,
    container_workdir: &str,
) -> String {
    let abs = strip_extended_win_prefix(absolutize_dir(host_path));
    if let Ok(rel) = abs.strip_prefix(host_workdir) {
        let rel_posix = rel.to_string_lossy().replace('\\', "/");
        let base = container_workdir.trim_end_matches('/');
        if rel_posix.is_empty() {
            base.to_string()
        } else {
            format!("{base}/{rel_posix}")
        }
    } else {
        host_path.to_string_lossy().to_string()
    }
}

fn execute_portable_shell(
    script: &str,
    req: &CommandRequest,
) -> Result<CommandOutput, SandboxError> {
    if tokio::runtime::Handle::try_current().is_ok() {
        let script_owned = script.to_string();
        let req_owned = req.clone();
        return thread::spawn(move || execute_portable_shell_inner(&script_owned, &req_owned))
            .join()
            .map_err(|_| {
                SandboxError::Runtime("portable shell worker thread panicked".to_string())
            })?;
    }
    execute_portable_shell_inner(script, req)
}

fn execute_portable_shell_inner(
    script: &str,
    req: &CommandRequest,
) -> Result<CommandOutput, SandboxError> {
    let start = Instant::now();
    let list = deno_task_shell::parser::parse(script).map_err(|err| SandboxError::ShellParse {
        command: script.to_string(),
        message: err.to_string(),
    })?;

    let abs_cwd = absolutize_dir(&req.working_dir);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| SandboxError::Runtime(e.to_string()))?;

    let env_overrides = req.env.clone();
    let stdin_payload = req.stdin.clone();
    let timeout = req.timeout;
    let display_cmd = script.to_string();

    let local = tokio::task::LocalSet::new();
    let (exit_code, stdout, stderr) = local.block_on(&rt, async move {
        let kill_signal = KillSignal::default();

        // Start from inherited OS env, then overlay Helium/step env with case-insensitive
        // Windows normalization handled by ShellState::apply_env_var.
        let base_env: HashMap<OsString, OsString> = std::env::vars_os().collect();
        let mut state = ShellState::new(base_env, abs_cwd, HashMap::new(), kill_signal.clone());
        for (k, v) in &env_overrides {
            state.apply_env_var(k.as_ref(), v.as_ref());
        }

        let (stdin_reader, mut stdin_writer) = deno_task_shell::pipe();
        let (stdout_reader, stdout_writer) = deno_task_shell::pipe();
        let (stderr_reader, stderr_writer) = deno_task_shell::pipe();

        let stdin_task = tokio::task::spawn_blocking(move || {
            if let Some(payload) = stdin_payload {
                let _ = stdin_writer.write_all(payload.as_bytes());
            }
            drop(stdin_writer);
        });

        let stdout_task = stdout_reader.pipe_to_string_handle();
        let stderr_task = stderr_reader.pipe_to_string_handle();

        let exit_res = {
            let mut exec_fut = std::pin::pin!(deno_task_shell::execute_with_pipes(
                list,
                state,
                stdin_reader,
                stdout_writer,
                stderr_writer,
            ));

            tokio::select! {
                code = &mut exec_fut => Ok(code),
                _ = tokio::time::sleep(timeout) => {
                    kill_signal.send(SignalKind::SIGKILL);
                    let _ = tokio::time::timeout(Duration::from_secs(2), &mut exec_fut).await;
                    Err(SandboxError::Timeout {
                        command: display_cmd,
                        timeout_ms: timeout.as_millis() as u64,
                    })
                }
            }
        };

        let _ = stdin_task.await;
        let exit_code = exit_res?;
        let stdout = stdout_task.await.unwrap_or_default();
        let stderr = stderr_task.await.unwrap_or_default();
        Ok::<_, SandboxError>((exit_code, stdout, stderr))
    })?;

    Ok(CommandOutput {
        exit_code,
        stdout,
        stderr,
        duration_ms: start.elapsed().as_millis() as u64,
    })
}

fn execute_os_command(
    mut cmd: Command,
    display_command: &str,
    req: &CommandRequest,
) -> Result<CommandOutput, SandboxError> {
    let start = Instant::now();
    cmd.current_dir(&req.working_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if req.stdin.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    for (k, v) in &req.env {
        cmd.env(k, v);
    }

    let mut child = cmd.spawn().map_err(|source| SandboxError::Spawn {
        command: display_command.to_string(),
        source,
    })?;

    let stdin_handle = if let Some(payload) = req.stdin.clone() {
        let mut stdin_pipe = child.stdin.take();
        Some(thread::spawn(move || {
            if let Some(ref mut pipe) = stdin_pipe {
                let _ = pipe.write_all(payload.as_bytes());
                let _ = pipe.flush();
            }
        }))
    } else {
        None
    };

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });

    let stderr_handle = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        String::from_utf8_lossy(&buf).to_string()
    });

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= req.timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(h) = stdin_handle {
                        let _ = h.join();
                    }
                    let _ = stdout_handle.join();
                    let _ = stderr_handle.join();
                    return Err(SandboxError::Timeout {
                        command: display_command.to_string(),
                        timeout_ms: req.timeout.as_millis() as u64,
                    });
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(source) => {
                return Err(SandboxError::Wait {
                    command: display_command.to_string(),
                    source,
                });
            }
        }
    };

    if let Some(h) = stdin_handle {
        let _ = h.join();
    }
    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    let exit_code = status.code().unwrap_or(-1);

    Ok(CommandOutput {
        exit_code,
        stdout,
        stderr,
        duration_ms: start.elapsed().as_millis() as u64,
    })
}

fn absolutize_dir(dir: &Path) -> PathBuf {
    if dir.is_absolute() {
        dir.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        let joined = cwd.join(dir);
        std::fs::canonicalize(&joined).unwrap_or(joined)
    } else {
        dir.to_path_buf()
    }
}

/// Resolves a bare program name against `env["PATH"]` (falling back to the host `PATH`)
/// so direct `argv` execution honors injected directories such as `HELIUM_BIN`'s folder
/// consistently across Windows, Linux, and macOS.
pub(crate) fn resolve_program_in_env_path(
    program: &str,
    working_dir: &Path,
    env: &BTreeMap<String, String>,
) -> PathBuf {
    let p = Path::new(program);
    if p.is_absolute() || program.contains('/') || program.contains('\\') {
        if p.is_absolute() {
            return p.to_path_buf();
        }
        let rel = working_dir.join(p);
        if rel.exists() {
            return rel;
        }
        return p.to_path_buf();
    }

    let path_var = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| OsString::from(v))
        .or_else(|| std::env::var_os("PATH"));

    let Some(path_os) = path_var else {
        return PathBuf::from(program);
    };

    #[cfg(windows)]
    let exts: Vec<String> = {
        let pathext = env
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATHEXT"))
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var("PATHEXT").ok())
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
        pathext
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
            .collect()
    };

    for dir in std::env::split_paths(&path_os) {
        let direct = dir.join(program);
        if direct.is_file() {
            return direct;
        }
        #[cfg(windows)]
        {
            let lower = program.to_ascii_lowercase();
            if !exts.iter().any(|ext| lower.ends_with(ext)) {
                for ext in &exts {
                    let candidate = dir.join(format!("{program}{ext}"));
                    if candidate.is_file() {
                        return candidate;
                    }
                }
            }
        }
    }

    PathBuf::from(program)
}

fn build_explicit_host_shell_command(command: &str, shell: ShellMode) -> Command {
    match shell {
        ShellMode::Portable => unreachable!("portable shell is handled by deno_task_shell"),
        ShellMode::System => {
            #[cfg(target_os = "windows")]
            {
                build_cmd_command(command)
            }
            #[cfg(not(target_os = "windows"))]
            {
                let mut cmd = Command::new("sh");
                cmd.args(["-c", command]);
                cmd
            }
        }
        ShellMode::Sh => {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", command]);
            cmd
        }
        ShellMode::Bash => {
            let mut cmd = Command::new("bash");
            cmd.args(["-c", command]);
            cmd
        }
        ShellMode::Pwsh => {
            let mut cmd = Command::new("pwsh");
            cmd.args(["-NoProfile", "-Command", command]);
            cmd
        }
        ShellMode::Powershell => {
            let mut cmd = Command::new("powershell");
            cmd.args(["-NoProfile", "-Command", command]);
            cmd
        }
        ShellMode::Cmd => build_cmd_command(command),
    }
}

#[cfg(target_os = "windows")]
fn build_cmd_command(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new("cmd");
    cmd.arg("/C").raw_arg(command);
    cmd
}

#[cfg(not(target_os = "windows"))]
fn build_cmd_command(command: &str) -> Command {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", command]);
    cmd
}

#[cfg(test)]
mod tests {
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
        assert!(args
            .contains(&"HELIUM_ARTIFACTS_DIR=/workspace/.helium/runs/r1/artifacts/s1".to_string()));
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
}
