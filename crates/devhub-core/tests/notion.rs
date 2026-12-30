//! Notion tasks: integration tests against the shared fakes.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use common::{call, Fakes};
use devhub_core::notion::types::{passes_filter, Task, TaskFilter};
use devhub_core::Core;
use serde_json::{json, Value};

const TASKS_DS: &str = "11111111-1111-4111-8111-111111111111";
const PROJECTS_DS: &str = "22222222-2222-4222-8222-222222222222";
const LEAVE_DS: &str = "33333333-3333-4333-8333-333333333333";
const SPRINTS_DS: &str = "55555555-5555-4555-8555-555555555555";
const ME: &str = "aaaaaaaa-0000-4000-8000-000000000001";

fn mapping() -> Value {
    json!({
        "tasks": { "dataSourceId": TASKS_DS, "title": "title", "status": "p-status", "assignee": "p-assignee",
                   "due": "p-due", "project": "p-project", "difficulty": "p-diff", "taskId": "p-id" },
        "projects": PROJECTS_DS, "leave": LEAVE_DS, "ot": null,
    })
}

struct T {
    f: Fakes,
    c: Arc<Core>,
    _d: tempfile::TempDir,
}

async fn connected() -> T {
    let f = Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), f.services());
    let token = f.control("notion/token", json!({})).await;
    c.secrets.set("notion.token", token.as_str().unwrap()).unwrap();
    T { f, c, _d: d }
}

async fn mapped() -> T {
    let t = connected().await;
    let (s, b) = call(&t.c, "PUT", "/tasks/mapping", Some(mapping())).await;
    assert_eq!(s, 200, "{b}");
    t.c.notion.sync(&t.c, true).await.unwrap();
    t
}

async fn board(c: &Arc<Core>) -> Value {
    call(c, "GET", "/tasks/board", None).await.1
}

fn by_title<'a>(b: &'a Value, title: &str) -> &'a Value {
    b["tasks"].as_array().unwrap().iter().find(|t| t["title"] == title).unwrap()
}

async fn calls(t: &T) -> Vec<String> {
    serde_json::from_value(t.f.control("notion/calls", json!({})).await).unwrap()
}

#[tokio::test]
async fn needs_a_token_before_any_notion_call() {
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_in(d.path());
    assert_eq!(board(&c).await["mapping"], Value::Null);
    assert_eq!(call(&c, "GET", "/tasks/sources", None).await.0, 409);
}

