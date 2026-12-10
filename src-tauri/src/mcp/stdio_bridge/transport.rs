use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio::task::JoinSet;

use super::auth::load_bearer_token;
use super::compact::adapt_gemini_response;
use super::MCP_SESSION_HEADER;

const MAX_IN_FLIGHT_REQUESTS: usize = 32;
const MAX_SSE_BUFFER_BYTES: usize = 256 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) struct BridgeState {
    pub(super) client: reqwest::Client,
    pub(super) endpoint: String,
    pub(super) auth_file: Option<PathBuf>,
    pub(super) bearer_token: RwLock<Option<String>>,
    pub(super) session_id: RwLock<Option<String>>,
    pub(super) recovery: Mutex<RecoveryState>,
    pub(super) selection_gate: RwLock<()>,
}

#[derive(Default)]
pub(super) struct RecoveryState {
    initialize: Option<Value>,
    protocol_version: Option<String>,
    workspace_selection: Option<Value>,
    selection_revision: u64,
}

#[derive(Clone, PartialEq, Eq)]
struct SessionSnapshot {
    id: Option<String>,
    protocol_version: Option<String>,
    selection_revision: u64,
}

impl SessionSnapshot {
    fn same_transport(&self, other: &Self) -> bool {
        self.id == other.id && self.protocol_version == other.protocol_version
    }
}

async fn snapshot(state: &BridgeState) -> SessionSnapshot {
    let recovery = state.recovery.lock().await;
    SessionSnapshot {
        id: state.session_id.read().await.clone(),
        protocol_version: recovery.protocol_version.clone(),
        selection_revision: recovery.selection_revision,
    }
}

pub(super) async fn forward_process_stdio(state: Arc<BridgeState>) -> Result<(), String> {
    let (in_tx, in_rx) = mpsc::unbounded_channel::<Result<String, String>>();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();

    let reader_handle = std::thread::Builder::new()
        .name("mcp-stdio-stdin".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            let locked = stdin.lock();
            for line_result in locked.lines() {
                match line_result {
                    Ok(line) => {
                        if in_tx.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        let _ = in_tx.send(Err(format!("stdin read error: {err}")));
                        break;
                    }
                }
            }
        })
        .map_err(|err| format!("Unable to start stdin reader thread: {err}"))?;

    let writer_handle = std::thread::Builder::new()
        .name("mcp-stdio-stdout".into())
        .spawn(move || -> Result<(), String> {
            let stdout = std::io::stdout();
            let mut locked = stdout.lock();
            while let Some(line) = out_rx.blocking_recv() {
                locked
                    .write_all(line.as_bytes())
                    .and_then(|_| locked.write_all(b"\n"))
                    .and_then(|_| locked.flush())
                    .map_err(|err| format!("stdout write error: {err}"))?;
            }
            Ok(())
        })
        .map_err(|err| format!("Unable to start stdout writer thread: {err}"))?;

    let bridge_res = forward_line_channel(state, in_rx, out_tx).await;
    let writer_res = writer_handle
        .join()
        .map_err(|_| "stdout writer thread panicked".to_string())?;
    // Only join the blocking stdin reader when the channel drained to EOF cleanly;
    // on an early bridge error, stdin may still be blocked waiting for input.
    if bridge_res.is_ok() {
        let _ = reader_handle.join();
    }
    bridge_res?;
    writer_res
}

