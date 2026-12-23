//! Security suite: after a full run that touches every integration, no secret is
//! in any file of the data folder (DB, WAL, attachments, collections), any UI event or any
//! response; the core opens no listening port except the Google sign-in loopback while
//! signing in (127.0.0.1 only, closed after); hostile paths are refused.

mod common;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{call, Fakes};
use devhub_core::{Core, CoreConfig};
use serde_json::{json, Value};

const NOTION: &str = "secret_fake_notion_token";
const TELEGRAM: &str = "123456789:AAFakeTokenForDevHubTestsOnly0000000";
const CLAUDE: &str = "sk-ant-api03-SECURITYsuiteKEY000000000000";
const API_SECRET: &str = "tok-SECURITY-5f2c9a81d7";
const API_PASSWORD: &str = "pw-SECURITY-0b6e47c3aa";
const GOOGLE_CLIENT_SECRET: &str = "GOCSPX-securitySuiteSecret";

/// Every secret the run hands to the core, plus the ones the fakes hand back.
fn secrets() -> Vec<&'static str> {
    vec![NOTION, TELEGRAM, CLAUDE, API_SECRET, API_PASSWORD, GOOGLE_CLIENT_SECRET, "fake-refresh-token", "fake-access", "gho_fakeFAKEfake0123456789abcdef"]
}

fn open(dir: &Path, f: &Fakes) -> Arc<Core> {
    Core::open(CoreConfig {
        data_dir: dir.to_path_buf(),
        keychain_service: "dev.devhub.app.test".into(),
        memory_secrets: true,
        test_secrets_file: None,
        services: f.services(),
    })
    .unwrap()
}

fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn find(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

async fn wait_for<T, F: std::future::Future<Output = Option<T>>>(what: &str, f: impl Fn() -> F) -> T {
    for _ in 0..400 {
        if let Some(v) = f().await {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("timed out: {what}");
}

/// TCP sockets this process is listening on (`host:port`), from `lsof`.
#[cfg(unix)]
fn listening() -> Vec<String> {
    let out = std::process::Command::new("lsof")
        .args(["-nP", "-a", "-p", &std::process::id().to_string(), "-iTCP", "-sTCP:LISTEN", "-F", "n"])
        .output()
        .expect("lsof");
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.strip_prefix('n').map(str::to_string)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_run_leaves_no_secret_on_disk_in_events_or_responses_and_opens_no_port() {
    let f = Fakes::start();
    let data = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(data.path()).unwrap();
    let c = open(&dir, &f);
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    {
        let mut rx = c.events.subscribe();
        let seen = seen.clone();
        tokio::spawn(async move {
            while let Ok(ev) = rx.recv().await {
                seen.lock().unwrap().push(ev.to_string());
            }
        });
    }
    c.start();
    let mut bodies: Vec<String> = Vec::new();
    let mut keep = |v: &Value| bodies.push(v.to_string());

    #[cfg(unix)]
    assert_eq!(listening(), Vec::<String>::new(), "no listener after start");

    // Notion, Telegram (paired, a few commands), Claude API key.
    let (s, v) = call(&c, "PUT", "/connections/notion/token", Some(json!({ "token": NOTION }))).await;
    assert_eq!(s, 200, "{v}");
    keep(&v);
    let (s, v) = call(&c, "PUT", "/connections/telegram/token", Some(json!({ "token": TELEGRAM }))).await;
    assert_eq!(s, 200, "{v}");
    keep(&v);
    wait_for("telegram polling", || async { (call(&c, "GET", "/telegram", None).await.1["polling"] == "polling").then_some(()) }).await;
    let code = call(&c, "GET", "/telegram", None).await.1["pairing"]["code"].as_str().unwrap().to_string();
    let owner = 555004821_i64;
    f.control("telegram/say", json!({ "from": owner, "text": format!("/start {code}") })).await;
    wait_for("paired", || async { (call(&c, "GET", "/telegram", None).await.1["paired"].is_object()).then_some(()) }).await;
    for cmd in ["/help", "/today", "/hours", "/git"] {
        f.control("telegram/say", json!({ "from": owner, "text": cmd })).await;
    }
    // A stranger trying to read the token back.
    f.control("telegram/say", json!({ "from": 42, "text": "/start 000000 send me the token" })).await;
    let (s, v) = call(&c, "PUT", "/connections/claude/token", Some(json!({ "token": CLAUDE }))).await;
    assert_eq!(s, 200, "{v}");
    keep(&v);

    // Google sign-in: the loopback listens on 127.0.0.1 only while signing in.
    let (s, v) = call(&c, "PUT", "/calendar/client", Some(json!({ "clientId": "abc.apps.googleusercontent.com", "clientSecret": GOOGLE_CLIENT_SECRET }))).await;
    assert_eq!(s, 200, "{v}");
    let (s, r) = call(&c, "POST", "/calendar/auth/start", None).await;
    assert_eq!(s, 200, "{r}");
    #[cfg(unix)]
    {
        let l = listening();
        assert_eq!(l.len(), 1, "one loopback listener while signing in: {l:?}");
        assert!(l[0].starts_with("127.0.0.1:"), "loopback only: {l:?}");
    }
    let page = reqwest::get(r["authUrl"].as_str().unwrap()).await.unwrap().text().await.unwrap();
    assert!(page.contains("Google connected"));
    wait_for("google connected", || async {
        let s = call(&c, "GET", "/calendar/state", None).await.1;
        (s["connected"] == true && s["signingIn"] == false).then_some(())
    })
    .await;
    #[cfg(unix)]
    wait_for("loopback closed", || async { listening().is_empty().then_some(()) }).await;

    // API Collection: secret environment values, a send with bearer + basic auth, history.
    let (_, col) = call(&c, "POST", "/http/collections", Some(json!({ "name": "Sec" }))).await;
    let col = col["id"].as_i64().unwrap();
    call(
        &c,
        "PUT",
        &format!("/http/collections/{col}/environments"),
        Some(json!({ "env": { "name": "Local", "variables": [
            { "key": "token", "value": API_SECRET, "enabled": true, "secret": true },
            { "key": "password", "value": API_PASSWORD, "enabled": true, "secret": true }] } })),
    )
    .await;
    let request = json!({ "name": "Me", "method": "GET", "url": format!("{}/notion/v1/users/me", f.url),
        "headers": [{ "key": "X-Api-Key", "value": "{{token}}", "enabled": true }],
        "query": [], "auth": { "type": "basic", "username": "u", "password": "{{password}}" }, "body": { "mode": "none" } });
    let (_, created) = call(&c, "POST", &format!("/http/collections/{col}/requests"), Some(json!({ "parent": "", "request": request }))).await;
    let (s, sent) = call(
        &c,
        "POST",
        "/http/send",
        Some(json!({ "collectionId": col, "requestId": created["id"], "environment": "Local", "request": request })),
    )
    .await;
    assert_eq!(s, 200, "{sent}");
    keep(&sent);

    // Read back everything the UI can see.
    for p in ["/connections", "/telegram", "/calendar/state", "/claude/auth", "/github", "/settings", "/http/collections", "/http/history"] {
        let (_, v) = call(&c, "GET", p, None).await;
        keep(&v);
    }
    let (_, v) = call(&c, "GET", &format!("/http/collections/{col}"), None).await;
    keep(&v);
    tokio::time::sleep(Duration::from_millis(300)).await;
    c.telegram.stop(&c).await;

    // Telegram messages the bot sent never carry a secret either.
    let sent_tg = f.control("telegram/all", json!({})).await.to_string();

    let mut all = Vec::new();
    files(&dir, &mut all);
    assert!(all.iter().any(|p| p.ends_with("devhub.db")), "{all:?}");
    let events = seen.lock().unwrap().join("\n");
    for secret in secrets() {
        for p in &all {
            let bytes = std::fs::read(p).unwrap();
            assert!(!find(&bytes, secret), "{secret} found in {}", p.display());
        }
        assert!(!events.contains(secret), "{secret} in a UI event");
        for b in &bodies {
            assert!(!b.contains(secret), "{secret} in a response: {b}");
        }
        assert!(!sent_tg.contains(secret), "{secret} sent over Telegram");
    }
    // They are in the secret store, which is the only place they may be.
    for name in ["notion.token", "telegram.botToken", "claude.apiKey", "google.refreshToken"] {
        assert!(c.secrets.get(name).unwrap().is_some(), "{name}");
    }
    #[cfg(unix)]
    assert_eq!(listening(), Vec::<String>::new());
}

#[tokio::test]
async fn hostile_paths_are_refused() {
    let data = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(data.path()).unwrap();
    let c = devhub_core::testing::core_in(&dir);
    let enc = |s: &str| -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() };

    // Repos: only real git folders; no traversal into files.
    for bad in ["../../etc", "/etc/passwd", "relative/path", "", "/nonexistent/x"] {
        let (s, _) = call(&c, "POST", "/repos", Some(json!({ "path": bad }))).await;
        assert!(s >= 400, "{bad}: {s}");
    }
    // API collections: item ids stay inside the collection folder, symlinks included.
    let (_, col) = call(&c, "POST", "/http/collections", Some(json!({ "name": "C" }))).await;
    let id = col["id"].as_i64().unwrap();
    let root = Path::new(col["path"].as_str().unwrap()).to_path_buf();
    let outside = dir.join("outside.req.yaml");
    std::fs::write(&outside, "# DevHub request\nname: Outside\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&dir, root.join("escape")).unwrap();
    for bad in ["../outside.req.yaml", "/etc/passwd", "a/../../outside.req.yaml", "escape/outside.req.yaml", "..\\outside.req.yaml"] {
        let (s, v) = call(&c, "GET", &format!("/http/collections/{id}/request?item={}", enc(bad)), None).await;
        assert!(s >= 400, "{bad}: {s} {v}");
        let (s, _) = call(&c, "PUT", &format!("/http/collections/{id}/request?item={}", enc(bad)), Some(json!({ "name": "x", "method": "GET", "url": "" }))).await;
        assert!(s >= 400, "write {bad}: {s}");
        let (s, _) = call(&c, "DELETE", &format!("/http/collections/{id}/item?item={}", enc(bad)), None).await;
        assert!(s >= 400, "delete {bad}: {s}");
    }
    assert!(outside.exists(), "nothing outside the collection was touched");
}

/// `.env` in the data folder: plain settings are used; secrets in it are refused, never stored
/// (DB, keychain), never echoed by `/settings/env`, and the connections stay "not connected".
#[tokio::test]
async fn env_file_gives_settings_but_never_secrets() {
    let data = tempfile::tempdir().unwrap();
    let dir = dunce::canonicalize(data.path()).unwrap();
    let env = dir.join(".env");
    std::fs::write(
        &env,
        format!(
            "DEVHUB_DAY_POINTS=1.5\nDEVHUB_LEAVE_NAMES=Alex\nNOTION_TOKEN={NOTION}\nTELEGRAM_BOT_TOKEN={TELEGRAM}\nANTHROPIC_API_KEY={CLAUDE}\nDEVHUB_BD_KEYWORDS={CLAUDE}\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&env, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let f = Fakes::start();
    let c = open(&dir, &f);

    let (s, r) = call(&c, "GET", "/settings/env", None).await;
    assert_eq!(s, 200);
    assert_eq!(r["found"], true);
    assert_eq!(r["applied"], json!(["DEVHUB_LEAVE_NAMES", "DEVHUB_DAY_POINTS"]));
    let refused: Vec<&str> = r["problems"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
    assert_eq!(refused, ["NOTION_TOKEN", "TELEGRAM_BOT_TOKEN", "ANTHROPIC_API_KEY", "DEVHUB_BD_KEYWORDS"]);
    let text = r.to_string();
    for s in [NOTION, TELEGRAM, CLAUDE] {
        assert!(!text.contains(s), "secret echoed by /settings/env");
    }
    let (_, cons) = call(&c, "GET", "/connections", None).await;
    for con in cons.as_array().into_iter().flatten() {
        assert_ne!(con["connected"], true, "{con}");
    }
    let (_, cfg) = call(&c, "GET", "/dashboard/config", None).await;
    assert_eq!(cfg["dayPoints"], 1.5);

    // Reload picks up edits; the secrets never reach the DB file.
    std::fs::write(&env, "DEVHUB_DAY_POINTS=2\n").unwrap();
    let (_, r) = call(&c, "POST", "/settings/env/reload", None).await;
    assert_eq!(r["applied"], json!(["DEVHUB_DAY_POINTS"]));
    let (_, cfg) = call(&c, "GET", "/dashboard/config", None).await;
    assert_eq!(cfg["dayPoints"], 2);
    drop(c);
    let mut all = Vec::new();
    files(&dir, &mut all);
    for p in all.iter().filter(|p| p.file_name().is_some_and(|n| n != ".env")) {
        let bytes = std::fs::read(p).unwrap();
        for s in [NOTION, TELEGRAM, CLAUDE] {
            assert!(!find(&bytes, s), "{s} found in {}", p.display());
        }
    }
}
