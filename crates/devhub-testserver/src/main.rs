//! DEV/TEST ONLY. Serves the DevHub core over HTTP on 127.0.0.1 so Playwright (Chromium + WebKit)
//! can drive the real Rust code. The desktop app never ships or starts this binary: in the app
//! the UI reaches the core through Tauri IPC and nothing listens on a port.
//!
//! Security rule 2: 127.0.0.1 only, a per-launch session token on every API/WebSocket call,
//! Host and Origin checked, no CORS headers.
//!
//! Env: DEVHUB_PORT, DEVHUB_SESSION_TOKEN (≥ 32 chars), DEVHUB_DATA_DIR, DEVHUB_KEYCHAIN_SERVICE,
//!      DEVHUB_ALLOWED_ORIGINS (comma list), DEVHUB_CLAUDE_SIDECAR_DIR, DEVHUB_CLAUDE_FAKE,
//!      DEVHUB_WEB_DIST (serve a built UI, for the perf suite),
//!      DEVHUB_FAKES_URL (fake Notion / Google / GitHub / Telegram for E2E).

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequest, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use base64::Engine;
use devhub_core::{Body, Core, CoreConfig};
use subtle::ConstantTimeEq;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

struct App {
    core: Arc<Core>,
    /// Perf suite: the `perf` build of the UI served from this folder.
    web: Option<PathBuf>,
    /// E2E: the fake-services server; `/api/telegram/fake/*` plays the phone side through it.
    fakes: Option<String>,
    token: String,
    hosts: HashSet<String>,
    origins: HashSet<String>,
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

/// The Claude sidecar from source (`DEVHUB_CLAUDE_SIDECAR_DIR` = apps/sidecar, set by
/// scripts/dev.mjs); `DEVHUB_CLAUDE_FAKE` swaps in the scripted agent (E2E).
fn claude_opts() -> devhub_core::claude::ClaudeOpts {
    let fake = env("DEVHUB_CLAUDE_FAKE").is_some();
    devhub_core::claude::ClaudeOpts {
        sidecar: env("DEVHUB_CLAUDE_SIDECAR_DIR")
            .map(|d| devhub_core::claude::sidecar::SidecarCmd::dev(std::path::Path::new(&d), fake)),
        fake_auth: fake,
        ..Default::default()
    }
}

#[tokio::main]
async fn main() {
    let port: u16 = env("DEVHUB_PORT").and_then(|p| p.parse().ok()).unwrap_or(4317);
    let token = env("DEVHUB_SESSION_TOKEN").expect("DEVHUB_SESSION_TOKEN is required");
    assert!(token.len() >= 32, "DEVHUB_SESSION_TOKEN must be at least 32 characters");
    let data_dir = PathBuf::from(env("DEVHUB_DATA_DIR").expect("DEVHUB_DATA_DIR is required"));
    // One DevHub per data folder (same rule as the app).
    let _lock = match devhub_core::lock::acquire(&data_dir) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(3);
        }
    };
    let core = Core::open(CoreConfig {
        data_dir,
        keychain_service: env("DEVHUB_KEYCHAIN_SERVICE")
            .unwrap_or_else(|| "dev.devhub.app.test".into()),
        memory_secrets: false,
        // E2E: secrets in a JSON file instead of the keychain (see TestFileStore).
        test_secrets_file: env("DEVHUB_TEST_SECRETS_FILE").map(Into::into),
        // E2E: the shared fake-services server (packages/fakes).
        services: match env("DEVHUB_FAKES_URL") {
            Some(f) => devhub_core::Services {
                notion_base: format!("{f}/notion"),
                notion_gap: std::time::Duration::ZERO,
                google: devhub_core::google::GoogleOpts {
                    endpoints: Some(devhub_core::google::oauth::Endpoints {
                        auth: format!("{f}/google/auth"),
                        token: format!("{f}/google/token"),
                        revoke: format!("{f}/google/revoke"),
                        api: format!("{f}/google/calendar/v3"),
                    }),
                    fake_consent: true,
                    client_id: Some("fake-desktop-client.apps.googleusercontent.com".into()),
                },
                github: devhub_core::github::GitHubOpts {
                    api_base: Some(format!("{f}/github")),
                    fake_gh: true,
                    fake_token: Some("gho_fakeFAKEfake0123456789abcdef".into()),
                },
                claude: claude_opts(),
                telegram: devhub_core::telegram::TelegramOpts { base: format!("{f}/telegram"), poll_timeout: 0, tick: std::time::Duration::from_millis(300), retry: std::time::Duration::from_millis(200) },
            },
            None => devhub_core::Services { claude: claude_opts(), ..Default::default() },
        },
    })
    .expect("open core");
    core.start();
    // E2E: "choose a folder" answers with this one.
    if let Some(dir) = env("DEVHUB_FAKE_FOLDER").map(PathBuf::from) {
        let _ = core.folder_picker.set(Box::new(move |done| done(Some(dir.clone()))));
    }

    let own = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let mut origins: HashSet<String> = own.iter().map(|h| format!("http://{h}")).collect();
    for o in env("DEVHUB_ALLOWED_ORIGINS").unwrap_or_default().split(',') {
        if !o.trim().is_empty() {
            origins.insert(o.trim().to_string());
        }
    }
    let app = Arc::new(App {
        core,
        fakes: env("DEVHUB_FAKES_URL"),
        web: env("DEVHUB_WEB_DIST").map(PathBuf::from),
        token,
        hosts: own.into_iter().collect(),
        origins,
    });

    let router = Router::new()
        .route("/api/{*rest}", any(api))
        .route("/ws", get(ws))
        // Attached files (20 MB as base64); the app has no such limit on IPC.
        .layer(axum::extract::DefaultBodyLimit::max(30_000_000))
        .fallback(get(web))
        .with_state(app);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind 127.0.0.1");
    println!("DEVHUB_READY port={port}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("serve");
}

