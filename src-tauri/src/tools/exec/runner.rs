use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::tools::context::ToolContext;
use crate::tools::session::{ExecSession, SessionStore};
use crate::tools::workspace::WorkspaceError;

use super::output::enrich_exec_result;
use super::platform::{command_for_program, platform_command_path};
use super::request::CommandRunOptions;
use super::resolver::parse_and_resolve;

/// How long a timed-out / background session stays readable before map eviction.
const SESSION_EVICT_AFTER_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) async fn run_command(
    ctx: &ToolContext,
    cmd: &str,
    cwd: &Path,
    options: &CommandRunOptions,
) -> Result<Value, WorkspaceError> {
    let start = Instant::now();
    let session = spawn_session(
        ctx,
        cmd,
        cwd,
        options.tty,
        options.native_shell,
        &options.env_vars,
    )
    .await?;
    let deadline = start + options.limit;

    write_initial_stdin(&session, cmd, options).await?;

    if options.yield_time.is_zero() {
        return Ok(background_snapshot(
            ctx,
            session,
            start,
            deadline,
            cmd,
            cwd,
            options.max_output,
        ));
    }

    wait_for_command(ctx, session, start, deadline, cmd, cwd, options).await
}

async fn spawn_session(
    ctx: &ToolContext,
    cmd: &str,
    cwd: &Path,
    tty: bool,
    native_shell: bool,
    env_vars: &[(String, String)],
) -> Result<Arc<ExecSession>, WorkspaceError> {
    let search_path = ctx.executable_path_env();
    let native = native_shell;
    let mut command = if native {
        super::platform::native_shell_command(cmd, tty)
    } else {
        let (program, args) = parse_and_resolve(
            cmd,
            cwd,
            ctx.workspace.root(),
            &ctx.policy,
            search_path.as_deref(),
        )?;
        command_for_program(&program, &args)
    };
    if !native {
        if let Some(path) = search_path.as_ref() {
            command.env("PATH", path);
        }
    }
    for (key, value) in env_vars {
        command.env(key, value);
    }
    command.current_dir(platform_command_path(cwd));
    #[cfg(unix)]
    let (pty_reader, pty_writer) = if tty {
        let pty =
            super::platform::create_pty_stdio().map_err(|error| WorkspaceError::ToolDetails {
                code: "PTY_CREATE_FAILED",
                message: format!("Failed to create terminal: {error}"),
                category: "runtime",
                retryable: true,
                details: json!({ "suggestion": "检查系统 PTY 资源与当前用户终端权限后重试" }),
            })?;
        command
            .stdin(pty.stdin)
            .stdout(pty.stdout)
            .stderr(pty.stderr);
        super::platform::attach_controlling_terminal(&mut command);
        (Some(pty.reader), Some(pty.writer))
    } else {
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        (None, None)
    };
    #[cfg(not(unix))]
    {
        command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
    }

    #[cfg(windows)]
    command
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONLEGACYWINDOWSSTDIO", "0");

    let (child, grant) = crate::tools::risk_grant::spawn_authorized(
        crate::tools::policy::is_high_risk_command(cmd),
        || {
            command.spawn().map_err(|e| WorkspaceError::ToolDetails {
                code: "COMMAND_SPAWN_FAILED",
                message: format!("Failed to start command: {e}"),
                category: "runtime",
                retryable: true,
                details: json!({
                    "termination_reason": "spawn_failed",
                    "recoverable": true,
                    "suggestion": "检查命令路径、权限和运行时环境后重试"
                }),
            })
        },
    )?;
    let session = {
        #[cfg(unix)]
        let session = match (pty_reader, pty_writer) {
            (Some(reader), Some(writer)) => ExecSession::new_with_pty(child, reader, writer),
            _ => ExecSession::new_with_mode(child, tty),
        };
        #[cfg(not(unix))]
        let session = ExecSession::new_with_mode(child, tty);
        ctx.sessions
            .insert(session.with_high_risk_grant(grant.clone()))
    };
    session.spawn_readers().await;
    if let Some((deadline, mut cancel)) = grant {
        let guarded = session.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = guarded.wait_until_exited() => return,
                _ = cancel.changed() => {},
                _ = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {},
            }
            if !guarded.has_exited() {
                guarded.mark_termination_reason("authorization_ended");
                guarded.kill_and_wait().await;
            }
        });
    }
    Ok(session)
}

async fn write_initial_stdin(
    session: &Arc<ExecSession>,
    cmd: &str,
    options: &CommandRunOptions,
) -> Result<(), WorkspaceError> {
    if options.tty && !options.native_shell || !options.tty && options.stdin_text.is_empty() {
        return Ok(());
    }
    session.ensure_input_authorized()?;
    let input = if options.tty && options.native_shell {
        format!("{cmd}\n")
    } else {
        options.stdin_text.clone()
    };
    session.write_input(input.as_bytes()).await?;
    if !options.tty {
        session.close_input().await;
    }
    Ok(())
}

