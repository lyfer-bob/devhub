//! Claude Workspace through the core with the real sidecar (TypeScript, tsx) and the scripted
//! fake Agent SDK: no model is called. Ported from the old Node claude.test.ts, plus sidecar
//! crash recovery and the Notion "start this task" flow.

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{call, claude_fake};
use devhub_core::Core;
use serde_json::{json, Value};

struct T {
    core: Arc<Core>,
    dir: tempfile::TempDir,
    events: Arc<Mutex<Vec<Value>>>,
    _data: tempfile::TempDir,
}

fn setup() -> T {
    let data = tempfile::tempdir().unwrap();
    let services = devhub_core::Services { claude: claude_fake(), ..Default::default() };
    let core = devhub_core::testing::core_with(data.path(), services);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.ts"), "export const limit = 5;\n").unwrap();
    std::fs::write(dir.path().join(".env"), "SECRET=hunter2\n").unwrap();
    let events = Arc::new(Mutex::new(vec![]));
    let mut rx = core.events.subscribe();
    let sink = events.clone();
    tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            sink.lock().unwrap().push(ev);
        }
    });
    T { core, dir, events, _data: data }
}

impl T {
    fn path(&self) -> String {
        dunce::canonicalize(self.dir.path()).unwrap().to_string_lossy().into_owned()
    }
    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("app.ts")).unwrap()
    }
    async fn project(&self) -> i64 {
        let (st, p) = call(&self.core, "POST", "/claude/projects", Some(json!({ "path": self.path() }))).await;
        assert_eq!(st, 201, "{p}");
        p["id"].as_i64().unwrap()
    }
    fn last_run(&self, id: &str) -> Option<Value> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|e| e["type"] == "claude.run" && e["run"]["id"] == id)
            .map(|e| e["run"].clone())
    }
    fn items(&self, id: &str) -> Vec<Value> {
        let mut rows: indexmap::IndexMap<String, Value> = indexmap::IndexMap::new();
        for e in self.events.lock().unwrap().iter() {
            if e["type"] == "claude.item" && e["runId"] == id {
                rows.insert(e["item"]["id"].as_str().unwrap().to_string(), e["item"].clone());
            }
        }
        rows.into_values().collect()
    }
    fn tools(&self, id: &str) -> Vec<Value> {
        self.items(id).into_iter().filter(|i| i["kind"] == "tool").collect()
    }
    async fn start(&self, body: Value) -> String {
        let (st, r) = call(&self.core, "POST", "/claude/runs", Some(body)).await;
        assert_eq!(st, 201, "{r}");
        r["id"].as_str().unwrap().to_string()
    }
}

