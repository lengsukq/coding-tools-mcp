//! A single-hop, mutually authenticated preview stream over the existing LAN gateway.
use super::{manager, secure_stream};
use crate::{
    lan_peer::{
        self,
        crypto::{random_hex_32, sign_peer_request},
    },
    settings::{AppSettings, PairedPeerConfig},
};
use axum::{
    body::Body,
    extract::Request,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::DuplexStream,
    net::TcpStream,
    sync::{watch, Semaphore},
};

const PATH: &str = "/api/lan/v1/port-preview";
const PROTOCOL: &str = "ctm-port-stream-v1";
const ACK: &str = "x-ctm-port-ack";
const MAX_SECONDS: u64 = 86400;
// Bound replay tombstones; retain them for the maximum possible lease duration.
const MAX_RECENT_LEASES: usize = 4096;

struct Lease {
    id: String,
    port: u16,
    expires: Instant,
    cancel: watch::Sender<()>,
    connections: Arc<Semaphore>,
}
#[derive(Default)]
struct Incoming {
    peer: Option<String>,
    peer_binding: Option<String>,
    minutes: u64,
    allowed: HashSet<u16>,
    dynamic_ports: bool,
    used: HashSet<u16>,
    closed: HashMap<String, Instant>,
    leases: HashMap<String, Lease>,
}
type IncomingRegistry = Arc<Mutex<Incoming>>;
static INCOMING: LazyLock<IncomingRegistry> = LazyLock::new(|| {
    Arc::new(Mutex::new(Incoming {
        minutes: 10,
        ..Incoming::default()
    }))
});
fn incoming() -> std::sync::MutexGuard<'static, Incoming> {
    INCOMING.lock().unwrap_or_else(|e| e.into_inner())
}
fn expire_incoming(s: &mut Incoming) {
    let now = Instant::now();
    s.closed.retain(|_, deadline| *deadline > now);
    let closed = &mut s.closed;
    s.leases.retain(|id, l| {
        let active = l.expires > now;
        if !active {
            closed.insert(id.clone(), now + Duration::from_secs(MAX_SECONDS));
            manager::audit("port_tunnel_peer_expired", id, l.port);
        }
        active
    });
}
#[cfg(feature = "desktop-ui")]
pub(super) fn incoming_status() -> Value {
    let mut s = incoming();
    expire_incoming(&mut s);
    json!({"peer_id":s.peer,"max_minutes":s.minutes,"max_active":manager::MAX_ACTIVE,"dynamic_ports":s.dynamic_ports,"allowed_ports":s.allowed,"leases":s.leases.values().map(|l|json!({"tunnel_id":l.id,"port":l.port,"remaining_seconds":l.expires.saturating_duration_since(Instant::now()).as_secs(),"active_connections":16-l.connections.available_permits()})).collect::<Vec<_>>()})
}
pub(super) fn close_incoming() {
    let mut s = incoming();
    s.leases.clear();
    s.peer = None;
    s.peer_binding = None;
    s.allowed.clear();
    s.dynamic_ports = false;
    s.used.clear();
    s.closed.clear();
}
pub(super) fn peer_enabled(settings: &AppSettings, id: &str) -> bool {
    settings.lan_federation.enabled
        && settings.lan_federation.trust_level == "full"
        && settings
            .lan_federation
            .paired_peers
            .iter()
            .any(|p| p.enabled && p.device_id == id)
}
#[cfg(feature = "desktop-ui")]
pub(super) fn peer_binding(settings: &AppSettings, id: &str) -> Option<String> {
    if !peer_enabled(settings, id) {
        return None;
    }

    let peer = settings
        .lan_federation
        .paired_peers
        .iter()
        .find(|p| p.device_id == id && p.enabled)?;
    let secret = lan_peer::get_peer_secret(id, Some(settings))?;
    Some(binding_for(peer, &secret))
}
fn binding_for(peer: &PairedPeerConfig, secret: &str) -> String {
    crate::util::hash::encode_hex_lower(&secure_stream::key(
        secret,
        &format!("{}\n{}", peer.device_id, peer.fingerprint),
        "owner-approval",
    ))
}
#[cfg(feature = "desktop-ui")]
pub(crate) fn configure_incoming(
    peer: Option<String>,
    minutes: u64,
    ports: Vec<u16>,
    dynamic_ports: bool,
) -> Result<Value, String> {
    if !(1..=1440).contains(&minutes)
        || ports.len() > 32
        || ports.iter().any(|p| !manager::valid_port(*p, 0))
        || (peer.is_some() && !dynamic_ports && ports.is_empty())
        || (dynamic_ports && !ports.is_empty())
    {
        return Err("INVALID_PEER_PREVIEW_POLICY".into());
    }
    let binding = peer
        .as_deref()
        .map(|id| {
            peer_binding(&AppSettings::load_or_default(), id).ok_or("PEER_NOT_ENABLED_OR_READONLY")
        })
        .transpose()?;
    let mut s = incoming();
    s.leases.clear();
    s.used.clear();
    s.closed.clear();
    s.dynamic_ports = peer.is_some() && dynamic_ports;
    s.peer = peer;
    s.peer_binding = binding;
    s.minutes = minutes;
    s.allowed = ports.into_iter().collect();
    drop(s);
    manager::audit("port_tunnel_peer_policy_changed", "incoming-policy", 0);
    Ok(incoming_status())
}
struct LeaseTicket {
    deadline: Instant,
    cancel: watch::Receiver<()>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}
