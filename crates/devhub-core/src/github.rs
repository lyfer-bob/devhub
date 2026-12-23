//! GitHub through the gh CLI login on this machine. The token is read with `gh auth token`
//! when needed, kept in memory for a few minutes, sent only to the GitHub API, never stored,
//! logged or returned to the page.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Value};
use tokio::time::Instant;

use crate::{Core, Response};

const TOKEN_TTL: Duration = Duration::from_secs(5 * 60);
const PR_TTL: Duration = Duration::from_secs(60);
const PR_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){pullRequests(first:50,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title url state isDraft headRefName reviewDecision updatedAt commits(last:1){nodes{commit{statusCheckRollup{state}}}}}}}}";

#[derive(Clone, Debug, Default)]
pub struct GitHubOpts {
    /// API base (default https://api.github.com).
    pub api_base: Option<String>,
    /// Tests/E2E: never run the real `gh`; `fake_token` is the login (None = logged out).
    pub fake_gh: bool,
    pub fake_token: Option<String>,
}

#[derive(Debug)]
pub struct GitHubError(pub u16, pub String);

pub struct GitHub {
    http: reqwest::Client,
    base: String,
    opts: GitHubOpts,
    tok: Mutex<Option<(String, Instant)>>,
    prs: Mutex<HashMap<String, (Instant, Vec<Value>)>>,
    last_error: Mutex<Option<String>>,
}

static REMOTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:https://(?:[^@/]+@)?github\.com/|ssh://git@github\.com(?::\d+)?/|git@github\.com:)([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?/?$").unwrap()
});

/// "owner/name" from a git remote URL on github.com (https, ssh or scp-like), else None.
pub fn parse_remote(url: &str) -> Option<String> {
    let c = REMOTE.captures(url.trim())?;
    Some(format!("{}/{}", &c[1], &c[2]))
}

async fn gh_auth_token() -> Option<String> {
    let mut cmd = tokio::process::Command::new(crate::paths::program("gh"));
    cmd.args(["auth", "token", "--hostname", "github.com"])
        .env("PATH", crate::paths::search_path())
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output()).await.ok()?.ok()?;
    let t = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let ok = out.status.success()
        && (20..=255).contains(&t.len())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    ok.then_some(t)
}

impl GitHub {
    pub fn new(opts: GitHubOpts) -> Self {
        Self {
            http: reqwest::Client::builder().timeout(Duration::from_secs(15)).build().expect("http client"),
            base: opts.api_base.clone().unwrap_or_else(|| "https://api.github.com".into()),
            opts,
            tok: Default::default(),
            prs: Default::default(),
            last_error: Default::default(),
        }
    }

    fn gh_installed(&self) -> bool {
        self.opts.fake_gh || crate::paths::on_path("gh")
    }

    async fn token(&self) -> Result<String, GitHubError> {
        if let Some((t, at)) = self.tok.lock().unwrap().clone() {
            if at.elapsed() < TOKEN_TTL {
                return Ok(t);
            }
        }
        let t = if self.opts.fake_gh { self.opts.fake_token.clone() } else { gh_auth_token().await };
        let Some(t) = t else {
            *self.tok.lock().unwrap() = None;
            return Err(GitHubError(
                409,
                if self.gh_installed() {
                    crate::i18n::t("GitHub CLI is not logged in: open Terminal and run gh auth login", "GitHub CLI ยังไม่ได้ login: เปิด Terminal แล้วรัน gh auth login").into()
                } else {
                    {
                        let cmd = if cfg!(windows) { "winget install GitHub.cli" } else { "brew install gh" };
                        crate::tr!("GitHub CLI (gh) not found: install it with {cmd}, then run gh auth login", "ไม่พบ GitHub CLI (gh): ติดตั้งด้วย {cmd} แล้วรัน gh auth login")
                    }
                },
            ));
        };
        *self.tok.lock().unwrap() = Some((t.clone(), Instant::now()));
        Ok(t)
    }