async fn until<V>(mut f: impl FnMut() -> Option<V>) -> V {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "timed out");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn lists_terminal_sessions_opens_history_and_renames_tags_forks() {
    let t = setup();
    let pid = t.project().await;
    let (_, projects) = call(&t.core, "GET", "/claude/projects", None).await;
    assert_eq!(projects[0]["path"], json!(t.path()));
    // Same folder again: the same project.
    assert_eq!(t.project().await, pid);
    let (st, sessions) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions"), None).await;
    assert_eq!(st, 200, "{sessions}");
    assert_eq!(sessions.as_array().unwrap().len(), 1);
    assert!(sessions[0]["title"].as_str().unwrap().contains("auth module"));
    assert_eq!(sessions[0]["customTitle"], json!(false));
    let sid = sessions[0]["id"].as_str().unwrap().to_string();
    let (_, h) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/{sid}"), None).await;
    let kinds: Vec<&str> = h["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["user", "assistant", "notice"]);
    assert_eq!(h["usage"]["inputTokens"], json!(1200));
    assert_eq!(h["usage"]["costUsd"], Value::Null);

    let base = format!("/claude/projects/{pid}/sessions/{sid}");
    assert_eq!(call(&t.core, "PUT", &format!("{base}/title"), Some(json!({ "title": "  Auth flow " }))).await.0, 200);
    assert_eq!(call(&t.core, "PUT", &format!("{base}/tag"), Some(json!({ "tag": "DEV-142" }))).await.0, 200);
    let (st, fork) = call(&t.core, "POST", &format!("{base}/fork"), None).await;
    assert_eq!(st, 201);
    let (_, after) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions"), None).await;
    let orig = after.as_array().unwrap().iter().find(|s| s["id"] == json!(sid)).unwrap();
    assert_eq!((orig["title"].as_str(), orig["tag"].as_str(), orig["customTitle"].as_bool()), (Some("Auth flow"), Some("DEV-142"), Some(true)));
    assert!(after.as_array().unwrap().iter().any(|s| s["id"] == fork["sessionId"]));
    assert!(t.events.lock().unwrap().iter().any(|e| e["type"] == "claude.sessions"));
    // Empty tag clears it; long tags are refused.
    assert_eq!(call(&t.core, "PUT", &format!("{base}/tag"), Some(json!({ "tag": "" }))).await.0, 200);
    assert_eq!(call(&t.core, "PUT", &format!("{base}/tag"), Some(json!({ "tag": "x".repeat(51) }))).await.0, 400);

    // Removing the project keeps the sessions on disk but drops it from the list.
    assert_eq!(call(&t.core, "DELETE", &format!("/claude/projects/{pid}"), None).await.0, 200);
    assert_eq!(call(&t.core, "GET", "/claude/projects", None).await.1, json!([]));
    assert_eq!(call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions"), None).await.0, 404);
}

#[tokio::test]
async fn rejects_bad_input() {
    let t = setup();
    assert_eq!(call(&t.core, "POST", "/claude/projects", Some(json!({ "path": "rel" }))).await.0, 400);
    assert_eq!(call(&t.core, "POST", "/claude/projects", Some(json!({ "path": "/no/such/dir/devhub" }))).await.0, 400);
    let file = t.dir.path().join("app.ts").to_string_lossy().into_owned();
    assert_eq!(call(&t.core, "POST", "/claude/projects", Some(json!({ "path": file }))).await.0, 400);
    let pid = t.project().await;
    let (st, r) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/..%2F..%2Fetc"), None).await;
    assert_eq!((st, r["error"].as_str()), (400, Some("bad_request")));
    assert_eq!(call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/not-a-uuid"), None).await.0, 400);
    assert_eq!(call(&t.core, "GET", "/claude/projects/x/sessions", None).await.0, 404);
    // bypassPermissions is never accepted (security rule 3), at start or later.
    for mode in ["bypassPermissions", "dontAsk", ""] {
        let (st, _) = call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "hi", "mode": mode }))).await;
        assert_eq!(st, 400, "{mode}");
    }
    assert_eq!(call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "" }))).await.0, 400);
    assert_eq!(call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": 999, "prompt": "hi" }))).await.0, 404);
    let (st, _) = call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "hi", "sessionId": "../x" }))).await;
    assert_eq!(st, 400);
    let id = t.start(json!({ "projectId": pid, "prompt": "hi" })).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    assert_eq!(call(&t.core, "PUT", &format!("/claude/runs/{id}/mode"), Some(json!({ "mode": "bypassPermissions" }))).await.0, 400);
    assert_eq!(call(&t.core, "POST", &format!("/claude/runs/{id}/approvals/x"), Some(json!({ "decision": "maybe" }))).await.0, 400);
    assert_eq!(call(&t.core, "POST", "/claude/runs/nope/messages", Some(json!({ "text": "x" }))).await.0, 404);
    assert_eq!(call(&t.core, "GET", "/claude/runs/nope/items", None).await.0, 404);
    // Delete session: bad ids, a session with no file, and a session that is running here.
    assert_eq!(call(&t.core, "DELETE", &format!("/claude/projects/{pid}/sessions/..%2F..%2Fetc"), None).await.0, 400);
    let missing = "00000000-0000-4000-8000-00000000dead";
    assert_eq!(call(&t.core, "DELETE", &format!("/claude/projects/{pid}/sessions/{missing}"), None).await.0, 404);
    let sid = until(|| t.last_run(&id)?["sessionId"].as_str().map(str::to_string)).await;
    let (st, r) = call(&t.core, "DELETE", &format!("/claude/projects/{pid}/sessions/{sid}"), None).await;
    assert_eq!(st, 409, "{r}");
}

#[tokio::test]
async fn an_edit_waits_for_approval_and_deny_leaves_the_file_alone() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "edit app.ts limit = 5 => limit = 10" })).await;
    let run = until(|| t.last_run(&id).filter(|r| !r["approvals"].as_array().unwrap().is_empty())).await;
    let a = run["approvals"][0].clone();
    assert_eq!(a["tool"], "Edit");
    assert_eq!(a["diff"], json!({ "path": "app.ts", "before": "export const limit = 5;\n", "after": "export const limit = 10;\n" }));
    // Nothing written while waiting.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(t.file().contains("limit = 5"));

    let aid = a["id"].as_str().unwrap();
    let path = format!("/claude/runs/{id}/approvals/{aid}");
    assert_eq!(call(&t.core, "POST", &path, Some(json!({ "decision": "deny" }))).await.0, 200);
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    assert!(t.file().contains("limit = 5"));
    assert_eq!(t.tools(&id)[0]["status"], "denied");
    // Answering twice is refused.
    assert_eq!(call(&t.core, "POST", &path, Some(json!({ "decision": "allow" }))).await.0, 409);

    // Same run, follow-up message, allowed this time.
    let (st, _) = call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "edit app.ts limit = 5 => limit = 10" }))).await;
    assert_eq!(st, 200);
    let b = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    let path = format!("/claude/runs/{id}/approvals/{}", b["id"].as_str().unwrap());
    assert_eq!(call(&t.core, "POST", &path, Some(json!({ "decision": "allow" }))).await.0, 200);
    until(|| t.file().contains("limit = 10").then_some(())).await;
    let done = until(|| t.last_run(&id).filter(|r| r["state"] == "idle" && r["usage"]["costUsd"].as_f64().unwrap_or(0.0) > 0.02)).await;
    // The live rows survive a reload.
    let (_, items) = call(&t.core, "GET", &format!("/claude/runs/{id}/items"), None).await;
    assert!(items.as_array().unwrap().iter().any(|i| i["kind"] == "user" && i["id"].as_str().unwrap().starts_with("local-")));
    // The cost is kept per session and shows in its history.
    let sid = done["sessionId"].as_str().unwrap();
    let (_, h) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/{sid}"), None).await;
    assert!(h["usage"]["costUsd"].as_f64().unwrap() > 0.0);
    let (_, runs) = call(&t.core, "GET", "/claude/runs", None).await;
    assert_eq!(runs.as_array().unwrap().len(), 1);
    assert_eq!(call(&t.core, "DELETE", &format!("/claude/runs/{id}"), None).await.0, 200);
    assert_eq!(call(&t.core, "GET", "/claude/runs", None).await.1, json!([]));
}