fn reserve(
    s: &mut Incoming,
    peer: &str,
    id: &str,
    port: u16,
    seconds: u64,
    gateway: u16,
    prepare: bool,
) -> Result<LeaseTicket, &'static str> {
    expire_incoming(s);
    if s.peer.as_deref() != Some(peer)
        || (!s.dynamic_ports && !s.allowed.contains(&port))
        || !manager::valid_port(port, gateway)
        || seconds == 0
        || seconds > MAX_SECONDS
        || seconds > s.minutes * 60
    {
        return Err("PEER_PORT_NOT_APPROVED");
    }
    if !s.leases.contains_key(id) {
        if !prepare {
            return Err("PEER_PORT_PREPARE_REQUIRED");
        }
        if s.closed.contains_key(id) || s.closed.len() + s.leases.len() >= MAX_RECENT_LEASES {
            return Err("PEER_PORT_LEASE_CLOSED");
        }
        if (!s.dynamic_ports && s.used.contains(&port))
            || s.leases.values().any(|l| l.port == port)
            || s.leases.len() >= manager::MAX_ACTIVE
        {
            return Err("PEER_PORT_LEASE_USED_OR_LIMIT");
        }
        if !s.dynamic_ports {
            s.used.insert(port);
        }
        s.leases.insert(
            id.into(),
            Lease {
                id: id.into(),
                port,
                expires: Instant::now() + Duration::from_secs(seconds),
                cancel: watch::channel(()).0,
                connections: Arc::new(Semaphore::new(16)),
            },
        );
        manager::audit("port_tunnel_peer_reserved", id, port);
    }
    let l = s.leases.get(id).ok_or("PEER_PORT_LEASE_MISSING")?;
    if l.port != port {
        return Err("PEER_PORT_LEASE_MISMATCH");
    }
    let permit = l
        .connections
        .clone()
        .try_acquire_owned()
        .map_err(|_| "PEER_PORT_CONNECTION_LIMIT")?;
    Ok(LeaseTicket {
        deadline: l.expires.min(Instant::now() + Duration::from_secs(seconds)),
        cancel: l.cancel.subscribe(),
        _permit: permit,
    })
}
fn parse_path(path: &str) -> Option<(&str, u16, u64, &str)> {
    let mut fields = path.strip_prefix(&format!("{PATH}/"))?.split('/');
    let id = fields.next()?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let port = fields.next()?.parse().ok()?;
    let seconds = fields.next()?.parse().ok()?;
    let mode = fields.next()?;
    if fields.next().is_some()
        || seconds == 0
        || seconds > MAX_SECONDS
        || !matches!(mode, "prepare" | "stream" | "close")
    {
        return None;
    }
    Some((id, port, seconds, mode))
}
fn transcript(source: &str, target: &str, path: &str, nonce: &str) -> String {
    format!("{source}\n{target}\n{path}\n{nonce}")
}
fn proof(secret: &str, transcript: &str) -> String {
    crate::util::hash::encode_hex_lower(&secure_stream::key(secret, transcript, "ack"))
}
fn unchanged_peer(settings: &AppSettings, peer: &PairedPeerConfig, secret: &str) -> bool {
    peer_enabled(settings, &peer.device_id)
        && settings
            .lan_federation
            .paired_peers
            .iter()
            .any(|p| p.device_id == peer.device_id && p.fingerprint == peer.fingerprint)
        && lan_peer::get_peer_secret(&peer.device_id, Some(settings))
            .is_some_and(|s| crate::auth::constant_time_eq(s.as_bytes(), secret.as_bytes()))
}
async fn peer_revoked(peer: PairedPeerConfig, secret: String) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    loop {
        tick.tick().await;
        let peer = peer.clone();
        let secret = secret.clone();
        let ok = tokio::task::spawn_blocking(move || {
            unchanged_peer(&AppSettings::load_or_default(), &peer, &secret)
        })
        .await
        .unwrap_or(false);
        if !ok {
            return;
        }
    }
}
async fn stopped(ticket: &mut LeaseTicket) {
    if ticket.cancel.has_changed().is_err() || Instant::now() >= ticket.deadline {
        return;
    }
    tokio::select! {_=ticket.cancel.changed()=>{},_=tokio::time::sleep_until(tokio::time::Instant::from_std(ticket.deadline))=>{}}
}
pub(crate) async fn accept(
    settings: AppSettings,
    peer: PairedPeerConfig,
    secret: String,
    request: Request,
) -> Response {
    let revoked = peer_revoked(peer.clone(), secret.clone());
    accept_incoming(settings, peer, secret, request, INCOMING.clone(), revoked).await
}

