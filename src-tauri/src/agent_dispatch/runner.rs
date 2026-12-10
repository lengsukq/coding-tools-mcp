use super::*;
use std::{
    io::{IsTerminal, Write},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const OUTPUT_LIMIT: usize = 32 * 1024;

const USAGE: &str = "agent config-path | preset <codex|claude|gemini> <absolute-binary> | status | run <run-id> | reject <run-id> | recover <run-id> | summary <run-id> <reviewed-text>\nRun status/approval commands from the registered workspace root.";

pub(super) async fn cli(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args == ["--help"] {
        println!("{USAGE}");
        return Ok(());
    }
    let root = Harness::default_root().map_err(|e| e.to_string())?;
    if args == ["config-path"] {
        println!("{}", root.join("agent-dispatch/templates.json").display());
        return Ok(());
    }
    if let [action, name, program] = args {
        if action == "preset" {
            let template = preset(name, PathBuf::from(program)).ok_or("Unknown preset")?;
            template.validate()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&template).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
    }
    let workspace = std::env::current_dir()
        .and_then(|path| path.canonicalize())
        .map_err(|e| e.to_string())?;
    let harness = Harness::for_canonical_workspace(workspace.clone(), root);
    let queue = Queue::new(&harness);
    match args {
        [action] if action == "status" => {
            println!(
                "{}",
                queue.current()?.map_or(Value::Null, |job| job.public())
            );
            Ok(())
        }
        [action, id] if action == "run" => run(&queue, &harness, &workspace, id).await,
        [action, id] if action == "reject" => {
            let _guard = queue.lock()?;
            let mut job = queue.get(id)?;
            if job.state() != Status::Pending {
                return Err("Only a pending task can be rejected".into());
            }
            job.status = Status::Cancelled;
            job.objective.clear();
            queue.save(&job)?;
            audit(&harness, &job, "agent_dispatch_rejected");
            Ok(())
        }
        [action, id] if action == "recover" => {
            let mut job = queue.get(id)?;
            if job.state() != Status::Running {
                return Err("Only an interrupted run can be recovered".into());
            }
            if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
                return Err("Recovery requires a local terminal".into());
            }
            eprint!("Confirm the previous CLI and its processes have exited. Type the full run ID to mark the record failed: ");
            io::stderr().flush().map_err(|e| e.to_string())?;
            let mut reply = String::new();
            io::stdin()
                .read_line(&mut reply)
                .map_err(|e| e.to_string())?;
            if reply.trim() != id {
                return Err("Not approved".into());
            }
            let _lease = workspace_lease(&harness, true)?;
            let _lock = queue.lock()?;
            job = queue.get(id)?;
            if job.state() != Status::Running {
                return Err("The run is no longer active".into());
            }
            job.status = Status::Failed;
            job.objective.clear();
            queue.save(&job)?;
            audit(&harness, &job, "agent_dispatch_recovered");
            Ok(())
        }
        [action, id, summary] if action == "summary" => {
            if !io::stdin().is_terminal() {
                return Err("Publishing a summary requires a local terminal".into());
            }
            validate_objective(summary)?;
            if summary.len() > 4096 {
                return Err("A reviewed summary must be at most 4 KiB".into());
            }
            let _guard = queue.lock()?;
            let mut job = queue.get(id)?;
            if matches!(
                job.state(),
                Status::Pending | Status::Running | Status::Expired
            ) {
                return Err("The run must finish before publishing a summary".into());
            }
            job.summary = Some(summary.clone());
            queue.save(&job)
        }
        _ => Err(USAGE.into()),
    }
}

fn review_cli(job: &Job, workspace: &Path, template: &Template) -> Result<(), String> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err("Run must be approved interactively in the host terminal".into());
    }
    // Debug formatting escapes terminal controls in filesystem paths and provider text.
    eprintln!(
        "Workspace: {workspace:?}\nCLI: {:?} {:?}\nTask: {:?}",
        template.program, template.args, job.objective
    );
    eprint!("This CLI receives the task and can access its configured provider and tools. Type the full run ID to approve: ");
    io::stderr().flush().map_err(|e| e.to_string())?;
    let mut reply = String::new();
    io::stdin()
        .read_line(&mut reply)
        .map_err(|e| e.to_string())?;
    if reply.trim() != job.id {
        return Err("Not approved".into());
    }
    Ok(())
}