#[tokio::test]
async fn allow_for_this_session_on_an_edit_switches_to_accept_edits() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "edit app.ts limit = 5 => limit = 6" })).await;
    let a = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    let path = format!("/claude/runs/{id}/approvals/{}", a["id"].as_str().unwrap());
    assert_eq!(call(&t.core, "POST", &path, Some(json!({ "decision": "allowSession" }))).await.0, 200);
    until(|| (t.last_run(&id)?["mode"] == "acceptEdits").then_some(())).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "edit app.ts limit = 6 => limit = 7" }))).await;
    until(|| t.file().contains("limit = 7").then_some(())).await;
    assert_eq!(t.last_run(&id).unwrap()["approvals"], json!([]));

    // A Bash approval answered "for this session" passes the SDK's rule suggestions back.
    call(&t.core, "PUT", &format!("/claude/runs/{id}/mode"), Some(json!({ "mode": "default" }))).await;
    until(|| (t.last_run(&id)?["mode"] == "default").then_some(())).await;
    call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "bash ls -la" }))).await;
    let b = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    assert_eq!(b["tool"], "Bash");
    assert_eq!(b["diff"], Value::Null);
    let path = format!("/claude/runs/{id}/approvals/{}", b["id"].as_str().unwrap());
    call(&t.core, "POST", &path, Some(json!({ "decision": "allowSession" }))).await;
    until(|| t.tools(&id).iter().find(|i| i["name"] == "Bash" && i["status"] == "ok").cloned()).await;
    assert_eq!(t.last_run(&id).unwrap()["mode"], "default");
}

#[tokio::test]
async fn blocks_rm_rf_and_env_reads_without_asking_in_every_mode() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "read .env", "mode": "acceptEdits" })).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    let tool = &t.tools(&id)[0];
    assert_eq!((tool["name"].as_str(), tool["status"].as_str()), (Some("Read"), Some("denied")));
    assert!(tool["result"].as_str().unwrap().contains(".env"));

    for cmd in ["bash rm -rf /", "bash git push --force origin main", "bash cat .env"] {
        let n = t.tools(&id).len();
        call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": cmd }))).await;
        until(|| (t.tools(&id).len() == n + 1 && t.last_run(&id)?["state"] == "idle").then_some(())).await;
        let last = t.tools(&id).pop().unwrap();
        assert_eq!((last["name"].as_str(), last["status"].as_str()), (Some("Bash"), Some("denied")), "{cmd}");
    }
    let all = serde_json::to_string(&*t.events.lock().unwrap()).unwrap();
    assert!(!all.contains("hunter2"));
    assert!(!all.contains("claude.approval"));
}

#[tokio::test]
async fn auto_mode_runs_without_asking_but_the_deny_rules_still_hold() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "edit app.ts limit = 5 => limit = 9", "mode": "auto" })).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    assert!(t.file().contains("limit = 9"), "auto edits without an approval card");
    for cmd in ["bash rm -rf /", "bash git push --force origin main", "bash cat .env"] {
        let n = t.tools(&id).len();
        call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": cmd }))).await;
        until(|| (t.tools(&id).len() == n + 1 && t.last_run(&id)?["state"] == "idle").then_some(())).await;
        let last = t.tools(&id).pop().unwrap();
        assert_eq!((last["name"].as_str(), last["status"].as_str()), (Some("Bash"), Some("denied")), "{cmd}");
    }
    let all = serde_json::to_string(&*t.events.lock().unwrap()).unwrap();
    assert!(!all.contains("claude.approval"));
    assert!(!all.contains("hunter2"));
}

#[tokio::test]
async fn plan_mode_denies_changes_and_interrupt_cancels_a_pending_approval() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "edit app.ts limit = 5 => limit = 9", "mode": "plan" })).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    assert_eq!(t.tools(&id)[0]["status"], "denied");
    assert!(t.file().contains("limit = 5"));

    call(&t.core, "PUT", &format!("/claude/runs/{id}/mode"), Some(json!({ "mode": "default" }))).await;
    call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "edit app.ts limit = 5 => limit = 9" }))).await;
    until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    assert_eq!(call(&t.core, "POST", &format!("/claude/runs/{id}/interrupt"), None).await.0, 200);
    until(|| (t.last_run(&id)?["state"] == "idle" && t.last_run(&id)?["approvals"] == json!([])).then_some(())).await;
    assert!(t.file().contains("limit = 5"));
    let last = t.tools(&id).pop().unwrap();
    assert_ne!(last["status"], "ok");
}

