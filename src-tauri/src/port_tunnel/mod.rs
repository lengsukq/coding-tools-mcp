//! Reverse proxy for approved loopback HTTP ports. Never routes to arbitrary hosts.
mod manager;
pub(crate) mod remote;
mod secure_stream;
use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use std::{
    pin::Pin,
    sync::atomic::Ordering,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{mpsc, watch},
};

pub(crate) use manager::{close_all, definition, observe_base};
#[cfg(feature = "desktop-ui")]
pub(crate) use manager::{local_close, local_config, local_status};
#[cfg(feature = "desktop-ui")]
pub(crate) use remote::configure_incoming;

struct PendingRemote<'a> {
    id: &'a str,
    owner: &'a str,
}
impl Drop for PendingRemote<'_> {
    fn drop(&mut self) {
        let _ = manager::finish_remote(self.id, self.owner, false);
    }
}

pub(crate) async fn call(
    owner: &str,
    gateway: u16,
    args: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let result = manager::call(owner, gateway, args)?;
    if result["status"] != "connecting" || args["action"] != "create" {
        return Ok(result);
    }
    let id = result["tunnel_id"].as_str().ok_or("INVALID_TUNNEL_ID")?;
    let entry = manager::pending(id, owner).ok_or("PORT_TUNNEL_REVOKED")?;
    let _pending = PendingRemote { id, owner };
    let mut cancel = entry.cancel.clone();
    let success = tokio::select! {biased;
        _=cancel.changed()=>false,
        r=tokio::time::timeout(Duration::from_secs(12),remote::prepare(&entry))=>r.is_ok_and(|r|r.is_ok())
    };
    manager::finish_remote(id, owner, success)
}

fn error(status: StatusCode) -> Response {
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; sandbox",
            ),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        "Port preview unavailable",
    )
        .into_response()
}
struct Frames {
    rx: mpsc::Receiver<Result<Bytes, std::io::Error>>,
    deadline: std::time::Instant,
    cancel: watch::Receiver<()>,
    shutdown: watch::Receiver<bool>,
    stopped: bool,
}
impl futures_core::Stream for Frames {
    type Item = Result<Bytes, std::io::Error>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.stopped {
            return Poll::Ready(None);
        }
        if *self.shutdown.borrow()
            || self.cancel.has_changed().is_err()
            || std::time::Instant::now() >= self.deadline
        {
            self.stopped = true;
            self.rx.close();
            return Poll::Ready(Some(Err(std::io::Error::other(
                "Port preview expired or revoked",
            ))));
        }
        self.rx.poll_recv(cx)
    }
}
async fn ended(entry: &mut manager::Entry, shutdown: &mut watch::Receiver<bool>) {
    if *shutdown.borrow() || entry.cancel.has_changed().is_err() {
        return;
    }
    tokio::select! { _=entry.cancel.changed()=>{}, _=shutdown.changed()=>{}, _=tokio::time::sleep_until(tokio::time::Instant::from_std(entry.expires))=>{} }
}
fn request_header_allowed(name: &str) -> bool {
    matches!(
        name,
        "accept"
            | "accept-language"
            | "content-type"
            | "content-length"
            | "range"
            | "if-range"
            | "if-none-match"
            | "if-modified-since"
            | "user-agent"
            | "sec-websocket-key"
            | "sec-websocket-version"
            | "sec-websocket-protocol"
    )
}
fn response_header_allowed(name: &str) -> bool {
    matches!(
        name,
        "content-type"
            | "content-length"
            | "content-encoding"
            | "content-range"
            | "accept-ranges"
            | "etag"
            | "last-modified"
            | "sec-websocket-accept"
            | "sec-websocket-protocol"
    )
}
fn filter_headers(headers: &mut HeaderMap, allowed: fn(&str) -> bool) {
    let denied: Vec<_> = headers
        .keys()
        .filter(|name| !allowed(name.as_str()))
        .cloned()
        .collect();
    for name in denied {
        headers.remove(name);
    }
}
fn safe_suffix(raw: &str) -> bool {
    let p = raw.split('?').next().unwrap_or("");
    let lower = p.to_ascii_lowercase();
    p.starts_with('/')
        && !p.starts_with("//")
        && !p.contains('\\')
        && !lower.contains("%2f")
        && !lower.contains("%5c")
        && !lower.contains("%2e")
        && !p.split('/').any(|s| matches!(s, "." | ".."))
}
fn rewritten_location(raw: &str, port: u16, suffix: &str, prefix: &str) -> Option<String> {
    let local = reqwest::Url::parse(&format!("http://127.0.0.1:{port}{suffix}")).ok()?;
    let dest = local.join(raw).ok()?;
    if dest.origin() != local.origin() || !dest.username().is_empty() || dest.password().is_some() {
        return None;
    }
    let mut out = if dest.path().starts_with(&format!("{prefix}/")) {
        dest.path().to_string()
    } else {
        format!("{prefix}{}", dest.path())
    };
    if let Some(q) = dest.query() {
        out.push('?');
        out.push_str(q);
    }
    if let Some(f) = dest.fragment() {
        out.push('#');
        out.push_str(f);
    }
    Some(out)
}
fn security_headers(headers: &mut HeaderMap, base: &str, prefix: &str) {
    // Opaque origin: never allow-same-origin, popups, top navigation, forms or workers.
    // Only the capability path may load active subresources; no service-worker scope.
    let src = format!("{base}{prefix}/");
    let ws = src.replacen("https://", "wss://", 1);
    let csp=format!("sandbox allow-scripts; default-src 'none'; script-src {src} 'unsafe-inline' 'unsafe-eval'; style-src {src} 'unsafe-inline'; img-src {src} data: blob:; font-src {src} data:; media-src {src} blob:; connect-src {src} {ws}; frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'");
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_str(&csp)
            .unwrap_or(HeaderValue::from_static("sandbox; default-src 'none'")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, private"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("null"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type, range"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("cross-origin"),
    );
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=(), usb=()"),
    );
}
pub(crate) async fn proxy(
    gateway: u16,
    shutdown: watch::Receiver<bool>,
    request: Request,
) -> Response {
    let Some((token, _)) = request
        .uri()
        .path()
        .strip_prefix("/p/")
        .and_then(|p| p.split_once('/'))
    else {
        return error(StatusCode::NOT_FOUND);
    };
    let token = token.to_owned();
    if *shutdown.borrow() || token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return error(StatusCode::NOT_FOUND);
    }
    let Some((entry, base)) = manager::lookup(&token, gateway) else {
        return error(StatusCode::NOT_FOUND);
    };
    proxy_entry(entry, base, shutdown, request).await
}

