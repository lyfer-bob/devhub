//! Git: integration tests on the fixture repo (scripts/make-fixture-repo.mjs).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use devhub_core::{Body, Core, Request};
use serde_json::{json, Value};

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let fx = dir.path().join("fx");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/make-fixture-repo.mjs");
    let out = Command::new("node").arg(script).arg(&fx).output().expect("node");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let repo = fx.join("work");
    (dir, dunce::canonicalize(repo).unwrap())
}

fn git(repo: &Path, args: &[&str]) -> String {
    let o = Command::new("git").args(args).current_dir(repo).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

async fn call(c: &Arc<Core>, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let r = c
        .handle(Request {
            method: method.into(),
            path: path.into(),
            body: body.map(Body::Json).unwrap_or_default(),
        })
        .await;
    (r.status, r.into_value())
}

async fn setup(repo: &Path) -> (Arc<Core>, i64) {
    let c = devhub_core::testing::core();
    let (s, r) = call(&c, "POST", "/repos", Some(json!({ "path": repo }))).await;
    assert_eq!(s, 200, "{r}");
    (c, r["id"].as_i64().unwrap())
}

#[tokio::test]
async fn adds_a_repo_by_top_level_from_subfolder_without_duplicates() {
    let (dir, repo) = fixture();
    let c = devhub_core::testing::core();
    let (_, a) = call(&c, "POST", "/repos", Some(json!({ "path": repo.join("src") }))).await;
    assert_eq!(a["name"], "work");
    let (_, b) = call(&c, "POST", "/repos", Some(json!({ "path": repo }))).await;
    assert_eq!(a["id"], b["id"]);
    assert_eq!(call(&c, "POST", "/repos", Some(json!({ "path": "relative/path" }))).await.0, 400);
    assert_eq!(call(&c, "POST", "/repos", Some(json!({ "path": dir.path() }))).await.0, 400);
    assert_eq!(call(&c, "POST", "/repos", Some(json!({ "path": dir.path().join("missing") }))).await.0, 400);
    assert_eq!(call(&c, "GET", "/repos", None).await.1.as_array().unwrap().len(), 1);
    let id = a["id"].as_i64().unwrap();
    let (s, list) = call(&c, "DELETE", &format!("/repos/{id}"), None).await;
    assert_eq!((s, list), (200, json!([])));
}

#[tokio::test]
async fn log_matches_git_log_all_topo_order_paged_and_stale_gen() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    let expected: Vec<String> =
        git(&repo, &["log", "--all", "--topo-order", "--format=%H %P"]).trim().lines().map(str::to_string).collect();
    let (_, p1) = call(&c, "GET", &format!("/repos/{id}/log?skip=0&limit=4"), None).await;
    let gen = p1["gen"].as_u64().unwrap();
    let (_, p2) = call(&c, "GET", &format!("/repos/{id}/log?skip=4&limit=100&gen={gen}"), None).await;
    assert_eq!(p1["done"], false);
    assert_eq!(p2["done"], true);
    let got: Vec<String> = p1["commits"]
        .as_array()
        .unwrap()
        .iter()
        .chain(p2["commits"].as_array().unwrap())
        .map(|c| {
            let mut v = vec![c[0].as_str().unwrap().to_string()];
            v.extend(c[1].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()));
            v.join(" ")
        })
        .collect();
    assert_eq!(got, expected);
    assert_eq!(call(&c, "GET", &format!("/repos/{id}/log?skip=0&limit=10&gen=999999"), None).await.0, 409);
}

#[tokio::test]
async fn refs_with_tracking_info() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    let (_, body) = call(&c, "GET", &format!("/repos/{id}/refs"), None).await;
    let by = |n: &str| body["refs"].as_array().unwrap().iter().find(|r| r["name"] == n).unwrap().clone();
    assert_eq!(body["headBranch"], "feature/DEV-142");
    assert_eq!(body["defaultBranch"], "main");
    let m = by("main");
    assert_eq!((m["kind"].clone(), m["upstream"].clone(), m["ahead"].clone(), m["behind"].clone()),
        (json!("head"), json!("origin/main"), json!(1), json!(0)));
    let f = by("feature/DEV-142");
    assert_eq!((f["current"].clone(), f["ahead"].clone(), f["merged"].clone()), (json!(true), json!(0), json!(false)));
    assert_eq!(by("fix/DEV-139")["merged"], true);
    assert_eq!(by("v1.0.0")["kind"], "tag");
    assert_eq!(by("v1.0.0")["sha"], git(&repo, &["rev-parse", "v1.0.0^{commit}"]).trim());
    assert!(!body["refs"].as_array().unwrap().iter().any(|r| r["name"] == "origin/HEAD"));
}

#[tokio::test]
async fn commit_detail_renames_binary_merge_root() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    let (_, body) = call(&c, "GET", &format!("/repos/{id}/commits/main"), None).await;
    assert_eq!(body["message"], "refactor: rename util to helpers, add logo");
    let files = body["files"].as_array().unwrap();
    assert!(files.contains(&json!({"status":"R","path":"src/helpers.ts","oldPath":"src/util.ts","added":0,"deleted":0})));
    assert!(files.contains(&json!({"status":"A","path":"logo.png","oldPath":null,"added":null,"deleted":null})));
    let (_, merge) = call(&c, "GET", &format!("/repos/{id}/commits/v1.0.0"), None).await;
    assert_eq!(merge["parents"].as_array().unwrap().len(), 2);
    let paths: Vec<&str> = merge["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["src/app.ts"]);
    let root = git(&repo, &["rev-list", "--max-parents=0", "HEAD"]);
    let (_, r) = call(&c, "GET", &format!("/repos/{id}/commits/{}", root.trim()), None).await;
    assert_eq!(r["base"], Value::Null);
    let st: Vec<&str> = r["files"].as_array().unwrap().iter().map(|f| f["status"].as_str().unwrap()).collect();
    assert_eq!(st, ["A", "A"]);
}