#[tokio::test]
async fn streams_text_into_one_row_and_records_the_session_cost() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "สวัสดี" })).await;
    let done = until(|| t.last_run(&id).filter(|r| r["state"] == "idle")).await;
    let rows = t.items(&id);
    let kinds: Vec<&str> = rows.iter().map(|r| r["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["user", "assistant"]);
    assert_eq!(rows[1]["text"], "Got it: สวัสดี");
    assert!(rows[1].get("streaming").is_none());
    // The draft streamed into the same row first.
    let drafts = t.events.lock().unwrap().iter().filter(|e| e["type"] == "claude.item" && e["item"]["streaming"] == json!(true)).count();
    assert!(drafts >= 2);
    let sid = done["sessionId"].as_str().unwrap();
    let (_, h) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/{sid}"), None).await;
    assert!(h["usage"]["costUsd"].as_f64().unwrap() > 0.0);
    let kinds: Vec<&str> = h["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["user", "assistant"]);

    // Resuming the session while its run is still open is fine once it is idle; a second open
    // run on a running session is refused.
    let again = t.start(json!({ "projectId": pid, "prompt": "ต่อ", "sessionId": sid })).await;
    let (st, second) = call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "x", "sessionId": sid }))).await;
    assert!(st == 409 || st == 201);
    let mut resumed = until(|| t.last_run(&again).filter(|r| r["state"] == "idle")).await;
    // On a fast machine the first run is already idle: the second one then runs and costs too.
    if st == 201 {
        let second = second["id"].as_str().unwrap();
        resumed = until(|| t.last_run(second).filter(|r| r["state"] == "idle")).await;
    }
    // The resumed run reports the whole session; the first turn is not added a second time.
    let whole = resumed["usage"]["costUsd"].as_f64().unwrap();
    assert!(whole > h["usage"]["costUsd"].as_f64().unwrap());
    let (_, h) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/{sid}"), None).await;
    assert_eq!(h["usage"]["costUsd"].as_f64().unwrap(), whole);
    // A fork starts a new session.
    let forked = t.start(json!({ "projectId": pid, "prompt": "แยก", "sessionId": sid, "fork": true })).await;
    let f = until(|| t.last_run(&forked).filter(|r| r["state"] == "idle")).await;
    assert_ne!(f["sessionId"], json!(sid));
}

#[tokio::test]
async fn uses_the_api_key_only_in_api_mode_and_never_exposes_it() {
    let t = setup();
    assert_eq!(call(&t.core, "GET", "/claude/auth", None).await.1, json!({ "mode": "local", "ready": true, "method": "fake" }));
    t.core.db.conn().execute("INSERT INTO connections (id, claude_mode, updated_at) VALUES ('claude', 'api', 'x')", []).unwrap();
    assert_eq!(call(&t.core, "GET", "/claude/auth", None).await.1, json!({ "mode": "api", "ready": false, "method": null }));
    let pid = t.project().await;
    let (st, r) = call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "hi" }))).await;
    assert_eq!((st, r["error"].as_str()), (409, Some("conflict")));
    t.core.secrets.set("claude.apiKey", "sk-ant-test-123456").unwrap();
    let auth = call(&t.core, "GET", "/claude/auth", None).await.1;
    assert_eq!(auth, json!({ "mode": "api", "ready": true, "method": "API key" }));
    let id = t.start(json!({ "projectId": pid, "prompt": "hi" })).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    let all = serde_json::to_string(&*t.events.lock().unwrap()).unwrap();
    assert!(!all.contains("sk-ant"));
}

#[tokio::test]
async fn a_crashed_sidecar_ends_its_runs_and_the_next_call_starts_a_new_one() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "edit app.ts limit = 5 => limit = 8" })).await;
    until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    // The process goes away (killed) while an approval is waiting.
    t.core.claude.shutdown().await;
    let r = until(|| t.last_run(&id).filter(|r| r["state"] == "error")).await;
    assert_eq!(r["approvals"], json!([]));
    assert!(t.file().contains("limit = 5"));
    // A new run works again.
    let id2 = t.start(json!({ "projectId": pid, "prompt": "สวัสดี" })).await;
    until(|| (t.last_run(&id2)?["state"] == "idle").then_some(())).await;
}

