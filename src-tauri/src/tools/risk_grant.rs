//! Volatile, local-owner-only authorization for classified high-risk commands.
//! Never serialized into settings or accepted from MCP arguments.
use crate::tools::workspace::WorkspaceError;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const MAX_MINUTES: u64 = 10;
pub(crate) type GrantTicket = (Instant, watch::Receiver<()>);
pub(crate) fn ticket_active(ticket: &GrantTicket) -> bool {
    Instant::now() < ticket.0 && ticket.1.has_changed().is_ok()
}
static GRANT: Mutex<Option<Lease>> = Mutex::new(None);

struct Lease {
    deadline: Instant,
    cancel: watch::Sender<()>,
}

fn remaining(lease: &Lease) -> Duration {
    lease.deadline.saturating_duration_since(Instant::now())
}

fn audit(event: &str) {
    use crate::tool_audit::{record_tool_call, ToolAuditCall, ToolAuditInput};
    let body = json!({});
    let id = Value::Null;
    let call = ToolAuditCall::new(ToolAuditInput {
        request_id: &id,
        tool_name: event,
        session_id: None,
        auth_method: "local_loopback",
        client_id: None,
        request_bytes: 0,
        body: &body,
    })
    .with_peer_context(Some("local".into()), None);
    record_tool_call(
        call,
        None,
        &json!({"result":{"isError":false,"structuredContent":{"ok":true}}}),
    );
}

fn expire(state: &mut Option<Lease>) {
    if state
        .as_ref()
        .is_some_and(|lease| remaining(lease).is_zero())
    {
        state.take();
        audit("high_risk_grant_expired");
    }
}

pub(crate) fn status() -> Value {
    let mut state = GRANT.lock().unwrap_or_else(|e| e.into_inner());
    expire(&mut state);
    let ms = state
        .as_ref()
        .map(|l| remaining(l).as_millis() as u64)
        .unwrap_or(0);
    json!({"active":state.is_some(),"remaining_ms":ms,"default_minutes":1,"max_minutes":MAX_MINUTES})
}

pub(crate) fn active() -> bool {
    let mut state = GRANT.lock().unwrap_or_else(|e| e.into_inner());
    expire(&mut state);
    state.is_some()
}

#[cfg(feature = "desktop-ui")]
pub(crate) fn local_enable(minutes: u64) -> Result<Value, String> {
    if !(1..=MAX_MINUTES).contains(&minutes) {
        return Err("临时授权时长必须为 1–10 分钟".into());
    }
    let deadline = Instant::now() + Duration::from_secs(minutes * 60);
    {
        let mut state = GRANT.lock().unwrap_or_else(|e| e.into_inner());
        expire(&mut state);
        if state.is_some() {
            return Err("当前已有授权，请先撤销，不支持直接续期".into());
        }
        let (cancel, _) = watch::channel(());
        *state = Some(Lease { deadline, cancel });
        audit("high_risk_grant_enabled");
    }
    drop(crate::async_rt::spawn(async move {
        tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
        let mut state = GRANT.lock().unwrap_or_else(|e| e.into_inner());
        expire(&mut state);
    }));
    Ok(status())
}

#[cfg(feature = "desktop-ui")]
pub(crate) fn local_revoke() -> Value {
    {
        let mut state = GRANT.lock().unwrap_or_else(|e| e.into_inner());
        expire(&mut state);
        if state.take().is_some() {
            audit("high_risk_grant_revoked");
        }
    }
    status()
}

pub(crate) fn denied() -> WorkspaceError {
    WorkspaceError::Tool {
        code: "HIGH_RISK_TEMPORARY_AUTHORIZATION_REQUIRED",
        message: "High-risk command requires temporary authorization from the target device owner's local UI".into(),
        category: "permission",
        retryable: false,
    }
}

// Serialize the final spawn check with local revocation. The receiver is tied
// to this grant generation, not a future grant. No lock is held across await.
pub(crate) fn spawn_authorized<T>(
    high_risk: bool,
    spawn: impl FnOnce() -> Result<T, WorkspaceError>,
) -> Result<(T, Option<GrantTicket>), WorkspaceError> {
    if !high_risk {
        return spawn().map(|child| (child, None));
    }
    let mut state = GRANT.lock().unwrap_or_else(|e| e.into_inner());
    expire(&mut state);
    let lease = state.as_ref().ok_or_else(denied)?;
    let receiver = lease.cancel.subscribe();
    let child = spawn()?;
    Ok((child, Some((lease.deadline, receiver))))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_denies_high_risk_spawn_without_calling_spawn() {
        assert!(!active());
        assert!(spawn_authorized(true, || -> Result<(), WorkspaceError> {
            panic!("must not spawn")
        })
        .is_err());
        assert!(spawn_authorized(false, || Ok(42)).is_ok());
    }
    #[test]
    fn grant_generation_closes_on_drop() {
        let (cancel, mut receiver) = watch::channel(());
        let lease = Lease {
            deadline: Instant::now() + Duration::from_secs(60),
            cancel,
        };
        assert!(remaining(&lease) > Duration::ZERO);
        let ticket = (lease.deadline, receiver.clone());
        assert!(ticket_active(&ticket));
        drop(lease);
        assert!(!ticket_active(&ticket));
        assert!(crate::async_rt::block_on(receiver.changed()).is_err());
    }
    #[test]
    fn duration_is_bounded_without_changing_live_device_grant() {
        let (cancel, _) = watch::channel(());
        let expired = Lease {
            deadline: Instant::now() - Duration::from_secs(1),
            cancel,
        };
        assert!(remaining(&expired).is_zero());
        assert_eq!(MAX_MINUTES, 10);
        assert_eq!(status()["default_minutes"], 1);
    }
}