async fn accept_incoming(
    settings: AppSettings,
    peer: PairedPeerConfig,
    secret: String,
    mut request: Request,
    registry: IncomingRegistry,
    revoked: impl std::future::Future<Output = ()> + Send + 'static,
) -> Response {
    if !peer_enabled(&settings, &peer.device_id)
        || request.headers().contains_key(header::TRANSFER_ENCODING)
        || request
            .headers()
            .get(header::CONTENT_LENGTH)
            .is_some_and(|v| v != "0")
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = request.uri().path().to_string();
    if request.uri().query().is_some() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some((id, port, seconds, mode)) = parse_path(&path) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if mode == "stream"
        && request
            .headers()
            .get(header::UPGRADE)
            .and_then(|v| v.to_str().ok())
            != Some(PROTOCOL)
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(nonce) = request
        .headers()
        .get(lan_peer::NONCE_HEADER)
        .and_then(|v| v.to_str().ok())
    else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let (local, _) = lan_peer::identity_from_settings(Some(&settings));
    let transcript = transcript(&peer.device_id, &local.device_id, &path, nonce);
    let ack = proof(&secret, &transcript);
    let binding = binding_for(&peer, &secret);
    if mode == "close" {
        let mut s = registry.lock().unwrap_or_else(|e| e.into_inner());
        expire_incoming(&mut s);
        if s.peer.as_deref() != Some(peer.device_id.as_str())
            || s.peer_binding.as_deref() != Some(binding.as_str())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
        if let Some(l) = s.leases.get(id) {
            if l.port != port {
                return StatusCode::FORBIDDEN.into_response();
            }
            s.leases.remove(id);
            s.closed
                .insert(id.into(), Instant::now() + Duration::from_secs(MAX_SECONDS));
            manager::audit("port_tunnel_peer_closed", id, port);
        } else if (s.dynamic_ports || s.allowed.contains(&port))
            && manager::valid_port(port, settings.global_gateway.local_port)
            && !s.closed.contains_key(id)
        {
            if s.closed.len() + s.leases.len() >= MAX_RECENT_LEASES {
                return StatusCode::TOO_MANY_REQUESTS.into_response();
            }
            // A delayed prepare for this ID must not resurrect a closed mapping.
            s.closed
                .insert(id.into(), Instant::now() + Duration::from_secs(MAX_SECONDS));
        }
        return ack_response(StatusCode::NO_CONTENT, &ack);
    }
    let mut ticket = {
        let mut s = registry.lock().unwrap_or_else(|e| e.into_inner());
        if s.peer_binding.as_deref() != Some(binding.as_str()) {
            return StatusCode::FORBIDDEN.into_response();
        }
        match reserve(
            &mut s,
            &peer.device_id,
            id,
            port,
            seconds,
            settings.global_gateway.local_port,
            mode == "prepare",
        ) {
            Ok(t) => t,
            Err(_) => return StatusCode::FORBIDDEN.into_response(),
        }
    };
    if mode == "prepare" {
        let deadline = ticket.deadline;
        let registry = registry.clone();
        let mut cancel = ticket.cancel.clone();
        tokio::spawn(async move {
            tokio::select! {
                _=cancel.changed()=>{},
                _=tokio::time::sleep_until(tokio::time::Instant::from_std(deadline))=>{
                    expire_incoming(&mut registry.lock().unwrap_or_else(|e|e.into_inner()));
                }
            }
        });
    }
    let stream = tokio::select! {biased;_=stopped(&mut ticket)=>return StatusCode::GONE.into_response(),r=tokio::time::timeout(Duration::from_secs(3),TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,port)))=>r};
    let Ok(Ok(stream)) = stream else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if mode == "prepare" {
        drop(stream);
        return ack_response(StatusCode::NO_CONTENT, &ack);
    }
    let upgrade = hyper::upgrade::on(&mut request);
    let send = secure_stream::key(&secret, &transcript, "target-to-source");
    let recv = secure_stream::key(&secret, &transcript, "source-to-target");
    tokio::spawn(async move {
        tokio::select! {
            biased;
            _=stopped(&mut ticket)=>{},
            _=revoked=>{},
            _=async move {if let Ok(wire)=upgrade.await{let _=secure_stream::bridge(stream,TokioIo::new(wire),send,recv).await;}}=>{}
        }
    });
    let mut response = ack_response(StatusCode::SWITCHING_PROTOCOLS, &ack);
    response
        .headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    response
        .headers_mut()
        .insert(header::UPGRADE, HeaderValue::from_static(PROTOCOL));
    response
}
fn ack_response(status: StatusCode, ack: &str) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(ACK, HeaderValue::from_str(ack).expect("hex proof"));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}
static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .http1_only()
        .connect_timeout(Duration::from_secs(2))
        .build()
        .expect("LAN preview client")
});