#[tokio::test]
async fn git_commands_get_an_undo_point_and_unreadable_commands_ask_outside_auto() {
    let t = setup();
    let g = |args: &[&str]| {
        let o = std::process::Command::new("git")
            .current_dir(t.dir.path())
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    std::fs::write(t.dir.path().join(".gitignore"), ".env\n").unwrap();
    g(&["init", "-q", "-b", "main"]);
    g(&["add", "."]);
    g(&["commit", "-q", "-m", "one"]);
    std::fs::write(t.dir.path().join("app.ts"), "export const limit = 6;\n").unwrap();
    g(&["commit", "-q", "-am", "two"]);
    let two = g(&["rev-parse", "HEAD"]);
    std::fs::write(t.dir.path().join("app.ts"), "export const limit = 7;\n").unwrap(); // uncommitted work

    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "bash git reset --hard HEAD~1", "mode": "auto" })).await;
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    assert_eq!(t.file(), "export const limit = 5;\n", "the agent's reset ran");
    let tool_id = t.tools(&id)[0]["id"].as_str().unwrap().to_string();
    assert!(t.last_run(&id).unwrap()["undo"][&tool_id].is_string(), "an undo point was taken first");

    let undo = format!("/claude/runs/{id}/undo");
    assert_eq!(call(&t.core, "POST", &undo, Some(json!({}))).await.0, 400);
    let (st, r) = call(&t.core, "POST", &undo, Some(json!({ "toolId": tool_id }))).await;
    assert_eq!(st, 200, "{r}");
    assert!(r["redo"].is_string());
    assert_eq!(t.file(), "export const limit = 7;\n", "uncommitted work is back");
    assert_eq!(g(&["rev-parse", "HEAD"]), two);
    assert_eq!(call(&t.core, "POST", &undo, Some(json!({ "toolId": tool_id }))).await.0, 404, "used once");
    until(|| t.last_run(&id)?["undo"].get(&tool_id).is_none().then_some(())).await;
    assert!(t.last_run(&id).unwrap()["redo"][&tool_id].is_string(), "the card offers Redo now");

    // Redo: back to how the agent left it, and the card offers Undo again.
    let redo = format!("/claude/runs/{id}/redo");
    let (st, r) = call(&t.core, "POST", &redo, Some(json!({ "toolId": tool_id }))).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(t.file(), "export const limit = 5;\n");
    assert_ne!(g(&["rev-parse", "HEAD"]), two);
    assert_eq!(call(&t.core, "POST", &redo, Some(json!({ "toolId": tool_id }))).await.0, 404);
    until(|| t.last_run(&id)?["undo"][&tool_id].is_string().then_some(())).await;
    assert!(t.last_run(&id).unwrap()["redo"].get(&tool_id).is_none());
    assert_eq!(call(&t.core, "POST", &undo, Some(json!({ "toolId": tool_id }))).await.0, 200, "and undo again");
    assert_eq!(t.file(), "export const limit = 7;\n");

    // Auto mode never asks here: Claude Code's classifier decides. The deny rules still hold,
    // also through a variable.
    let say = |text: &str| json!({ "text": text });
    let msgs = format!("/claude/runs/{id}/messages");
    for (cmd, status) in [("bash $TOOL --version", "ok"), ("bash echo ls | sh", "ok"), ("bash x=rm; $x -rf /tmp/devhub-test", "denied")] {
        let n = t.tools(&id).len();
        call(&t.core, "POST", &msgs, Some(say(cmd))).await;
        until(|| (t.tools(&id).len() > n && t.last_run(&id)?["state"] == "idle").then_some(())).await;
        assert_eq!(t.tools(&id).pop().unwrap()["status"], status, "{cmd}");
    }
    assert!(!t.events.lock().unwrap().iter().any(|e| e["type"] == "claude.approval"), "nobody had to click");

    // Every other mode asks about a command DevHub cannot read, and says why.
    assert_eq!(call(&t.core, "PUT", &format!("/claude/runs/{id}/mode"), Some(json!({ "mode": "default" }))).await.0, 200);
    call(&t.core, "POST", &msgs, Some(say("bash $TOOL --version"))).await;
    let approval = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    assert!(approval["reason"].as_str().unwrap().contains("variable"), "{approval}");
    let aid = approval["id"].as_str().unwrap();
    assert_eq!(call(&t.core, "POST", &format!("/claude/runs/{id}/approvals/{aid}"), Some(json!({ "decision": "deny" }))).await.0, 200);
    until(|| (t.last_run(&id)?["state"] == "idle").then_some(())).await;
    assert_eq!(t.tools(&id).pop().unwrap()["status"], "denied");
}