async fn wait_for_command(
    ctx: &ToolContext,
    session: Arc<ExecSession>,
    start: Instant,
    deadline: Instant,
    cmd: &str,
    cwd: &Path,
    options: &CommandRunOptions,
) -> Result<Value, WorkspaceError> {
    session.refresh_status().await;
    if session.has_exited() {
        return finalize_exited_command(ctx, &session, start, cmd, cwd, options.max_output).await;
    }
    if options.tty {
        return Ok(background_snapshot(
            ctx,
            session,
            start,
            deadline,
            cmd,
            cwd,
            options.max_output,
        ));
    }

    let yield_deadline = start + options.yield_time;
    let wait_until = deadline.min(yield_deadline);
    let remaining = wait_until.saturating_duration_since(Instant::now());

    tokio::select! {
        _ = session.wait_until_exited() => {
            finalize_exited_command(ctx, &session, start, cmd, cwd, options.max_output).await
        }
        _ = tokio::time::sleep(remaining) => {
            session.refresh_status().await;
            if session.has_exited() {
                return finalize_exited_command(ctx, &session, start, cmd, cwd, options.max_output).await;
            }
            if deadline <= yield_deadline || Instant::now() >= deadline {
                timeout_result(ctx, session, options.max_output).await
            } else {
                Ok(background_snapshot(
                    ctx,
                    session,
                    start,
                    deadline,
                    cmd,
                    cwd,
                    options.max_output,
                ))
            }
        }
    }
}

async fn finalize_exited_command(
    ctx: &ToolContext,
    session: &ExecSession,
    start: Instant,
    cmd: &str,
    cwd: &Path,
    max_output: usize,
) -> Result<Value, WorkspaceError> {
    session.wait_for_readers().await;
    let snapshot = session.snapshot(max_output);
    ctx.sessions.remove(&session.session_id);
    Ok(merge_exec_result(snapshot, start, cmd, cwd, false))
}

async fn timeout_result(
    ctx: &ToolContext,
    session: Arc<ExecSession>,
    max_output: usize,
) -> Result<Value, WorkspaceError> {
    session.mark_termination_reason("timeout");
    session.kill_and_wait().await;
    session.refresh_status().await;
    session.wait_for_readers().await;
    let snapshot = session.snapshot(max_output);
    schedule_session_eviction(ctx.sessions.clone(), session.session_id.clone());
    Err(WorkspaceError::ToolDetails {
        code: "TIMEOUT",
        message: "Command timed out.".into(),
        category: "runtime",
        retryable: true,
        details: json!({
            "termination_reason": "timeout",
            "recoverable": true,
            "suggestion": "读取 output_refs，调整 timeout_ms 后重试",
            "session": snapshot
        }),
    })
}

fn background_snapshot(
    ctx: &ToolContext,
    session: Arc<ExecSession>,
    start: Instant,
    deadline: Instant,
    cmd: &str,
    cwd: &Path,
    max_output: usize,
) -> Value {
    let snapshot = session.snapshot(max_output);
    if !session.has_exited() {
        drop(spawn_timeout_monitor(
            ctx.sessions.clone(),
            session,
            deadline,
        ));
    }
    merge_exec_result(snapshot, start, cmd, cwd, true)
}

fn spawn_timeout_monitor(
    sessions: Arc<SessionStore>,
    session: Arc<ExecSession>,
    deadline: Instant,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let remaining = deadline.saturating_duration_since(Instant::now());
        tokio::select! {
            // Wake and terminate immediately when the command exits before its deadline.
            _ = session.wait_until_exited() => return,
            _ = tokio::time::sleep(remaining) => {}
        }
        session.refresh_status().await;
        if !session.has_exited() {
            session.mark_termination_reason("timeout");
            session.kill_and_wait().await;
            session.refresh_status().await;
            session.wait_for_readers().await;
        }
        schedule_session_eviction(sessions, session.session_id.clone());
    })
}

fn schedule_session_eviction(sessions: Arc<SessionStore>, session_id: String) {
    tokio::spawn(async move {
        tokio::time::sleep(SESSION_EVICT_AFTER_TIMEOUT).await;
        sessions.remove(&session_id);
    });
}