async fn proxy_entry(
    mut entry: manager::Entry,
    base: String,
    mut shutdown: watch::Receiver<bool>,
    mut request: Request,
) -> Response {
    if entry.cancel.has_changed().is_err()
        || *shutdown.borrow()
        || std::time::Instant::now() >= entry.expires
    {
        return error(StatusCode::GONE);
    }
    let token = entry.token.clone();
    let Some(authority) = base.strip_prefix("https://") else {
        return error(StatusCode::NOT_FOUND);
    };
    if !request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .or_else(|| request.uri().authority().map(|v| v.as_str()))
        .is_some_and(|h| h.eq_ignore_ascii_case(authority))
    {
        return error(StatusCode::NOT_FOUND);
    }
    let prefix = format!("/p/{token}");
    let path = request
        .uri()
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("");
    let Some(suffix) = path.strip_prefix(&prefix) else {
        return error(StatusCode::BAD_REQUEST);
    };
    // A trailing slash is required so relative SPA assets remain inside the capability.
    if suffix.is_empty() {
        return error(StatusCode::NOT_FOUND);
    }
    if !safe_suffix(suffix) {
        return error(StatusCode::BAD_REQUEST);
    }
    let suffix = suffix.to_string();
    if request
        .headers()
        .get(header::ORIGIN)
        .is_some_and(|o| o != "null")
        || request.headers().contains_key("service-worker")
        || request
            .headers()
            .get("sec-fetch-dest")
            .is_some_and(|v| v == "serviceworker" || v == "worker" || v == "sharedworker")
    {
        return error(StatusCode::FORBIDDEN);
    }
    if request.method() == Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        security_headers(res.headers_mut(), &base, &prefix);
        return res;
    }
    if !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) {
        return error(StatusCode::METHOD_NOT_ALLOWED);
    }
    let Ok(permit) = entry.connections.clone().try_acquire_owned() else {
        return error(StatusCode::TOO_MANY_REQUESTS);
    };
    let ws = request.method() == Method::GET
        && request
            .headers()
            .get(header::UPGRADE)
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let down_upgrade = ws.then(|| hyper::upgrade::on(&mut request));
    let port = entry.port;
    let target = format!("127.0.0.1:{port}");
    let mut end_entry = entry.clone();
    let mut end_shutdown = shutdown.clone();
    trait PreviewIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
    impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> PreviewIo for T {}
    let connection = tokio::select! {
        _=ended(&mut end_entry,&mut end_shutdown)=>return error(StatusCode::GONE),
        r=tokio::time::timeout(Duration::from_secs(12),async {
            if entry.device_id.is_some(){
                remote::connect(&entry).await.map(|s|Box::new(s) as Box<dyn PreviewIo>)
            }else{
                TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,port)).await.map(|s|Box::new(s) as Box<dyn PreviewIo>).map_err(|_|"LOCAL_PORT_UNREACHABLE".into())
            }
        })=>r,
    };
    let Ok(Ok(stream)) = connection else {
        return error(StatusCode::BAD_GATEWAY);
    };
    let Ok((mut sender, conn)) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await
    else {
        return error(StatusCode::BAD_GATEWAY);
    };
    let mut driver_entry = entry.clone();
    let mut driver_shutdown = shutdown.clone();
    tokio::spawn(async move {
        tokio::select! {_=ended(&mut driver_entry,&mut driver_shutdown)=>{},_=conn.with_upgrades()=>{}}
    });
    let (mut parts, body) = request.into_parts();
    let upstream_path = if entry.preserve_path {
        format!("{prefix}{suffix}")
    } else {
        suffix.clone()
    };
    let Ok(uri) = upstream_path.parse::<Uri>() else {
        return error(StatusCode::BAD_REQUEST);
    };
    parts.uri = uri;
    parts.version = axum::http::Version::HTTP_11;
    filter_headers(&mut parts.headers, request_header_allowed);
    // Do not send Gateway cookies, bearer token, MCP session, forwarded headers,
    // referer (contains capability), or browser identity to the target.
    parts.headers.insert(
        header::HOST,
        HeaderValue::from_str(&target).expect("loopback host"),
    );
    if ws {
        parts
            .headers
            .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        parts
            .headers
            .insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        parts
            .headers
            .insert(header::ORIGIN, HeaderValue::from_static("null"));
    }
    entry.requests.fetch_add(1, Ordering::Relaxed);
    let result = tokio::select! {_=ended(&mut entry,&mut shutdown)=>return error(StatusCode::GONE),r=sender.send_request(hyper::Request::from_parts(parts,body))=>r};
    let Ok(mut upstream) = result else {
        return error(StatusCode::BAD_GATEWAY);
    };
    if upstream.status() == StatusCode::SWITCHING_PROTOCOLS {
        let Some(down) = down_upgrade else {
            return error(StatusCode::BAD_GATEWAY);
        };
        if !upstream
            .headers()
            .get(header::UPGRADE)
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
        {
            return error(StatusCode::BAD_GATEWAY);
        }
        let up = hyper::upgrade::on(&mut upstream);
        let (mut parts, _) = upstream.into_parts();
        filter_headers(&mut parts.headers, response_header_allowed);
        parts
            .headers
            .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        parts
            .headers
            .insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        security_headers(&mut parts.headers, &base, &prefix);
        tokio::spawn(async move {
            let _permit = permit;
            tokio::select! {_=ended(&mut entry,&mut shutdown)=>{},_=async move{
                if let Ok((d,u))=tokio::try_join!(down,up){let mut d=TokioIo::new(d);let mut u=TokioIo::new(u);let _=tokio::io::copy_bidirectional(&mut d,&mut u).await;}
            }=>{}}
        });
        return Response::from_parts(parts, Body::empty());
    }
    let (mut parts, mut body) = upstream.into_parts();
    let location = parts
        .headers
        .get(header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    filter_headers(&mut parts.headers, response_header_allowed);
    if !parts.headers.contains_key(header::CONTENT_TYPE) {
        parts.headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/plain; charset=utf-8"),
        );
    }
    if let Some(location) = location {
        let Some(loc) = rewritten_location(&location, port, &upstream_path, &prefix)
            .and_then(|s| HeaderValue::from_str(&s).ok())
        else {
            return error(StatusCode::BAD_GATEWAY);
        };
        parts.headers.insert(header::LOCATION, loc);
    }
    // Upstream cookies are intentionally discarded: a shared origin is not a
    // safe place to expose application cookies or service workers.
    security_headers(&mut parts.headers, &base, &prefix);
    let (tx, rx) = mpsc::channel(4);
    let frames = Frames {
        rx,
        deadline: entry.expires,
        cancel: entry.cancel.clone(),
        shutdown: shutdown.clone(),
        stopped: false,
    };
    tokio::spawn(async move {
        let _permit = permit;
        loop {
            tokio::select! {biased;_=ended(&mut entry,&mut shutdown)=>break,_=tx.closed()=>break,frame=body.frame()=>{
                match frame {
                    Some(Ok(frame))=>{if let Ok(bytes)=frame.into_data(){entry.bytes.fetch_add(bytes.len() as u64,Ordering::Relaxed);tokio::select!{_=ended(&mut entry,&mut shutdown)=>break,r=tx.send(Ok(bytes))=>if r.is_err(){break;}}}},
                    Some(Err(e))=>{let _=tx.try_send(Err(std::io::Error::other(e)));break;},
                    None=>break
                }
            }}
        }
    });
    Response::from_parts(parts, Body::from_stream(frames))
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn websocket_upgrade_is_bidirectional_and_revocation_closes_it() {
        let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = backend.local_addr().unwrap().port();
        let upstream =
            axum::Router::new().fallback(axum::routing::any(|mut request: Request| async move {
                assert_eq!(request.uri().to_string(), "/hmr?token=test");
                assert_eq!(request.headers()[header::ORIGIN], "null");
                assert_eq!(request.headers()["sec-websocket-protocol"], "vite-hmr");
                let upgrade = hyper::upgrade::on(&mut request);
                tokio::spawn(async move {
                    let mut wire = TokioIo::new(upgrade.await.unwrap());
                    let mut bytes = [0; 3];
                    wire.read_exact(&mut bytes).await.unwrap();
                    assert_eq!(&bytes, b"HMR");
                    wire.write_all(b"ACK").await.unwrap();
                    let mut byte = [0; 1];
                    let _ = wire.read(&mut byte).await;
                });
                (
                    StatusCode::SWITCHING_PROTOCOLS,
                    [
                        (header::CONNECTION, "upgrade"),
                        (header::UPGRADE, "websocket"),
                        (
                            "sec-websocket-accept".parse().unwrap(),
                            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=",
                        ),
                        ("sec-websocket-protocol".parse().unwrap(), "vite-hmr"),
                    ],
                )
                    .into_response()
            }));
        let upstream_task = tokio::spawn(async move {
            axum::serve(backend, upstream).await.unwrap();
        });
        let frontend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let frontend_port = frontend.local_addr().unwrap().port();
        let (entry, grant) = manager::test_entry(port, false);
        let token = entry.token.clone();
        let (_shutdown_tx, shutdown) = watch::channel(false);
        let app = axum::Router::new().fallback(axum::routing::any(move |req: Request| {
            let entry = entry.clone();
            let shutdown = shutdown.clone();
            async move { proxy_entry(entry, "https://preview.example".into(), shutdown, req).await }
        }));
        let frontend_task = tokio::spawn(async move {
            axum::serve(frontend, app).await.unwrap();
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            let resp = reqwest::Client::builder()
                .no_proxy()
                .http1_only()
                .build()
                .unwrap()
                .get(format!(
                    "http://127.0.0.1:{frontend_port}/p/{token}/hmr?token=test"
                ))
                .header(header::HOST, "preview.example")
                .header(header::ORIGIN, "null")
                .header(header::CONNECTION, "upgrade")
                .header(header::UPGRADE, "websocket")
                .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                .header("sec-websocket-version", "13")
                .header("sec-websocket-protocol", "vite-hmr")
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);
            assert_eq!(resp.headers()["sec-websocket-protocol"], "vite-hmr");
            let mut wire = resp.upgrade().await.unwrap();
            wire.write_all(b"HMR").await.unwrap();
            let mut reply = [0; 3];
            wire.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply, b"ACK");
            drop(grant);
            let mut data = [0; 1];
            assert!(matches!(wire.read(&mut data).await, Ok(0) | Err(_)));
        })
        .await
        .unwrap();
        frontend_task.abort();
        upstream_task.abort();
    }

    #[tokio::test]
    async fn spa_preserved_prefix_routes_assets_and_rewrites_redirects_once() {
        let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = backend.local_addr().unwrap().port();
        let (entry, _grant) = manager::test_entry(port, true);
        let prefix = format!("/p/{}", entry.token);
        let upstream_prefix = prefix.clone();
        let app = axum::Router::new().fallback(axum::routing::any(move |req: Request| {
            let expected = upstream_prefix.clone();
            async move {
                assert!(req.uri().path().starts_with(&expected));
                if req.uri().path().ends_with("/redirect") {
                    (
                        StatusCode::FOUND,
                        [(header::LOCATION, format!("{expected}/app/profile"))],
                    )
                        .into_response()
                } else {
                    (
                        StatusCode::OK,
                        [(header::CONTENT_TYPE, "application/javascript")],
                        req.uri().to_string(),
                    )
                        .into_response()
                }
            }
        }));
        let task = tokio::spawn(async move {
            axum::serve(backend, app).await.unwrap();
        });
        let (_shutdown_tx, shutdown) = watch::channel(false);
        let req = Request::builder()
            .uri(format!("{prefix}/src/main.ts?import"))
            .header(header::HOST, "preview.example")
            .header(header::ORIGIN, "null")
            .body(Body::empty())
            .unwrap();
        let response = proxy_entry(
            entry.clone(),
            "https://preview.example".into(),
            shutdown.clone(),
            req,
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 4096)
                .await
                .unwrap(),
            format!("{prefix}/src/main.ts?import")
        );
        let req = Request::builder()
            .uri(format!("{prefix}/redirect"))
            .header(header::HOST, "preview.example")
            .body(Body::empty())
            .unwrap();
        let response = proxy_entry(
            entry.clone(),
            "https://preview.example".into(),
            shutdown.clone(),
            req,
        )
        .await;
        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(
            response.headers()[header::LOCATION],
            format!("{prefix}/app/profile")
        );
        let req = Request::builder()
            .uri(format!("{prefix}/worker.js"))
            .header(header::HOST, "preview.example")
            .header("service-worker", "script")
            .body(Body::empty())
            .unwrap();
        let response = proxy_entry(entry, "https://preview.example".into(), shutdown, req).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        task.abort();
    }
    #[tokio::test]
    async fn streaming_proxy_strips_credentials_and_forwards_path() {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let app = axum::Router::new().fallback(axum::routing::any(|request: Request| async move {
            assert!(!request.headers().contains_key(header::AUTHORIZATION));
            assert!(!request.headers().contains_key(header::COOKIE));
            assert!(!request.headers().contains_key("mcp-session-id"));
            let path = request.uri().to_string();
            let body = axum::body::to_bytes(request.into_body(), 1024)
                .await
                .unwrap();
            (
                [
                    (header::SET_COOKIE, "danger=1; Path=/"),
                    (header::CONTENT_TYPE, "text/plain"),
                ],
                format!("{path}:{}", String::from_utf8_lossy(&body)),
            )
                .into_response()
        }));
        let task = tokio::spawn(async move {
            let _ = axum::serve(socket, app).await;
        });
        let (entry, _grant) = manager::test_entry(port, false);
        let (_shutdown_tx, shutdown) = watch::channel(false);
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("/p/{}/api?x=1", entry.token))
            .header(header::HOST, "preview.example")
            .header(header::ORIGIN, "null")
            .header(header::COOKIE, "secret=1")
            .header(header::AUTHORIZATION, "Bearer secret")
            .header("mcp-session-id", "secret")
            .body(Body::from("hello"))
            .unwrap();
        let resp = proxy_entry(entry, "https://preview.example".into(), shutdown, req).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert!(!resp.headers().contains_key(header::SET_COOKIE));
        assert!(resp.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .contains("sandbox allow-scripts"));
        assert_eq!(
            axum::body::to_bytes(resp.into_body(), 1024).await.unwrap(),
            "/api?x=1:hello"
        );
        task.abort();
    }
    #[tokio::test]
    async fn revoked_buffer_does_not_release_queued_bytes() {
        let (tx, rx) = mpsc::channel(4);
        let (grant, cancel) = watch::channel(());
        let (_shutdown_tx, shutdown) = watch::channel(false);
        tx.send(Ok(Bytes::from_static(b"secret"))).await.unwrap();
        drop(grant);
        let body = Body::from_stream(Frames {
            rx,
            deadline: std::time::Instant::now() + Duration::from_secs(60),
            cancel,
            shutdown,
            stopped: false,
        });
        assert!(axum::body::to_bytes(body, 1024).await.is_err());
    }
    #[test]
    fn redirect_is_confined() {
        assert_eq!(
            rewritten_location("/assets/x", 5173, "/abc", "/p/token").as_deref(),
            Some("/p/token/assets/x")
        );
        assert!(rewritten_location("https://example.com/", 5173, "/", "/p/token").is_none());
    }
    #[test]
    fn security_policy_has_opaque_origin() {
        let mut h = HeaderMap::new();
        security_headers(&mut h, "https://example.com", "/p/token");
        let c = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(c.contains("sandbox allow-scripts"));
        assert!(!c.contains("allow-same-origin"));
        assert!(c.contains("worker-src 'none'"));
        assert!(!request_header_allowed("authorization"));
        assert!(!request_header_allowed("cookie"));
        assert!(!response_header_allowed("set-cookie"));
    }
    #[test]
    fn no_path_escape() {
        for p in ["//mcp", "/../mcp", "/%2e%2e/mcp", "/a%2fb", "/a\\b"] {
            assert!(!safe_suffix(p));
        }
        assert!(safe_suffix("/src/main.ts?x=1"));
    }
}