#[tokio::test]
async fn claudes_question_is_answered_by_picking_not_by_allow() {
    let t = setup();
    let pid = t.project().await;
    // Auto mode still asks: a question is for the user, not the classifier.
    let id = t.start(json!({ "projectId": pid, "prompt": "ask", "mode": "auto" })).await;
    let a = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    assert_eq!(a["kind"], "question");
    let q = &a["questions"][0];
    assert_eq!(q["question"], "Which base branch?");
    assert_eq!(q["options"][0]["label"], "release-2.4");
    assert_eq!(q["options"][0]["recommended"], true);
    assert_eq!(q["options"][1]["recommended"], false);
    let path = format!("/claude/runs/{id}/approvals/{}", a["id"].as_str().unwrap());

    // "Allow" with no answer used to reach Claude as "the user did not answer".
    for d in ["allow", "allowSession"] {
        let (st, b) = call(&t.core, "POST", &path, Some(json!({ "decision": d }))).await;
        assert_eq!(st, 400, "{b}");
    }
    // Answers must cover the questions asked, and only those.
    for bad in [json!({}), json!({ "Which base branch?": "" }), json!({ "other?": "x" }), json!("x")] {
        let (st, b) = call(&t.core, "POST", &path, Some(json!({ "decision": "answer", "answers": bad }))).await;
        assert_eq!(st, 400, "{b}");
    }
    assert_eq!(t.last_run(&id).unwrap()["approvals"].as_array().unwrap().len(), 1, "still waiting");

    let pick = json!({ "decision": "answer", "answers": { "Which base branch?": "release-2.4 (Recommended)" } });
    assert_eq!(call(&t.core, "POST", &path, Some(pick.clone())).await.0, 200);
    let tool = until(|| t.tools(&id).iter().find(|i| i["name"] == "AskUserQuestion" && i["status"] == "ok").cloned()).await;
    assert!(tool.to_string().contains("release-2.4 (Recommended)"), "{tool}");
    assert_eq!(call(&t.core, "POST", &path, Some(pick)).await.0, 409, "answered once");

    // Skipping tells Claude to carry on without an answer.
    call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "ask many" }))).await;
    let b = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    assert_eq!(b["questions"].as_array().unwrap().len(), 2);
    assert_eq!(b["questions"][1]["multiSelect"], true);
    let path = format!("/claude/runs/{id}/approvals/{}", b["id"].as_str().unwrap());
    assert_eq!(call(&t.core, "POST", &path, Some(json!({ "decision": "deny" }))).await.0, 200);
    let skipped = until(|| t.tools(&id).iter().filter(|i| i["name"] == "AskUserQuestion").nth(1).filter(|i| i["status"] != "running").cloned()).await;
    assert_eq!(skipped["status"], "denied");
}

#[tokio::test]
async fn shows_what_is_running_and_stops_a_background_task() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "background pnpm dev", "mode": "auto" })).await;
    // The turn is over, the command is not.
    let run = until(|| t.last_run(&id).filter(|r| r["state"] == "idle")).await;
    let a = &run["activity"][0];
    assert_eq!(run["activity"].as_array().unwrap().len(), 1, "{run}");
    assert_eq!((&a["name"], &a["detail"], &a["description"], &a["background"]), (&json!("Bash"), &json!("pnpm dev"), &json!("Start the dev server"), &json!(true)));
    assert!(a["startedAt"].as_i64().unwrap() > 1_700_000_000_000);

    let stop = |task: &str| format!("/claude/runs/{id}/tasks/{task}/stop");
    assert_eq!(call(&t.core, "POST", &stop("nope"), None).await.0, 404);
    let task = a["id"].as_str().unwrap().to_string();
    assert_eq!(call(&t.core, "POST", &stop(&task), None).await.0, 200);
    until(|| t.last_run(&id).filter(|r| r["activity"] == json!([]))).await;
    assert_eq!(call(&t.core, "POST", &stop(&task), None).await.0, 404, "stopped once");

    // A command of the turn itself: Stop ends the turn.
    call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "slow pnpm test" }))).await;
    let run = until(|| t.last_run(&id).filter(|r| r["activity"][0]["detail"] == "pnpm test")).await;
    assert_eq!((&run["state"], &run["activity"][0]["background"]), (&json!("running"), &json!(false)));
    assert_eq!(call(&t.core, "POST", &format!("/claude/runs/{id}/interrupt"), None).await.0, 200);
    let run = until(|| t.last_run(&id).filter(|r| r["state"] == "idle")).await;
    assert_eq!(run["activity"], json!([]));
}

#[tokio::test]
async fn a_command_waiting_for_approval_does_not_count_as_running() {
    let t = setup();
    let pid = t.project().await;
    let id = t.start(json!({ "projectId": pid, "prompt": "slow pnpm test", "mode": "default" })).await;
    let run = until(|| t.last_run(&id).filter(|r| r["approvals"].get(0).is_some())).await;
    assert_eq!(run["activity"], json!([]));
    let aid = run["approvals"][0]["id"].as_str().unwrap();
    assert_eq!(call(&t.core, "POST", &format!("/claude/runs/{id}/approvals/{aid}"), Some(json!({ "decision": "allow" }))).await.0, 200);
    let run = until(|| t.last_run(&id).filter(|r| r["activity"].get(0).is_some())).await;
    assert_eq!(run["activity"][0]["detail"], "pnpm test");
    t.core.claude.shutdown().await;
    let run = until(|| t.last_run(&id).filter(|r| r["state"] == "error")).await;
    assert_eq!(run["activity"], json!([]), "nothing runs once Claude Code is gone");
}