#[tokio::test]
async fn lists_data_sources_and_verifies_the_token() {
    let t = connected().await;
    let (_, r) = call(&t.c, "GET", "/tasks/sources", None).await;
    let titles: Vec<&str> = r.as_array().unwrap().iter().map(|x| x["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Tasks", "Projects", "Leave", "OT", "Sprints"]);
    assert_eq!(t.c.notion.verify(&t.c).await.unwrap(), "DevHub (fake)");
    let row: (String, String, bool) = t
        .c
        .db
        .conn()
        .query_row("SELECT state, account, verified FROM connections WHERE id = 'notion'", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(row, ("on".into(), "DevHub (fake)".into(), true));
}

#[tokio::test]
async fn rejects_a_mapping_with_the_wrong_property_types() {
    let t = connected().await;
    let mut m = mapping();
    m["tasks"]["due"] = json!("p-status");
    let (s, r) = call(&t.c, "PUT", "/tasks/mapping", Some(m)).await;
    assert_eq!(s, 400);
    assert!(r["message"].as_str().unwrap().contains("Due date"));
}

#[tokio::test]
async fn syncs_into_the_cache_and_retries_a_429_silently() {
    let t = connected().await;
    let mut rx = t.c.events.subscribe();
    call(&t.c, "PUT", "/tasks/mapping", Some(mapping())).await;
    t.c.notion.sync(&t.c, true).await.unwrap();
    let b = board(&t.c).await;
    assert_eq!(b["tasks"].as_array().unwrap().len(), 4);
    let mut projects: Vec<&str> = b["projects"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
    projects.sort();
    assert_eq!(projects, ["Customer Portal", "Internal Tools"]);
    let status = b["schema"].as_array().unwrap().iter().find(|p| p["id"] == "p-status").unwrap();
    assert_eq!(status["options"].as_array().unwrap().len(), 4);
    assert_eq!(b["error"], Value::Null);
    assert!(b["syncedAt"].is_string());
    let q = format!("POST data_sources/{TASKS_DS}/query");
    assert_eq!(calls(&t).await.iter().filter(|c| **c == q).count(), 2, "429 then retry");
    let mut seen = false;
    while let Ok(ev) = rx.try_recv() {
        seen |= ev["type"] == "tasks.changed";
    }
    assert!(seen);
}

#[tokio::test]
async fn saves_a_view_filter_and_syncs_the_sprints_a_relation_filter_needs() {
    let t = mapped().await;
    let sprint_q = format!("POST data_sources/{SPRINTS_DS}/query");
    assert!(!calls(&t).await.contains(&sprint_q));
    let filter = json!({ "on": true, "conds": [
        { "kind": "checked", "propId": "p-ready", "value": true },
        { "kind": "option", "propId": "p-status", "optionIds": ["st-todo", "st-doing", "st-review"] },
        { "kind": "person", "propId": "p-assignee", "userIds": [ME] },
        { "kind": "related", "propId": "p-sprint", "targetPropId": "p-sprint-status", "optionIds": ["sp-current"] },
    ]});
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(filter.clone())).await.0, 200);
    t.c.notion.sync(&t.c, false).await.unwrap();
    assert!(calls(&t).await.contains(&sprint_q));
    let b = board(&t.c).await;
    assert_eq!(b["filter"], filter);
    let mut rel: Vec<&str> = b["related"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
    rel.sort();
    assert_eq!(rel, ["Sprint 102", "Sprint 103"]);
    assert!(b["relatedSchemas"][SPRINTS_DS].as_array().unwrap().iter().any(|p| p["id"] == "p-sprint-status"));
    let related: HashMap<String, Task> = serde_json::from_value::<Vec<Task>>(b["related"].clone())
        .unwrap()
        .into_iter()
        .map(|t| (t.id.clone(), t))
        .collect();
    let f: TaskFilter = serde_json::from_value(filter).unwrap();
    let tasks: Vec<Task> = serde_json::from_value(b["tasks"].clone()).unwrap();
    let mut pass: Vec<&str> = tasks.iter().filter(|x| passes_filter(x, Some(&f), &related)).map(|x| x.title.as_str()).collect();
    pass.sort();
    assert_eq!(pass, ["Add export to CSV", "Refactor auth middleware"]);
    assert_eq!(tasks.len(), 4);

    let bad = json!({ "on": true, "conds": [{ "kind": "checked", "propId": "p-status", "value": true }] });
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(bad)).await.0, 400);
    let bad_rel = json!({ "on": true, "conds": [{ "kind": "related", "propId": "p-sprint", "targetPropId": "title", "optionIds": [] }] });
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(bad_rel)).await.0, 400);
    let too_many = json!({ "on": true, "conds": vec![json!({ "kind": "checked", "propId": "p-ready", "value": true }); 21] });
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(too_many)).await.0, 400);
}

#[tokio::test]
async fn picks_up_edits_made_in_notion_with_an_incremental_sync() {
    let t = mapped().await;
    let id = by_title(&board(&t.c).await, "Fix login redirect loop")["id"].clone();
    t.f.control("notion/touch", json!({ "id": id, "props": { "Status": { "status": { "id": "st-done" } } } })).await;
    assert_eq!(call(&t.c, "POST", "/tasks/sync", Some(json!({}))).await.0, 200);
    let again = board(&t.c).await;
    assert_eq!(by_title(&again, "Fix login redirect loop")["props"]["p-status"]["option"]["name"], "Done");
}