pub(super) async fn forward_line_channel(
    state: Arc<BridgeState>,
    mut in_rx: mpsc::UnboundedReceiver<Result<String, String>>,
    out_tx: mpsc::UnboundedSender<String>,
) -> Result<(), String> {
    let mut in_flight = JoinSet::new();
    let mut sse_task: Option<tokio::task::JoinHandle<()>> = None;

    while let Some(item) = in_rx.recv().await {
        while let Some(res) = in_flight.try_join_next() {
            if let Err(err) = res {
                eprintln!("mcp-stdio request task panicked: {err}");
            }
        }
        let raw_line = item?;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(trimmed) {
            Ok(val) => val,
            Err(err) => {
                eprintln!("mcp-stdio invalid JSON-RPC line: {err}");
                let _ = out_tx.send(
                    json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("Parse error: {err}") }
                    })
                    .to_string(),
                );
                continue;
            }
        };

        // Run `initialize` synchronously before subsequent stdin lines so `Mcp-Session-Id`
        // is captured even when a client pipelines `notifications/initialized` right behind it.
        if is_initialize_request(&message)
            || extract_request_method(&message) == Some("notifications/initialized")
        {
            let supports_list_changed =
                process_message(Arc::clone(&state), message, out_tx.clone()).await;
            if supports_list_changed && sse_task.is_none() {
                let state_ref = Arc::clone(&state);
                let tx = out_tx.clone();
                sse_task = Some(tokio::spawn(async move {
                    run_sse_notification_loop(state_ref, tx).await;
                }));
            }
        } else {
            while in_flight.len() >= MAX_IN_FLIGHT_REQUESTS {
                if let Some(Err(err)) = in_flight.join_next().await {
                    eprintln!("mcp-stdio request task panicked: {err}");
                }
            }
            let state_ref = Arc::clone(&state);
            let tx = out_tx.clone();
            in_flight.spawn(async move {
                let _ = process_message(state_ref, message, tx).await;
            });
        }
    }

    if let Some(handle) = sse_task.take() {
        handle.abort();
    }
    while let Some(res) = in_flight.join_next().await {
        if let Err(err) = res {
            eprintln!("mcp-stdio request task panicked: {err}");
        }
    }
    Ok(())
}

fn extract_request_method(message: &Value) -> Option<&str> {
    message.get("method").and_then(Value::as_str)
}

fn is_initialize_request(message: &Value) -> bool {
    extract_request_method(message) == Some("initialize")
}

fn extract_request_id(message: &Value) -> Option<Value> {
    let id = message.get("id")?;
    if id.is_null() {
        None
    } else {
        Some(id.clone())
    }
}

async fn process_message(
    state: Arc<BridgeState>,
    message: Value,
    out_tx: mpsc::UnboundedSender<String>,
) -> bool {
    let request_id = extract_request_id(&message);
    let request_method = extract_request_method(&message).map(str::to_string);
    let response = post_with_auth_retry(&state, &message).await;
    let mut supports_list_changed = false;
    match response {
        Ok(messages) => {
            for payload in messages {
                if payload.is_null() {
                    continue;
                }
                if request_method.as_deref() == Some("initialize")
                    && payload
                        .pointer("/result/capabilities/tools/listChanged")
                        .and_then(Value::as_bool)
                        == Some(true)
                {
                    supports_list_changed = true;
                }
                let adapted = adapt_gemini_response(request_method.as_deref(), payload);
                let _ = out_tx.send(adapted.to_string());
            }
        }
        Err(err_message) => {
            eprintln!("mcp-stdio bridge request failed: {err_message}");
            if let Some(id) = request_id {
                let _ = out_tx.send(
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32000, "message": err_message }
                    })
                    .to_string(),
                );
            }
        }
    }
    supports_list_changed
}