#[tokio::test]
async fn file_pair_compare_history_blame_tree_search() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    let fix = git(&repo, &["rev-parse", "fix/DEV-139"]).trim().to_string();
    let (s, pair) = call(&c, "GET", &format!("/repos/{id}/file-pair?from={fix}~1&to={fix}&path=src/app.ts"), None).await;
    assert_eq!(s, 200, "{pair}");
    assert!(pair["old"]["text"].is_string() && pair["new"]["text"].is_string());
    assert_ne!(pair["old"]["text"], pair["new"]["text"]);
    let (_, bin) = call(&c, "GET", &format!("/repos/{id}/file-pair?to=main&path=logo.png"), None).await;
    assert_eq!(bin["new"]["binary"], true);
    assert_eq!(bin["old"]["text"], Value::Null);

    let (_, cmp) = call(&c, "GET", &format!("/repos/{id}/compare?base=main&head=feature/DEV-142"), None).await;
    assert!(cmp["mergeBase"].is_string());
    assert!(!cmp["commits"].as_array().unwrap().is_empty());

    let (_, h) = call(&c, "GET", &format!("/repos/{id}/file-history?rev=main&path=src/helpers.ts"), None).await;
    let paths: Vec<&str> = h.as_array().unwrap().iter().map(|e| e["path"].as_str().unwrap()).collect();
    assert!(paths.contains(&"src/util.ts"), "follows the rename: {paths:?}");

    let (_, b) = call(&c, "GET", &format!("/repos/{id}/blame?rev=main&path=src/app.ts"), None).await;
    let want: Vec<String> = git(&repo, &["show", "main:src/app.ts"]).trim_end().lines().map(str::to_string).collect();
    let got: Vec<String> = b["lines"].as_array().unwrap().iter().map(|l| l[2].as_str().unwrap().to_string()).collect();
    assert_eq!(got, want);

    let (_, t) = call(&c, "GET", &format!("/repos/{id}/tree?rev=main"), None).await;
    assert!(t["paths"].as_array().unwrap().contains(&json!("src/helpers.ts")));

    let q = |field: &str, text: &str| format!("/repos/{id}/search?field={field}&q={}", urlencode(text));
    let (_, s1) = call(&c, "GET", &q("message", "RENAME util"), None).await;
    assert_eq!(s1["commits"].as_array().unwrap().len(), 1);
    let (_, s2) = call(&c, "GET", &q("message", ".*"), None).await;
    assert_eq!(s2["commits"].as_array().unwrap().len(), 0, "literal, not regex");
    let short = git(&repo, &["rev-parse", "--short=7", "fix/DEV-139"]);
    let (_, s3) = call(&c, "GET", &q("sha", short.trim()), None).await;
    assert_eq!(s3["commits"][0][0], fix);
    let (_, s4) = call(&c, "GET", &q("path", "HELPERS"), None).await;
    assert!(!s4["commits"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn rejects_option_like_revs_and_traversal() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    for p in [
        format!("/repos/{id}/commits/--all"),
        format!("/repos/{id}/file-pair?to=main&path=../../etc/passwd"),
        format!("/repos/{id}/file-pair?to=main&path=/etc/passwd"),
        format!("/repos/{id}/compare?base=--output=/tmp/x&head=main"),
        format!("/repos/{id}/blame?rev=main&path=-x"),
        format!("/repos/{id}/tree?rev=a..b"),
    ] {
        assert_eq!(call(&c, "GET", &p, None).await.0, 400, "{p}");
    }
    assert_eq!(call(&c, "GET", "/repos/999/refs", None).await.0, 404);
    assert_eq!(call(&c, "GET", "/repos/abc/refs", None).await.0, 404);
}

#[tokio::test]
async fn a_new_commit_rebuilds_the_log_and_emits_git_changed() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    let mut rx = c.events.subscribe();
    let (_, p1) = call(&c, "GET", &format!("/repos/{id}/log?skip=0&limit=1000"), None).await;
    std::fs::write(repo.join("NEW.md"), "x").unwrap();
    git(&repo, &["add", "NEW.md"]);
    let o = Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@e.st", "commit", "-qm", "new"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(o.status.success());
    let ev = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let v = rx.recv().await.unwrap();
            if v["type"] == "git.changed" {
                return v;
            }
        }
    })
    .await
    .expect("git.changed within 10 s");
    assert_eq!(ev["repoId"], id);
    let (_, p2) = call(&c, "GET", &format!("/repos/{id}/log?skip=0&limit=1000"), None).await;
    assert_ne!(p1["gen"], p2["gen"]);
    assert_eq!(p2["commits"].as_array().unwrap().len(), p1["commits"].as_array().unwrap().len() + 1);
}

fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}