async fn run(queue: &Queue, harness: &Harness, workspace: &Path, id: &str) -> Result<(), String> {
    let mut job = queue.get(id)?;
    if job.state() != Status::Pending {
        return Err("The task is no longer pending".into());
    }
    let config = Config::load(&queue.root)?;
    let template = config.template(workspace, &job.executor)?.clone();
    let mut template = template;
    template.program = template
        .program
        .canonicalize()
        .map_err(|e| format!("CLI is unavailable: {e}"))?;
    if template.program.starts_with(workspace) || !template.program.is_file() {
        return Err("Install the executable outside the project before enabling it".into());
    }
    review_cli(&job, workspace, &template)?;
    let _lease = workspace_lease(harness, true)?;
    {
        let _guard = queue.lock()?;
        job = queue.get(id)?;
        if job.state() != Status::Pending {
            return Err("The task is no longer pending".into());
        }
        let latest = Config::load(&queue.root)?;
        let current = latest.template(workspace, &job.executor)?;
        if current.program.canonicalize().ok().as_ref() != Some(&template.program)
            || current.args != template.args
            || current.timeout_seconds != template.timeout_seconds
        {
            return Err("Template changed while approval was pending; review it again".into());
        }
        refresh_workspace_authorization(
            &crate::mcp::gateway::WorkspaceRegistry::default(),
            &job,
            workspace,
        )?;
        let mode = crate::planning::PlanningService::new(workspace)
            .state()
            .map_err(|e| e.to_string())?
            .mode;
        if mode != crate::planning::PlanningMode::Direct
            || harness.current_task().map_err(|e| e.to_string())?.is_some()
        {
            return Err("Finish any active Harness task and use Direct mode before approving external execution".into());
        }
        job.status = Status::Running;
        queue.save(&job)?;
    }
    audit(harness, &job, "agent_dispatch_started");
    let result = execute(workspace, &template, &job.objective).await;
    let _guard = queue.lock()?;
    job.objective.clear();
    match result {
        Ok((status, code, stdout, stderr)) => {
            job.status = status;
            job.exit_code = code;
            queue.save(&job)?;
            audit(harness, &job, "agent_dispatch_finished");
            // Never send raw agent text to MCP or render its terminal escapes.
            println!("status={status:?} exit={code:?}\nstdout={stdout:?}\nstderr={stderr:?}");
            if status == Status::Completed {
                Ok(())
            } else {
                Err(format!("Agent exited with {status:?}"))
            }
        }
        Err(e) => {
            job.status = Status::Failed;
            queue.save(&job)?;
            audit(harness, &job, "agent_dispatch_finished");
            Err(e.to_string())
        }
    }
}

async fn drain(mut reader: impl AsyncRead + Unpin) -> io::Result<String> {
    let mut log = Vec::new();
    let mut truncated = false;
    let mut buf = [0; 4096];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let take = n.min(OUTPUT_LIMIT - log.len());
        log.extend_from_slice(&buf[..take]);
        truncated |= take < n;
    }
    let mut result = String::from_utf8_lossy(&log).into_owned();
    if truncated {
        result.push_str("\n[output truncated]");
    }
    Ok(result)
}

async fn execute(
    workspace: &Path,
    template: &Template,
    objective: &str,
) -> io::Result<(Status, Option<i32>, String, String)> {
    let (args, input) = template.input(objective);
    let mut command = Command::new(&template.program);
    command
        .args(args)
        .current_dir(workspace)
        .env_clear()
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .process_group(0);
    for name in [
        "HOME",
        "USER",
        "LOGNAME",
        "LANG",
        "LC_ALL",
        "PATH",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let mut terminated = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut child = command.spawn()?;
    let group = child
        .id()
        .ok_or_else(|| io::Error::other("Child process ID unavailable"))? as i32;
    let stdout = tokio::spawn(drain(child.stdout.take().expect("piped stdout")));
    let stderr = tokio::spawn(drain(child.stderr.take().expect("piped stderr")));
    let child_input = child.stdin.take();
    let writer = tokio::spawn(async move {
        if let Some((mut stdin, input)) = child_input.zip(input) {
            stdin.write_all(input.as_bytes()).await?;
        }
        Ok::<_, io::Error>(())
    });
    let timeout = Duration::from_secs(template.timeout_seconds);
    let result = tokio::select! {
        status = child.wait() => status.map(|status| {
            (if status.success() { Status::Completed } else { Status::Failed }, status.code())
        }),
        _ = tokio::time::sleep(timeout) => Ok((Status::TimedOut, None)),
        signal = tokio::signal::ctrl_c() => signal.map(|_| (Status::Cancelled, None)),
        _ = terminated.recv() => Ok((Status::Cancelled, None)),
    };
    // SAFETY: the private process group was created for this child's execution.
    unsafe {
        libc::kill(-group, libc::SIGKILL);
    }
    let _ = child.wait().await;
    let (input_result, stdout, stderr) =
        tokio::try_join!(join_pipe(writer), join_pipe(stdout), join_pipe(stderr))?;
    let (status, code) = result?;
    // Some CLIs short-circuit before reading stdin on their own error path.
    if status == Status::Completed {
        input_result?;
    }
    Ok((status, code, stdout?, stderr?))
}

async fn join_pipe<T>(mut task: tokio::task::JoinHandle<T>) -> io::Result<T> {
    match tokio::time::timeout(Duration::from_secs(2), &mut task).await {
        Ok(result) => result.map_err(io::Error::other),
        Err(_) => {
            task.abort();
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "CLI pipe did not close after process shutdown",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn literal_stdin_reaches_fixture_and_keeps_output_local() {
        let ws = tempfile::tempdir().unwrap();
        let template = Template {
            program: "/bin/cat".into(),
            args: vec![],
            timeout_seconds: 3,
        };
        let (status, code, stdout, _) = execute(ws.path(), &template, "-x; $(ignored)")
            .await
            .unwrap();
        assert_eq!((status, code), (Status::Completed, Some(0)));
        assert!(stdout.ends_with("-x; $(ignored)"));
    }

    #[tokio::test]
    async fn timeout_stops_child() {
        let ws = tempfile::tempdir().unwrap();
        let template = Template {
            program: "/bin/sleep".into(),
            args: vec!["10".into()],
            timeout_seconds: 1,
        };
        let result = execute(ws.path(), &template, "fixture").await.unwrap();
        assert_eq!(result.0, Status::TimedOut);
    }
}
