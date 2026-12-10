//! Workspace-scoped handoff to locally approved coding CLIs.
//! The MCP process never starts a child or interprets the task as a command.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    harness::{Harness, OperationRecordInput},
    tools::{
        workspace::{tool_ok, WorkspaceError, WorkspaceResult},
        ToolContext,
    },
    util::fs::{atomic_write_bytes, lock_file},
};

#[cfg(unix)]
mod runner;

const MAX_TASK: usize = 16 * 1024;
const MAX_FILE: u64 = 256 * 1024;
const PENDING_SECONDS: u64 = 3600;
const MAX_RECENT_RUNS: usize = 24;
const PLACEHOLDER: &str = "{task}";

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Template {
    program: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default = "default_timeout")]
    timeout_seconds: u64,
}

fn default_timeout() -> u64 {
    600
}

impl Template {
    fn validate(&self) -> Result<(), String> {
        let markers = self
            .args
            .iter()
            .filter(|arg| arg.as_str() == PLACEHOLDER)
            .count();
        if !self.program.is_absolute()
            || self.args.len() > 32
            || markers > 1
            || self.args.iter().any(|arg| {
                arg.len() > 4096
                    || arg.contains('\0')
                    || (arg.contains(PLACEHOLDER) && arg != PLACEHOLDER)
            })
            || !(1..=1800).contains(&self.timeout_seconds)
        {
            return Err("Use an absolute executable, at most one standalone {task}, and a 1–1800 second timeout".into());
        }
        Ok(())
    }

    fn input(&self, objective: &str) -> (Vec<String>, Option<String>) {
        // A fixed prefix prevents a task starting with '-' from becoming a CLI option.
        let prompt = format!("Work only on the approved development task. Do not commit, push, or publish.\n\nTask:\n{objective}");
        let mut stdin = Some(prompt.clone());
        let args = self
            .args
            .iter()
            .map(|arg| {
                if arg == PLACEHOLDER {
                    stdin = None;
                    prompt.clone()
                } else {
                    arg.clone()
                }
            })
            .collect();
        (args, stdin)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default)]
    workspaces: BTreeMap<PathBuf, Vec<String>>,
    #[serde(default)]
    templates: BTreeMap<String, Template>,
}

fn preset(name: &str, program: PathBuf) -> Option<Template> {
    let args = match name {
        "codex" => vec![
            "--ask-for-approval",
            "never",
            "exec",
            "--sandbox",
            "workspace-write",
            "--json",
            "-",
        ],
        "claude" => vec![
            "-p",
            "--permission-mode",
            "plan",
            "--output-format",
            "stream-json",
            "--verbose",
            PLACEHOLDER,
        ],
        "gemini" => vec![
            "--approval-mode",
            "plan",
            "--output-format",
            "stream-json",
            "-p",
            PLACEHOLDER,
        ],
        _ => return None,
    };
    Some(Template {
        program,
        args: args.into_iter().map(str::to_owned).collect(),
        timeout_seconds: default_timeout(),
    })
}

impl Config {
    fn load(root: &Path) -> Result<Self, String> {
        read_json(&root.join("templates.json")).map(|v| v.unwrap_or_default())
    }