fn deny(status: StatusCode, code: &str) -> Response {
    (status, Json(serde_json::json!({ "error": code }))).into_response()
}

/// Host, Origin and Sec-Fetch-Site checks (DNS rebinding, cross-site requests).
fn guard(app: &App, h: &HeaderMap) -> Option<Response> {
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !app.hosts.contains(&host.to_ascii_lowercase()) {
        return Some(deny(StatusCode::FORBIDDEN, "bad_host"));
    }
    if let Some(o) = h.get(header::ORIGIN) {
        if !o.to_str().is_ok_and(|o| app.origins.contains(o)) {
            return Some(deny(StatusCode::FORBIDDEN, "bad_origin"));
        }
    }
    if h.get("sec-fetch-site").is_some_and(|v| v == "cross-site") {
        return Some(deny(StatusCode::FORBIDDEN, "cross_site"));
    }
    None
}

fn token_ok(app: &App, given: Option<&str>) -> bool {
    given.is_some_and(|g| g.as_bytes().ct_eq(app.token.as_bytes()).into())
}

fn security_headers(r: &mut Response) {
    let h = r.headers_mut();
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("x-frame-options", "DENY"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        ("cache-control", "no-store"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
}

async fn api(State(app): State<Arc<App>>, req: Request) -> Response {
    let mut r = api_inner(&app, req).await;
    security_headers(&mut r);
    r
}

async fn api_inner(app: &Arc<App>, req: Request) -> Response {
    if let Some(r) = guard(app, req.headers()) {
        return r;
    }
    let given = req.headers().get("x-devhub-token").and_then(|v| v.to_str().ok());
    if !token_ok(app, given) {
        return deny(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let method: Method = req.method().clone();
    let uri: Uri = req.uri().clone();
    if let Some(action) = uri.path().strip_prefix("/api/telegram/fake/") {
        return fake_phone(app, &method, action, req).await;
    }
    let path = uri
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .strip_prefix("/api")
        .unwrap_or("/")
        .to_string();
    let Ok(bytes) = Bytes::from_request(req, &()).await else {
        return deny(StatusCode::PAYLOAD_TOO_LARGE, "too_large");
    };
    let body = if bytes.is_empty() {
        Body::None
    } else {
        match serde_json::from_slice(&bytes) {
            Ok(v) => Body::Json(v),
            Err(_) => Body::Json(serde_json::Value::Null),
        }
    };
    // Like an IPC call in the app, a request runs to the end even if the page goes away
    // (axum would otherwise drop the handler mid-write when the browser closes the page).
    let core = app.core.clone();
    let req = devhub_core::Request { method: method.to_string(), path, body };
    let Ok(res) = tokio::spawn(async move { core.handle(req).await }).await else {
        return deny(StatusCode::INTERNAL_SERVER_ERROR, "internal");
    };
    let status = StatusCode::from_u16(res.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if let Some(t) = res.text {
        let json = [(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))];
        return (status, json, t.get().to_string()).into_response();
    }
    match (res.json, res.raw) {
        (_, Some(raw)) => {
            let bytes = B64.decode(raw.data).unwrap_or_default();
            let mut r = (status, bytes).into_response();
            if let Ok(v) = HeaderValue::from_str(&raw.content_type) {
                r.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            if let Some(Ok(v)) = raw.disposition.as_deref().map(HeaderValue::from_str) {
                r.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            r
        }
        (Some(v), None) => (status, Json(v)).into_response(),
        (None, None) => status.into_response(),
    }
}

/// E2E only: `POST /api/telegram/fake/{say|tap}` and `GET /api/telegram/fake/sent` act as
/// the phone through the fake Telegram (fake-services). 404 when no fakes are configured.
async fn fake_phone(app: &App, method: &Method, action: &str, req: Request) -> Response {
    let Some(base) = &app.fakes else {
        return deny(StatusCode::NOT_FOUND, "not_found");
    };
    let ok = matches!((method.as_str(), action), ("POST", "say" | "tap") | ("GET", "sent"));
    if !ok {
        return deny(StatusCode::NOT_FOUND, "not_found");
    }
    let body = match Bytes::from_request(req, &()).await {
        Ok(b) if !b.is_empty() => b,
        _ => Bytes::from_static(b"{}"),
    };
    let res = reqwest::Client::new()
        .post(format!("{base}/_control/telegram/{action}"))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await;
    match res {
        Ok(r) => match r.json::<serde_json::Value>().await {
            Ok(v) => (StatusCode::OK, Json(v)).into_response(),
            Err(_) => deny(StatusCode::BAD_GATEWAY, "fakes"),
        },
        Err(_) => deny(StatusCode::BAD_GATEWAY, "fakes"),
    }
}

/// The built UI (perf suite only). Same CSP as the app, plus the dev-only HTTP/WS connection.
async fn web(State(app): State<Arc<App>>, headers: HeaderMap, uri: Uri) -> Response {
    let Some(root) = &app.web else {
        return deny(StatusCode::NOT_FOUND, "not_found");
    };
    if let Some(r) = guard(&app, &headers) {
        return r;
    }
    let rel = uri.path().trim_start_matches('/');
    let safe = !rel.split('/').any(|p| p == ".." || p.starts_with('.') || p.contains('\\'));
    let file = if safe && !rel.is_empty() { root.join(rel) } else { root.join("index.html") };
    let file = if file.is_file() { file } else { root.join("index.html") };
    let Ok(bytes) = tokio::fs::read(&file).await else {
        return deny(StatusCode::NOT_FOUND, "not_found");
    };
    let ct = match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "json" => "application/json",
        _ => "application/octet-stream",
    };
    let mut r = (StatusCode::OK, bytes).into_response();
    security_headers(&mut r);
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; frame-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        ),
    );
    r
}

async fn ws(State(app): State<Arc<App>>, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    if let Some(r) = guard(&app, &headers) {
        return r;
    }
    let protocols = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let given = protocols
        .split(',')
        .map(str::trim)
        .find_map(|p| p.strip_prefix("auth."));
    if !token_ok(&app, given) {
        return deny(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    up.protocols(["devhub.v1"]).on_upgrade(move |socket| relay(app, socket))
}

async fn relay(app: Arc<App>, mut socket: WebSocket) {
    let mut rx = app.core.events.subscribe();
    let hello = serde_json::json!({ "type": "hello", "serverTime": devhub_core::now_iso() });
    if socket.send(Message::Text(hello.to_string().into())).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(v) => {
                    if socket.send(Message::Text(v.to_string().into())).await.is_err() { break; }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            msg = socket.recv() => match msg {
                Some(Ok(Message::Text(t))) => {
                    if serde_json::from_str::<serde_json::Value>(t.as_str())
                        .ok()
                        .is_some_and(|v| v["type"] == "ping")
                    {
                        let pong = serde_json::json!({ "type": "pong", "at": devhub_core::now_iso() });
                        if socket.send(Message::Text(pong.to_string().into())).await.is_err() { break; }
                    }
                }
                Some(Ok(_)) => {}
                _ => break,
            },
        }
    }
}
