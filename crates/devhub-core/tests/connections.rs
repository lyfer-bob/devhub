//! Port of the old Node connections.test.ts: the Connections page API, now in the core, plus
//! migrations on a real file and data carried over from a Node-migrated database.

mod common;

use std::sync::{Arc, Mutex};

use common::call;
use devhub_core::Core;
use serde_json::{json, Value};

fn setup(fake_local: bool) -> (Arc<Core>, tempfile::TempDir, Arc<Mutex<Vec<Value>>>) {
    let data = tempfile::tempdir().unwrap();
    let mut services = devhub_core::Services::default();
    services.claude.fake_auth = fake_local;
    let core = devhub_core::testing::core_with(data.path(), services);
    let events = Arc::new(Mutex::new(vec![]));
    let mut rx = core.events.subscribe();
    let sink = events.clone();
    tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            sink.lock().unwrap().push(ev);
        }
    });
    (core, data, events)
}

fn by_id<'a>(list: &'a Value, id: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()
}

#[tokio::test]
async fn lists_all_5_services_off_by_default() {
    let (c, _d, _) = setup(false);
    let (st, list) = call(&c, "GET", "/connections", None).await;
    assert_eq!(st, 200);
    let ids: Vec<&str> = list.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["notion", "google", "github", "claude", "telegram"]);
    assert!(list.as_array().unwrap().iter().all(|c| c["state"] == "off" && c["account"].is_null() && c["verified"] == false));
    assert_eq!(by_id(&list, "claude")["claudeMode"], "local");
    assert!(by_id(&list, "notion").get("claudeMode").is_none());
}

#[tokio::test]
async fn stores_a_token_in_the_secret_store_only_and_never_returns_it() {
    let (c, _d, events) = setup(false);
    let token = "ntn_supersecretvalue_a7f2";
    let (st, list) = call(&c, "PUT", "/connections/notion/token", Some(json!({ "token": token }))).await;
    assert_eq!(st, 200);
    assert!(!list.to_string().contains("supersecret"));
    let n = by_id(&list, "notion");
    assert_eq!((n["state"].as_str(), n["account"].as_str(), n["verified"].as_bool()), (Some("on"), Some("token ••••a7f2"), Some(false)));
    assert_eq!(c.secrets.get("notion.token").unwrap().as_deref(), Some(token));
    // Nothing secret in SQLite (rule 1).
    let dump: String = c
        .db
        .conn()
        .query_row("SELECT group_concat(id || coalesce(account,'') || state) FROM connections", [], |r| r.get(0))
        .unwrap();
    assert!(!dump.contains("supersecret"));
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(events.lock().unwrap().iter().any(|e| e["type"] == "connections.changed"));
    // Disconnect removes it from the keychain at once.
    let (_, list) = call(&c, "DELETE", "/connections/notion", None).await;
    assert_eq!(by_id(&list, "notion")["state"], "off");
    assert!(c.secrets.get("notion.token").unwrap().is_none());
}

#[tokio::test]
async fn claude_api_key_and_mode() {
    let (c, _d, _) = setup(true);
    let (_, list) = call(&c, "PUT", "/connections/claude/mode", Some(json!({ "mode": "api" }))).await;
    let cl = by_id(&list, "claude");
    assert_eq!((cl["claudeMode"].as_str(), cl["claudeLocal"].as_bool(), cl["state"].as_str()), (Some("api"), Some(true), Some("off")));
    let (st, _) = call(&c, "PUT", "/connections/claude/mode", Some(json!({ "mode": "bypass" }))).await;
    assert_eq!(st, 400);
    let (_, list) = call(&c, "PUT", "/connections/claude/token", Some(json!({ "token": "sk-ant-api03-xxxxxxxxxxxx1234" }))).await;
    assert_eq!(by_id(&list, "claude")["state"], "on");
    assert_eq!(by_id(&list, "claude")["account"], "token ••••1234");
    assert!(!list.to_string().contains("sk-ant"));
    let (_, list) = call(&c, "DELETE", "/connections/claude", None).await;
    assert_eq!(by_id(&list, "claude")["state"], "off");
    assert_eq!(by_id(&list, "claude")["claudeMode"], "api");
    assert!(c.secrets.get("claude.apiKey").unwrap().is_none());
}

#[tokio::test]
async fn rejects_tokens_for_sign_in_services_unknown_ids_and_short_tokens() {
    let (c, _d, _) = setup(false);
    let put = |id: &'static str, token: &'static str| {
        let c = c.clone();
        async move { call(&c, "PUT", &format!("/connections/{id}/token"), Some(json!({ "token": token }))).await.0 }
    };
    assert_eq!(put("google", "whatever-12345").await, 400);
    assert_eq!(put("github", "whatever-12345").await, 400);
    assert_eq!(put("nope", "whatever-12345").await, 404);
    assert_eq!(put("notion", "abc").await, 400);
    assert_eq!(call(&c, "DELETE", "/connections/nope", None).await.0, 404);
    assert_eq!(call(&c, "POST", "/connections", None).await.0, 404);
    assert_eq!(call(&c, "PUT", "/connections/notion/token", Some(json!("x"))).await.0, 400);
}

#[tokio::test]
async fn github_row_alone_counts_and_google_needs_its_refresh_token() {
    let (c, _d, _) = setup(false);
    devhub_core::connections::mark_verified(&c, "github", "octocat");
    devhub_core::connections::mark_verified(&c, "google", "me@example.com");
    let (_, list) = call(&c, "GET", "/connections", None).await;
    assert_eq!(by_id(&list, "github")["state"], "on");
    assert_eq!(by_id(&list, "github")["account"], "octocat");
    // A row without the keychain item is not "on" (keychain is the source of truth).
    assert_eq!(by_id(&list, "google")["state"], "off");
    assert!(by_id(&list, "google")["account"].is_null());
    c.secrets.set("google.refreshToken", "1//refresh").unwrap();
    let (_, list) = call(&c, "GET", "/connections", None).await;
    assert_eq!(by_id(&list, "google")["state"], "on");
    assert_eq!(by_id(&list, "google")["account"], "me@example.com");
    let (_, list) = call(&c, "DELETE", "/connections/github", None).await;
    assert_eq!(by_id(&list, "github")["state"], "off");
}