    fn allowed<'a>(&'a self, workspace: &Path) -> impl Iterator<Item = &'a String> {
        self.workspaces
            .get(workspace)
            .into_iter()
            .flatten()
            .filter(|name| {
                self.templates
                    .get(*name)
                    .is_some_and(|t| t.validate().is_ok())
            })
    }

    fn template(&self, workspace: &Path, name: &str) -> Result<&Template, String> {
        if self.allowed(workspace).any(|id| id == name) {
            return self
                .templates
                .get(name)
                .ok_or_else(|| "Unknown executor".into());
        }
        Err("Executor is not enabled for this workspace on the host".into())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
    TimedOut,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Job {
    id: String,
    #[serde(default)]
    registered_workspace_id: Option<String>,
    executor: String,
    objective: String,
    submitted_at: u64,
    status: Status,
    exit_code: Option<i32>,
    #[serde(default)]
    summary: Option<String>,
}

impl Job {
    fn state(&self) -> Status {
        if self.status == Status::Pending
            && now().saturating_sub(self.submitted_at) >= PENDING_SECONDS
        {
            Status::Expired
        } else {
            self.status
        }
    }

    fn public(&self) -> Value {
        json!({
            "run_id": self.id, "executor": self.executor, "status": self.state(),
            "exit_code": self.exit_code, "summary": self.summary,
            "verified": false, "local_approval_required": self.state() == Status::Pending,
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct JobLedger {
    // Most recent first. Only the first entry can occupy the active slot.
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredLedger {
    Ledger(JobLedger),
    Legacy(Job),
}

struct Queue {
    root: PathBuf,
    workspace_id: String,
}

impl Queue {
    fn new(harness: &Harness) -> Self {
        Self {
            root: harness.store_root().join("agent-dispatch"),
            workspace_id: harness.workspace_id().to_string(),
        }
    }

    fn dir(&self) -> PathBuf {
        self.root.join("workspaces").join(&self.workspace_id)
    }
    fn path(&self) -> PathBuf {
        self.dir().join("current.json")
    }
    fn lock(&self) -> Result<crate::util::fs::FileLock, String> {
        self.ensure_private_root()?;
        lock_file(&self.dir().join("queue.lock")).map_err(|e| e.to_string())
    }
    fn ensure_private_root(&self) -> Result<(), String> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.root)
                .map_err(|e| e.to_string())?;
            let metadata = fs::symlink_metadata(&self.root).map_err(|e| e.to_string())?;
            if !metadata.is_dir() {
                return Err("Agent data directory must not be a symbolic link".into());
            }
            if metadata.permissions().mode() & 0o077 != 0 {
                fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700)).map_err(
                    |_| "Set agent-dispatch directory permissions to 0700 before use".to_owned(),
                )?;
            }
        }
        Ok(())
    }

    fn ledger(&self) -> Result<JobLedger, String> {
        Ok(match read_json::<StoredLedger>(&self.path())? {
            Some(StoredLedger::Ledger(ledger)) => ledger,
            Some(StoredLedger::Legacy(job)) => JobLedger { jobs: vec![job] },
            None => JobLedger::default(),
        })
    }

    fn current(&self) -> Result<Option<Job>, String> {
        Ok(self.ledger()?.jobs.into_iter().next())
    }

    // The caller holds the queue lock. An update to an old run never changes
    // which job is current, even when a new task is already pending.
    fn save(&self, job: &Job) -> Result<(), String> {
        let mut ledger = self.ledger()?;
        let existing = ledger
            .jobs
            .iter_mut()
            .find(|entry| entry.id == job.id)
            .ok_or_else(|| "Run is no longer in the local history".to_owned())?;
        *existing = job.clone();
        write_json(&self.path(), &ledger)
    }

    fn get(&self, id: &str) -> Result<Job, String> {
        self.ledger()?
            .jobs
            .into_iter()
            .find(|job| job.id == id)
            .ok_or_else(|| "No retained run with that ID in this workspace".into())
    }

    fn submit(
        &self,
        workspace: &Path,
        registered_workspace_id: Option<String>,
        executor: String,
        objective: String,
    ) -> Result<Job, String> {
        Config::load(&self.root)?.template(workspace, &executor)?;
        let _lock = self.lock()?;
        let mut ledger = self.ledger()?;
        if ledger
            .jobs
            .first()
            .is_some_and(|job| matches!(job.state(), Status::Pending | Status::Running))
        {
            return Err("Workspace already has a pending or running CLI task".into());
        }
        let job = Job {
            id: uuid::Uuid::new_v4().simple().to_string(),
            registered_workspace_id,
            executor,
            objective,
            submitted_at: now(),
            status: Status::Pending,
            exit_code: None,
            summary: None,
        };
        // Keep status/summary for older runs, not unneeded unexecuted prompt text.
        for previous in &mut ledger.jobs {
            if previous.state() == Status::Expired {
                previous.status = Status::Expired;
                previous.objective.clear();
            }
        }
        ledger.jobs.insert(0, job.clone());
        ledger.jobs.truncate(MAX_RECENT_RUNS);
        write_json(&self.path(), &ledger)?;
        Ok(job)
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("Agent configuration or record is too large".into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("Agent record exceeds storage size limit".into());
    }
    atomic_write_bytes(path, &bytes).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    List,
    Submit { executor: String, objective: String },
    Status { run_id: String },
}

pub(crate) fn read_only_request(args: &Value) -> bool {
    matches!(
        args.get("action").and_then(Value::as_str),
        Some("list" | "status")
    )
}

fn audit(harness: &Harness, job: &Job, kind: &str) {
    let _ = harness.record_operation(OperationRecordInput {
        operation_id: None,
        task_id: None,
        tool: "agent_dispatch".into(),
        kind: kind.into(),
        input_summary: json!({"run_id": job.id, "executor": job.executor}),
        result_summary: json!({"status": job.state(), "exit_code": job.exit_code}),
    });
}

pub(crate) fn call(ctx: &ToolContext, args: &Value) -> WorkspaceResult<Value> {
    let output = dispatch(ctx, args).map_err(|message| WorkspaceError::Tool {
        code: "AGENT_DISPATCH_REJECTED",
        message,
        category: "agent_dispatch",
        retryable: false,
    })?;
    Ok(tool_ok(output))
}

fn validate_objective(objective: &str) -> Result<(), String> {
    if objective.trim().is_empty()
        || objective.len() > MAX_TASK
        || objective
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
    {
        return Err(
            "Objective must be non-empty text, at most 16 KiB, without terminal controls".into(),
        );
    }
    Ok(())
}

fn eligible_profile(profile: crate::tools::registry::ToolProfile) -> bool {
    use crate::tools::registry::ToolProfile;
    matches!(
        profile,
        ToolProfile::Compact | ToolProfile::Core | ToolProfile::Advanced
    )
}

#[cfg(unix)]
fn validate_registered_workspace(
    profile: &crate::workspace::WorkspaceProfile,
    workspace: &Path,
) -> Result<(), String> {
    if !eligible_profile(crate::tools::registry::ToolProfile::from_config(
        &profile.runtime.tool_profile,
    )) {
        return Err("The registered workspace is now read-only".into());
    }
    let current = Path::new(&profile.path)
        .canonicalize()
        .map_err(|_| "The registered workspace is no longer available".to_owned())?;
    if current != workspace {
        return Err("The registered workspace no longer points to this project".into());
    }
    Ok(())
}

#[cfg(unix)]
fn refresh_workspace_authorization(
    registry: &crate::mcp::gateway::WorkspaceRegistry,
    job: &Job,
    workspace: &Path,
) -> Result<(), String> {
    let id = job
        .registered_workspace_id
        .as_deref()
        .ok_or("This pending task has no registered workspace ID; reject it and submit it again")?;
    let profile = registry.resolve(id).map_err(|_| {
        "Could not verify that the original workspace is still registered".to_owned()
    })?;
    validate_registered_workspace(&profile, workspace)
}

/// Shared with ordinary MCP mutations; the approved external CLI holds the
/// exclusive side for its whole run. File handles are process-scoped leases.
#[cfg(unix)]
pub(crate) fn workspace_lease(harness: &Harness, external: bool) -> Result<fs::File, String> {
    let directory = harness
        .store_root()
        .join("workspaces")
        .join(harness.workspace_id());
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let path = directory.join(".workspace-write.lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    let result = if external {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    result.map_err(|e| format!("Workspace write lease unavailable: {e}"))?;
    Ok(file)
}

pub(crate) fn mcp_write_lease(harness: &Harness) -> Result<Option<fs::File>, WorkspaceError> {
    #[cfg(unix)]
    {
        workspace_lease(harness, false)
            .map(Some)
            .map_err(|message| WorkspaceError::Tool {
                code: "WORKSPACE_WRITE_BUSY",
                message,
                category: "workspace",
                retryable: true,
            })
    }
    #[cfg(not(unix))]
    {
        let _ = harness;
        Ok(None)
    }
}

fn dispatch(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !cfg!(unix) {
        return Err("Local Agent execution currently requires macOS or Linux".into());
    }
    if !eligible_profile(ctx.tool_profile) {
        return Err("Agent dispatch is unavailable in read-only workspaces".into());
    }
    let request: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let queue = Queue::new(&ctx.harness);
    let workspace = ctx.workspace.root();
    match request {
        Request::List => {
            let config = Config::load(&queue.root)?;
            let executors = config.allowed(workspace).cloned().collect::<Vec<_>>();
            Ok(json!({"executors": executors, "local_approval_required": true}))
        }
        Request::Submit {
            executor,
            objective,
        } => {
            validate_objective(&objective)?;
            let registered_workspace_id = ctx.registered_workspace_id.clone();
            if registered_workspace_id.is_none() {
                return Err("Submit this task through a registered workspace".into());
            }
            let job = queue.submit(workspace, registered_workspace_id, executor, objective)?;
            audit(&ctx.harness, &job, "agent_dispatch_submitted");
            Ok(job.public())
        }
        Request::Status { run_id } => Ok(queue.get(&run_id)?.public()),
    }
}

#[cfg(unix)]
pub(crate) async fn cli(args: &[String]) -> Result<(), String> {
    runner::cli(args).await
}

#[cfg(not(unix))]
pub(crate) async fn cli(_: &[String]) -> Result<(), String> {
    Err("Local Agent execution currently requires macOS or Linux".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn owner_config_scopes_templates_and_pending_run_to_workspace() {
        let store = tempfile::tempdir().unwrap();
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let a = a.path().canonicalize().unwrap();
        let b = b.path().canonicalize().unwrap();
        let ctx = ToolContext::for_test(a.clone(), store.path().into())
            .unwrap()
            .with_registered_workspace_id("test-a".into());
        let other = ToolContext::for_test(b, store.path().into())
            .unwrap()
            .with_registered_workspace_id("test-b".into());
        let queue = Queue::new(&ctx.harness);
        let config = Config {
            workspaces: BTreeMap::from([(a, vec!["fixture".into()])]),
            templates: BTreeMap::from([(
                "fixture".into(),
                Template {
                    program: "/bin/cat".into(),
                    args: vec![],
                    timeout_seconds: 10,
                },
            )]),
        };
        write_json(&queue.root.join("templates.json"), &config).unwrap();
        assert_eq!(
            dispatch(&ctx, &json!({"action":"list"})).unwrap()["executors"],
            json!(["fixture"])
        );
        assert_eq!(
            dispatch(&other, &json!({"action":"list"})).unwrap()["executors"],
            json!([])
        );
        let submit = json!({"action":"submit","executor":"fixture","objective":"Private prompt"});
        assert!(dispatch(&other, &submit).is_err());
        let job = dispatch(&ctx, &submit).unwrap();
        assert_eq!(job["status"], "pending");
        assert!(job.get("objective").is_none());
        assert!(dispatch(&ctx, &submit).is_err());
        let request = json!({"action":"status","run_id":job["run_id"]});
        assert_eq!(dispatch(&ctx, &request).unwrap()["status"], "pending");
        assert!(dispatch(&other, &request).is_err());
    }

    #[test]
    fn queued_job_requires_original_writable_registration_at_start() {
        use crate::{mcp::gateway::WorkspaceRegistry, workspace::WorkspaceProfile};
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let root = first.path().canonicalize().unwrap();
        let profile = WorkspaceProfile::new(root.to_string_lossy().into_owned(), None);
        let job = Job {
            id: "one".into(),
            registered_workspace_id: Some(profile.id.clone()),
            executor: "fixture".into(),
            objective: "Fixture task".into(),
            status: Status::Pending,
            submitted_at: now(),
            exit_code: None,
            summary: None,
        };
        let allowed = WorkspaceRegistry::from_profiles(vec![profile.clone()]);
        assert!(refresh_workspace_authorization(&allowed, &job, &root).is_ok());

        let removed = WorkspaceRegistry::from_profiles(vec![]);
        assert!(refresh_workspace_authorization(&removed, &job, &root).is_err());

        let mut read_only = profile.clone();
        read_only.runtime.tool_profile = "read-only".into();
        let read_only = WorkspaceRegistry::from_profiles(vec![read_only]);
        assert!(refresh_workspace_authorization(&read_only, &job, &root).is_err());

        let mut changed_root = profile;
        changed_root.path = second.path().to_string_lossy().into_owned();
        let changed_root = WorkspaceRegistry::from_profiles(vec![changed_root]);
        assert!(refresh_workspace_authorization(&changed_root, &job, &root).is_err());
    }

    #[test]
    fn new_submission_does_not_overwrite_terminal_status_or_summary() {
        let workspace = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let root = workspace.path().canonicalize().unwrap();
        let ctx = ToolContext::for_test(root.clone(), store.path().into())
            .unwrap()
            .with_registered_workspace_id("registered-fixture".into());
        let queue = Queue::new(&ctx.harness);
        write_json(
            &queue.root.join("templates.json"),
            &Config {
                workspaces: BTreeMap::from([(root, vec!["fixture".into()])]),
                templates: BTreeMap::from([(
                    "fixture".into(),
                    Template {
                        program: "/bin/cat".into(),
                        args: vec![],
                        timeout_seconds: 10,
                    },
                )]),
            },
        )
        .unwrap();

        let submit = json!({"action":"submit","executor":"fixture","objective":"first"});
        let first = dispatch(&ctx, &submit).unwrap();
        let first_id = first["run_id"].as_str().unwrap();
        {
            let _lock = queue.lock().unwrap();
            let mut job = queue.get(first_id).unwrap();
            job.status = Status::Completed;
            job.objective.clear();
            queue.save(&job).unwrap();
        }
        let second = dispatch(&ctx, &submit).unwrap();
        {
            let _lock = queue.lock().unwrap();
            let mut old = queue.get(first_id).unwrap();
            old.summary = Some("Reviewed the first run".into());
            queue.save(&old).unwrap();
        }
        assert_eq!(queue.current().unwrap().unwrap().id, second["run_id"]);
        let status = dispatch(&ctx, &json!({"action":"status","run_id":first_id})).unwrap();
        assert_eq!(status["status"], "completed");
        assert_eq!(status["summary"], "Reviewed the first run");
    }

    #[test]
    fn external_lease_blocks_mcp_write_and_task_start_in_same_workspace() {
        let workspace = tempfile::tempdir().unwrap();
        let store = tempfile::tempdir().unwrap();
        let ctx = ToolContext::for_test(workspace.path().into(), store.path().into()).unwrap();
        let second = ToolContext::for_test(workspace.path().into(), store.path().into()).unwrap();
        let external = workspace_lease(&ctx.harness, true).unwrap();
        assert!(mcp_write_lease(&second.harness).is_err());
        let denied_patch = crate::tools::call_tool(&second, "apply_patch", &json!({}));
        assert!(denied_patch.to_string().contains("WORKSPACE_WRITE_BUSY"));
        let denied_task = crate::tools::call_tool(
            &second,
            "task_manage",
            &json!({"action":"start","objective":"Concurrent"}),
        );
        assert!(denied_task.to_string().contains("WORKSPACE_WRITE_BUSY"));
        let read = crate::tools::call_tool(&second, "list_dir", &json!({"path":"."}));
        assert_eq!(read["ok"], true);
        drop(external);
        let first_writer = mcp_write_lease(&ctx.harness).unwrap();
        let second_writer = mcp_write_lease(&second.harness).unwrap();
        assert!(workspace_lease(&ctx.harness, true).is_err());
        drop(first_writer);
        assert!(workspace_lease(&ctx.harness, true).is_err());
        drop(second_writer);
        assert!(workspace_lease(&ctx.harness, true).is_ok());
    }

    #[test]
    fn rejects_shell_options_and_non_standalone_interpolation() {
        let request = json!({"action":"submit","executor":"x","objective":"fix","program":"bash", "cwd": "/"});
        assert!(serde_json::from_value::<Request>(request).is_err());
        let mut tpl = Template {
            program: "/bin/echo".into(),
            args: vec!["--prompt={task}".into()],
            timeout_seconds: 10,
        };
        assert!(tpl.validate().is_err());
        tpl.args = vec!["-p".into(), "{task}".into()];
        assert!(tpl.validate().is_ok());
        let (args, stdin) = tpl.input("--unknown-option");
        assert!(stdin.is_none());
        assert_eq!(args.len(), 2);
        assert!(!args[1].starts_with('-'));
        assert!(args[1].ends_with("--unknown-option"));
    }
}
