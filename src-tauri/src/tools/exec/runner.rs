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
    let session = spawn_session(ctx, cmd, cwd, options.tty, &options.env_vars).await?;
    let deadline = start + options.limit;

    write_initial_stdin(&session, options).await?;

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
    env_vars: &[(String, String)],
) -> Result<Arc<ExecSession>, WorkspaceError> {
    let write_lease = crate::agent_dispatch::mcp_write_lease(&ctx.harness)?;
    let search_path = ctx.executable_path_env();
    let (program, args) = parse_and_resolve(
        cmd,
        cwd,
        ctx.workspace.root(),
        &ctx.policy,
        search_path.as_deref(),
    )?;
    let mut command = command_for_program(&program, &args);
    if let Some(path) = search_path.as_ref() {
        command.env("PATH", path);
    }
    for (key, value) in env_vars {
        command.env(key, value);
    }
    command
        .current_dir(platform_command_path(cwd))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());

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
    let session = ctx
        .sessions
        .insert(ExecSession::new_with_mode(child, tty).with_high_risk_grant(grant.clone()));
    session.spawn_readers(write_lease).await;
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
    options: &CommandRunOptions,
) -> Result<(), WorkspaceError> {
    if options.tty || options.stdin_text.is_empty() {
        return Ok(());
    }
    let mut stdin_guard = session.stdin.lock().await;
    session.ensure_input_authorized()?;
    if let Some(stdin) = stdin_guard.as_mut() {
        use tokio::io::AsyncWriteExt;
        stdin
            .write_all(options.stdin_text.as_bytes())
            .await
            .map_err(|_| WorkspaceError::Tool {
                code: "SESSION_CLOSED",
                message: "Failed to write stdin.".into(),
                category: "runtime",
                retryable: false,
            })?;
        let _ = stdin.shutdown().await;
    }
    *stdin_guard = None;
    session.mark_stdin_closed();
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

    #[cfg(unix)]
    #[tokio::test]
    async fn background_session_retains_workspace_lease_until_process_exits() {
        let workspace = tempdir().unwrap();
        let storage = tempdir().unwrap();
        let context =
            ToolContext::for_test(workspace.path().into(), storage.path().into()).unwrap();
        let session = spawn_session(&context, "cat", workspace.path(), true, &[])
            .await
            .unwrap();
        assert!(crate::agent_dispatch::workspace_lease(&context.harness, true).is_err());

        // Without initial input cat remains alive; stop it through the real session path.
        session.kill_and_wait().await;
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if crate::agent_dispatch::workspace_lease(&context.harness, true).is_ok() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("child lifetime lease released");
    }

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

        let session = spawn_session(&ctx, cmd, workspace.path(), false, &[])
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
}