    async fn api(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value, GitHubError> {
        let token = self.token().await?;
        let mut rb = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header("User-Agent", "DevHub")
            .bearer_auth(token);
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let res = rb.send().await.map_err(|_| GitHubError(502, crate::i18n::t("Could not reach GitHub", "ติดต่อ GitHub ไม่ได้").into()))?;
        let st = res.status().as_u16();
        if st == 401 {
            *self.tok.lock().unwrap() = None;
            return Err(GitHubError(401, crate::i18n::t("GitHub rejected the gh token: run gh auth login again", "GitHub ไม่รับ token ของ gh: รัน gh auth login ใหม่").into()));
        }
        if !res.status().is_success() {
            return Err(GitHubError(502, crate::tr!("GitHub replied {st}", "GitHub ตอบ {st}")));
        }
        res.json().await.map_err(|_| GitHubError(502, crate::i18n::t("GitHub sent an unexpected reply", "GitHub ตอบกลับผิดรูปแบบ").into()))
    }

    fn row(core: &Core) -> Option<(String, Option<String>)> {
        crate::connections::row(core, "github")
    }

    fn connected(core: &Core) -> bool {
        Self::row(core).is_some_and(|(s, _)| s == "on")
    }

    pub fn state(&self, core: &Core) -> Value {
        let row = Self::row(core);
        let on = row.as_ref().is_some_and(|(s, _)| s == "on");
        json!({
            "ghInstalled": self.gh_installed(),
            "connected": on,
            "account": if on { json!(row.and_then(|r| r.1)) } else { Value::Null },
            "error": self.last_error.lock().unwrap().clone(),
        })
    }

    /// Checks the gh login against GitHub and marks the connection on.
    pub async fn connect(&self, core: &Core) -> Result<Value, GitHubError> {
        match self.api(reqwest::Method::GET, "/user", None).await {
            Ok(me) => {
                *self.last_error.lock().unwrap() = None;
                crate::connections::mark_verified(core, "github", me["login"].as_str().unwrap_or(""));
                Ok(self.state(core))
            }
            Err(e) => {
                *self.last_error.lock().unwrap() = Some(e.1.clone());
                core.events.emit(json!({ "type": "connections.changed" }));
                Err(e)
            }
        }
    }

    /// Startup: connect on its own when gh is logged in and the user has never chosen (no
    /// saved row). After an explicit disconnect the row says "off" and this does nothing.
    pub async fn auto_connect(&self, core: &Core) -> bool {
        let updated: Option<String> = core
            .db
            .conn()
            .query_row("SELECT updated_at FROM connections WHERE id = 'github'", [], |r| r.get(0))
            .ok();
        if Self::connected(core) || updated.is_some() {
            return false;
        }
        match self.connect(core).await {
            Ok(_) => true,
            Err(_) => {
                *self.last_error.lock().unwrap() = None; // no gh login yet: the card explains it
                false
            }
        }
    }

    pub fn disconnect(&self) {
        *self.tok.lock().unwrap() = None;
        self.prs.lock().unwrap().clear();
        *self.last_error.lock().unwrap() = None;
    }

    /// PRs (open + recent merged/closed) of the repo's GitHub origin, with CI rollup.
    pub async fn repo(&self, core: &Core, repo_path: &str, fresh: bool) -> Value {
        let origin = crate::git::exec::run_allow(std::path::Path::new(repo_path), &["remote", "get-url", "origin"], &[2, 128])
            .await
            .unwrap_or_default();
        let Some(slug) = parse_remote(&origin) else {
            return json!({ "slug": null, "connected": Self::connected(core), "prs": [], "error": null });
        };
        if !Self::connected(core) {
            return json!({ "slug": slug, "connected": false, "prs": [], "error": null });
        }
        let hit = self.prs.lock().unwrap().get(&slug).cloned();
        if let Some((at, prs)) = &hit {
            if !fresh && at.elapsed() < PR_TTL {
                return json!({ "slug": slug, "connected": true, "prs": prs, "error": null });
            }
        }
        let (owner, name) = slug.split_once('/').unwrap_or_default();
        let body = json!({ "query": PR_QUERY, "variables": { "owner": owner, "name": name } });
        match self.api(reqwest::Method::POST, "/graphql", Some(body)).await {
            Ok(r) => {
                let repo = &r["data"]["repository"];
                if repo.is_null() {
                    return json!({ "slug": slug, "connected": true, "prs": [], "error": crate::i18n::t("Repo not found on GitHub, or no access to it", "ไม่พบ repo นี้บน GitHub หรือไม่มีสิทธิ์เข้าถึง") });
                }
                let prs: Vec<Value> = repo["pullRequests"]["nodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|n| n["url"].as_str().is_some_and(|u| u.starts_with("https://github.com/")))
                    .map(|n| {
                        json!({
                            "number": n["number"], "title": n["title"], "url": n["url"], "state": n["state"],
                            "draft": n["isDraft"].as_bool().unwrap_or(false), "branch": n["headRefName"],
                            "checks": n["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["state"],
                            "review": n["reviewDecision"], "updatedAt": n["updatedAt"],
                        })
                    })
                    .collect();
                self.prs.lock().unwrap().insert(slug.clone(), (Instant::now(), prs.clone()));
                json!({ "slug": slug, "connected": true, "prs": prs, "error": null })
            }
            Err(e) => json!({ "slug": slug, "connected": true, "prs": hit.map(|h| h.1).unwrap_or_default(), "error": e.1 }),
        }
    }
}

/// gh already logged in on this machine → GitHub connects without a click (once). Retried a
/// few times: the first launch of a new build can sit on a macOS keychain prompt.
pub fn start_background(core: &Arc<Core>) {
    if core.github.opts.fake_gh {
        return;
    }
    let c = core.clone();
    tokio::spawn(async move {
        for wait in [0u64, 15, 60, 300] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            if c.github.auto_connect(&c).await {
                eprintln!("[github] connected with the gh login");
                return;
            }
            if crate::connections::row(&c, "github").is_some() {
                return; // the user chose already
            }
        }
    });
}

/// `/github…` routes.
pub async fn route(core: &Arc<Core>, method: &str, path: &str, q: &str) -> Option<Response> {
    if path != "/github" && !path.starts_with("/github/") {
        return None;
    }
    let gh = &core.github;
    let err = |e: GitHubError| Response::json(e.0, json!({ "error": "github", "message": e.1 }));
    Some(match (method, path) {
        ("GET", "/github") => Response::json(200, gh.state(core)),
        ("POST", "/github/connect") => match gh.connect(core).await {
            Ok(v) => Response::json(200, v),
            Err(e) => err(e),
        },
        _ => match crate::route::matches("/github/repos/:id", path) {
            Some(p) if method == "GET" => {
                let Ok(id) = p["id"].parse::<i64>() else { return Some(Response::error(404, "not_found")) };
                let Ok(repo) = crate::git::Registry::get(&core.db, id) else { return Some(Response::error(404, "not_found")) };
                let fresh = crate::route::query(q).get("fresh").map(String::as_str) == Some("1");
                Response::json(200, gh.repo(core, &repo.path, fresh).await)
            }
            _ => Response::error(404, "not_found"),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes() {
        assert_eq!(parse_remote("https://github.com/acme/app.git").as_deref(), Some("acme/app"));
        assert_eq!(parse_remote("git@github.com:acme/app").as_deref(), Some("acme/app"));
        assert_eq!(parse_remote("ssh://git@github.com:22/acme/app.git/").as_deref(), Some("acme/app"));
        assert_eq!(parse_remote("https://token@github.com/a/b").as_deref(), Some("a/b"));
        assert_eq!(parse_remote("https://gitlab.com/a/b"), None);
        assert_eq!(parse_remote("https://github.com.evil.io/a/b"), None);
    }
}
