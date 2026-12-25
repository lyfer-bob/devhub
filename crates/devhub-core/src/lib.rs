//! DevHub core: all disk, network and secret work behind one request router
//! (`method + path + JSON`). The desktop app reaches it through one Tauri command; the dev-only
//! test server reaches it over HTTP. Only the Claude sidecar (the Agent SDK) runs outside Rust.

pub mod connections;
pub mod api;
pub mod claude;
pub mod dashboard;
pub mod dates;
pub mod db;
pub mod envfile;
pub mod desktop;
pub mod events;
pub mod export;
pub mod git;
pub mod github;
pub mod google;
pub mod http;
pub mod i18n;
pub mod lock;
pub mod notion;
pub mod paths;
pub mod route;
pub mod secrets;
pub mod settings;
pub mod telegram;
pub mod trash;
#[doc(hidden)]
pub mod testing;

use std::path::PathBuf;
use std::sync::Arc;

pub use events::Events;
pub use http::{Body, Request, Response};

/// The number of this version; `Core::version` is what the user sees.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct CoreConfig {
    /// App data folder (holds `devhub.db`, attachments, logs).
    pub data_dir: PathBuf,
    /// OS keychain service name (separate per test run).
    pub keychain_service: String,
    /// Use an in-memory secret store instead of the OS keychain (tests only).
    pub memory_secrets: bool,
    /// DEV/TEST ONLY (set by devhub-testserver for E2E): secrets in this JSON file instead of
    /// the keychain. The desktop app always passes `None`.
    pub test_secrets_file: Option<PathBuf>,
    /// Service endpoints; tests point them at fakes (the desktop app always uses the defaults).
    pub services: Services,
}

/// Where the integrations live. Only the dev test server changes these.
#[derive(Clone, Debug)]
pub struct Services {
    pub notion_base: String,
    /// Gap between Notion requests (~3 req/s).
    pub notion_gap: std::time::Duration,
    pub google: google::GoogleOpts,
    pub github: github::GitHubOpts,
    pub claude: claude::ClaudeOpts,
    pub telegram: telegram::TelegramOpts,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            notion_base: "https://api.notion.com".into(),
            notion_gap: std::time::Duration::from_millis(350),
            google: google::GoogleOpts::default(),
            github: github::GitHubOpts::default(),
            claude: claude::ClaudeOpts::default(),
            telegram: telegram::TelegramOpts::default(),
        }
    }
}

/// Shows the system's "choose a folder" window and calls back with the choice (`None`: cancelled).
pub type FolderPicker = Box<dyn Fn(Box<dyn FnOnce(Option<PathBuf>) + Send>) + Send + Sync>;

pub struct Core {
    /// Set by the desktop app. Only the person at the screen can choose; the page just asks.
    pub folder_picker: std::sync::OnceLock<FolderPicker>,
    pub db: db::Db,
    pub secrets: Arc<dyn secrets::SecretStore>,
    pub events: Events,
    pub repos: Arc<git::Registry>,
    pub notion: notion::Notion,
    pub calendar: Arc<google::Calendar>,
    pub github: github::GitHub,
    pub dashboard: dashboard::Dashboard,
    pub api: api::Api,
    pub claude: claude::Claude,
    pub telegram: telegram::Telegram,
    /// Set by the desktop app when it was not built by the release workflow.
    pub prerelease: std::sync::OnceLock<()>,
    pub(crate) started_at: String,
    pub(crate) data_dir: PathBuf,
    /// What the last `.env` load did (key names only).
    pub(crate) env: std::sync::Mutex<envfile::Report>,
}

impl Core {
    pub fn open(cfg: CoreConfig) -> Result<Arc<Self>, db::DbError> {
        let db = db::Db::open(&cfg.data_dir.join("devhub.db"))?;
        let env = envfile::load(&db, &cfg.data_dir);
        settings::apply_language(&db);
        let secrets: Arc<dyn secrets::SecretStore> = if cfg.memory_secrets {
            Arc::new(secrets::MemoryStore::default())
        } else if let Some(f) = cfg.test_secrets_file {
            Arc::new(secrets::TestFileStore::new(f))
        } else {
            Arc::new(secrets::Keychain::new(&cfg.keychain_service))
        };
        let events = Events::new();
        let core = Self::assemble(db, secrets, events, &cfg.data_dir, &cfg.services);
        *core.env.lock().unwrap() = env;
        Ok(core)
    }