async fn signed_exchange(
    addr: std::net::SocketAddr,
    source: &str,
    target: &str,
    secret: &str,
    path: &str,
    mode: &str,
) -> Result<(reqwest::Response, String), String> {
    let nonce = random_hex_32();
    let ts = crate::util::time::unix_now_ms();
    let sig = sign_peer_request(secret, source, "GET", path, ts, &nonce, b"");
    let url = format!("http://{addr}{path}");
    let mut req = CLIENT.get(url).timeout(Duration::from_secs(5));
    if mode == "stream" {
        req = req
            .header(header::CONNECTION, "upgrade")
            .header(header::UPGRADE, PROTOCOL);
    }
    let resp = req
        .header(lan_peer::PEER_ID_HEADER, source)
        .header(lan_peer::HOP_HEADER, "1")
        .header(lan_peer::NONCE_HEADER, &nonce)
        .header(lan_peer::TIMESTAMP_HEADER, ts.to_string())
        .header(lan_peer::SIGNATURE_HEADER, sig)
        .send()
        .await
        .map_err(|_| "PEER_PREVIEW_UNREACHABLE")?;
    let transcript = transcript(source, target, path, &nonce);
    let ack = proof(secret, &transcript);
    let expected = if mode == "stream" {
        StatusCode::SWITCHING_PROTOCOLS
    } else {
        StatusCode::NO_CONTENT
    };
    if resp.status() != expected
        || (mode == "stream"
            && resp
                .headers()
                .get(header::UPGRADE)
                .and_then(|v| v.to_str().ok())
                != Some(PROTOCOL))
        || !resp
            .headers()
            .get(ACK)
            .is_some_and(|v| crate::auth::constant_time_eq(v.as_bytes(), ack.as_bytes()))
    {
        return Err("PEER_PREVIEW_REJECTED_OR_UNSUPPORTED".into());
    }
    Ok((resp, transcript))
}
pub(super) async fn prepare(entry: &manager::Entry) -> Result<(), String> {
    exchange(entry, "prepare").await.map(|_| ())
}
pub(super) async fn connect(entry: &manager::Entry) -> Result<DuplexStream, String> {
    exchange(entry, "stream")
        .await?
        .ok_or_else(|| "PEER_UPGRADE_FAILED".into())
}
pub(super) async fn release(entry: &manager::Entry) {
    let _ = exchange(entry, "close").await;
}
async fn exchange(entry: &manager::Entry, mode: &str) -> Result<Option<DuplexStream>, String> {
    let device = entry.device_id.as_deref().ok_or("REMOTE_DEVICE_REQUIRED")?;
    let device = device.to_owned();
    let (settings, peer, secret, source) = tokio::task::spawn_blocking(move || {
        let settings = AppSettings::load_or_default();
        if !peer_enabled(&settings, &device) {
            return Err("PEER_NOT_ENABLED_OR_READONLY");
        }
        let peer = settings
            .lan_federation
            .paired_peers
            .iter()
            .find(|p| p.device_id == device && p.enabled)
            .cloned()
            .ok_or("PEER_NOT_FOUND")?;
        let secret =
            lan_peer::get_peer_secret(&device, Some(&settings)).ok_or("PEER_SECRET_MISSING")?;
        let (local, _) = lan_peer::identity_from_settings(Some(&settings));
        Ok((settings, peer, secret, local.device_id))
    })
    .await
    .map_err(|_| "PEER_CONFIG_UNAVAILABLE")??;
    if entry.peer_binding.as_deref() != Some(binding_for(&peer, &secret).as_str()) {
        return Err("PEER_APPROVAL_STALE".into());
    }
    let seconds = if mode == "close" {
        1
    } else {
        entry
            .expires
            .saturating_duration_since(Instant::now())
            .as_secs()
    };
    if seconds == 0 {
        return Err("TUNNEL_EXPIRED".into());
    }
    let path = format!("{PATH}/{}/{}/{seconds}/{mode}", entry.id, entry.port);
    // Numeric, explicitly paired addresses only. No redirects, DNS or caller-specified hosts.
    let addresses: Vec<String> = std::iter::once(peer.host.clone())
        .chain(peer.addresses.clone())
        .collect();
    for host in &addresses {
        let Ok(ip) = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() else {
            continue;
        };
        if ip.is_loopback()
            || ip.is_unspecified()
            || !crate::local_network::is_allowed_peer_ip(
                ip,
                &settings.lan_federation.extra_subnets,
                &addresses,
            )
        {
            continue;
        }
        let (resp, transcript) = match signed_exchange(
            std::net::SocketAddr::new(ip, peer.port),
            &source,
            &peer.device_id,
            &secret,
            &path,
            mode,
        )
        .await
        {
            Ok(v) => v,
            Err(e) if e == "PEER_PREVIEW_UNREACHABLE" => continue,
            Err(e) => return Err(e),
        };
        if mode != "stream" {
            return Ok(None);
        }
        let wire = resp.upgrade().await.map_err(|_| "PEER_UPGRADE_FAILED")?;
        let (plain, bridge) = tokio::io::duplex(65536);
        let send = secure_stream::key(&secret, &transcript, "source-to-target");
        let recv = secure_stream::key(&secret, &transcript, "target-to-source");
        let mut cancel = entry.cancel.clone();
        let deadline = entry.expires;
        tokio::spawn(async move {
            tokio::select! {biased;
                _=cancel.changed()=>{},
                _=tokio::time::sleep_until(tokio::time::Instant::from_std(deadline))=>{},
                _=peer_revoked(peer,secret)=>{},
                _=secure_stream::bridge(bridge,wire,send,recv)=>{}
            }
        });
        return Ok(Some(plain));
    }
    Err("PEER_PREVIEW_UNREACHABLE".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn signed_peer_prepare_stream_close_roundtrip() {
        let source = "dev_preview_source";
        let target = "dev_preview_target";
        let secret = "isolated-test-pair-secret";
        let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = backend.local_addr().unwrap().port();
        let backend_task = tokio::spawn(async move {
            loop {
                let (mut s, _) = backend.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut request = [0; 5];
                    if s.read_exact(&mut request).await.is_ok() {
                        assert_eq!(&request, b"hello");
                        s.write_all(b"world").await.unwrap();
                        let mut data = [0; 1];
                        let _ = s.read(&mut data).await;
                    }
                });
            }
        });
        let peer = PairedPeerConfig {
            device_id: source.into(),
            device_name: "Fixture source".into(),
            fingerprint: "fixture-fingerprint".into(),
            os: String::new(),
            arch: String::new(),
            version: String::new(),
            host: "127.0.0.1".into(),
            port: 28765,
            addresses: vec![],
            enabled: true,
            paired_at_ms: 0,
        };
        let mut settings = AppSettings::default();
        settings.lan_federation.device_id = target.into();
        settings.lan_federation.enabled = true;
        settings.lan_federation.paired_peers = vec![peer.clone()];
        let registry = Arc::new(Mutex::new(Incoming {
            peer: Some(source.into()),
            peer_binding: Some(binding_for(&peer, secret)),
            minutes: 10,
            allowed: [port].into_iter().collect(),
            ..Incoming::default()
        }));
        let replay = Arc::new(lan_peer::crypto::ReplayGuard::default());
        let fixture = axum::Router::new().fallback(axum::routing::any(move |req: Request| {
            let (peer, settings, registry, replay) = (
                peer.clone(),
                settings.clone(),
                registry.clone(),
                replay.clone(),
            );
            async move {
                let h = req.headers();
                let nonce = h
                    .get(lan_peer::NONCE_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                let sig = h
                    .get(lan_peer::SIGNATURE_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                let ts = h
                    .get(lan_peer::TIMESTAMP_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                let now = crate::util::time::unix_now_ms();
                if h.get(lan_peer::PEER_ID_HEADER)
                    .and_then(|v| v.to_str().ok())
                    != Some(source)
                    || lan_peer::crypto::verify_peer_request_signature(
                        &lan_peer::crypto::PeerSignatureCheck {
                            peer_secret: secret,
                            caller_device_id: source,
                            method: "GET",
                            path_and_query: req.uri().path(),
                            timestamp_ms: ts,
                            nonce,
                            body: b"",
                            provided_signature: sig,
                            now_ms: now,
                        },
                    )
                    .is_err()
                    || !replay.check_and_record(source, nonce, now)
                {
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                accept_incoming(
                    settings,
                    peer,
                    secret.into(),
                    req,
                    registry,
                    std::future::pending(),
                )
                .await
            }
        }));
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            axum::serve(server, fixture).await.unwrap();
        });
        tokio::time::timeout(Duration::from_secs(8), async {
            let base = format!("{PATH}/{}/{port}/120", "a".repeat(32));
            assert!(signed_exchange(
                addr,
                source,
                target,
                secret,
                &format!("{base}/stream"),
                "stream"
            )
            .await
            .is_err());
            assert!(signed_exchange(
                addr,
                source,
                target,
                "wrong-secret",
                &format!("{base}/prepare"),
                "prepare"
            )
            .await
            .is_err());
            signed_exchange(
                addr,
                source,
                target,
                secret,
                &format!("{base}/prepare"),
                "prepare",
            )
            .await
            .unwrap();
            let (resp, transcript) = signed_exchange(
                addr,
                source,
                target,
                secret,
                &format!("{base}/stream"),
                "stream",
            )
            .await
            .unwrap();
            let wire = resp.upgrade().await.unwrap();
            let (mut plain, bridge) = tokio::io::duplex(65536);
            let send = secure_stream::key(secret, &transcript, "source-to-target");
            let recv = secure_stream::key(secret, &transcript, "target-to-source");
            let bridge_task = tokio::spawn(secure_stream::bridge(bridge, wire, send, recv));
            plain.write_all(b"hello").await.unwrap();
            let mut reply = [0; 5];
            plain.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"world");
            signed_exchange(
                addr,
                source,
                target,
                secret,
                &format!("{base}/close"),
                "close",
            )
            .await
            .unwrap();
            let mut byte = [0; 1];
            assert!(matches!(plain.read(&mut byte).await, Ok(0) | Err(_)));
            assert!(signed_exchange(
                addr,
                source,
                target,
                secret,
                &format!("{base}/prepare"),
                "prepare"
            )
            .await
            .is_err());
            bridge_task.abort();
        })
        .await
        .unwrap();
        server_task.abort();
        backend_task.abort();
    }
    #[test]
    fn dynamic_peer_ports_reuse_after_expiry_but_old_lease_cannot_resume() {
        let mut s = Incoming {
            peer: Some("paired-a".into()),
            minutes: 10,
            dynamic_ports: true,
            ..Incoming::default()
        };
        for port in 4000..4005 {
            let id = format!("{port:032x}");
            reserve(&mut s, "paired-a", &id, port, 600, 28765, true).unwrap();
        }
        assert!(reserve(&mut s, "paired-a", "extra", 4005, 600, 28765, true).is_err());
        assert!(reserve(&mut s, "other", "extra", 4005, 600, 28765, true).is_err());
        let id = format!("{:032x}", 4000);
        s.leases.get_mut(&id).unwrap().expires = Instant::now() - Duration::from_secs(1);
        expire_incoming(&mut s);
        assert!(reserve(&mut s, "paired-a", &id, 4000, 600, 28765, true).is_err());
        assert!(reserve(&mut s, "paired-a", "new", 4000, 600, 28765, true).is_ok());
        assert!(s.used.is_empty());
    }

    #[test]
    fn peer_lease_is_scoped_and_cannot_extend() {
        let mut s = Incoming {
            peer: Some("paired-a".into()),
            minutes: 10,
            allowed: [3000].into_iter().collect(),
            ..Incoming::default()
        };
        let id = "a".repeat(32);
        assert!(reserve(&mut s, "other", &id, 3000, 600, 28765, true).is_err());
        assert!(reserve(&mut s, "paired-a", &id, 3000, 601, 28765, true).is_err());
        assert!(reserve(&mut s, "paired-a", &id, 3000, 600, 28765, false).is_err());
        let t = reserve(&mut s, "paired-a", &id, 3000, 600, 28765, true).unwrap();
        let deadline = s.leases[&id].expires;
        let t2 = reserve(&mut s, "paired-a", &id, 3000, 600, 28765, false).unwrap();
        assert_eq!(deadline, t2.deadline);
        assert!(reserve(&mut s, "paired-a", &"b".repeat(32), 3000, 600, 28765, true).is_err());
        s.leases.clear();
        assert!(t.cancel.has_changed().is_err());
        assert!(reserve(&mut s, "paired-a", &id, 3000, 600, 28765, true).is_err());
    }
    #[test]
    fn signed_path_has_no_arbitrary_destination() {
        assert_eq!(
            parse_path(&format!("{PATH}/{}/3000/600/prepare", "a".repeat(32)))
                .unwrap()
                .1,
            3000
        );
        assert!(parse_path(&format!("{PATH}/{}/3000/600/extra", "a".repeat(32))).is_none());
        assert!(parse_path(&format!("{PATH}/{}/3000/86401/stream", "a".repeat(32))).is_none());
    }
}