async fn send_mcp_sse_get(
    state: &BridgeState,
    bearer_token: Option<&str>,
    session: &SessionSnapshot,
) -> Result<reqwest::Response, String> {
    let mut request = state
        .client
        .get(&state.endpoint)
        .header(ACCEPT, "text/event-stream");
    if let Some(token) = bearer_token {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(session_id) = &session.id {
        request = request.header(MCP_SESSION_HEADER, session_id);
    }
    if let Some(version) = &session.protocol_version {
        request = request.header("MCP-Protocol-Version", version);
    }
    request
        .send()
        .await
        .map_err(|err| format!("SSE GET failed: {err}"))
}

async fn run_sse_notification_loop(state: Arc<BridgeState>, out_tx: mpsc::UnboundedSender<String>) {
    let mut backoff_secs = 1u64;
    loop {
        if out_tx.is_closed() {
            return;
        }
        let mut session = snapshot(&state).await;
        if session.id.is_none()
            && session.protocol_version.is_none()
            && state.recovery.lock().await.initialize.is_some()
        {
            match recover_session(&state, &session).await {
                Ok(recovered) => session = recovered,
                Err(_) => {
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    backoff_secs = (backoff_secs * 2).min(10);
                    continue;
                }
            }
        }
        let current_token = state.bearer_token.read().await.clone();
        let mut resp = match send_mcp_sse_get(&state, current_token.as_deref(), &session).await {
            Ok(r) => r,
            Err(_) => {
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                backoff_secs = (backoff_secs * 2).min(10);
                continue;
            }
        };

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            let refreshed = load_bearer_token(state.auth_file.as_deref());
            if refreshed.is_some() && refreshed != current_token {
                *state.bearer_token.write().await = refreshed.clone();
                match send_mcp_sse_get(&state, refreshed.as_deref(), &session).await {
                    Ok(r) => resp = r,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                        backoff_secs = (backoff_secs * 2).min(10);
                        continue;
                    }
                }
            } else {
                return;
            }
        }

        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND && session.id.is_some() {
            let _ = recover_session(&state, &session).await;
            tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
            backoff_secs = (backoff_secs * 2).min(10);
            continue;
        }
        if matches!(
            status,
            reqwest::StatusCode::METHOD_NOT_ALLOWED
                | reqwest::StatusCode::NOT_FOUND
                | reqwest::StatusCode::NOT_IMPLEMENTED
                | reqwest::StatusCode::FORBIDDEN
        ) {
            return;
        }
        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !status.is_success() || !content_type.starts_with("text/event-stream") {
            return;
        }

        // Connected cleanly: reset reconnect backoff and stream SSE frames incrementally.
        backoff_secs = 1;
        tokio::select! {
            keep = stream_sse_notifications(resp, &out_tx) => {
                if !keep { return; }
            }
            _ = wait_for_session_change(&state, &session) => continue,
        }
        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
        backoff_secs = (backoff_secs * 2).min(10);
    }
}