    pub(crate) fn assemble(
        db: db::Db,
        secrets: Arc<dyn secrets::SecretStore>,
        events: Events,
        data_dir: &std::path::Path,
        services: &Services,
    ) -> Arc<Self> {
        let core = Arc::new(Self {
            folder_picker: Default::default(),
            db,
            secrets,
            repos: git::Registry::new(events.clone()),
            notion: notion::Notion::new(&services.notion_base, services.notion_gap),
            calendar: Arc::new(google::Calendar::new(services.google.clone())),
            github: github::GitHub::new(services.github.clone()),
            dashboard: Default::default(),
            api: api::Api::new(data_dir),
            claude: claude::Claude::new(&services.claude),
            telegram: telegram::Telegram::new(services.telegram.clone()),
            events,
            prerelease: Default::default(),
            started_at: now_iso(),
            data_dir: data_dir.to_path_buf(),
            env: Default::default(),
        });
        core.claude.bind(&core);
        claude::trust::init(&core);
        core
    }

    /// "1.3.0" for a published release, "1.3.0 (pre-release)" for a build made before it.
    pub fn version(&self) -> String {
        let mark = if self.prerelease.get().is_some() { " (pre-release)" } else { "" };
        format!("{VERSION}{mark}")
    }

    /// Starts background work (calendar and GitHub refresh, dashboard scan, Claude Code
    /// update, Telegram bot).
    /// Call once inside a Tokio runtime.
    pub fn start(self: &Arc<Self>) {
        google::start_background(self);
        github::start_background(self);
        dashboard::start_background(self);
        claude::update::start_background(self);
        claude::start_background(self);
        let c = self.clone();
        tokio::spawn(async move { c.telegram.start(&c).await });
    }

    /// The `.env` load report (key names and problems, never values); `reload` reads it again.
    fn env_report(&self, reload: bool) -> Response {
        if reload {
            let r = envfile::load(&self.db, &self.data_dir);
            *self.env.lock().unwrap() = r;
            self.events.emit(serde_json::json!({ "type": "dashboard.changed" }));
        }
        let r = self.env.lock().unwrap().clone();
        let mut v = serde_json::to_value(r).unwrap_or_default();
        v["keys"] = serde_json::json!(envfile::KEYS
            .iter()
            .map(|(k, en, th)| serde_json::json!({ "key": k, "about": i18n::t(en, th) }))
            .collect::<Vec<_>>());
        Response::json(200, v)
    }

    /// Answers one request. Never panics on bad input: bad requests get 4xx JSON errors.
    pub async fn handle(self: &Arc<Self>, req: Request) -> Response {
        if !http::path_ok(&req.path) {
            return Response::error(400, "bad_path");
        }
        let (path, query) = http::split_path(&req.path);
        let method = req.method.to_ascii_uppercase();
        match (method.as_str(), path) {
            ("GET", "/health") => Response::json(
                200,
                serde_json::json!({ "ok": true, "version": self.version(), "startedAt": self.started_at }),
            ),
            ("GET", "/settings") => settings::get(&self.db),
            ("PATCH", "/settings") => settings::patch(&self.db, &req.body),
            ("GET", "/settings/env") => self.env_report(false),
            ("POST", "/settings/env/reload") => self.env_report(true),
            ("POST", "/folder") => self.pick_folder().await,
            _ => {
                if let Some(r) =
                    git::route(&self.repos, &self.db, &method, path, query, &req.body).await
                {
                    return r;
                }
                if let Some(r) = self.connections_route(&method, path, &req.body).await {
                    return r;
                }
                if let Some(r) = notion::route(self, &method, path, query, &req.body).await {
                    return r;
                }
                if let Some(r) = google::route(self, &method, path, query, &req.body).await {
                    return r;
                }
                if let Some(r) = github::route(self, &method, path, query).await {
                    return r;
                }
                if let Some(r) = dashboard::route(self, &method, path, query, &req.body).await {
                    return r;
                }
                if let Some(r) = api::route(self, &method, path, query, &req.body).await {
                    return r;
                }
                if let Some(r) = claude::route(self, &method, path, &req.body).await {
                    return r;
                }
                if let Some(r) = telegram::route(self, &method, path, query, &req.body).await {
                    return r;
                }
                Response::error(404, "not_found")
            }
        }
    }

    /// `POST /folder`: the path the user chose, or null.
    async fn pick_folder(&self) -> Response {
        let Some(pick) = self.folder_picker.get() else { return Response::error(404, "not_found") };
        let (tx, rx) = tokio::sync::oneshot::channel();
        pick(Box::new(move |p| {
            let _ = tx.send(p);
        }));
        let path = rx.await.ok().flatten().map(|p| p.to_string_lossy().into_owned());
        Response::json(200, serde_json::json!({ "path": path }))
    }

