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

/// A repo that came as a zip can name programs in its `.git/config`. Looking at it runs none.
#[cfg(unix)]
#[tokio::test]
async fn looking_at_a_repo_runs_nothing_from_its_config() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, repo) = fixture();
    let hit = dir.path().join("hit");
    let bad = dir.path().join("bad.sh");
    std::fs::write(&bad, format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n[ -f \"$1\" ] && cat \"$1\"\nexit 0\n", hit.display())).unwrap();
    std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
    let bad = bad.to_str().unwrap();
    std::fs::write(repo.join("note.txt"), "hello\n").unwrap();
    std::fs::write(repo.join("gone.txt"), "a missing one\n").unwrap();
    std::fs::write(repo.join(".gitattributes"), "*.txt diff=x\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["-c", "user.name=T", "-c", "user.email=t@example.com", "commit", "-q", "-m", "attributes"]);
    // A partial clone whose missing file has to be fetched from "origin".
    let gone = git(&repo, &["rev-parse", "HEAD:gone.txt"]);
    let gone = gone.trim();
    std::fs::remove_file(repo.join(".git/objects").join(&gone[..2]).join(&gone[2..])).unwrap();
    for (k, v) in [
        ("diff.x.textconv", bad), ("diff.x.command", bad), ("diff.external", bad), ("core.fsmonitor", bad), ("core.pager", bad),
        ("core.sshCommand", bad), ("gpg.program", bad), ("log.showSignature", "true"), ("credential.helper", bad),
        ("core.repositoryformatversion", "1"), ("extensions.partialClone", "origin"), ("remote.origin.promisor", "true"),
        ("remote.origin.uploadpack", bad), ("core.askPass", bad), ("core.alternateRefsCommand", bad), ("protocol.ext.allow", "always"),
    ] {
        git(&repo, &["config", k, v]);
    }
    // A server that asks for a password.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let web = format!("http://127.0.0.1:{}/x", server.local_addr().unwrap().port());
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = asked.clone();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for mut c in server.incoming().flatten() {
            let _ = c.read(&mut [0; 4096]);
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = c.write_all(b"HTTP/1.1 401 No\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
    });
    for url in [web, repo.to_string_lossy().into_owned(), format!("ext::{bad} x"), "ssh://127.0.0.1:1/x".into()] {
        git(&repo, &["config", "remote.origin.url", &url]);
        let _ = std::fs::remove_file(&hit);
        let (c, id) = setup(&repo).await;
        let head = git(&repo, &["-c", "core.fsmonitor=false", "rev-parse", "HEAD"]);
        let head = head.trim();
        let mut ok = 0;
        for path in [
            "refs".to_string(), "log".into(), format!("commits/{head}"), format!("tree?rev={head}"),
            format!("blame?rev={head}&path=note.txt"), format!("file-history?rev={head}&path=note.txt"),
            format!("file-pair?to={head}&path=note.txt"), format!("file-pair?to={head}&path=gone.txt"), "search?field=message&q=attributes".into(),
        ] {
            let (st, _) = call(&c, "GET", &format!("/repos/{id}/{path}"), None).await;
            ok += usize::from(st == 200);
        }
        assert!(ok >= 7, "the routes were really used: {ok}");
        assert!(!hit.exists(), "{url}: {}", std::fs::read_to_string(&hit).unwrap_or_default());
    }
    assert!(asked.load(std::sync::atomic::Ordering::SeqCst) > 0, "the missing file was asked for");
}

/// Serves a folder over http (what `git clone` needs from a plain web server).
fn web_server(root: PathBuf) -> String {
    use std::io::{Read, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", server.local_addr().unwrap().port());
    std::thread::spawn(move || {
        for mut c in server.incoming().flatten() {
            let root = root.clone();
            std::thread::spawn(move || {
                let mut b = [0; 8192];
                let n = c.read(&mut b).unwrap_or(0);
                let req = String::from_utf8_lossy(&b[..n]).into_owned();
                let path = req.split(' ').nth(1).unwrap_or("").split('?').next().unwrap_or("").to_string();
                if path.starts_with("/slow") {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                }
                let (status, data) = match std::fs::read(root.join(path.trim_start_matches('/'))) {
                    _ if path.starts_with("/private") => ("401 No\r\nWWW-Authenticate: Basic realm=\"x\"", vec![]),
                    Ok(d) => ("200 OK", d),
                    Err(_) => ("404 Not Found", vec![]),
                };
                let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len());
                let _ = c.write_all(&data);
            });
        }
    });
    base
}