#[tokio::test]
async fn lists_models_and_runs_with_the_picked_one() {
    let t = setup();
    let pid = t.project().await;
    let (st, m) = call(&t.core, "GET", &format!("/claude/projects/{pid}/models"), None).await;
    assert_eq!(st, 200, "{m}");
    assert_eq!(m["current"], json!({ "model": "fake-large-2", "effort": "medium" }));
    let small = m["models"].as_array().unwrap().iter().find(|x| x["value"] == "small").unwrap();
    assert_eq!((&small["id"], &small["name"], &small["auto"]), (&json!("fake-small-2"), &json!("Small 2"), &json!(true)));
    let old = m["models"].as_array().unwrap().iter().find(|x| x["value"] == "claude-fake-small-1").unwrap();
    assert_eq!((&old["efforts"], &old["auto"]), (&json!([]), &json!(false)));

    for bad in [json!({ "model": "--flag" }), json!({ "model": "a b" }), json!({ "effort": "huge" })] {
        let mut b = json!({ "projectId": pid, "prompt": "hi" });
        b.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert_eq!(call(&t.core, "POST", "/claude/runs", Some(b)).await.0, 400, "{bad}");
    }

    let id = t.start(json!({ "projectId": pid, "prompt": "hi", "model": "small", "effort": "low" })).await;
    async fn using(t: &T, id: &str, model: &str, effort: &str) {
        let end = Instant::now() + Duration::from_secs(10);
        while !t.last_run(id).is_some_and(|r| r["model"] == model && r["effort"] == effort) {
            assert!(Instant::now() < end, "{model} {effort}: {:?}", t.last_run(id));
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    using(&t, &id, "fake-small-2", "low").await;
    let url = format!("/claude/runs/{id}/model");
    assert_eq!(call(&t.core, "PUT", &url, Some(json!({ "model": "large" }))).await.0, 200);
    using(&t, &id, "fake-large-2", "low").await;
    assert_eq!(call(&t.core, "PUT", &url, Some(json!({ "effort": "high" }))).await.0, 200);
    using(&t, &id, "fake-large-2", "high").await;
    assert_eq!(call(&t.core, "PUT", &url, Some(json!({}))).await.0, 400);
    let (st, e) = call(&t.core, "PUT", &url, Some(json!({ "model": "nope" }))).await;
    assert_eq!(st, 502, "{e}");
    assert_eq!(t.last_run(&id).unwrap()["model"], "fake-large-2", "a refused model changes nothing");
}

#[tokio::test]
async fn attached_files_reach_claude_and_show_in_the_chat() {
    use base64::Engine;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let t = setup();
    let pid = t.project().await;
    let add = |name: &'static str, data: String| {
        let core = t.core.clone();
        async move { call(&core, "POST", "/claude/attachments", Some(json!({ "name": name, "data": data }))).await }
    };
    let (st, png) = add("shot.png", b64(b"\x89PNG\r\n\x1a\nrest")).await;
    assert_eq!((st, &png["image"]), (201, &json!(true)), "{png}");
    let (_, md) = add("notes.md", b64(b"# hi")).await;
    assert_eq!(std::fs::read_to_string(md["path"].as_str().unwrap()).unwrap(), "# hi");
    assert_eq!(add(".env", b64(b"S=1")).await.0, 400);

    let files = json!([png["id"], md["id"]]);
    let id = t.start(json!({ "projectId": pid, "prompt": "compare", "files": files })).await;
    let run = until(|| t.last_run(&id).filter(|r| r["state"] == "idle")).await;
    let items = t.items(&id);
    assert_eq!((&items[0]["text"], &items[0]["files"]), (&json!("compare"), &json!([png, md])));
    let reply = items[1]["text"].as_str().unwrap();
    assert!(reply.contains("(images: 1)") && reply.contains(md["path"].as_str().unwrap()), "{reply}");

    // Only a file, no text. The history shows the same bubbles after a reload.
    let url = format!("/claude/runs/{id}/messages");
    assert_eq!(call(&t.core, "POST", &url, Some(json!({ "text": "" }))).await.0, 400);
    assert_eq!(call(&t.core, "POST", &url, Some(json!({ "text": "", "files": [md["id"]] }))).await.0, 200);
    until(|| t.last_run(&id).filter(|r| r["suggestion"] == "run the tests")).await;
    let sid = run["sessionId"].as_str().unwrap();
    let (_, h) = call(&t.core, "GET", &format!("/claude/projects/{pid}/sessions/{sid}"), None).await;
    assert_eq!((&h["items"][0]["text"], &h["items"][0]["files"]), (&json!("compare"), &json!([png, md])));
    assert_eq!(h["items"][2]["text"], "Look at the attached files");

    // The suggestion goes away with the next message.
    assert_eq!(call(&t.core, "POST", &url, Some(json!({ "text": "slow x" }))).await.0, 200);
    assert_eq!(until(|| t.last_run(&id).filter(|r| r["state"] == "running")).await["suggestion"], Value::Null);
    assert_eq!(call(&t.core, "POST", &url, Some(json!({ "text": "x", "files": ["../x"] }))).await.0, 404);

    let pic = format!("/claude/attachments/{}", png["id"].as_str().unwrap());
    assert_eq!(call(&t.core, "DELETE", &pic, None).await.0, 200);
    assert_eq!(call(&t.core, "DELETE", &pic, None).await.0, 404);
}

#[tokio::test]
async fn opens_files_claude_mentions() {
    let t = setup();
    let url = format!("/claude/projects/{}/open", t.project().await);
    let open = |body: Value| {
        let (core, url) = (t.core.clone(), url.clone());
        async move { call(&core, "POST", &url, Some(body)).await }
    };
    let (st, v) = open(json!({ "path": "app.ts:1" })).await;
    assert_eq!((st, &v["action"], &v["line"]), (200, &json!("view"), &json!(1)), "{v}");
    assert_eq!(v["text"], json!(t.file()));
    assert_eq!(open(json!({ "path": "app.ts", "reveal": true })).await.1["action"], "reveal");
    assert_eq!(open(json!({ "path": ".env" })).await.0, 403);
    assert_eq!(open(json!({ "path": "missing.ts" })).await.0, 404);
    assert_eq!(open(json!({})).await.0, 400);
}

/// An unused sidecar is stopped to free its memory; an open session keeps it, and the next call
/// starts a new one without anything being reported as a crash.
#[tokio::test(flavor = "multi_thread")]
async fn the_sidecar_rests_when_nothing_uses_it() {
    let t = setup();
    let pid = t.project().await;
    let sessions = format!("/claude/projects/{pid}/sessions");
    assert!(!t.core.claude.rest(Duration::ZERO).await, "nothing to stop yet");
    assert_eq!(call(&t.core, "GET", &sessions, None).await.0, 200);
    assert!(!t.core.claude.rest(Duration::from_secs(60)).await, "used just now");
    assert!(t.core.claude.rest(Duration::ZERO).await);
    assert_eq!(call(&t.core, "GET", &sessions, None).await.0, 200);

    let (st, run) = call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "hi", "mode": "default" }))).await;
    assert!(st < 300, "{run}");
    assert!(!t.core.claude.rest(Duration::ZERO).await, "an open session needs it");
    let id = run["id"].as_str().unwrap();
    let runs = call(&t.core, "GET", "/claude/runs", None).await.1;
    let mine = runs.as_array().unwrap().iter().find(|r| r["id"] == id).unwrap();
    assert!(mine["state"] != "error" && mine["state"] != "ended", "{mine}");
}