    /// `/connections…`: the list, pasted tokens, the Claude mode and sign-out. Every change
    /// answers with the whole list.
    async fn connections_route(self: &Arc<Self>, method: &str, path: &str, body: &Body) -> Option<Response> {
        if path == "/connections" {
            return Some(match method {
                "GET" => Response::json(200, self.connection_list()),
                _ => Response::error(404, "not_found"),
            });
        }
        if path == "/connections/claude/mode" && method == "PUT" {
            if let Some(r) = connections::set_claude_mode(self, body) {
                return Some(r);
            }
            return Some(Response::json(200, self.connection_list()));
        }
        if let Some(p) = route::matches("/connections/:id/test", path).filter(|_| method == "POST") {
            return Some(self.test_connection(&p["id"]).await);
        }
        let p = route::matches("/connections/:id/token", path).or_else(|| route::matches("/connections/:id", path))?;
        let id = p["id"].as_str();
        if !connections::IDS.contains(&id) {
            return Some(Response::error(404, "not_found"));
        }
        match (method, path.ends_with("/token")) {
            ("PUT", true) => {
                let Some(r) = connections::save_token(self, id, body).await else {
                    // Google and GitHub sign in; they take no pasted token.
                    return Some(Response::error(400, "not_supported"));
                };
                if r.status != 200 {
                    return Some(r);
                }
                match id {
                    // Check the token in the background; success shows the integration name.
                    "notion" => {
                        let c = self.clone();
                        tokio::spawn(async move {
                            let _ = c.notion.verify(&c).await;
                        });
                    }
                    // Start polling with the new token and show a pairing code.
                    "telegram" => self.telegram.token_saved(self).await,
                    _ => {}
                }
            }
            ("DELETE", false) => {
                match id {
                    "telegram" => self.telegram.disconnected(self).await,
                    "github" => self.github.disconnect(),
                    // Revoke the grant at Google and drop the cached events too.
                    "google" => self.calendar.sign_out(self).await,
                    _ => {}
                }
                connections::disconnect(self, id);
            }
            _ => return Some(Response::error(404, "not_found")),
        }
        Some(Response::json(200, self.connection_list()))
    }

    /// `POST /connections/:id/test`: calls the service now, with the saved login.
    async fn test_connection(&self, id: &str) -> Response {
        let start = std::time::Instant::now();
        let r = match id {
            "notion" => self.notion.verify(self).await.map_err(|e| e.1),
            "google" => self.calendar.check(self).await,
            "github" => self.github.connect(self).await.map_err(|e| e.1).map(|v| v["account"].as_str().unwrap_or("").to_string()),
            "claude" => self.claude.check(self).await,
            "telegram" => self.telegram.check(self).await,
            _ => return Response::error(404, "not_found"),
        };
        match r {
            Ok(detail) => Response::json(200, serde_json::json!({ "detail": detail, "ms": start.elapsed().as_millis() as u64 })),
            Err(message) => Response::json(502, serde_json::json!({ "error": "test_failed", "message": message })),
        }
    }

    fn connection_list(&self) -> serde_json::Value {
        let local = self.claude.fake_local() || paths::claude_installed();
        connections::list(self, local)
    }
}

/// Local YYYY-MM-DD (DEVHUB_TODAY overrides it in tests and E2E).
pub fn local_today() -> String {
    if let Ok(d) = std::env::var("DEVHUB_TODAY") {
        if d.len() == 10 {
            return d;
        }
    }
    dates::now_local().date().to_string()
}

/// `2026-12-15T10:09:44.024Z`, like JS `new Date().toISOString()`.
pub fn now_iso_ms() -> String {
    dates::iso_ms(dates::now_ms())
}

pub fn now_iso() -> String {
    jiff::Timestamp::now().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn core() -> Arc<Core> {
        crate::testing::core()
    }

    fn req(method: &str, path: &str, body: Body) -> Request {
        Request { method: method.into(), path: path.into(), body }
    }

    #[tokio::test]
    async fn routes_health_settings_and_refuses_odd_paths() {
        let c = core();
        let h = c.handle(req("get", "/health", Body::None)).await;
        assert_eq!(h.status, 200);
        assert_eq!(h.json.as_ref().unwrap()["ok"], json!(true));
        assert_eq!(h.json.as_ref().unwrap()["version"], json!(VERSION));
        c.prerelease.set(()).unwrap();
        let h = c.handle(req("GET", "/health", Body::None)).await;
        assert_eq!(h.json.as_ref().unwrap()["version"], json!(format!("{VERSION} (pre-release)")));
        let s = c.handle(req("PATCH", "/settings", Body::Json(json!({ "claudeUpdate": false })))).await;
        assert_eq!(s.json, Some(json!({ "claudeUpdate": false, "language": "en", "personFilter": { "pages": {} } })));
        assert_eq!(c.handle(req("GET", "/a/../settings", Body::None)).await.status, 400);
        assert_eq!(c.handle(req("GET", "//evil.com/x", Body::None)).await.status, 400);
        // An unknown route: not found, never a panic.
        assert_eq!(c.handle(req("GET", "/telegram/status", Body::None)).await.status, 404);
    }
}