#[tokio::test]
async fn settings_round_trip() {
    let (c, _d, _) = setup(false);
    assert_eq!(call(&c, "GET", "/settings", None).await.1, json!({ "claudeUpdate": true, "language": "en", "personFilter": { "pages": {} } }));
    let (_, v) = call(&c, "PATCH", "/settings", Some(json!({ "claudeUpdate": false }))).await;
    assert_eq!(v, json!({ "claudeUpdate": false, "language": "en", "personFilter": { "pages": {} } }));
}

#[tokio::test]
async fn claude_update_reports_and_never_runs_the_real_one_in_tests() {
    let (c, _d, _) = setup(true);
    let (st, r) = call(&c, "GET", "/claude/update", None).await;
    assert_eq!((st, r["state"].as_str()), (200, Some("idle")));
    assert_eq!(call(&c, "POST", "/claude/update", None).await.0, 200);
    for _ in 0..100 {
        if call(&c, "GET", "/claude/update", None).await.1["state"] == "current" {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the update never ended");
}

#[test]
fn opens_a_database_the_node_server_migrated_and_keeps_the_data() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("devhub.db");
    {
        // What the old Node runner left behind: its table, its tags and hashes, user data.
        let mut c = rusqlite::Connection::open(&file).unwrap();
        let ran = devhub_core::db::migrate(&mut c, devhub_core::db::MIGRATIONS).unwrap();
        assert_eq!(ran.len(), devhub_core::db::MIGRATIONS.len());
        c.execute("INSERT INTO connections (id, state, account, verified, updated_at) VALUES ('github', 'on', 'octocat', 1, 'x')", []).unwrap();
    }
    let db = devhub_core::db::Db::open(&file).unwrap();
    let account: String = db.conn().query_row("SELECT account FROM connections WHERE id='github'", [], |r| r.get(0)).unwrap();
    assert_eq!(account, "octocat");
    let n: i64 = db.conn().query_row("SELECT count(*) FROM __devhub_migrations", [], |r| r.get(0)).unwrap();
    assert_eq!(n as usize, devhub_core::db::MIGRATIONS.len());
    // A fresh file gets the whole schema.
    let fresh = devhub_core::db::Db::open(&d.path().join("new/devhub.db")).unwrap();
    let t: i64 = fresh.conn().query_row("SELECT count(*) FROM sqlite_master WHERE name='telegram_log'", [], |r| r.get(0)).unwrap();
    assert_eq!(t, 1);
}

/// Answers every request with this status; returns its address.
async fn api_answering(status: &'static str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).await.unwrap_or(0);
            assert!(String::from_utf8_lossy(&buf[..n]).contains("x-api-key: sk-ant-test-key-1234"));
            let _ = s.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{{}}").as_bytes()).await;
        }
    });
    base
}

#[tokio::test]
async fn test_button_calls_each_service() {
    let f = common::Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), f.services());
    for id in ["notion", "google", "telegram"] {
        let (st, r) = call(&c, "POST", &format!("/connections/{id}/test"), None).await;
        assert_eq!((st, r["error"].as_str()), (502, Some("test_failed")), "{id} is not connected");
        assert!(r["message"].as_str().is_some_and(|m| !m.is_empty()), "{id} says why");
    }
    assert_eq!(call(&c, "POST", "/connections/nope/test", None).await.0, 404);

    let token = f.control("notion/token", json!({})).await;
    c.secrets.set("notion.token", token.as_str().unwrap()).unwrap();
    c.secrets.set("telegram.botToken", "123456789:AAFakeTokenForDevHubTestsOnly0000000").unwrap();
    c.secrets.set("google.refreshToken", "fake-refresh-token").unwrap();
    for id in ["notion", "google", "github", "claude", "telegram"] {
        let (st, r) = call(&c, "POST", &format!("/connections/{id}/test"), None).await;
        assert_eq!(st, 200, "{id}: {r}");
        assert!(r["ms"].is_u64() && r["detail"].as_str().is_some_and(|d| !d.is_empty()), "{id}: {r}");
    }
    // A token that no longer works is reported, without the token in the answer.
    c.secrets.set("notion.token", "ntn_revokedvalue_0000").unwrap();
    let (st, r) = call(&c, "POST", "/connections/notion/test", None).await;
    assert_eq!(st, 502);
    assert!(!r.to_string().contains("revokedvalue"));
}

#[tokio::test]
async fn test_button_checks_a_claude_api_key_with_the_api() {
    for (answer, want) in [("200 OK", 200), ("401 Unauthorized", 502), ("500 Oops", 502)] {
        let d = tempfile::tempdir().unwrap();
        let mut services = devhub_core::Services::default();
        services.claude.api_base = api_answering(answer).await;
        let c = devhub_core::testing::core_with(d.path(), services);
        call(&c, "PUT", "/connections/claude/mode", Some(json!({ "mode": "api" }))).await;
        assert_eq!(call(&c, "POST", "/connections/claude/test", None).await.0, 502, "no key yet");
        c.secrets.set("claude.apiKey", "sk-ant-test-key-1234").unwrap();
        let (st, r) = call(&c, "POST", "/connections/claude/test", None).await;
        assert_eq!(st, want, "{answer}: {r}");
        assert!(!r.to_string().contains("sk-ant"));
    }
}