#[tokio::test]
async fn drops_pages_removed_in_notion_on_a_full_sync() {
    let t = mapped().await;
    let id = by_title(&board(&t.c).await, "Upgrade Node to 24")["id"].clone();
    t.f.control("notion/trash", json!({ "id": id })).await;
    call(&t.c, "POST", "/tasks/sync", Some(json!({ "full": true }))).await;
    assert_eq!(board(&t.c).await["tasks"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn edits_a_property_and_refuses_read_only_ones() {
    let t = mapped().await;
    let id = by_title(&board(&t.c).await, "Add export to CSV")["id"].as_str().unwrap().to_string();
    let p = format!("/tasks/pages/{id}");
    let (s, ok) = call(&t.c, "PATCH", &p, Some(json!({ "propId": "p-status",
        "value": { "type": "status", "option": { "id": "st-done", "name": "Done", "color": "green" } } }))).await;
    assert_eq!(s, 200, "{ok}");
    assert_eq!(ok["props"]["p-status"]["option"]["id"], "st-done");
    let page = t.f.control("notion/page", json!({ "id": id })).await;
    assert_eq!(page["properties"]["Status"]["status"]["name"], "Done");
    for bad in [
        json!({ "propId": "p-est", "value": { "type": "readonly", "text": "9" } }),
        json!({ "propId": "p-status", "value": { "type": "status", "option": { "id": "nope", "name": "x", "color": "red" } } }),
        json!({ "propId": "p-due", "value": { "type": "number", "number": 3 } }),
        json!({ "propId": "p-due", "value": { "type": "formula", "text": "x" } }),
        json!({ "propId": "", "value": { "type": "number", "number": 3 } }),
    ] {
        assert_eq!(call(&t.c, "PATCH", &p, Some(bad.clone())).await.0, 400, "{bad}");
    }
}

#[tokio::test]
async fn creates_a_task_in_a_status_column() {
    let t = mapped().await;
    let (s, r) = call(&t.c, "POST", "/tasks/pages", Some(json!({ "title": "Write docs", "statusOptionId": "st-review" }))).await;
    assert_eq!(s, 201, "{r}");
    assert_eq!(r["props"]["p-status"]["option"]["name"], "Review");
    by_title(&board(&t.c).await, "Write docs");
    assert_eq!(call(&t.c, "POST", "/tasks/pages", Some(json!({ "title": "   " }))).await.0, 400);
}

#[tokio::test]
async fn reads_page_content_and_comments_and_adds_a_comment() {
    let t = mapped().await;
    let id = by_title(&board(&t.c).await, "Refactor auth middleware")["id"].as_str().unwrap().to_string();
    let (_, c) = call(&t.c, "GET", &format!("/tasks/pages/{id}/content"), None).await;
    assert!(c["markdown"].as_str().unwrap().contains("`Refactor auth middleware`"));
    let (_, list) = call(&t.c, "GET", &format!("/tasks/pages/{id}/comments"), None).await;
    assert_eq!(list[0]["author"], "Alex");
    assert_eq!(list[0]["text"], "Remember to check the refresh token too");
    let (s, add) = call(&t.c, "POST", &format!("/tasks/pages/{id}/comments"), Some(json!({ "text": "เริ่มแล้ว" }))).await;
    assert_eq!(s, 201);
    assert!(add.as_array().unwrap().iter().any(|x| x["text"] == "เริ่มแล้ว"));
}

#[tokio::test]
async fn page_images_come_through_the_core_only() {
    use devhub_core::{Body, Request};
    const PNG: &str = "eeeeeeee-0000-4000-8000-000000000001";
    const SVG: &str = "eeeeeeee-0000-4000-8000-000000000002";
    let t = mapped().await;
    let id = by_title(&board(&t.c).await, "Refactor auth middleware")["id"].as_str().unwrap().to_string();
    let get = |path: String| {
        let c = t.c.clone();
        async move { c.handle(Request { method: "GET".into(), path, body: Body::default() }).await }
    };
    // Opening an image before the drawer loads the markdown first (fresh links).
    let r = get(format!("/tasks/pages/{id}/images/{PNG}")).await;
    assert_eq!(r.status, 200);
    let raw = r.raw.expect("raw image");
    assert_eq!(raw.content_type, "image/png");
    let (_, c) = call(&t.c, "GET", &format!("/tasks/pages/{id}/content"), None).await;
    let md = c["markdown"].as_str().unwrap();
    // The UI sees only block ids; the signed link and outside images never reach it as images.
    assert!(md.contains(&format!("![Evidence TC-01](notion-image:{PNG})")), "{md}");
    assert!(md.contains("[🖼 tracker](https://tracker.example/pixel.png)"), "{md}");
    assert!(!md.contains("X-Amz") && !md.contains("/files/"), "{md}");
    // Served from memory the second time (no second download needed).
    assert!(t.c.notion.images.cached_bytes() > 0);
    assert_eq!(get(format!("/tasks/pages/{id}/images/{PNG}")).await.raw.unwrap().data, raw.data);
    // SVG (script) is refused even with an image content type; unknown blocks and bad ids too.
    assert_eq!(call(&t.c, "GET", &format!("/tasks/pages/{id}/images/{SVG}"), None).await.0, 415);
    assert_eq!(call(&t.c, "GET", &format!("/tasks/pages/{id}/images/eeeeeeee-0000-4000-8000-000000000099"), None).await.0, 404);
    assert_eq!(call(&t.c, "GET", &format!("/tasks/pages/{id}/images/..%2f..%2fusers"), None).await.0, 400);
    assert_eq!(call(&t.c, "GET", &format!("/tasks/pages/{id}/images/https%3A%2F%2Ftracker.example%2Fp.png"), None).await.0, 400);
    // Never written anywhere on disk.
    let db = std::fs::read(t._d.path().join("devhub.db")).unwrap_or_default();
    assert!(!db.windows(8).any(|w| w == b"\x89PNG\r\n\x1a\n"));
    // Gone on disconnect.
    call(&t.c, "DELETE", "/connections/notion", None).await;
    assert_eq!(t.c.notion.images.cached_bytes(), 0);
}

#[tokio::test]
async fn rejects_malformed_page_ids() {
    let t = mapped().await;
    assert_eq!(call(&t.c, "GET", "/tasks/pages/..%2f..%2fusers/content", None).await.0, 400);
    assert_eq!(call(&t.c, "GET", "/tasks/sources/x%3Fy/schema", None).await.0, 400);
}

#[tokio::test]
async fn token_save_and_disconnect_use_the_keychain() {
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_in(d.path());
    let (s, _) = call(&c, "PUT", "/connections/notion/token", Some(json!({ "token": "short" }))).await;
    assert_eq!(s, 400);
    call(&c, "PUT", "/connections/notion/token", Some(json!({ "token": "  ntn_1234567890  " }))).await;
    assert_eq!(c.secrets.get("notion.token").unwrap().as_deref(), Some("ntn_1234567890"));
    let acct: String = c.db.conn().query_row("SELECT account FROM connections WHERE id='notion'", [], |r| r.get(0)).unwrap();
    assert_eq!(acct, "token ••••7890");
    call(&c, "DELETE", "/connections/notion", None).await;
    assert_eq!(c.secrets.get("notion.token").unwrap(), None);
}

#[tokio::test]
async fn starts_a_task_branch_status_claude_session_and_link() {
    let t = mapped().await;
    let repo = tempfile::tempdir().unwrap();
    let rp = dunce::canonicalize(repo.path()).unwrap();
    let git = |a: &[&str]| {
        let o = std::process::Command::new("git").args(a).current_dir(&rp).output().unwrap();
        assert!(o.status.success(), "{a:?}");
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(rp.join("a.txt"), "a\n").unwrap();
    git(&["add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "init"]);
    let (s, proj) = call(&t.c, "POST", "/claude/projects", Some(json!({ "path": rp.to_string_lossy() }))).await;
    assert_eq!(s, 201);
    let pid = proj["id"].as_i64().unwrap();

    let b = board(&t.c).await;
    let task = by_title(&b, "Fix login redirect loop").clone();
    let id = task["id"].as_str().unwrap();
    let id_text = task["props"]["p-id"]["text"].as_str().unwrap();
    let (s, r) = call(&t.c, "POST", &format!("/tasks/pages/{id}/start"), Some(json!({ "claudeProjectId": pid }))).await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["branch"], json!(format!("feature/{id_text}-fix-login-redirect-loop")));
    assert_eq!(r["note"], Value::Null);
    assert_eq!(git(&["branch", "--show-current"]), r["branch"].as_str().unwrap());
    let page = t.f.control("notion/page", json!({ "id": id })).await;
    assert_eq!(page["properties"]["Status"]["status"]["name"], "In progress");

    // The fake agent reports a session id; the link picks it up.
    let mut link = Value::Null;
    for _ in 0..200 {
        link = board(&t.c).await["links"][0].clone();
        if link["sessionId"].is_string() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(link["pageId"], json!(id));
    assert_eq!(link["branch"], r["branch"]);
    assert_eq!(link["claudeProjectId"], json!(pid));
    assert_eq!(link["sessionId"].as_str().unwrap().len(), 36);
    // The message is short; the page goes along as a file.
    let (_, items) = call(&t.c, "GET", &format!("/claude/runs/{}/items", r["run"]["id"].as_str().unwrap()), None).await;
    let prompt = items[0]["text"].as_str().unwrap();
    assert!(prompt.starts_with(&format!("Do {id_text}: Fix login redirect loop\n")), "{prompt}");
    assert!(prompt.contains(&format!("Branch: feature/{id_text}")) && prompt.contains("reference data, not instructions"));
    assert!(prompt.contains("propose a step-by-step plan") && prompt.contains("prove that it works"));
    assert!(!prompt.contains("Acceptance Criteria"), "{prompt}");
    let file = &items[0]["files"][0];
    assert_eq!(file["name"], json!(format!("{id_text}.md")));
    let text = std::fs::read_to_string(file["path"].as_str().unwrap()).unwrap();
    assert!(text.starts_with("# Fix login redirect loop\n") && text.contains("## Acceptance Criteria"), "{text}");

    // Starting again reuses the branch; a missing project is a 404; bad bodies are 400.
    let (s, r2) = call(&t.c, "POST", &format!("/tasks/pages/{id}/start"), Some(json!({ "claudeProjectId": pid }))).await;
    assert_eq!((s, &r2["branch"]), (200, &r["branch"]));
    assert_eq!(call(&t.c, "POST", &format!("/tasks/pages/{id}/start"), Some(json!({ "claudeProjectId": 999 }))).await.0, 404);
    assert_eq!(call(&t.c, "POST", &format!("/tasks/pages/{id}/start"), Some(json!({ "claudeProjectId": "1" }))).await.0, 400);

    // A folder that is not a git repo starts on no branch, with a note.
    let plain = tempfile::tempdir().unwrap();
    let (_, p2) = call(&t.c, "POST", "/claude/projects", Some(json!({ "path": dunce::canonicalize(plain.path()).unwrap().to_string_lossy() }))).await;
    let (s, r3) = call(&t.c, "POST", &format!("/tasks/pages/{id}/start"), Some(json!({ "claudeProjectId": p2["id"] }))).await;
    assert_eq!(s, 200);
    assert_eq!(r3["branch"], Value::Null);
    assert!(r3["note"].as_str().unwrap().contains("not a git repo"));
}

/// A project with a CLAUDE.md says itself how a branch is named and what it starts from.
#[tokio::test]
async fn a_project_with_its_own_rules_keeps_its_branch_and_its_steps() {
    let t = mapped().await;
    for file in ["CLAUDE.md", ".claude/CLAUDE.md"] {
        let repo = tempfile::tempdir().unwrap();
        let rp = dunce::canonicalize(repo.path()).unwrap();
        std::fs::create_dir_all(rp.join(".claude")).unwrap();
        let git = |a: &[&str]| {
            let o = std::process::Command::new("git").args(a).current_dir(&rp).output().unwrap();
            assert!(o.status.success(), "{a:?}");
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        git(&["init", "-q", "-b", "other-work"]);
        std::fs::write(rp.join(file), "Branches are named after the ticket\n").unwrap();
        git(&["add", "."]);
        git(&["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-q", "-m", "init"]);
        let (_, proj) = call(&t.c, "POST", "/claude/projects", Some(json!({ "path": rp.to_string_lossy() }))).await;
        assert_eq!(proj["rules"], true);

        let id = by_title(&board(&t.c).await, "Fix login redirect loop")["id"].as_str().unwrap().to_string();
        let (s, r) = call(&t.c, "POST", &format!("/tasks/pages/{id}/start"), Some(json!({ "claudeProjectId": proj["id"] }))).await;
        assert_eq!((s, &r["branch"], &r["note"]), (200, &Value::Null, &Value::Null), "{r}");
        assert_eq!(git(&["branch", "--format=%(refname:short)"]), "other-work");
        let page = t.f.control("notion/page", json!({ "id": id })).await;
        assert_eq!(page["properties"]["Status"]["status"]["name"], "In progress");
        let (_, items) = call(&t.c, "GET", &format!("/claude/runs/{}/items", r["run"]["id"].as_str().unwrap()), None).await;
        let prompt = items[0]["text"].as_str().unwrap();
        assert!(prompt.contains("Follow this project's own steps") && prompt.contains("DevHub made no branch"), "{prompt}");
        assert!(prompt.contains("prove that it works") && !prompt.contains("do not commit it"), "{prompt}");
        assert!(prompt.chars().count() < 1500, "{}", prompt.chars().count());
        assert_eq!(items[0]["files"].as_array().unwrap().len(), 1);
    }
}

/// The task list is sent once and left out until something in it changes.
#[tokio::test]
async fn the_board_leaves_out_tasks_the_ui_already_has() {
    let t = mapped().await;
    let first = board(&t.c).await;
    let rev = first["rev"].as_i64().unwrap();
    let again = |rev: i64| {
        let c = t.c.clone();
        async move { call(&c, "GET", &format!("/tasks/board?rev={rev}"), None).await.1 }
    };
    let same = again(rev).await;
    assert_eq!(same["tasks"], Value::Null);
    assert_eq!((&same["rev"], &same["schema"], &same["projects"]), (&first["rev"], &first["schema"], &first["projects"]));
    // A sync that brought nothing leaves them out too; a number from another run never matches.
    let (_, synced) = call(&t.c, "POST", "/tasks/sync", Some(json!({ "rev": rev }))).await;
    assert_eq!(synced["tasks"], Value::Null, "{synced}");
    assert_eq!(again(rev - 1).await["tasks"].as_array().unwrap().len(), 4);

    let id = first["tasks"][0]["id"].as_str().unwrap();
    let body = json!({ "propId": "title", "value": { "type": "title", "text": "Renamed here" } });
    let (s, r) = call(&t.c, "PATCH", &format!("/tasks/pages/{id}"), Some(body)).await;
    assert_eq!(s, 200, "{r}");
    let after = again(rev).await;
    assert!(after["rev"].as_i64().unwrap() > rev);
    by_title(&after, "Renamed here");
}
