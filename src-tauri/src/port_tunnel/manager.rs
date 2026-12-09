//! Device-owner controlled, ephemeral HTTP preview capabilities. Never persisted.
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

const DEFAULT_MINUTES: u64 = 10;
const MAX_MINUTES: u64 = 1440;
pub(super) const MAX_ACTIVE: usize = 5;
const MAX_APPROVED: usize = 32;

#[derive(Clone)]
pub(super) struct Entry {
    pub(super) id: String,
    pub(super) token: String,
    pub(super) port: u16,
    owner: String,
    label: String,
    pub(super) expires: Instant,
    pub(super) cancel: watch::Receiver<()>,
    pub(super) requests: Arc<AtomicU64>,
    pub(super) bytes: Arc<AtomicU64>,
    pub(super) connections: Arc<tokio::sync::Semaphore>,
    pub(super) preserve_path: bool,
    pub(super) device_id: Option<String>,
    pub(super) peer_binding: Option<String>,
    ready: bool,
}
struct Active {
    entry: Entry,
    _cancel: watch::Sender<()>,
}
#[derive(Default)]
struct PortTunnelManager {
    enabled: bool,
    minutes: u64,
    allowed: HashSet<u16>,
    dynamic_ports: bool,
    used: HashSet<u16>,
    entries: HashMap<String, Active>,
    base: String,
    device_id: Option<String>,
    peer_binding: Option<String>,
}
static MANAGER: std::sync::LazyLock<Mutex<PortTunnelManager>> = std::sync::LazyLock::new(|| {
    Mutex::new(PortTunnelManager {
        minutes: DEFAULT_MINUTES,
        ..PortTunnelManager::default()
    })
});
fn state() -> std::sync::MutexGuard<'static, PortTunnelManager> {
    MANAGER.lock().unwrap_or_else(|e| e.into_inner())
}
pub(super) fn valid_port(port: u16, gateway: u16) -> bool {
    port >= 1024
        && port != gateway
        && !matches!(
            port,
            1433 | 1521
                | 2049
                | 2375
                | 2376
                | 3306
                | 3389
                | 4369
                | 5037
                | 5555
                | 5432
                | 5900
                | 5984
                | 6379
                | 6443
                | 7000
                | 7474
                | 8500
                | 9000
                | 9042
                | 9092
                | 9200
                | 9222
                | 9229
                | 9300
                | 11211
                | 15672
                | 27017
                | 28765
        )
}
pub(super) fn normalize_base(raw: &str) -> Option<String> {
    let u = reqwest::Url::parse(raw).ok()?;
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || u.path() != "/"
    {
        return None;
    }
    let host = u.host_str()?;
    if host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified())
    {
        return None;
    }
    Some(u.as_str().trim_end_matches('/').into())
}
pub(super) fn audit(event: &str, id: &str, port: u16) {
    use crate::tool_audit::{record_tool_call, ToolAuditCall, ToolAuditInput};
    let body = json!({"tunnel_id":id,"port":port});
    let request_id = json!(format!("{id}:{port}"));
    let call = ToolAuditCall::new(ToolAuditInput {
        request_id: &request_id,
        tool_name: event,
        session_id: Some(id),
        auth_method: "local_loopback",
        client_id: None,
        request_bytes: 0,
        body: &body,
    });
    record_tool_call(
        call,
        None,
        &json!({"result":{"isError":false,"structuredContent":{"ok":true}}}),
    );
}
fn expire(s: &mut PortTunnelManager) {
    let ids: Vec<_> = s
        .entries
        .values()
        .filter(|a| Instant::now() >= a.entry.expires)
        .map(|a| a.entry.id.clone())
        .collect();
    for id in ids {
        if let Some(a) = s.entries.remove(&id) {
            audit("port_tunnel_expired", &id, a.entry.port);
            release_peer(a);
        }
    }
}
fn clear(s: &mut PortTunnelManager) {
    for (id, a) in s.entries.drain() {
        audit("port_tunnel_closed", &id, a.entry.port);
        release_peer(a);
    }
}
fn release_peer(active: Active) {
    // Drop the cancellation sender first; closing the target lease is best
    // effort, and both ends independently enforce the original deadline.
    let Active { entry, _cancel } = active;
    drop(_cancel);
    if entry.device_id.is_some() && !cfg!(test) {
        drop(crate::async_rt::spawn(async move {
            let _ =
                tokio::time::timeout(Duration::from_secs(12), super::remote::release(&entry)).await;
        }));
    }
}
fn summary(e: &Entry, base: &str) -> Value {
    let mut result = json!({"tunnel_id":e.id,"port":e.port,"label":e.label,"device_id":e.device_id,"path_mode":if e.preserve_path {"preserve"} else {"strip"},"remaining_seconds":e.expires.saturating_duration_since(Instant::now()).as_secs(),"requests":e.requests.load(Ordering::Relaxed),"response_bytes":e.bytes.load(Ordering::Relaxed),"active_connections":16-e.connections.available_permits(),"status":if e.ready {"active"} else {"connecting"}});
    if e.ready {
        result["public_url"] = json!(format!("{base}/p/{}/", e.token));
        result["base_path"] = json!(format!("/p/{}/", e.token));
    }
    result
}
pub(crate) fn observe_base(raw: &str) {
    let mut s = state();
    let base = normalize_base(raw).unwrap_or_default();
    if s.base != base {
        // A hostname change invalidates previously shared capabilities rather than
        // silently exposing them at another hostname. Owner can reapprove.
        clear(&mut s);
        s.enabled = false;
        s.base = base;
    }
}
pub(super) fn lookup(token: &str, gateway: u16) -> Option<(Entry, String)> {
    let mut s = state();
    expire(&mut s);
    if !s.enabled || s.base.is_empty() {
        return None;
    }
    s.entries
        .values()
        .find(|a| a.entry.ready && a.entry.token == token && valid_port(a.entry.port, gateway))
        .map(|a| (a.entry.clone(), s.base.clone()))
}
#[cfg(test)]
pub(super) fn test_entry(port: u16, preserve_path: bool) -> (Entry, watch::Sender<()>) {
    let (tx, rx) = watch::channel(());
    (
        Entry {
            id: "test".into(),
            token: "a".repeat(64),
            port,
            owner: "test".into(),
            label: "test".into(),
            expires: Instant::now() + Duration::from_secs(60),
            cancel: rx,
            requests: Arc::new(AtomicU64::new(0)),
            bytes: Arc::new(AtomicU64::new(0)),
            connections: Arc::new(tokio::sync::Semaphore::new(16)),
            preserve_path,
            device_id: None,
            peer_binding: None,
            ready: true,
        },
        tx,
    )
}
pub(crate) fn close_all() {
    let mut s = state();
    clear(&mut s);
    s.enabled = false;
    s.used.clear();
    s.dynamic_ports = false;
    s.device_id = None;
    s.peer_binding = None;
    s.base.clear();
    drop(s);
    super::remote::close_incoming();
}
pub(crate) fn definition() -> Value {
    json!({"name":"port_tunnel","title":"Temporary port preview","description":"Owner-approved temporary HTTP preview on the existing Global Gateway. When dynamic_ports is enabled, choose a development HTTP port directly; close and create a fresh mapping to change ports or reopen an expired preview. At most 5 active mappings across clients. Default 10 minutes; owner sets upper limit up to 24h. No implicit renewal. Capability URL is secret. Protected ports and the gateway are excluded. For paired devices both owners must approve the peer; legacy exact-port policies remain supported. Use path_mode=preserve for an app configured with the returned base_path; otherwise the prefix is stripped.","inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["create","list","status","close","capabilities"]},"port":{"type":"integer","minimum":1024,"maximum":65535},"device_id":{"type":"string","description":"Omit for local; use approved paired device ID for a remote target."},"duration_minutes":{"type":"integer","minimum":1,"maximum":1440},"label":{"type":"string","maxLength":80},"path_mode":{"type":"string","enum":["strip","preserve"],"default":"strip"},"tunnel_id":{"type":"string"}},"required":["action"],"additionalProperties":false},"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":true}})
}
pub(super) fn call(owner: &str, gateway: u16, args: &Value) -> Result<Value, String> {
    let mut s = state();
    expire(&mut s);
    let before = s.entries.len();
    let result = call_inner(&mut s, owner, gateway, args)?;
    let new_deadline = if s.entries.len() > before {
        result
            .get("tunnel_id")
            .and_then(Value::as_str)
            .and_then(|id| s.entries.get(id))
            .map(|a| a.entry.expires)
    } else {
        None
    };
    drop(s);
    if let Some(expires) = new_deadline {
        drop(crate::async_rt::spawn(async move {
            tokio::time::sleep_until(tokio::time::Instant::from_std(expires)).await;
            expire(&mut state());
        }));
    }
    Ok(result)
}

fn call_inner(
    s: &mut PortTunnelManager,
    owner: &str,
    gateway: u16,
    args: &Value,
) -> Result<Value, String> {
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    if args.as_object().is_none_or(|o| {
        o.keys().any(|k| {
            !matches!(
                k.as_str(),
                "action"
                    | "port"
                    | "duration_minutes"
                    | "label"
                    | "tunnel_id"
                    | "path_mode"
                    | "device_id"
            )
        })
    }) {
        return Err("INVALID_ARGUMENTS".into());
    }
    if action == "capabilities" {
        return Ok(
            json!({"enabled":s.enabled,"available":!s.base.is_empty(),"default_minutes":DEFAULT_MINUTES.min(s.minutes),"max_minutes":s.minutes,"hard_max_minutes":MAX_MINUTES,"max_active":MAX_ACTIVE,"active_count":s.entries.len(),"dynamic_ports":s.dynamic_ports,"allowed_ports":s.allowed,"remote_devices":true,"approved_device_id":s.device_id}),
        );
    }
    if !s.enabled || s.base.is_empty() {
        return Err("PORT_TUNNEL_DISABLED_OR_NO_HTTPS_GATEWAY".into());
    }
    match action {
        "create" => {
            let device_id = match args.get("device_id") {
                None => None,
                Some(v) => match v.as_str() {
                    Some("local" | "self") => None,
                    Some(id) if crate::lan_peer::identity::valid_device_id(id) => {
                        Some(id.to_owned())
                    }
                    _ => return Err("INVALID_DEVICE_ID".into()),
                },
            };
            if device_id != s.device_id {
                return Err("DEVICE_NOT_APPROVED".into());
            }
            let port = args
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| valid_port(*p, gateway) && (s.dynamic_ports || s.allowed.contains(p)))
                .ok_or("PORT_NOT_APPROVED")?;
            if let Some(a) = s
                .entries
                .values()
                .find(|a| a.entry.port == port && a.entry.owner == owner)
            {
                if !a.entry.ready {
                    return Err("PORT_TUNNEL_CONNECTING".into());
                }
                return Ok(summary(&a.entry, &s.base));
            }
            if s.entries.values().any(|a| a.entry.port == port) {
                return Err("PORT_ALREADY_MAPPED".into());
            }
            if !s.dynamic_ports && s.used.contains(&port) {
                return Err("PORT_LEASE_ALREADY_USED: owner must reapprove".into());
            }
            if s.entries.len() >= MAX_ACTIVE {
                return Err("PORT_TUNNEL_LIMIT".into());
            }
            let minutes = match args.get("duration_minutes") {
                Some(v) => v.as_u64().ok_or("INVALID_DURATION")?,
                None => DEFAULT_MINUTES.min(s.minutes),
            };
            if minutes == 0 || minutes > s.minutes || minutes > MAX_MINUTES {
                return Err("INVALID_DURATION".into());
            }
            let label = args
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            let preserve_path = match args.get("path_mode") {
                None => false,
                Some(v) if v.as_str() == Some("strip") => false,
                Some(v) if v.as_str() == Some("preserve") => true,
                _ => return Err("INVALID_PATH_MODE".into()),
            };
            let id = uuid::Uuid::new_v4().simple().to_string();
            let token = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            let (tx, rx) = watch::channel(());
            let expires = Instant::now() + Duration::from_secs(minutes * 60);
            let entry = Entry {
                id: id.clone(),
                token,
                port,
                owner: owner.into(),
                label,
                expires,
                cancel: rx,
                requests: Arc::new(AtomicU64::new(0)),
                bytes: Arc::new(AtomicU64::new(0)),
                connections: Arc::new(tokio::sync::Semaphore::new(16)),
                preserve_path,
                ready: device_id.is_none(),
                device_id,
                peer_binding: s.peer_binding.clone(),
            };
            let result = summary(&entry, &s.base);
            if !s.dynamic_ports {
                s.used.insert(port);
            }
            s.entries.insert(id.clone(), Active { entry, _cancel: tx });
            audit("port_tunnel_created", &id, port);
            Ok(result)
        }
        "list" => Ok(
            json!({"tunnels":s.entries.values().filter(|a|a.entry.owner==owner).map(|a|summary(&a.entry,&s.base)).collect::<Vec<_>>()}),
        ),
        "status" | "close" => {
            let id = args
                .get("tunnel_id")
                .and_then(Value::as_str)
                .ok_or("MISSING_TUNNEL_ID")?;
            let a = s
                .entries
                .get(id)
                .filter(|a| a.entry.owner == owner)
                .ok_or("TUNNEL_NOT_FOUND")?;
            if action == "status" {
                return Ok(summary(&a.entry, &s.base));
            }
            let port = a.entry.port;
            if let Some(a) = s.entries.remove(id) {
                release_peer(a);
            }
            audit("port_tunnel_closed", id, port);
            Ok(json!({"closed":true}))
        }
        _ => Err("UNKNOWN_ACTION".into()),
    }
}
#[cfg(feature = "desktop-ui")]
pub(crate) fn local_config(
    enabled: bool,
    minutes: u64,
    ports: Vec<u16>,
    device_id: Option<String>,
    dynamic_ports: bool,
) -> Result<Value, String> {
    if !(1..=MAX_MINUTES).contains(&minutes)
        || ports.len() > MAX_APPROVED
        || ports.iter().any(|p| !valid_port(*p, 0))
        || (enabled && !dynamic_ports && ports.is_empty())
        || (dynamic_ports && !ports.is_empty())
    {
        return Err("INVALID_PORT_TUNNEL_POLICY".into());
    }
    let binding = if enabled {
        device_id
            .as_deref()
            .map(|id| {
                super::remote::peer_binding(&crate::settings::AppSettings::load_or_default(), id)
                    .ok_or("PEER_NOT_ENABLED_OR_READONLY")
            })
            .transpose()?
    } else {
        None
    };
    let mut s = state();
    clear(&mut s);
    s.enabled = enabled;
    s.minutes = minutes;
    s.allowed = ports.into_iter().collect();
    s.dynamic_ports = enabled && dynamic_ports;
    s.used.clear();
    s.device_id = if enabled { device_id } else { None };
    s.peer_binding = binding;
    audit(
        if enabled {
            "port_tunnel_policy_enabled"
        } else {
            "port_tunnel_policy_revoked"
        },
        "device-policy",
        0,
    );
    drop(s);
    Ok(local_status())
}
#[cfg(feature = "desktop-ui")]
pub(crate) fn local_status() -> Value {
    let mut s = state();
    expire(&mut s);
    let mut result = json!({"enabled":s.enabled,"max_minutes":s.minutes,"max_active":MAX_ACTIVE,"dynamic_ports":s.dynamic_ports,"allowed_ports":s.allowed,"device_id":s.device_id,"public_base":s.base,"tunnels":s.entries.values().map(|a|summary(&a.entry,&s.base)).collect::<Vec<_>>()});
    drop(s);
    let settings = crate::settings::AppSettings::load_or_default();
    result["peers"] = json!(settings
        .lan_federation
        .paired_peers
        .iter()
        .filter(|p| super::remote::peer_enabled(&settings, &p.device_id))
        .map(|p| json!({"id":p.device_id,"name":p.device_name}))
        .collect::<Vec<_>>());
    result["incoming"] = super::remote::incoming_status();
    result
}
#[cfg(feature = "desktop-ui")]
pub(crate) fn local_close(id: &str) -> Value {
    let mut s = state();
    if let Some(a) = s.entries.remove(id) {
        audit("port_tunnel_closed", id, a.entry.port);
        release_peer(a);
    }
    drop(s);
    local_status()
}
pub(super) fn pending(id: &str, owner: &str) -> Option<Entry> {
    let mut s = state();
    expire(&mut s);
    s.entries
        .get(id)
        .filter(|a| !a.entry.ready && a.entry.owner == owner && a.entry.device_id.is_some())
        .map(|a| a.entry.clone())
}
pub(super) fn finish_remote(id: &str, owner: &str, success: bool) -> Result<Value, String> {
    let mut s = state();
    expire(&mut s);
    let base = s.base.clone();
    let entry = s
        .entries
        .get_mut(id)
        .filter(|a| !a.entry.ready && a.entry.owner == owner)
        .ok_or("PORT_TUNNEL_REVOKED")?;
    if !success {
        let port = entry.entry.port;
        if let Some(a) = s.entries.remove(id) {
            release_peer(a);
        }
        audit("port_tunnel_peer_connection_failed", id, port);
        return Err("PEER_PREVIEW_REJECTED_OR_UNREACHABLE".into());
    }
    entry.entry.ready = true;
    Ok(summary(&entry.entry, &base))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn manager() -> PortTunnelManager {
        PortTunnelManager {
            enabled: true,
            minutes: 10,
            base: "https://preview.example".into(),
            allowed: [3000, 3001, 3002, 3003, 3004, 3005].into_iter().collect(),
            ..PortTunnelManager::default()
        }
    }
    #[test]
    fn dynamic_ports_reuse_slots_without_reapproval_and_keep_owner_limits() {
        let mut m = manager();
        m.dynamic_ports = true;
        m.allowed.clear();
        for port in 4000..4005 {
            call_inner(&mut m, "a", 5173, &json!({"action":"create","port":port})).unwrap();
        }
        assert!(call_inner(&mut m, "b", 5173, &json!({"action":"create","port":4005})).is_err());
        assert!(call_inner(&mut m, "b", 5173, &json!({"action":"create","port":4000})).is_err());
        let first = m
            .entries
            .values()
            .find(|a| a.entry.port == 4000)
            .unwrap()
            .entry
            .clone();
        call_inner(
            &mut m,
            "a",
            5173,
            &json!({"action":"close","tunnel_id":first.id}),
        )
        .unwrap();
        let second =
            call_inner(&mut m, "a", 5173, &json!({"action":"create","port":4000})).unwrap();
        assert_ne!(second["tunnel_id"], first.id);
        assert_ne!(
            second["public_url"],
            format!("{}/p/{}/", m.base, first.token)
        );
        assert!(first.cancel.has_changed().is_err());
        let id = second["tunnel_id"].as_str().unwrap();
        m.entries.get_mut(id).unwrap().entry.expires = Instant::now() - Duration::from_secs(1);
        expire(&mut m);
        assert!(call_inner(&mut m, "a", 5173, &json!({"action":"create","port":4006})).is_ok());
        assert!(call_inner(&mut m, "a", 5173, &json!({"action":"create","port":3306})).is_err());
        assert!(call_inner(&mut m, "a", 5173, &json!({"action":"create","port":5173})).is_err());
        assert!(m.used.is_empty());
    }

    #[test]
    fn default_ttl_and_owner_scope_and_no_renewal() {
        let mut m = manager();
        let args = json!({"action":"create","port":3000});
        let a = call_inner(&mut m, "a", 5173, &args).unwrap();
        let id = a["tunnel_id"].as_str().unwrap();
        let deadline = m.entries[id].entry.expires;
        assert!(deadline.saturating_duration_since(Instant::now()) <= Duration::from_secs(600));
        assert!(deadline.saturating_duration_since(Instant::now()) > Duration::from_secs(590));
        let b = call_inner(&mut m, "a", 5173, &args).unwrap();
        assert_eq!(a["tunnel_id"], b["tunnel_id"]);
        assert_eq!(deadline, m.entries[id].entry.expires);
        assert!(call_inner(&mut m, "b", 5173, &args).is_err());
        assert!(call_inner(
            &mut m,
            "b",
            5173,
            &json!({"action":"status","tunnel_id":id})
        )
        .is_err());
        let rx = m.entries[id].entry.cancel.clone();
        call_inner(&mut m, "a", 5173, &json!({"action":"close","tunnel_id":id})).unwrap();
        assert!(rx.has_changed().is_err());
        assert!(call_inner(&mut m, "a", 5173, &args).is_err());
    }
    #[test]
    fn limit_and_expiry_and_disabled_policy() {
        let mut m = manager();
        assert!(call_inner(
            &mut m,
            "a",
            5173,
            &json!({"action":"create","port":3000,"duration_minutes":11})
        )
        .is_err());
        assert!(call_inner(
            &mut m,
            "a",
            5173,
            &json!({"action":"create","port":3000,"duration_minutes":0})
        )
        .is_err());
        assert!(call_inner(
            &mut m,
            "a",
            5173,
            &json!({"action":"create","port":3000,"duration_minutes":1441})
        )
        .is_err());
        assert!(call_inner(&mut m, "a", 5173, &json!({"action":"create","port":4000})).is_err());
        for p in 3000..3005 {
            call_inner(&mut m, "a", 5173, &json!({"action":"create","port":p})).unwrap();
        }
        assert!(call_inner(&mut m, "a", 5173, &json!({"action":"create","port":3005})).is_err());
        let id = m.entries.keys().next().unwrap().clone();
        let entry = &mut m.entries.get_mut(&id).unwrap().entry;
        let rx = entry.cancel.clone();
        entry.expires = Instant::now() - Duration::from_secs(1);
        expire(&mut m);
        assert_eq!(m.entries.len(), 4);
        assert!(rx.has_changed().is_err());
        clear(&mut m);
        m.enabled = false;
        assert!(call_inner(&mut m, "a", 5173, &json!({"action":"create","port":3005})).is_err());
    }
    #[test]
    fn port_policy_blocks_sensitive_and_self() {
        for p in [0, 22, 443, 2375, 3306, 5432, 6379, 28765, 5173] {
            assert!(!valid_port(p, 5173));
        }
        assert!(valid_port(3000, 5173));
    }
    #[test]
    fn base_must_be_https_root() {
        assert!(normalize_base("https://example.com/").is_some());
        for x in [
            "http://example.com",
            "https://example.com/mcp",
            "https://user@example.com",
            "https://localhost",
            "https://example.com/?x=1",
        ] {
            assert!(normalize_base(x).is_none());
        }
    }
}
