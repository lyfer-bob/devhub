//! GitHub: integration tests (fake gh login + fake GitHub API).

mod common;

use std::process::Command;

use common::{call, Fakes};
use serde_json::{json, Value};

fn repo_with_origin(dir: &std::path::Path, origin: &str) -> String {
    let p = dir.join("work");
    std::fs::create_dir_all(&p).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["remote", "add", "origin", origin]] {
        assert!(Command::new("git").args(&args).current_dir(&p).status().unwrap().success());
    }
    dunce::canonicalize(&p).unwrap().to_string_lossy().into_owned()
}

#[tokio::test]
async fn connects_with_the_gh_login_never_returns_the_token_lists_prs_with_ci() {
    let f = Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), f.services());
    let (_, s) = call(&c, "GET", "/github", None).await;
    assert_eq!((s["connected"].clone(), s["ghInstalled"].clone()), (json!(false), json!(true)));

    let (st, body) = call(&c, "POST", "/github/connect", None).await;
    assert_eq!(st, 200);
    assert!(body.to_string().contains("octo-dev"));
    assert!(!body.to_string().contains("gho_"));
    let row = devhub_core::connections::row(&c, "github").unwrap();
    assert_eq!(row, ("on".into(), Some("octo-dev".into())));

    let path = repo_with_origin(d.path(), "git@github.com:acme/app.git");
    let (_, r) = call(&c, "POST", "/repos", Some(json!({ "path": path }))).await;
    let id = r["id"].as_i64().unwrap();
    let (_, gh) = call(&c, "GET", &format!("/github/repos/{id}"), None).await;
    assert_eq!(gh["slug"], "acme/app");
    let prs: Vec<(i64, String, String)> = gh["prs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["number"].as_i64().unwrap(), p["branch"].as_str().unwrap().into(), p["checks"].as_str().unwrap().into()))
        .collect();
    assert_eq!(prs, [(12, "feature/login".into(), "FAILURE".into()), (9, "fix/typo".into(), "SUCCESS".into())]);
    // Cached for a minute: a second read makes no API call.
    let n = f.control("github/calls", json!({})).await.as_array().unwrap().len();
    call(&c, "GET", &format!("/github/repos/{id}"), None).await;
    assert_eq!(f.control("github/calls", json!({})).await.as_array().unwrap().len(), n);

    call(&c, "DELETE", "/connections/github", None).await;
    assert_eq!(devhub_core::connections::row(&c, "github").unwrap().0, "off");
    let (_, off) = call(&c, "GET", &format!("/github/repos/{id}"), None).await;
    assert_eq!((off["connected"].clone(), off["prs"].clone()), (json!(false), json!([])));
    assert_eq!(call(&c, "GET", "/github/repos/abc", None).await.0, 404);
    assert_eq!(call(&c, "GET", "/github/repos/999", None).await.0, 404);
}

fn logged_out(f: &Fakes) -> devhub_core::Services {
    let mut s = f.services();
    s.github.fake_token = None;
    s
}

#[tokio::test]
async fn explains_what_to_do_when_gh_is_not_logged_in() {
    let f = Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), logged_out(&f));
    let (st, r) = call(&c, "POST", "/github/connect", None).await;
    assert_eq!(st, 409);
    assert!(r["message"].as_str().unwrap().contains("gh auth login"));
}

#[tokio::test]
async fn auto_connects_once_but_never_after_the_user_disconnected() {
    let f = Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), f.services());
    assert!(c.github.auto_connect(&c).await);
    assert_eq!(devhub_core::connections::row(&c, "github").unwrap(), ("on".into(), Some("octo-dev".into())));
    call(&c, "DELETE", "/connections/github", None).await;
    assert!(!c.github.auto_connect(&c).await);
    assert_eq!(devhub_core::connections::row(&c, "github").unwrap().0, "off");

    let c2 = devhub_core::testing::core_with(d.path(), logged_out(&f));
    assert!(!c2.github.auto_connect(&c2).await);
    assert_eq!(c2.github.state(&c2)["error"], Value::Null);
}