#[tokio::test]
async fn a_burst_of_mcp_calls_asks_in_auto_mode_too() {
    let t = setup();
    let pid = t.project().await;
    let search = r#"notion API-post-search {"query":"weekly notes"}"#;
    let id = t.start(json!({ "projectId": pid, "prompt": search, "mode": "auto" })).await;
    let idle = |n: usize| {
        let (t, id) = (&t, id.clone());
        async move { until(|| (t.tools(&id).len() == n && t.last_run(&id)?["state"] == "idle").then_some(())).await }
    };
    let send = |text: &'static str| {
        let (t, id) = (&t, id.clone());
        async move { assert_eq!(call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": text }))).await.0, 200) }
    };
    idle(1).await;
    for n in 2..=40 {
        send(search).await;
        idle(n).await;
    }
    assert!(!serde_json::to_string(&*t.events.lock().unwrap()).unwrap().contains("claude.approval"), "normal use is not asked about");

    send(search).await;
    let a = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    assert!(a["reason"].as_str().unwrap().contains("41 times"), "{a}");
    assert_eq!(a["input"]["query"], "weekly notes");
    let decide = |a: &Value, d: &'static str| {
        let (t, path) = (&t, format!("/claude/runs/{id}/approvals/{}", a["id"].as_str().unwrap()));
        async move { call(&t.core, "POST", &path, Some(json!({ "decision": d }))).await }
    };
    let (st, b) = decide(&a, "deny").await;
    assert!(st < 300, "{st} {b}");
    idle(41).await;
    assert_eq!(t.tools(&id).pop().unwrap()["status"], "denied");

    // Still in the same minute: asked again, and let go on for the session.
    send(search).await;
    let a = until(|| t.last_run(&id).and_then(|r| r["approvals"].get(0).cloned())).await;
    decide(&a, "allowSession").await;
    idle(42).await;
    send(search).await;
    idle(43).await;
    assert_eq!(t.tools(&id).pop().unwrap()["status"], "ok");
}

/// A folder with its own Claude Code settings: nothing starts there before the user says so.
#[tokio::test]
async fn a_folder_with_its_own_settings_waits_for_trust() {
    let t = setup();
    std::fs::write(t.dir.path().join(".mcp.json"), "{}").unwrap();
    let (st, p) = call(&t.core, "POST", "/claude/projects", Some(json!({ "path": t.path() }))).await;
    assert_eq!((st, &p["untrusted"]), (201, &json!([".mcp.json"])));
    let id = &p["id"];
    let start = || Some(json!({ "projectId": id, "prompt": "hello", "mode": "default" }));
    for (method, path, body) in [("GET", format!("/claude/projects/{id}/models"), None), ("POST", "/claude/runs".into(), start())] {
        let (st, r) = call(&t.core, method, &path, body).await;
        assert_eq!(st, 409, "{path} {r}");
        assert!(r["message"].as_str().unwrap().contains(".mcp.json"), "{r}");
    }
    let (st, p) = call(&t.core, "POST", &format!("/claude/projects/{id}/trust"), None).await;
    assert_eq!((st, &p["untrusted"]), (200, &json!([])));
    assert_eq!(call(&t.core, "GET", &format!("/claude/projects/{id}/models"), None).await.0, 200);
    assert_eq!(call(&t.core, "POST", "/claude/runs", start()).await.0, 201);
}