async fn wait_for_session_change(state: &BridgeState, session: &SessionSnapshot) {
    loop {
        if !snapshot(state).await.same_transport(session) {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Returns `true` to retry connection after transient stream EOF, or `false` if stdout closed.
async fn stream_sse_notifications(
    mut response: reqwest::Response,
    out_tx: &mpsc::UnboundedSender<String>,
) -> bool {
    let mut buffer = String::new();
    let mut current_data: Vec<String> = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        if out_tx.is_closed() {
            return false;
        }
        buffer.push_str(&String::from_utf8_lossy(&chunk));
        if buffer.len() > MAX_SSE_BUFFER_BYTES {
            buffer.clear();
            current_data.clear();
            continue;
        }
        while let Some(newline_pos) = buffer.find('\n') {
            let line = buffer[..newline_pos].trim_end_matches('\r').to_string();
            buffer.drain(..=newline_pos);
            if line.is_empty() {
                if !current_data.is_empty() {
                    let payload = current_data.join("\n");
                    current_data.clear();
                    if !forward_sse_notification_payload(&payload, out_tx) {
                        return false;
                    }
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("data:") {
                current_data.push(rest.trim_start().to_string());
            }
        }
    }
    !out_tx.is_closed()
}

fn forward_sse_notification_payload(raw: &str, out_tx: &mpsc::UnboundedSender<String>) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[DONE]" {
        return true;
    }
    let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
        return true;
    };
    let is_notification = value.is_object()
        && value.get("method").and_then(Value::as_str).is_some()
        && value.get("id").is_none_or(Value::is_null);
    if !is_notification {
        return true;
    }
    out_tx.send(value.to_string()).is_ok()
}

// A recovery handshake is private to the HTTP side. Only the original
// host request's response is written to stdout.
struct PostResult {
    session_id: Option<String>,
    messages: Vec<Value>,
    expired: bool,
}

async fn post_with_auth_retry(state: &BridgeState, message: &Value) -> Result<Vec<Value>, String> {
    if is_initialize_request(message) {
        let _selection_guard = state.selection_gate.write().await;
        let mut recovery = state.recovery.lock().await;
        recovery.selection_revision = recovery.selection_revision.wrapping_add(1);
        *state.session_id.write().await = None;
        recovery.protocol_version = None;
        recovery.workspace_selection = None;
        recovery.initialize = None;
        let fresh = SessionSnapshot {
            id: None,
            protocol_version: None,
            selection_revision: recovery.selection_revision,
        };
        let result = handshake_post(state, message, &fresh).await?;
        if let Some(version) = initialize_version(&result.messages) {
            recovery.initialize = Some(message.clone());
            recovery.protocol_version = Some(version);
            *state.session_id.write().await = result.session_id;
        }
        return Ok(result.messages);
    }

    // Serialize workspace selections so the cached selection has the same
    // ordering as the successful server-side selections.
    let selection = message.pointer("/params/name").and_then(Value::as_str)
        == Some("workspace_select")
        && extract_request_method(message) == Some("tools/call");
    let _selection_guard = if selection {
        Some(state.selection_gate.write().await)
    } else {
        None
    };
    let mut session = snapshot(state).await;
    // Hold a shared gate only for recovery/replay, not for ordinary long-running
    // tool calls. An intervening workspace selection invalidates stale replays.
    let mut replay_guard = None;
    if session.id.is_none()
        && session.protocol_version.is_none()
        && state.recovery.lock().await.initialize.is_some()
    {
        if !selection {
            replay_guard = Some(state.selection_gate.read().await);
        }
        session = recover_session_inner(state, &session, true).await?;
        if extract_request_method(message) == Some("notifications/initialized") {
            return Ok(Vec::new());
        }
    }
    let mut result = match post_rpc(state, message, &session).await {
        Ok(result) => result,
        Err(error) => {
            if selection {
                invalidate_selection(state).await;
            }
            return Err(error);
        }
    };
    if result.expired {
        if !selection && replay_guard.is_none() {
            replay_guard = Some(state.selection_gate.read().await);
        }
        session = recover_session_inner(state, &session, true).await?;
        if extract_request_method(message) == Some("notifications/initialized") {
            return Ok(Vec::new());
        }
        // Retry only a rejection that proves the request did not execute.
        // Never replay network failures or arbitrary JSON-RPC errors.
        result = match post_rpc(state, message, &session).await {
            Ok(result) => result,
            Err(error) => {
                if selection {
                    invalidate_selection(state).await;
                }
                return Err(error);
            }
        };
        if result.expired {
            return Err("MCP session expired again after recovery".into());
        }
    }
    if selection && tool_succeeded(&result.messages) {
        let mut recovery = state.recovery.lock().await;
        if *state.session_id.read().await == session.id {
            recovery.workspace_selection = Some(message.clone());
            recovery.selection_revision = recovery.selection_revision.wrapping_add(1);
        }
    }
    drop(replay_guard);
    Ok(result.messages)
}

// A lost response to workspace_select is ambiguous: the server may have
// changed its selection. Never restore an older workspace after that.
async fn invalidate_selection(state: &BridgeState) {
    let mut recovery = state.recovery.lock().await;
    recovery.workspace_selection = None;
    recovery.selection_revision = recovery.selection_revision.wrapping_add(1);
}

fn initialize_version(messages: &[Value]) -> Option<String> {
    messages.iter().find_map(|message| {
        message
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

fn tool_succeeded(messages: &[Value]) -> bool {
    messages.iter().any(|message| {
        message
            .pointer("/result/structuredContent/ok")
            .and_then(Value::as_bool)
            == Some(true)
            && message.pointer("/result/isError").and_then(Value::as_bool) != Some(true)
    })
}

async fn recover_session(
    state: &BridgeState,
    failed: &SessionSnapshot,
) -> Result<SessionSnapshot, String> {
    let _selection_guard = state.selection_gate.read().await;
    recover_session_inner(state, failed, false).await
}

async fn recover_session_inner(
    state: &BridgeState,
    failed: &SessionSnapshot,
    enforce_selection_revision: bool,
) -> Result<SessionSnapshot, String> {
    let mut recovery = state.recovery.lock().await;
    if enforce_selection_revision && recovery.selection_revision != failed.selection_revision {
        return Err(
            "MCP workspace selection changed during session expiry; retry the request explicitly"
                .into(),
        );
    }
    let current = SessionSnapshot {
        id: state.session_id.read().await.clone(),
        protocol_version: recovery.protocol_version.clone(),
        selection_revision: recovery.selection_revision,
    };
    // Another concurrent request may already have replaced the expired ID.
    if !current.same_transport(failed) && current.protocol_version.is_some() {
        return Ok(current);
    }
    let mut initialize = recovery.initialize.clone().ok_or_else(|| {
        "MCP session recovery requires a successful host initialize request".to_string()
    })?;
    initialize["id"] = json!(format!("bridge-reinitialize-{}", uuid::Uuid::new_v4()));
    *state.session_id.write().await = None;
    recovery.protocol_version = None;
    let fresh = SessionSnapshot {
        id: None,
        protocol_version: None,
        selection_revision: recovery.selection_revision,
    };
    let response = handshake_post(state, &initialize, &fresh).await?;
    let version = initialize_version(&response.messages)
        .ok_or_else(|| "MCP session recovery initialize failed".to_string())?;
    let new_session = SessionSnapshot {
        id: response.session_id,
        protocol_version: Some(version),
        selection_revision: recovery.selection_revision,
    };
    let notification = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
    let initialized = handshake_post(state, &notification, &new_session).await?;
    if initialized.expired
        || initialized
            .messages
            .iter()
            .any(|m| m.get("error").is_some())
    {
        return Err("MCP session recovery initialized notification failed".into());
    }

    // Re-establish only a previously confirmed workspace, never guess a
    // default or transfer a Computer Use capability to the new session.
    if let Some(mut selection) = recovery.workspace_selection.clone() {
        selection["id"] = json!(format!("bridge-workspace-{}", uuid::Uuid::new_v4()));
        let selected = handshake_post(state, &selection, &new_session).await?;
        if selected.expired {
            return Err("MCP session expired while restoring the previous workspace".into());
        }
        if !tool_succeeded(&selected.messages) {
            // The workspace may have been removed. Do not trap the bridge in
            // a permanent recovery loop or silently run against another one.
            recovery.workspace_selection = None;
            recovery.selection_revision = recovery.selection_revision.wrapping_add(1);
            recovery.protocol_version = new_session.protocol_version.clone();
            *state.session_id.write().await = new_session.id.clone();
            return Err("MCP session recovery could not restore the previous workspace; reconnect or select it again".into());
        }
    }
    recovery.protocol_version = new_session.protocol_version.clone();
    *state.session_id.write().await = new_session.id.clone();
    Ok(new_session)
}

async fn handshake_post(
    state: &BridgeState,
    message: &Value,
    session: &SessionSnapshot,
) -> Result<PostResult, String> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, post_rpc(state, message, session))
        .await
        .map_err(|_| "MCP session handshake timed out".to_string())?
}

async fn post_rpc(
    state: &BridgeState,
    message: &Value,
    session: &SessionSnapshot,
) -> Result<PostResult, String> {
    let current_token = state.bearer_token.read().await.clone();
    let mut response = send_mcp_post(state, message, current_token.as_deref(), session).await?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        let refreshed_token = load_bearer_token(state.auth_file.as_deref());
        if refreshed_token.is_some() && refreshed_token != current_token {
            *state.bearer_token.write().await = refreshed_token.clone();
            response = send_mcp_post(state, message, refreshed_token.as_deref(), session).await?;
        }
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(format!(
                "Authentication failed (HTTP 401) at {}. Click \"Prepare Local Bridge\" in Coding Tools MCP and retry.",
                state.endpoint
            ));
        }
    }
    decode_mcp_http_response(response, session.id.is_some()).await
}