fn merge_exec_result(
    mut snapshot: Value,
    start: Instant,
    command: &str,
    cwd: &Path,
    keep_session: bool,
) -> Value {
    if let Some(obj) = snapshot.as_object_mut() {
        let duration_ms = start.elapsed().as_millis();
        obj.insert("command".into(), json!(command));
        obj.insert("resolved_cwd".into(), json!(cwd.display().to_string()));
        obj.insert("duration_ms".into(), json!(duration_ms));
        obj.insert("elapsed_ms".into(), json!(duration_ms));
        obj.insert("transport_ok".into(), Value::Bool(true));
        let command_ok = match obj
            .get("termination_reason")
            .and_then(Value::as_str)
            .unwrap_or("running")
        {
            "exited" => obj
                .get("exit_code")
                .and_then(Value::as_i64)
                .map(|exit_code| exit_code == 0)
                .or(Some(false)),
            "running" => None,
            _ => Some(false),
        };
        obj.insert(
            "command_ok".into(),
            command_ok.map(Value::Bool).unwrap_or(Value::Null),
        );
        obj.insert("execution_mode".into(), json!("direct"));
        obj.insert(
            "warnings".into(),
            json!(if keep_session {
                vec!["session retained for read_output/write_stdin/kill_session"]
            } else {
                vec!["direct execution without shell"]
            }),
        );
    }
    enrich_exec_result(command, &mut snapshot);
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn wait_for_command_wakes_via_notify_without_long_delay() {
        let workspace = tempdir().expect("workspace");
        let harness = tempdir().expect("harness");
        let ctx =
            ToolContext::for_test(workspace.path().to_path_buf(), harness.path().to_path_buf())
                .expect("context");
        #[cfg(windows)]
        let cmd = r#"cmd.exe /d /c "echo notify-ok""#;
        #[cfg(not(windows))]
        let cmd = r#"sh -c "printf notify-ok""#;

        let options = CommandRunOptions {
            limit: Duration::from_secs(10),
            yield_time: Duration::from_secs(10),
            max_output: 4096,
            tty: false,
            native_shell: false,
            stdin_text: String::new(),
            env_vars: Vec::new(),
        };
        let started = Instant::now();
        let result = run_command(&ctx, cmd, workspace.path(), &options)
            .await
            .expect("command should finish");
        let elapsed = started.elapsed();

        assert_eq!(result["command_ok"], true);
        assert_eq!(result["exit_code"], 0);
        assert!(result["stdout"]
            .as_str()
            .unwrap_or_default()
            .contains("notify-ok"));
        assert!(
            elapsed < Duration::from_secs(2),
            "wait_for_command should wake via exit_notify instead of waiting for yield/deadline: {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn timeout_monitor_cancels_immediately_when_command_exits_early() {
        let workspace = tempdir().expect("workspace");
        let harness = tempdir().expect("harness");
        let ctx =
            ToolContext::for_test(workspace.path().to_path_buf(), harness.path().to_path_buf())
                .expect("context");
        #[cfg(windows)]
        let cmd = r#"cmd.exe /d /c "exit 0""#;
        #[cfg(not(windows))]
        let cmd = r#"sh -c "exit 0""#;

        let session = spawn_session(&ctx, cmd, workspace.path(), false, false, &[])
            .await
            .expect("spawn session");
        let monitor = spawn_timeout_monitor(
            ctx.sessions.clone(),
            Arc::clone(&session),
            Instant::now() + Duration::from_secs(60),
        );
        let finished = tokio::time::timeout(Duration::from_secs(2), monitor).await;
        assert!(
            finished.is_ok(),
            "timeout monitor must cancel promptly once the process exits early"
        );
        assert!(session.has_exited());
        ctx.sessions.remove(&session.session_id);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn native_pty_shell_preserves_environment_across_commands() {
        let workspace = tempdir().expect("workspace");
        let harness = tempdir().expect("harness");
        let mut ctx =
            ToolContext::for_test(workspace.path().to_path_buf(), harness.path().to_path_buf())
                .expect("context");
        ctx.policy.native_terminal = true;
        ctx.policy.permission_mode = crate::tools::policy::PermissionMode::from("dangerous");
        let options = CommandRunOptions {
            limit: Duration::from_secs(20),
            yield_time: Duration::from_millis(150),
            max_output: 4096,
            tty: true,
            native_shell: true,
            stdin_text: String::new(),
            env_vars: Vec::new(),
        };
        let first = run_command(
            &ctx,
            "export CODING_MCP_PTY_TEST=alive",
            workspace.path(),
            &options,
        )
        .await
        .expect("start PTY shell");
        let session_id = first["session_id"]
            .as_str()
            .expect("session id")
            .to_string();
        let session = ctx.sessions.get(&session_id).expect("PTY session retained");
        session
            .write_input(b"printf '%s\\n' \"$CODING_MCP_PTY_TEST\"\n")
            .await
            .expect("send follow-up command");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let snapshot = session.snapshot(4096);
        assert!(snapshot["interactive"].as_bool().unwrap_or(false));
        assert!(
            snapshot["stdout"]
                .as_str()
                .unwrap_or_default()
                .contains("alive"),
            "{snapshot}"
        );
        session.kill_and_wait().await;
        ctx.sessions.remove(&session_id);
    }
}