#[tokio::test]
async fn clones_from_a_url_into_a_new_folder() {
    let (dir, repo) = fixture();
    let dir = dunce::canonicalize(dir.path()).unwrap();
    git(&repo, &["clone", "-q", "--bare", ".", dir.join("web/portal.git").to_str().unwrap()]);
    git(&dir.join("web/portal.git"), &["update-server-info"]);
    let base = web_server(dir.join("web"));
    let (into, c) = (dir.join("projects"), devhub_core::testing::core());
    std::fs::create_dir(&into).unwrap();
    let clone = |url: String| call(&c, "POST", "/repos/clone", Some(json!({ "url": url, "parent": into })));

    let (s, r) = clone(format!("{base}/portal.git")).await;
    assert_eq!(s, 201, "{r}");
    assert_eq!((r["name"].as_str(), r["path"].as_str()), (Some("portal"), into.join("portal").to_str()));
    assert_eq!(call(&c, "GET", &format!("/repos/{}/refs", r["id"]), None).await.0, 200);
    std::fs::write(into.join("portal/mine.txt"), "x").unwrap();

    // There already: refused, and nothing in it is touched.
    let (s, r) = clone(format!("{base}/portal.git")).await;
    assert!(s == 400 && r["message"].as_str().unwrap().contains("already"), "{r}");
    assert!(into.join("portal/mine.txt").exists());

    // Failures say why and leave no folder behind.
    for (path, why) in [("gone.git", "not found"), ("private/x.git", "gh auth login")] {
        let (s, r) = clone(format!("{base}/{path}")).await;
        assert!(s == 400 && r["message"].as_str().unwrap().contains(why), "{path}: {r}");
    }
    let (s, _) = call(&c, "POST", "/repos/clone", Some(json!({ "url": format!("{base}/portal.git"), "parent": "projects" }))).await;
    assert_eq!(s, 400, "relative folder");

    // One at a time; Stop ends it at once.
    let started = std::time::Instant::now();
    let (first, ()) = tokio::join!(clone(format!("{base}/slow/big.git")), async {
        while call(&c, "GET", "/repos/clone", None).await.1.is_null() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(call(&c, "GET", "/repos/clone", None).await.1["name"], "big");
        assert_eq!(clone(format!("{base}/other.git")).await.0, 400);
        assert_eq!(call(&c, "DELETE", "/repos/clone", None).await.0, 200);
    });
    assert!(first.0 == 400 && first.1["message"].as_str().unwrap().contains("stopped"), "{}", first.1);
    assert!(started.elapsed().as_secs() < 10);
    assert!(call(&c, "GET", "/repos/clone", None).await.1.is_null());
    let left: Vec<_> = std::fs::read_dir(&into).unwrap().flatten().map(|f| f.file_name()).collect();
    assert_eq!(left, ["portal"]);
}

/// Undo points are commits of DevHub, kept under refs/devhub: not in the graph nor in a search,
/// but still there to go back to.
#[tokio::test]
async fn undo_points_are_not_in_the_graph_or_a_search() {
    let (_d, repo) = fixture();
    let (c, id) = setup(&repo).await;
    let shown = |v: &Value| v["commits"].as_array().unwrap().iter().map(|c| c[0].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let log = format!("/repos/{id}/log?skip=0&limit=500");
    let before = shown(&call(&c, "GET", &log, None).await.1);
    std::fs::write(repo.join("undo-only.txt"), "x").unwrap();
    let point = devhub_core::claude::undo::snapshot(&repo).unwrap();
    assert!(git(&repo, &["log", "--all", "--format=%H"]).contains(&point));

    let (c, id) = setup(&repo).await;
    let after = shown(&call(&c, "GET", &format!("/repos/{id}/log?skip=0&limit=500"), None).await.1);
    assert_eq!(after, before);
    for q in ["field=message&q=undo%20point", "field=author&q=DevHub", "field=path&q=undo-only"] {
        let (s, r) = call(&c, "GET", &format!("/repos/{id}/search?{q}"), None).await;
        assert_eq!((s, r["commits"].as_array().unwrap().len()), (200, 0), "{q}: {r}");
    }
    // Other refs outside branches and tags (a stash) stay in the graph.
    git(&repo, &["add", "undo-only.txt"]);
    git(&repo, &["-c", "user.name=a", "-c", "user.email=a@b.c", "stash"]);
    let (c, id) = setup(&repo).await;
    assert!(shown(&call(&c, "GET", &format!("/repos/{id}/log?skip=0&limit=500"), None).await.1).len() > before.len());
}