async fn send_mcp_post(
    state: &BridgeState,
    message: &Value,
    bearer_token: Option<&str>,
    session: &SessionSnapshot,
) -> Result<reqwest::Response, String> {
    let mut request = state
        .client
        .post(&state.endpoint)
        .header(ACCEPT, "application/json, text/event-stream")
        .header(CONTENT_TYPE, "application/json")
        .json(message);
    if let Some(token) = bearer_token {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(session_id) = &session.id {
        request = request.header(MCP_SESSION_HEADER, session_id);
    }
    if let Some(version) = &session.protocol_version {
        request = request.header("MCP-Protocol-Version", version);
    }
    request.send().await.map_err(|err| {
        format!(
            "Unable to reach Coding Tools MCP at {} (ensure Global MCP is running): {err}",
            state.endpoint
        )
    })
}

async fn decode_mcp_http_response(
    response: reqwest::Response,
    had_session: bool,
) -> Result<PostResult, String> {
    let session_id = response
        .headers()
        .get(MCP_SESSION_HEADER)
        .and_then(|val| val.to_str().ok())
        .map(str::trim)
        .filter(|val| !val.is_empty())
        .map(str::to_string);
    let status = response.status();
    if had_session && status == reqwest::StatusCode::NOT_FOUND {
        return Ok(PostResult {
            session_id: None,
            messages: Vec::new(),
            expired: true,
        });
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|val| val.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let body = response
        .text()
        .await
        .map_err(|err| format!("Failed reading MCP HTTP response body: {err}"))?;
    if !status.is_success() {
        let preview = body.trim();
        let detail = if preview.is_empty() {
            status.to_string()
        } else {
            format!("{status}: {preview}")
        };
        return Err(format!("MCP server returned {detail}"));
    }
    let messages = extract_jsonrpc_messages(&content_type, &body)?;
    // Backward compatibility with the old gateway's HTTP 200 rejection.
    // Only a single explicit invalid-session RPC error is safe to replay.
    let expired = had_session
        && messages.len() == 1
        && messages[0].pointer("/error/code").and_then(Value::as_i64) == Some(-32602)
        && messages[0]
            .pointer("/error/data/reason")
            .and_then(Value::as_str)
            == Some("MCP_SESSION_INVALID")
        && messages[0]
            .pointer("/error/data/retryable")
            .and_then(Value::as_bool)
            == Some(false);
    Ok(PostResult {
        session_id,
        messages,
        expired,
    })
}

pub(super) fn extract_jsonrpc_messages(
    content_type: &str,
    body: &str,
) -> Result<Vec<Value>, String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    if content_type.starts_with("text/event-stream") {
        let mut messages = Vec::new();
        for data_chunk in crate::mcp::sse::parse_sse_data_events(body) {
            if data_chunk.is_empty() || data_chunk == "[DONE]" {
                continue;
            }
            let value: Value = serde_json::from_str(&data_chunk)
                .map_err(|err| format!("Invalid SSE JSON-RPC payload: {err}"))?;
            if !value.is_null() {
                messages.push(value);
            }
        }
        return Ok(messages);
    }

    let value: Value =
        serde_json::from_str(trimmed).map_err(|err| format!("Invalid JSON-RPC response: {err}"))?;
    if value.is_null() {
        Ok(Vec::new())
    } else {
        Ok(vec![value])
    }
}
