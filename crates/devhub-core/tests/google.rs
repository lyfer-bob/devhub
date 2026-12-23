//! Google Calendar: integration tests against the shared fakes.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{call, Fakes};
use devhub_core::Core;
use serde_json::{json, Value};

struct T {
    f: Fakes,
    c: Arc<Core>,
    _d: tempfile::TempDir,
}

fn setup() -> T {
    let f = Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), f.services());
    T { f, c, _d: d }
}

async fn state(c: &Arc<Core>) -> Value {
    call(c, "GET", "/calendar/state", None).await.1
}

/// Runs the sign-in the way a browser would: open the auth URL (fake → loopback callback).
async fn sign_in(t: &T) -> Value {
    let (s, r) = call(&t.c, "POST", "/calendar/auth/start", None).await;
    assert_eq!(s, 200, "{r}");
    let page = reqwest::get(r["authUrl"].as_str().unwrap()).await.unwrap().text().await.unwrap();
    assert!(page.contains("Google connected"));
    for _ in 0..300 {
        let st = state(&t.c).await;
        if st["connected"] == true && !st["events"].as_array().unwrap().is_empty() && st["signingIn"] == false {
            return st;
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("sign-in did not finish: {}", state(&t.c).await);
}

async fn calls(t: &T) -> Vec<String> {
    serde_json::from_value(t.f.control("google/calls", json!({})).await).unwrap()
}

fn titles(s: &Value) -> Vec<String> {
    s["events"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn needs_an_oauth_client_before_sign_in() {
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_in(d.path());
    let s = state(&c).await;
    assert_eq!((s["hasClient"].clone(), s["connected"].clone()), (json!(false), json!(false)));
    assert_eq!(call(&c, "POST", "/calendar/auth/start", None).await.0, 409);
    assert_eq!(call(&c, "PUT", "/calendar/client", Some(json!({ "clientId": "nope" }))).await.0, 400);
    assert_eq!(call(&c, "PUT", "/calendar/client", Some(json!({ "clientId": "a b.apps.googleusercontent.com" }))).await.0, 400);
    let (_, ok) = call(&c, "PUT", "/calendar/client", Some(json!({ "clientId": "abc.apps.googleusercontent.com", "clientSecret": "GOCSPX-x" }))).await;
    assert_eq!(ok["hasClient"], true);
    assert_eq!(c.secrets.get("google.clientSecret").unwrap().as_deref(), Some("GOCSPX-x"));
}

#[tokio::test]
async fn signs_in_with_pkce_stores_only_the_refresh_token_and_syncs() {
    let t = setup();
    let s = sign_in(&t).await;
    assert_eq!(s["account"], "dev@example.com");
    assert_eq!(t.c.secrets.get("google.refreshToken").unwrap().as_deref(), Some("fake-refresh-token"));
    let text = s.to_string();
    assert!(!text.contains("fake-refresh") && !text.contains("fake-access"));
    assert!(titles(&s).contains(&"Sprint review".to_string()));
    let review = s["events"].as_array().unwrap().iter().find(|e| e["title"] == "Sprint review").unwrap();
    assert_eq!(review["meetUrl"], "https://meet.google.com/xyz-uvwx-rst");
    assert!(!review["description"].as_str().unwrap().contains('<'));
    assert_eq!(review["attachments"][0]["title"], "Sprint 24 notes");
    let row: (String, String, bool) = t
        .c
        .db
        .conn()
        .query_row("SELECT state, account, verified FROM connections WHERE id = 'google'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!(row, ("on".into(), "dev@example.com".into(), true));
}

#[tokio::test]
async fn pulls_only_changes_with_the_sync_token_and_recovers_from_410() {
    let t = setup();
    sign_in(&t).await;
    let before = calls(&t).await.len();
    let at = time::OffsetDateTime::now_utc() + time::Duration::hours(2);
    let start = devhub_core::google::iso_ms((at.unix_timestamp()) * 1000);
    let end = devhub_core::google::iso_ms((at.unix_timestamp() + 1800) * 1000);
    t.f.control("google/put", json!({ "id": "ev-new", "status": "confirmed", "summary": "Hotfix sync",
        "start": { "dateTime": start }, "end": { "dateTime": end }, "hangoutLink": "https://meet.google.com/hot-fix" })).await;
    t.f.control("google/remove", json!({ "id": "ev-1on1" })).await;
    let (_, s) = call(&t.c, "POST", "/calendar/sync", None).await;
    assert!(titles(&s).contains(&"Hotfix sync".to_string()));
    assert!(!titles(&s).contains(&"1:1 with team lead".to_string()));
    assert_eq!(calls(&t).await[before..], ["GET /calendar/v3/calendars/primary/events".to_string()]);

    t.f.control("google/expire", json!({})).await;
    let (_, again) = call(&t.c, "POST", "/calendar/sync", None).await;
    assert!(titles(&again).contains(&"Hotfix sync".to_string()));
    assert_eq!(again["error"], Value::Null);
}

#[tokio::test]
async fn a_changed_cache_window_triggers_a_full_pull() {
    let t = setup();
    sign_in(&t).await;
    let window = || t.c.db.setting("google.window").unwrap().unwrap();
    assert!(window().as_str().unwrap().contains('/'));
    t.c.db.put_setting("google.window", &json!("1209600000/2592000000")).unwrap();
    let before = calls(&t).await.len();
    call(&t.c, "POST", "/calendar/sync", None).await;
    let new: Vec<String> = calls(&t).await[before..].to_vec();
    assert_eq!(new, ["GET /calendar/v3/calendars/primary/events"]);
    assert_ne!(window(), json!("1209600000/2592000000"));
    // The full pull used the window, not the sync token.
}

#[tokio::test]
async fn refreshes_an_expired_access_token_after_a_restart() {
    let t = setup();
    sign_in(&t).await;
    // A new core on the same data (restart): only the refresh token survives.
    let fresh = devhub_core::testing::core_with(t._d.path(), t.f.services());
    fresh.secrets.set("google.refreshToken", "fake-refresh-token").unwrap();
    let before = calls(&t).await.iter().filter(|c| *c == "POST /token").count();
    let (s, _) = call(&fresh, "POST", "/calendar/sync?full=1", None).await;
    assert_eq!(s, 200);
    assert_eq!(calls(&t).await.iter().filter(|c| *c == "POST /token").count(), before + 1);
}

#[tokio::test]
async fn disconnect_revokes_at_google_and_clears_the_cache() {
    let t = setup();
    sign_in(&t).await;
    call(&t.c, "DELETE", "/connections/google", None).await;
    assert_eq!(t.f.control("google/revoked", json!({})).await, json!(["fake-refresh-token"]));
    assert!(!t.c.secrets.has("google.refreshToken").unwrap());
    let s = state(&t.c).await;
    assert_eq!((s["connected"].clone(), s["events"].clone(), s["account"].clone()), (json!(false), json!([]), Value::Null));
}

#[tokio::test]
async fn cancel_closes_the_loopback_listener() {
    let t = setup();
    let (_, r) = call(&t.c, "POST", "/calendar/auth/start", None).await;
    assert_eq!(state(&t.c).await["signingIn"], true);
    call(&t.c, "POST", "/calendar/auth/cancel", None).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(state(&t.c).await["signingIn"], false);
    assert!(reqwest::get(r["authUrl"].as_str().unwrap()).await.is_err(), "listener closed");
}
