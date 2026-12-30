//! Claude Workspace. The core owns everything here: projects, session costs, auth,
//! the live run registry, approvals and the hard deny rules. Only the Agent SDK itself runs in a
//! small Node sidecar (see `sidecar.rs`), which asks the core before every tool call.

pub mod activity;
pub mod attach;
pub mod cli;
pub mod files;
pub mod open;
pub mod shell;
pub mod undo;
pub mod update;
pub mod chat;
pub mod guard;
pub mod mcp;
pub mod question;
pub mod sidecar;
pub mod trust;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use regex::Regex;
use rusqlite::OptionalExtension;
use serde_json::{json, Map, Value};

use crate::api::model::{js_len, js_take};
use crate::i18n;
use crate::route::matches;
use crate::secrets::names;
use crate::{Body, Core, Response};
use activity::Activity;
use chat::{ChatBuilder, Usage};
use sidecar::{Handler, Incoming, Sidecar, SidecarCmd};

/// Largest file shown in an approval diff.
pub const DIFF_BYTES: usize = 1_500_000;
/// Modes the UI may pick. `bypassPermissions` is deliberately not accepted (security rule 3).
/// `auto` (the default): a model classifier approves each call and asks through
/// canUseTool when unsure; the deny-rule hook still runs first in every mode.
pub const MODES: [&str; 4] = ["default", "acceptEdits", "plan", "auto"];

/// Effort levels Claude Code knows; which ones a model has comes with the model list.
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

const CALL: Duration = Duration::from_secs(30);
/// A little over the sidecar's own limit (`TEXT_MS`).
const TEXT: Duration = Duration::from_secs(130);

#[derive(Clone, Debug)]
pub struct ClaudeOpts {
    pub sidecar: Option<SidecarCmd>,
    /// Tests and E2E: report the local Claude Code login as ready without running `claude`.
    pub fake_auth: bool,
    /// The Claude API, only to check a pasted key (tests point it elsewhere).
    pub api_base: String,
}

impl Default for ClaudeOpts {
    fn default() -> Self {
        Self { sidecar: SidecarCmd::bundled(), fake_auth: false, api_base: "https://api.anthropic.com".into() }
    }
}

#[derive(Debug)]
pub struct ClaudeError(pub u16, pub String);

impl Claude {
    /// Refuses to start when the machine's Claude Code is too old for the Agent SDK.
    pub async fn check_cli() -> R<()> {
        match crate::paths::claude_exe() {
            Some(exe) => match cli::problem(&exe).await {
                Some(m) => Err(ClaudeError::conflict(m)),
                None => Ok(()),
            },
            None => Ok(()),
        }
    }
}

impl ClaudeError {
    fn bad(m: impl Into<String>) -> Self {
        Self(400, m.into())
    }
    fn not_found(m: impl Into<String>) -> Self {
        Self(404, m.into())
    }
    fn conflict(m: impl Into<String>) -> Self {
        Self(409, m.into())
    }
    pub fn response(self) -> Response {
        let code = match self.0 {
            404 => "not_found",
            409 => "conflict",
            400 => "bad_request",
            502 => "claude_unavailable",
            _ => "internal",
        };
        Response::json(self.0, json!({ "error": code, "message": self.1 }))
    }
}

impl From<rusqlite::Error> for ClaudeError {
    fn from(_: rusqlite::Error) -> Self {
        Self(500, "internal".into())
    }
}

type R<T> = Result<T, ClaudeError>;

fn sidecar_err(e: String) -> ClaudeError {
    ClaudeError(502, e)
}

static SESSION_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$").unwrap());

pub fn check_session_id(id: &str) -> R<&str> {
    if SESSION_ID.is_match(id) {
        Ok(id)
    } else {
        Err(ClaudeError::bad(i18n::t("Invalid session id", "session id ไม่ถูกต้อง")))
    }
}

#[derive(Clone, Debug)]
pub struct Project {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub added_at: String,
}

impl Project {
    /// The project says itself how work is done in it: Claude Code reads these files on its own.
    pub fn has_rules(&self) -> bool {
        let dir = std::path::Path::new(&self.path);
        ["CLAUDE.md", ".claude/CLAUDE.md"].iter().any(|f| dir.join(f).is_file())
    }

    /// `untrusted`: the files in it that need the user's word before Claude Code starts there.
    pub fn json(&self, core: &Core) -> Value {
        json!({
            "id": self.id, "path": self.path, "name": self.name, "addedAt": self.added_at,
            "untrusted": trust::pending(core, &self.path),
            "rules": self.has_rules(),
        })
    }
}

struct Pending {
    approval: Value,
    ask: u64,
    /// The tool call this is about (empty when the SDK gave none).
    tool_id: String,
    tool: String,
    suggestions: Value,
    /// AskUserQuestion: the tool input and its questions, answered with `answer`.
    question: Option<(Value, Vec<Value>)>,
}

struct Run {
    id: String,
    project_id: i64,
    cwd: PathBuf,
    session_id: Option<String>,
    state: &'static str,
    mode: String,
    /// Model id and effort in use, as Claude Code reports them.
    model: Option<String>,
    effort: Option<String>,
    error: Option<String>,
    chat: ChatBuilder,
    usage: Usage,
    pending: IndexMap<String, Pending>,
    current_mid: String,
    local_ids: u64,
    /// Started from a Notion task: link the session to the page once its id is known.
    task_page: Option<String>,
    session_linked: bool,
    /// Undo points taken before git commands, by tool-use id.
    undo: IndexMap<String, String>,
    /// After an Undo: the point taken just before it, so it can be redone.
    redo: IndexMap<String, String>,
    /// Why the guard asked for approval, by tool-use id (shown on the approval card).
    ask_reasons: HashMap<String, String>,
    /// Calls to MCP servers: too many in a short time ask the user.
    mcp: mcp::Watch,
    /// Tool calls and background tasks running now.
    activity: Activity,
    /// What Claude Code thinks the user types next (shown as the placeholder; Tab takes it).
    suggestion: Option<String>,
}

impl Run {
    fn info(&self) -> Value {
        let mut v = json!({
            "id": self.id,
            "projectId": self.project_id,
            "sessionId": self.session_id,
            "state": self.state,
            "mode": self.mode,
            "model": self.model,
            "effort": self.effort,
            "approvals": self.pending.values().map(|p| p.approval.clone()).collect::<Vec<_>>(),
            "usage": self.usage.json(),
            "undo": self.undo,
            "redo": self.redo,
            "activity": self.activity.json(),
            "suggestion": self.suggestion,
        });
        if let Some(e) = &self.error {
            v["error"] = json!(e);
        }
        v
    }

    /// Takes `{model, effort}` as reported by Claude Code. True when something changed.
    fn set_model(&mut self, v: &Value) -> bool {
        let get = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let Some(model) = get("model") else { return false };
        let new = (Some(model), get("effort"));
        let changed = (&self.model, &self.effort) != (&new.0, &new.1);
        (self.model, self.effort) = new;
        changed
    }

    fn live(&self) -> bool {
        self.state != "ended" && self.state != "error"
    }
}

/// Things to do once the runs lock is released.
/// Why this write to Notion is refused: it is on a task only the lead may change.
async fn lead_only(core: &Core, t: Option<crate::notion::lock::Targets>) -> Option<String> {
    let why = core.notion.refuses(core, &t?).await?;
    eprintln!("[claude] blocked a Notion change");
    Some(why)
}

#[derive(Default)]
struct Out {
    events: Vec<Value>,
    replies: Vec<(u64, Value)>,
    cost: Option<(String, f64)>,
    link: Option<(String, String)>,
    /// Guard replies that wait for an undo point first: (ask, reply, run id, tool-use id, cwd).
    snapshots: Vec<(u64, Value, String, String, PathBuf)>,
    /// Guard replies that first need a look at Notion: is it one of the lead's tasks?
    notion: HashMap<u64, crate::notion::lock::Targets>,
}

pub struct Claude {
    /// The core this belongs to (set once by `Core::assemble`), for sidecar messages.
    core: OnceLock<Weak<Core>>,
    sidecar: Sidecar,
    runs: Mutex<IndexMap<String, Run>>,
    pub(crate) updater: update::Updater,
    fake_auth: bool,
    api_base: String,
}

/// Body of `POST /claude/runs`.
#[derive(Debug)]
pub struct StartRun {
    pub project_id: i64,
    pub session_id: Option<String>,
    pub fork: bool,
    pub prompt: String,
    pub mode: String,
    /// `None`: what Claude Code's own settings say.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Ids of attached files (see `attach`).
    pub files: Vec<String>,
}

impl StartRun {
    fn parse(v: &Value) -> R<Self> {
        let o = v.as_object().ok_or_else(|| ClaudeError::bad("invalid body"))?;
        let project_id = o
            .get("projectId")
            .and_then(Value::as_f64)
            .filter(|n| n.fract() == 0.0 && n.abs() < 9e15)
            .ok_or_else(|| ClaudeError::bad(i18n::t("projectId must be a number", "projectId ต้องเป็นตัวเลข")))? as i64;
        let session_id = match o.get("sessionId") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            _ => return Err(ClaudeError::bad(i18n::t("Invalid sessionId", "sessionId ไม่ถูกต้อง"))),
        };
        let fork = match o.get("fork") {
            None => false,
            Some(Value::Bool(b)) => *b,
            _ => return Err(ClaudeError::bad(i18n::t("fork must be true/false", "fork ต้องเป็น true/false"))),
        };
        let prompt = o.get("prompt").and_then(Value::as_str).unwrap_or_default().to_string();
        let files = parse_files(o.get("files"))?;
        if (prompt.is_empty() && files.is_empty()) || js_len(&prompt) > 100_000 {
            return Err(ClaudeError::bad(i18n::t("prompt: 1–100000 characters", "prompt: 1–100000 ตัวอักษร")));
        }
        let mode = parse_mode(o.get("mode"), true)?;
        let model = parse_model(o.get("model"))?;
        let effort = parse_effort(o.get("effort"))?;
        Ok(Self { project_id, session_id, fork, prompt, mode, model, effort, files })
    }
}

fn parse_files(v: Option<&Value>) -> R<Vec<String>> {
    match v {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::Array(a)) if a.len() <= attach::MAX_FILES && a.iter().all(Value::is_string) => {
            Ok(a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        }
        _ => Err(ClaudeError::bad(i18n::t("Up to 10 files per message", "แนบได้ไม่เกิน 10 ไฟล์ต่อข้อความ"))),
    }
}

fn parse_mode(v: Option<&Value>, optional: bool) -> R<String> {
    match v {
        None if optional => Ok("default".into()),
        Some(Value::String(m)) if MODES.contains(&m.as_str()) => Ok(m.clone()),
        _ => Err(ClaudeError::bad(i18n::t("mode must be default, acceptEdits, plan or auto", "mode ต้องเป็น default, acceptEdits, plan หรือ auto"))),
    }
}

/// A model from the list. Claude Code decides whether it exists; this only keeps the value sane.
fn parse_model(v: Option<&Value>) -> R<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(m))
            if (1..=200).contains(&m.len())
                && !m.starts_with('-')
                && m.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:/@[]".contains(&b)) =>
        {
            Ok(Some(m.clone()))
        }
        _ => Err(ClaudeError::bad(i18n::t("Invalid model", "model ไม่ถูกต้อง"))),
    }
}

fn parse_effort(v: Option<&Value>) -> R<Option<String>> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(e)) if EFFORTS.contains(&e.as_str()) => Ok(Some(e.clone())),
        _ => Err(ClaudeError::bad(i18n::t("Invalid effort", "effort ไม่ถูกต้อง"))),
    }
}

fn handler(weak: Weak<Core>) -> Handler {
    Arc::new(move |inc| {
        if let Some(core) = weak.upgrade() {
            core.claude.incoming(&core, inc);
        }
    })
}

impl Claude {
    /// Tests and E2E: report Claude Code as installed.
    pub(crate) fn fake_local(&self) -> bool {
        self.fake_auth
    }

    pub fn new(opts: &ClaudeOpts) -> Self {
        Self { core: OnceLock::new(), sidecar: Sidecar::new(opts.sidecar.clone()), runs: Mutex::new(IndexMap::new()), updater: Default::default(), fake_auth: opts.fake_auth, api_base: opts.api_base.clone() }
    }

    pub(crate) fn bind(&self, core: &Arc<Core>) {
        let _ = self.core.set(Arc::downgrade(core));
    }

    /// Frees the sidecar's memory after a quiet spell. Sessions that are open keep it.
    pub async fn rest(&self, idle: std::time::Duration) -> bool {
        self.sidecar.stop_if_idle(idle, || self.runs.lock().unwrap().values().any(Run::live)).await
    }

    async fn call(&self, _core: &Core, method: &str, params: Value) -> R<Value> {
        let weak = self.core.get().cloned().unwrap_or_default();
        self.sidecar.call(&handler(weak), method, params, CALL).await.map_err(sidecar_err)
    }

    // --- projects ------------------------------------------------------------------------

    pub fn projects(core: &Core) -> R<Vec<Project>> {
        let c = core.db.conn();
        let mut st = c.prepare("SELECT id, path, name, added_at FROM claude_projects ORDER BY name")?;
        let rows = st
            .query_map([], |r| Ok(Project { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? }))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn project(core: &Core, id: i64) -> R<Project> {
        core.db
            .conn()
            .query_row("SELECT id, path, name, added_at FROM claude_projects WHERE id = ?1", [id], |r| {
                Ok(Project { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, added_at: r.get(3)? })
            })
            .optional()?
            .ok_or_else(|| ClaudeError::not_found(i18n::t("Project not found", "ไม่พบโปรเจกต์")))
    }

    fn add_project(core: &Core, input: &str) -> R<Project> {
        if !Path::new(input).is_absolute() {
            return Err(ClaudeError::bad(i18n::t("Needs a full path, e.g. /Users/you/project", "ต้องเป็น path เต็ม เช่น /Users/you/project")));
        }
        // Sessions are keyed by the real cwd, so store the resolved path.
        let path = dunce::canonicalize(input)
            .ok()
            .filter(|p| p.is_dir())
            .ok_or_else(|| ClaudeError::bad(i18n::t("Folder not found", "ไม่พบโฟลเดอร์นี้")))?;
        let path = path.to_string_lossy().into_owned();
        let existing = core
            .db
            .conn()
            .query_row("SELECT id FROM claude_projects WHERE path = ?1", [&path], |r| r.get::<_, i64>(0))
            .optional()?;
        if let Some(id) = existing {
            return Self::project(core, id);
        }
        let name = Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| path.clone());
        let id = {
            let c = core.db.conn();
            c.execute(
                "INSERT INTO claude_projects (path, name, added_at) VALUES (?1, ?2, ?3)",
                (&path, &name, crate::now_iso_ms()),
            )?;
            c.last_insert_rowid()
        };
        Self::project(core, id)
    }

    async fn remove_project(&self, core: &Arc<Core>, id: i64) -> R<()> {
        let ids: Vec<String> = self.runs.lock().unwrap().values().filter(|r| r.project_id == id).map(|r| r.id.clone()).collect();
        for r in ids {
            self.close_run(core, &r).await;
        }
        core.db.conn().execute("DELETE FROM claude_projects WHERE id = ?1", [id])?;
        Ok(())
    }

    // --- sessions (read from ~/.claude through the SDK) -----------------------------------

    pub async fn sessions(&self, core: &Core, project_id: i64) -> R<Vec<Value>> {
        let p = Self::project(core, project_id)?;
        let list = self.call(core, "listSessions", json!({ "dir": p.path, "limit": 200 })).await?;
        let mut list: Vec<Value> = list
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !truthy(s.get("archived")))
            .collect();
        let lm = |s: &Value| s.get("lastModified").and_then(Value::as_f64).unwrap_or(0.0);
        list.sort_by(|a, b| lm(b).partial_cmp(&lm(a)).unwrap_or(std::cmp::Ordering::Equal));
        Ok(list
            .iter()
            .map(|s| {
                let str_of = |k: &str| s.get(k).and_then(Value::as_str).filter(|v| !v.is_empty());
                let title = str_of("customTitle").or(str_of("summary")).or(str_of("firstPrompt")).unwrap_or("session");
                let mut o = json!({
                    "id": s.get("sessionId").cloned().unwrap_or(Value::Null),
                    "title": js_take(title, 200),
                    "lastModified": s.get("lastModified").cloned().unwrap_or(json!(0)),
                });
                if truthy(s.get("createdAt")) {
                    o["createdAt"] = s["createdAt"].clone();
                }
                for k in ["gitBranch", "tag"] {
                    if let Some(v) = str_of(k) {
                        o[k] = json!(v);
                    }
                }
                o["customTitle"] = json!(str_of("customTitle").is_some());
                o
            })
            .collect())
    }

    pub(crate) async fn history(&self, core: &Arc<Core>, project_id: i64, sid: &str) -> R<Value> {
        let p = Self::project(core, project_id)?;
        check_session_id(sid)?;
        let mut params = json!({ "sessionId": sid, "dir": p.path });
        let file = files::config_dir().and_then(|c| files::session_files(&c, &p.path, sid).into_iter().next());
        let big = file.filter(|f| f.metadata().is_ok_and(|m| m.len() > BIG_SESSION));
        let msgs = match big.as_deref().and_then(std::path::Path::to_str) {
            Some(f) => {
                params["file"] = json!(f);
                self.sidecar.call_once("getSessionMessages", params, CALL).await.map_err(sidecar_err)?
            }
            None => self.call(core, "getSessionMessages", params).await?,
        };
        let (items, mut usage) = chat::history_to_chat(msgs.as_array().map(Vec::as_slice).unwrap_or_default());
        usage.cost = core
            .db
            .conn()
            .query_row("SELECT cost_usd FROM claude_costs WHERE session_id = ?1", [sid], |r| r.get::<_, f64>(0))
            .optional()?;
        Ok(json!({ "items": items, "usage": usage.json() }))
    }

    async fn session_call(&self, core: &Arc<Core>, project_id: i64, sid: &str, method: &str, extra: Value) -> R<Value> {
        let p = Self::project(core, project_id)?;
        check_session_id(sid)?;
        let mut params = json!({ "sessionId": sid, "dir": p.path });
        if let (Some(o), Some(e)) = (params.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        let r = self.call(core, method, params).await?;
        core.events.emit(json!({ "type": "claude.sessions", "projectId": project_id }));
        Ok(r)
    }

    /// "Delete session": the transcript (and its subagent folder) go to the Trash. Refused while
    /// the session is running here.
    pub async fn trash_session(&self, core: &Arc<Core>, project_id: i64, sid: &str) -> R<()> {
        let p = Self::project(core, project_id)?;
        check_session_id(sid)?;
        if self.runs.lock().unwrap().values().any(|r| r.live() && r.session_id.as_deref() == Some(sid)) {
            return Err(ClaudeError::conflict(i18n::t("This session is running: close it before deleting", "session นี้กำลังทำงานอยู่ ปิดก่อนแล้วค่อยลบ")));
        }
        let files = files::config_dir().map(|c| files::session_files(&c, &p.path, sid)).unwrap_or_default();
        if files.is_empty() {
            return Err(ClaudeError::not_found(i18n::t("No file for this session in ~/.claude/projects", "ไม่พบไฟล์ของ session นี้ใน ~/.claude/projects")));
        }
        for f in &files {
            crate::trash::to_trash(f).map_err(|e| ClaudeError(500, crate::tr!("Cannot move to the trash: {e}", "ย้ายไปถังขยะไม่ได้: {e}")))?;
        }
        core.db.conn().execute("UPDATE task_links SET session_id = NULL WHERE session_id = ?1", [sid])?;
        core.events.emit(json!({ "type": "claude.sessions", "projectId": project_id }));
        Ok(())
    }

    // --- auth ----------------------------------------------------------------------------

    fn auth_mode(core: &Core) -> String {
        core.db
            .conn()
            .query_row("SELECT claude_mode FROM connections WHERE id = 'claude'", [], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
            .filter(|m| m == "api")
            .unwrap_or_else(|| "local".into())
    }

    async fn auth(&self, core: &Core) -> Value {
        let mode = Self::auth_mode(core);
        if mode == "api" {
            let set = matches!(core.secrets.get(names::CLAUDE_API_KEY), Ok(Some(_)));
            return json!({ "mode": mode, "ready": set, "method": if set { json!("API key") } else { Value::Null } });
        }
        let (logged_in, method) = if self.fake_auth { (true, Some("fake".to_string())) } else { local_status().await };
        json!({ "mode": mode, "ready": logged_in, "method": method })
    }

    /// The Test button. Uses no tokens: asks Claude Code for its login, or the API for its
    /// models with the saved key.
    pub(crate) async fn check(&self, core: &Core) -> Result<String, String> {
        if Self::auth_mode(core) != "api" {
            if self.fake_auth || local_status().await.0 {
                return Ok(i18n::t("logged in with Claude Code", "login ด้วย Claude Code อยู่").into());
            }
            return Err(if crate::paths::claude_installed() {
                i18n::t("Claude Code is not logged in · run claude in a terminal, then /login", "Claude Code ยังไม่ได้ login · เปิด terminal รัน claude แล้วพิมพ์ /login")
            } else {
                i18n::t("Claude Code is not installed on this machine", "ยังไม่ได้ติดตั้ง Claude Code ในเครื่องนี้")
            }
            .into());
        }
        let Ok(Some(key)) = core.secrets.get(names::CLAUDE_API_KEY) else {
            return Err(i18n::t("No Claude API key saved yet", "ยังไม่ได้บันทึก Claude API key").into());
        };
        let offline = || i18n::t("Cannot reach the Claude API (check the internet connection)", "ติดต่อ Claude API ไม่ได้ (ตรวจอินเทอร์เน็ต)").to_string();
        // No redirects: the key must not follow one to another host.
        let http = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(CALL).build().map_err(|_| offline())?;
        let res = http
            .get(format!("{}/v1/models?limit=1", self.api_base))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .send()
            .await
            .map_err(|_| offline())?;
        match res.status().as_u16() {
            200 => Ok(i18n::t("the API key works", "API key ใช้ได้").into()),
            401 | 403 => Err(i18n::t("The API key was refused · paste a new one", "API key ใช้ไม่ได้ · วาง key ใหม่").into()),
            status => Err(crate::tr!("The Claude API answered HTTP {status}", "Claude API ตอบ HTTP {status}")),
        }
    }

    // --- runs ----------------------------------------------------------------------------

    /// A turn is running or starting.
    pub(crate) fn busy(&self) -> bool {
        self.runs.lock().unwrap().values().any(|r| r.state == "running" || r.state == "starting")
    }

    pub fn list_runs(&self) -> Vec<Value> {
        self.runs.lock().unwrap().values().map(Run::info).collect()
    }

    pub(crate) fn run_items(&self, id: &str) -> R<Vec<Value>> {
        let runs = self.runs.lock().unwrap();
        let r = runs.get(id).ok_or_else(|| ClaudeError::not_found(i18n::t("No running session with this id", "ไม่พบ session ที่กำลังทำงาน")))?;
        Ok(r.chat.items.clone())
    }

    /// Folder, login and Claude Code binary for the sidecar.
    fn base_options(core: &Core, cwd: &str) -> R<Value> {
        let mut options = json!({ "cwd": cwd });
        // API-key mode: the key goes from the keychain to the sidecar for this call only. It is
        // never logged or sent to the UI.
        if Self::auth_mode(core) == "api" {
            match core.secrets.get(names::CLAUDE_API_KEY) {
                Ok(Some(k)) => options["apiKey"] = json!(k),
                _ => return Err(ClaudeError::conflict(i18n::t("No Claude API key saved yet on the Connections page", "ยังไม่ได้บันทึก Claude API key ในหน้า Connections"))),
            }
        }
        // The Claude Code already installed on this machine (same version and login as the
        // terminal). Without it the SDK looks for its own native binary next to its module.
        if let Some(exe) = crate::paths::claude_exe() {
            options["claudePath"] = json!(exe.to_string_lossy());
        }
        Ok(options)
    }

    /// One text from Claude about something DevHub collected. It has no tools and sees no project:
    /// what others wrote in that text can at worst change the words of the answer.
    pub async fn text(&self, core: &Arc<Core>, system: &str, prompt: &str) -> R<String> {
        self.updater.wait().await?;
        Self::check_cli().await?;
        let options = Self::base_options(core, &std::env::temp_dir().to_string_lossy())?;
        let weak = self.core.get().cloned().unwrap_or_default();
        let params = json!({ "options": options, "system": system, "prompt": prompt, "model": "sonnet" });
        let r = self.sidecar.call(&handler(weak), "text", params, TEXT).await.map_err(sidecar_err)?;
        Ok(r.as_str().unwrap_or("").to_string())
    }

    /// Models this login can use in a project, and what Claude Code would use by itself.
    async fn models(&self, core: &Arc<Core>, project_id: i64) -> R<Value> {
        let p = Self::project(core, project_id)?;
        trust::check(core, &p.path)?;
        Self::check_cli().await?;
        let options = Self::base_options(core, &p.path)?;
        let r = self.call(core, "models", json!({ "options": options })).await?;
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let models: Vec<Value> = r["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| !text(m, "value").is_empty())
            .map(|m| {
                json!({
                    "value": text(m, "value"),
                    "id": Some(text(m, "resolvedModel")).filter(|s| !s.is_empty()).unwrap_or_else(|| text(m, "value")),
                    "name": Some(text(m, "displayName")).filter(|s| !s.is_empty()).unwrap_or_else(|| text(m, "value")),
                    "description": text(m, "description"),
                    "efforts": m.get("supportedEffortLevels").and_then(Value::as_array).into_iter().flatten()
                        .filter(|e| e.as_str().is_some_and(|e| EFFORTS.contains(&e))).collect::<Vec<_>>(),
                    "auto": truthy(m.get("supportsAutoMode")),
                })
            })
            .collect();
        let known = |k: &str| r["current"].get(k).cloned().unwrap_or(Value::Null);
        Ok(json!({ "models": models, "current": { "model": known("model"), "effort": known("effort") } }))
    }

    /// Changes the model and/or effort of a live run, from its next message on.
    async fn set_model(&self, core: &Arc<Core>, id: &str, model: Option<String>, effort: Option<String>) -> R<()> {
        self.with_run(id, |_| Ok(()))?;
        let mut params = json!({ "runId": id });
        if let Some(m) = model {
            params["model"] = json!(m);
        }
        if let Some(e) = effort {
            params["effort"] = json!(e);
        }
        let now = self.call(core, "setModel", params).await?;
        let _ = self.with_run(id, |r| {
            r.set_model(&now);
            Ok(())
        });
        self.emit_run(core, id);
        Ok(())
    }

    /// Starts a run. `task_page`: a Notion page to link to the new session once its id is known.
    pub async fn start_run(&self, core: &Arc<Core>, b: StartRun, task_page: Option<String>) -> R<Value> {
        let p = Self::project(core, b.project_id)?;
        if let Some(s) = &b.session_id {
            check_session_id(s)?;
        }
        if !MODES.contains(&b.mode.as_str()) {
            return Err(ClaudeError::bad(i18n::t("Invalid mode", "mode ไม่ถูกต้อง")));
        }
        trust::check(core, &p.path)?;
        let (prompt, images) = attach::compose(&core.data_dir, &b.prompt, &b.files)?;
        self.updater.wait().await?;
        Self::check_cli().await?;
        if let (Some(s), false) = (&b.session_id, b.fork) {
            let busy = self
                .runs
                .lock()
                .unwrap()
                .values()
                .any(|r| r.session_id.as_deref() == Some(s) && (r.state == "running" || r.state == "starting"));
            if busy {
                return Err(ClaudeError::conflict(i18n::t("This session is already running", "session นี้กำลังทำงานอยู่")));
            }
        }
        let mut options = Self::base_options(core, &p.path)?;
        let id = uuid::Uuid::new_v4().to_string();
        let mut run = Run {
            id: id.clone(),
            project_id: p.id,
            cwd: PathBuf::from(&p.path),
            session_id: if b.fork { None } else { b.session_id.clone() },
            state: "starting",
            mode: b.mode.clone(),
            model: None,
            effort: None,
            error: None,
            chat: ChatBuilder::default(),
            usage: Usage { cost: Some(0.0), ..Default::default() },
            pending: IndexMap::new(),
            current_mid: String::new(),
            local_ids: 0,
            task_page,
            session_linked: false,
            undo: IndexMap::new(),
            redo: IndexMap::new(),
            ask_reasons: HashMap::new(),
            mcp: mcp::Watch::default(),
            activity: Activity::default(),
            suggestion: None,
        };
        let item = run.chat.upsert(chat::user_row(&format!("local-{id}-0"), &prompt));
        run.local_ids = 1;
        let info = run.info();
        self.runs.lock().unwrap().insert(id.clone(), run);
        core.events.emit(json!({ "type": "claude.item", "runId": id, "item": item }));
        // Attached files live outside the project: Claude may read them without asking.
        let attached = attach::root(&core.data_dir);
        let _ = std::fs::create_dir_all(&attached);
        options["additionalDirectories"] = json!([attached.to_string_lossy()]);
        options["permissionMode"] = json!(b.mode);
        if let Some(m) = &b.model {
            options["model"] = json!(m);
        }
        if let Some(e) = &b.effort {
            options["effort"] = json!(e);
        }
        if let Some(s) = &b.session_id {
            options["resume"] = json!(s);
            if b.fork {
                options["forkSession"] = json!(true);
            }
        }
        let started = self.call(core, "start", json!({ "runId": id, "options": options, "prompt": prompt, "images": images })).await;
        if let Err(e) = started {
            self.runs.lock().unwrap().shift_remove(&id);
            return Err(e);
        }
        Ok(info)
    }

    fn with_run<T>(&self, id: &str, f: impl FnOnce(&mut Run) -> R<T>) -> R<T> {
        let mut runs = self.runs.lock().unwrap();
        let r = runs.get_mut(id).ok_or_else(|| ClaudeError::not_found(i18n::t("No running session with this id", "ไม่พบ session ที่กำลังทำงาน")))?;
        f(r)
    }

    pub async fn send(&self, core: &Arc<Core>, id: &str, text: &str, files: &[String]) -> R<Value> {
        let (text, images) = attach::compose(&core.data_dir, text, files)?;
        self.updater.wait().await?;
        let (item, info) = self.with_run(id, |r| {
            if !r.live() {
                return Err(ClaudeError::conflict(i18n::t("This session has ended: continue it from the session list", "session นี้ปิดไปแล้ว เริ่มต่อใหม่จากรายการ session")));
            }
            let item = r.chat.upsert(chat::user_row(&format!("local-{}-{}", r.id, r.local_ids), &text));
            r.local_ids += 1;
            r.suggestion = None;
            if r.state != "starting" {
                r.state = "running";
            }
            Ok((item, r.info()))
        })?;
        core.events.emit(json!({ "type": "claude.item", "runId": id, "item": item }));
        if info["state"] == "running" {
            self.emit_run(core, id);
        }
        self.call(core, "send", json!({ "runId": id, "text": text, "images": images })).await?;
        Ok(info)
    }

    pub async fn set_mode(&self, core: &Arc<Core>, id: &str, mode: &str) -> R<()> {
        if !MODES.contains(&mode) {
            return Err(ClaudeError::bad(i18n::t("Invalid mode", "mode ไม่ถูกต้อง")));
        }
        // First here, then in Claude: a command that comes in between is judged by the new mode.
        let before = self.with_run(id, |r| Ok(std::mem::replace(&mut r.mode, mode.to_string())))?;
        let r = self.call(core, "setMode", json!({ "runId": id, "mode": mode })).await;
        if r.is_err() {
            let _ = self.with_run(id, |r| {
                r.mode = before;
                Ok(())
            });
        }
        self.emit_run(core, id);
        r.map(|_| ())
    }

    pub async fn interrupt(&self, core: &Arc<Core>, id: &str) -> R<()> {
        let asks = self.with_run(id, |r| Ok(r.pending.drain(..).map(|(_, p)| p.ask).collect::<Vec<_>>()))?;
        for a in asks {
            self.sidecar
                .reply(a, json!({ "behavior": "deny", "message": i18n::t("The user stopped Claude", "ผู้ใช้หยุด Claude"), "interrupt": true }))
                .await;
        }
        let r = self.call(core, "interrupt", json!({ "runId": id })).await;
        self.emit_run(core, id);
        r.map(|_| ())
    }

    /// Stops one background task; Claude is told it was stopped. The task leaves the list when
    /// Claude Code reports the new set.
    pub async fn stop_task(&self, core: &Arc<Core>, id: &str, task_id: &str) -> R<()> {
        self.with_run(id, |r| {
            if r.activity.has_task(task_id) {
                Ok(())
            } else {
                Err(ClaudeError::not_found(i18n::t("This task has already finished", "งานนี้จบไปแล้ว")))
            }
        })?;
        self.call(core, "stopTask", json!({ "runId": id, "taskId": task_id })).await.map(|_| ())
    }

    /// The user's answer to an approval card.
    pub async fn decide(&self, core: &Arc<Core>, id: &str, approval_id: &str, decision: &str) -> R<()> {
        let p = self.with_run(id, |r| {
            let p = r.pending.get(approval_id).ok_or_else(|| ClaudeError::conflict(i18n::t("This request has already been answered", "คำขอนี้ตอบไปแล้ว")))?;
            // A question is answered with a choice, not allowed empty-handed.
            if p.question.is_some() && decision != "deny" {
                return Err(ClaudeError::bad(i18n::t("This question needs an answer", "คำถามนี้ต้องเลือกคำตอบ")));
            }
            let p = r.pending.shift_remove(approval_id).expect("just found");
            r.mcp.answered(&p.tool, &p.tool_id, decision);
            if decision != "deny" {
                r.activity.go(&p.tool_id, now_ms());
            }
            Ok(p)
        })?;
        let result = match decision {
            "deny" if p.question.is_some() => json!({
                "behavior": "deny",
                "message": i18n::t(
                    "The user skipped this question. Carry on the way you think best, or ask in the chat as a message.",
                    "ผู้ใช้ข้ามคำถามนี้ ทำต่อด้วยทางที่เหมาะสมที่สุด หรือถามในแชตเป็นข้อความ",
                ),
                "decisionClassification": "user_reject",
            }),
            "deny" => json!({ "behavior": "deny", "message": i18n::t("The user denied this", "ผู้ใช้ปฏิเสธ"), "decisionClassification": "user_reject" }),
            "allowSession" if guard::is_edit_tool(&p.tool) => {
                // "Allow every edit in this session" = acceptEdits for this run (demo.html), but
                // only from default: auto already lets edits through and covers Bash too.
                let in_default = self.with_run(id, |r| Ok(r.mode == "default")).unwrap_or(false);
                if in_default {
                    let _ = self.set_mode(core, id, "acceptEdits").await;
                }
                json!({ "behavior": "allow", "decisionClassification": "user_temporary" })
            }
            "allowSession" => {
                let rules: Vec<Value> = p
                    .suggestions
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(Value::is_object)
                    .map(|mut s| {
                        s["destination"] = json!("session");
                        s
                    })
                    .collect();
                json!({ "behavior": "allow", "updatedPermissions": rules, "decisionClassification": "user_temporary" })
            }
            _ => json!({ "behavior": "allow", "decisionClassification": "user_temporary" }),
        };
        self.sidecar.reply(p.ask, result).await;
        self.emit_run(core, id);
        Ok(())
    }

    /// The user's answers to an AskUserQuestion card, keyed by question text.
    pub async fn answer(&self, core: &Arc<Core>, id: &str, approval_id: &str, answers: &Map<String, Value>) -> R<()> {
        let p = self.with_run(id, |r| {
            let p = r.pending.get(approval_id).ok_or_else(|| ClaudeError::conflict(i18n::t("This request has already been answered", "คำขอนี้ตอบไปแล้ว")))?;
            let (input, qs) = p.question.as_ref().ok_or_else(|| ClaudeError::bad(i18n::t("This request is not a question", "คำขอนี้ไม่ใช่คำถาม")))?;
            let updated = question::answered_input(input, qs, answers).map_err(ClaudeError::bad)?;
            let p = r.pending.shift_remove(approval_id).expect("just found");
            r.activity.go(&p.tool_id, now_ms());
            Ok((p.ask, updated))
        })?;
        self.sidecar.reply(p.0, json!({ "behavior": "allow", "updatedInput": p.1 })).await;
        self.emit_run(core, id);
        Ok(())
    }

    /// Undo (`redo == false`): put the repository back to the point taken before tool call
    /// `tool_id`. Redo: put it back to how it was just before that Undo. Each one records the
    /// state it leaves, so the card flips between Undo and Redo.
    pub async fn undo(&self, core: &Arc<Core>, id: &str, tool_id: &str, redo: bool) -> R<Value> {
        let (cwd, point) = self.with_run(id, |r| {
            if r.state == "running" || r.state == "starting" {
                return Err(ClaudeError::conflict(i18n::t(
                    "Claude is working: press Stop or wait for it to finish, then Undo / Redo",
                    "Claude กำลังทำงานอยู่ กด Stop หรือรอให้เสร็จก่อนแล้วค่อย Undo / Redo",
                )));
            }
            let map = if redo { &r.redo } else { &r.undo };
            let point = map.get(tool_id).cloned().ok_or_else(|| ClaudeError::not_found(if redo {
                    i18n::t("No redo point for this command", "ไม่มีจุด redo ของคำสั่งนี้")
                } else {
                    i18n::t("No undo point for this command", "ไม่มีจุด undo ของคำสั่งนี้")
                }))?;
            Ok((r.cwd.clone(), point))
        })?;
        let back = tokio::task::spawn_blocking(move || undo::restore(&cwd, &point))
            .await
            .map_err(|e| ClaudeError(500, e.to_string()))?
            .map_err(|e| ClaudeError(409, e))?;
        let _ = self.with_run(id, |r| {
            let (from, to) = if redo { (&mut r.redo, &mut r.undo) } else { (&mut r.undo, &mut r.redo) };
            from.shift_remove(tool_id);
            if let Some(b) = &back {
                to.insert(tool_id.to_string(), b.clone());
            }
            Ok(())
        });
        self.emit_run(core, id);
        Ok(json!({ "ok": true, "redo": if redo { Value::Null } else { json!(back) }, "undo": if redo { json!(back) } else { Value::Null } }))
    }

    pub async fn close_run(&self, core: &Arc<Core>, id: &str) {
        let asks: Option<Vec<u64>> = self.runs.lock().unwrap().shift_remove(id).map(|r| r.pending.values().map(|p| p.ask).collect());
        let Some(asks) = asks else {
            return;
        };
        for a in asks {
            self.sidecar.reply(a, json!({ "behavior": "deny", "message": i18n::t("The session has ended", "session ปิดแล้ว") })).await;
        }
        let _ = self.call(core, "close", json!({ "runId": id })).await;
    }

    /// App exit: stop the sidecar; its runs end (state `error`).
    pub async fn shutdown(&self) {
        self.sidecar.stop().await;
    }

    // --- sidecar messages ------------------------------------------------------------------

    fn emit_run(&self, core: &Arc<Core>, id: &str) {
        let mut out = Out::default();
        if let Some(r) = self.runs.lock().unwrap().get_mut(id) {
            run_event(r, &mut out);
        }
        self.flush(core, out);
    }

    fn flush(&self, core: &Arc<Core>, mut out: Out) {
        for ev in out.events {
            core.events.emit(ev);
        }
        if let Some((sid, total)) = out.cost {
            let now = crate::now_iso_ms();
            let _ = core.db.conn().execute(
                "INSERT INTO claude_costs (session_id, cost_usd, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(session_id) DO UPDATE SET cost_usd = excluded.cost_usd, updated_at = excluded.updated_at",
                (&sid, total, &now),
            );
        }
        if let Some((page, sid)) = out.link {
            let _ = core.db.conn().execute(
                "UPDATE task_links SET session_id = ?2, updated_at = ?3 WHERE page_id = ?1",
                (&page, &sid, crate::now_iso_ms()),
            );
            core.events.emit(json!({ "type": "tasks.changed" }));
        }
        for (ask, reply, run_id, tool_id, cwd) in out.snapshots {
            let c = core.clone();
            let notion = out.notion.remove(&ask);
            tokio::spawn(async move {
                if let Some(w) = lead_only(&c, notion).await {
                    return c.claude.sidecar.reply(ask, json!({ "deny": w })).await;
                }
                // The tool waits for this reply, so the point is taken before the command runs.
                match tokio::task::spawn_blocking(move || undo::snapshot(&cwd)).await {
                    Ok(Ok(point)) => {
                        let ok = c.claude.with_run(&run_id, |r| {
                            r.undo.insert(tool_id, point);
                            Ok(())
                        });
                        if ok.is_ok() {
                            c.claude.emit_run(&c, &run_id);
                        }
                    }
                    Ok(Err(e)) => eprintln!("[claude] no undo point: {e}"),
                    Err(e) => eprintln!("[claude] undo point failed: {e}"),
                }
                c.claude.sidecar.reply(ask, reply).await;
            });
        }
        if !out.replies.is_empty() {
            let c = core.clone();
            tokio::spawn(async move {
                for (ask, mut result) in out.replies {
                    if let Some(w) = lead_only(&c, out.notion.remove(&ask)).await {
                        result = json!({ "deny": w });
                    }
                    c.claude.sidecar.reply(ask, result).await;
                }
            });
        }
    }

    fn incoming(&self, core: &Arc<Core>, inc: Incoming) {
        let mut out = Out::default();
        match inc {
            Incoming::Message { run_id, message } => {
                if let Some(r) = self.runs.lock().unwrap().get_mut(&run_id) {
                    on_message(r, &message, &mut out);
                }
            }
            Incoming::End { run_id, error } => {
                if let Some(r) = self.runs.lock().unwrap().get_mut(&run_id) {
                    r.error = error;
                    finish(r, if r.error.is_some() { "error" } else { "ended" }, &mut out);
                }
            }
            Incoming::Died => {
                for r in self.runs.lock().unwrap().values_mut().filter(|r| r.live()) {
                    r.error = Some(i18n::t("The Claude sidecar stopped", "Claude sidecar หยุดทำงาน").into());
                    finish(r, "error", &mut out);
                }
                // Nobody is left to answer.
                out.replies.clear();
            }
            Incoming::Abort { run_id, ask } => {
                if let Some(r) = self.runs.lock().unwrap().get_mut(&run_id) {
                    let aid = r.pending.iter().find(|(_, p)| p.ask == ask).map(|(k, _)| k.clone());
                    if let Some(aid) = aid {
                        r.pending.shift_remove(&aid);
                        out.replies.push((ask, json!({ "behavior": "deny", "message": i18n::t("Cancelled", "ยกเลิกแล้ว") })));
                        run_event(r, &mut out);
                    }
                }
            }
            Incoming::Ask { ask, method, params } => self.on_ask(ask, &method, &params, &mut out),
        }
        self.flush(core, out);
    }

    fn on_ask(&self, ask: u64, method: &str, p: &Value, out: &mut Out) {
        let tool = p.get("tool").and_then(Value::as_str).unwrap_or_default();
        let empty = Map::new();
        let input = p.get("input").and_then(Value::as_object).unwrap_or(&empty);
        let run_id = p.get("runId").and_then(Value::as_str).unwrap_or_default();
        let tool_id = p.get("toolUseId").and_then(Value::as_str).unwrap_or_default();
        if method == "guard" {
            let cwd = self.runs.lock().unwrap().get(run_id).map(|r| r.cwd.clone());
            let c = guard::check(tool, input, cwd.as_deref());
            if let Some(w) = c.deny {
                eprintln!("[claude] blocked {tool}: {w}");
                out.replies.push((ask, json!({ "deny": w })));
                return;
            }
            if let Some(t) = crate::notion::lock::targets(tool, input) {
                out.notion.insert(ask, t);
            }
            let mut runs = self.runs.lock().unwrap();
            let mut run = runs.get_mut(run_id).filter(|r| r.live());
            // Auto mode: a command DevHub cannot read is left to Claude Code's own classifier, which
            // still asks the user when it is unsure. Every other mode asks here.
            let why = c.ask.filter(|_| run.as_ref().is_none_or(|r| r.mode != "auto"));
            // A burst of MCP calls is asked about in Auto mode too.
            let burst = run.as_mut().and_then(|r| r.mcp.ask(tool, tool_id, now_ms()));
            let why = burst.or(why);
            let reply = json!({ "deny": null, "ask": why });
            if let (Some(r), Some(why)) = (run, &why) {
                if !tool_id.is_empty() {
                    r.ask_reasons.insert(tool_id.to_string(), why.clone());
                }
            }
            match runs.get(run_id).filter(|r| r.live() && c.git_changes_repo && !tool_id.is_empty()) {
                Some(r) => out.snapshots.push((ask, reply, run_id.to_string(), tool_id.to_string(), r.cwd.clone())),
                None => out.replies.push((ask, reply)),
            }
            return;
        }
        let cwd = self.runs.lock().unwrap().get(run_id).map(|r| r.cwd.clone());
        let checked = guard::check(tool, input, cwd.as_deref());
        if method != "canUseTool" {
            out.replies.push((ask, Value::Null));
            return;
        }
        if let Some(w) = checked.deny {
            out.replies.push((ask, json!({ "behavior": "deny", "message": w })));
            return;
        }
        let mut runs = self.runs.lock().unwrap();
        let Some(r) = runs.get_mut(run_id).filter(|r| r.live()) else {
            out.replies.push((ask, json!({ "behavior": "deny", "message": i18n::t("The session has ended", "session ปิดแล้ว") })));
            return;
        };
        let id = uuid::Uuid::new_v4().to_string();
        r.activity.wait(tool_id);
        if tool == question::TOOL {
            let Some(qs) = question::parse(input) else {
                out.replies.push((ask, json!({ "behavior": "deny", "message": i18n::t("DevHub cannot show this question: ask it in the chat as a message instead", "DevHub แสดงคำถามนี้ไม่ได้ ถามในแชตเป็นข้อความแทน") })));
                return;
            };
            let approval = json!({
                "id": id, "tool": tool, "title": i18n::t("Claude has a question", "Claude มีคำถาม"), "kind": "question",
                "input": {}, "diff": null, "questions": qs,
            });
            r.pending.insert(
                id,
                Pending { approval: approval.clone(), ask, tool_id: tool_id.to_string(), tool: tool.to_string(), suggestions: json!([]), question: Some((Value::Object(input.clone()), qs)) },
            );
            out.events.push(json!({ "type": "claude.approval", "runId": r.id, "approval": approval }));
            run_event(r, out);
            return;
        }
        let title = p.get("title").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| crate::tr!("Claude wants to use {tool}", "Claude ขอใช้ {tool}"));
        let mut approval = json!({
            "id": id,
            "tool": tool,
            "title": title,
            "input": chat::shrink_input(&Value::Object(input.clone()), false),
            "diff": if guard::is_edit_tool(tool) { guard::build_diff(tool, input, &r.cwd) } else { Value::Null },
        });
        // Judged on the whole command: the one shown above may be cut.
        if crate::telegram::bot::is_dangerous(input) {
            approval["dangerous"] = json!(true);
        }
        // DevHub cannot tell what will run: "Allow all" on the phone does not stand for it.
        if checked.ask.is_some() {
            approval["unread"] = json!(true);
        }
        if r.mcp.is_burst(tool_id) {
            approval["burst"] = json!(true);
        }
        let guard_reason = r.ask_reasons.remove(tool_id);
        if let Some(reason) = guard_reason.or_else(|| p.get("decisionReason").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)) {
            approval["reason"] = json!(reason);
        }
        r.pending.insert(
            id,
            Pending {
                approval: approval.clone(),
                ask,
                tool_id: tool_id.to_string(),
                tool: tool.to_string(),
                suggestions: p.get("suggestions").cloned().unwrap_or(json!([])),
                question: None,
            },
        );
        out.events.push(json!({ "type": "claude.approval", "runId": r.id, "approval": approval }));
        run_event(r, out);
    }
}

/// Reading a session file larger than this would leave the sidecar holding hundreds of MB.
const BIG_SESSION: u64 = 8 * 1024 * 1024;

/// A sidecar nobody has used this long is stopped.
const SIDECAR_IDLE: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub fn start_background(core: &Arc<Core>) {
    let weak = Arc::downgrade(core);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let Some(c) = weak.upgrade() else { return };
            c.claude.rest(SIDECAR_IDLE).await;
        }
    });
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

fn run_event(r: &mut Run, out: &mut Out) {
    if let (Some(sid), Some(page), false) = (&r.session_id, &r.task_page, r.session_linked) {
        out.link = Some((page.clone(), sid.clone()));
        r.session_linked = true;
    }
    out.events.push(json!({ "type": "claude.run", "run": r.info() }));
    if r.state == "idle" || r.state == "ended" {
        out.events.push(json!({ "type": "claude.sessions", "projectId": r.project_id }));
    }
}

/// What is running changed: the run alone, without the session-list refresh of `run_event`.
fn activity_event(r: &Run, out: &mut Out) {
    out.events.push(json!({ "type": "claude.run", "run": r.info() }));
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn finish(r: &mut Run, state: &'static str, out: &mut Out) {
    for (_, p) in r.pending.drain(..) {
        out.replies.push((p.ask, json!({ "behavior": "deny", "message": i18n::t("The session has ended", "session ปิดแล้ว") })));
    }
    r.state = state;
    r.activity.clear();
    run_event(r, out);
}

fn on_message(r: &mut Run, m: &Value, out: &mut Out) {
    let item = |out: &mut Out, id: &str, it: Value| out.events.push(json!({ "type": "claude.item", "runId": id, "item": it }));
    let sub_agent = truthy(m.get("parent_tool_use_id"));
    let uuid = m.get("uuid").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    match m.get("type").and_then(Value::as_str) {
        Some("system") => {
            if m.get("subtype").and_then(Value::as_str) == Some("init") {
                r.session_id = m.get("session_id").and_then(Value::as_str).map(str::to_string);
                r.state = "running";
                run_event(r, out);
            } else if r.activity.system(m, now_ms()) {
                activity_event(r, out);
            }
        }
        // From the sidecar itself, not the SDK.
        Some("devhub_model") => {
            if r.set_model(m) {
                run_event(r, out);
            }
        }
        // Comes after `result`, so the run is idle; a late one for an older turn is dropped.
        Some("prompt_suggestion") if r.state == "idle" => {
            let s = m.get("suggestion").and_then(Value::as_str).unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            r.suggestion = Some(js_take(&s, 500).to_string()).filter(|s| !s.is_empty());
            activity_event(r, out);
        }
        Some("stream_event") if !sub_agent => {
            let e = m.get("event").cloned().unwrap_or(Value::Null);
            let index = e.get("index").and_then(Value::as_u64).unwrap_or(0);
            match e.get("type").and_then(Value::as_str) {
                Some("message_start") => {
                    if let Some(id) = e.pointer("/message/id").and_then(Value::as_str) {
                        r.current_mid = id.to_string();
                    }
                }
                Some("content_block_start") if e.pointer("/content_block/type").and_then(Value::as_str) == Some("text") => {
                    let mid = r.current_mid.clone();
                    let it = r.chat.stream_start(&mid, index);
                    item(out, &r.id, it);
                }
                Some("content_block_delta") if e.pointer("/delta/type").and_then(Value::as_str) == Some("text_delta") => {
                    let mid = r.current_mid.clone();
                    let text = e.pointer("/delta/text").and_then(Value::as_str).unwrap_or("");
                    if let Some(it) = r.chat.stream_delta(&mid, index, text) {
                        item(out, &r.id, it);
                    }
                }
                _ => {}
            }
        }
        Some("assistant") if !sub_agent => {
            let mut changed = false;
            for it in r.chat.assistant(m.get("message").unwrap_or(&Value::Null), &uuid) {
                changed |= r.activity.tool_row(&it, now_ms());
                item(out, &r.id, it);
            }
            if changed {
                activity_event(r, out);
            }
        }
        Some("user") if !sub_agent => {
            // Our own prompts were already shown; only tool results come back here.
            let mut changed = false;
            for it in r.chat.user(m.get("message").unwrap_or(&Value::Null), &uuid, true) {
                changed |= r.activity.tool_row(&it, now_ms());
                item(out, &r.id, it);
            }
            if changed {
                activity_event(r, out);
            }
        }
        Some("result") => {
            r.usage.add(m.get("usage"));
            // total_cost_usd is the whole session so far, also after a resume: the latest one wins.
            // Adding them up counted the earlier turns again at every resume.
            let total = m.get("total_cost_usd").and_then(Value::as_f64).unwrap_or(0.0);
            if total > 0.0 {
                r.usage.cost = Some(total);
                if let Some(sid) = &r.session_id {
                    out.cost = Some((sid.clone(), total));
                }
            }
            if m.get("subtype").and_then(Value::as_str) != Some("success") {
                let errs: Vec<String> = m
                    .get("errors")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(|e| e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string())).collect())
                    .unwrap_or_default();
                let text = Some(errs.join("\n")).filter(|s| !s.is_empty()).unwrap_or_else(|| i18n::t("Claude stopped because of an error", "Claude หยุดเพราะเกิดข้อผิดพลาด").into());
                let it = r.chat.upsert(json!({ "kind": "notice", "id": uuid, "text": text, "error": true }));
                item(out, &r.id, it);
            }
            r.state = "idle";
            r.activity.turn_done();
            run_event(r, out);
        }
        _ => {}
    }
}

/// `claude auth status --json` → logged in? Never returns account details beyond the method.
async fn local_status() -> (bool, Option<String>) {
    let mut c = tokio::process::Command::new(crate::paths::program("claude"));
    c.args(["auth", "status", "--json"])
        .env("PATH", crate::paths::search_path())
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000);
    }
    let Ok(Ok(o)) = tokio::time::timeout(Duration::from_secs(10), c.output()).await else {
        return (false, None);
    };
    let Ok(j) = serde_json::from_slice::<Value>(&o.stdout) else {
        return (false, None);
    };
    let method = j.get("authMethod").and_then(Value::as_str).filter(|m| *m != "none").map(str::to_string);
    (j.get("loggedIn") == Some(&Value::Bool(true)), method)
}

// --- routes ----------------------------------------------------------------------------------

fn body_obj(body: &Body) -> Value {
    match body {
        Body::Json(v) => v.clone(),
        _ => Value::Null,
    }
}

fn pid(p: &std::collections::HashMap<String, String>) -> R<i64> {
    p["pid"].parse::<i64>().map_err(|_| ClaudeError::not_found(i18n::t("Project not found", "ไม่พบโปรเจกต์")))
}

fn str_field(b: &Value, k: &str) -> Option<String> {
    b.get(k).and_then(Value::as_str).map(str::to_string)
}

/// `/claude…` routes. `None` when the path is not ours.
pub async fn route(core: &Arc<Core>, method: &str, path: &str, body: &Body) -> Option<Response> {
    if path != "/claude" && !path.starts_with("/claude/") {
        return None;
    }
    let c = &core.claude;
    let b = body_obj(body);
    let ok = json!({ "ok": true });
    let r: R<Response> = async {
        let j = |v: Value| Ok(Response::json(200, v));
        match (method, path) {
            ("GET", "/claude/auth") => return j(c.auth(core).await),
            ("GET", "/claude/projects") => return j(json!(Claude::projects(core)?.iter().map(|p| p.json(core)).collect::<Vec<_>>())),
            ("POST", "/claude/projects") => {
                let p = str_field(&b, "path").filter(|p| !p.is_empty() && js_len(p) <= 4096).ok_or_else(|| ClaudeError::bad(i18n::t("Enter the folder path", "ใส่ path ของโฟลเดอร์")))?;
                return Ok(Response::json(201, Claude::add_project(core, &p)?.json(core)));
            }
            ("POST", "/claude/attachments") => {
                let (Some(name), Some(data)) = (str_field(&b, "name"), str_field(&b, "data")) else {
                    return Err(ClaudeError::bad("name and data are required"));
                };
                let dir = core.data_dir.clone();
                let saved = tokio::task::spawn_blocking(move || attach::save(&dir, &name, &data)).await;
                return Ok(Response::json(201, saved.map_err(|_| ClaudeError(500, "internal".into()))??));
            }
            ("GET", "/claude/update") => return j(update::report(core).await),
            ("POST", "/claude/update") => {
                if c.busy() {
                    return Err(ClaudeError::conflict(i18n::t(
                        "Claude is working · update when it is done",
                        "Claude กำลังทำงานอยู่ · อัปเดตได้เมื่อทำงานเสร็จ",
                    )));
                }
                let bg = core.clone();
                tokio::spawn(async move { update::run(&bg).await });
                return j(ok);
            }
            ("GET", "/claude/runs") => return j(json!(c.list_runs())),
            ("POST", "/claude/runs") => {
                let s = StartRun::parse(&b)?;
                return Ok(Response::json(201, c.start_run(core, s, None).await?));
            }
            _ => {}
        }
        if let Some(p) = matches("/claude/projects/:pid", path) {
            if method == "DELETE" {
                c.remove_project(core, pid(&p)?).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/attachments/:id", path) {
            if method == "GET" {
                let (mime, bytes) = attach::image(&core.data_dir, &p["id"])?;
                return Ok(Response::raw(200, mime, None, &bytes));
            }
            if method == "DELETE" {
                attach::remove(&core.data_dir, &p["id"])?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/open", path) {
            if method == "POST" {
                let project = Claude::project(core, pid(&p)?)?;
                let raw = str_field(&b, "path").filter(|s| s.len() <= 4096).ok_or_else(|| ClaudeError::bad("path is required"))?;
                let cwd = PathBuf::from(&project.path);
                let roots = [cwd.clone(), attach::root(&core.data_dir)];
                let (action, line) = open::decide(&cwd, &roots, &raw, truthy(b.get("reveal")))?;
                return j(open::run(action, line, c.fake_local()).await?);
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/trust", path) {
            if method == "POST" {
                let p = Claude::project(core, pid(&p)?)?;
                trust::allow(core, &p.path)?;
                return j(p.json(core));
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/models", path) {
            if method == "GET" {
                return j(c.models(core, pid(&p)?).await?);
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/sessions", path) {
            if method == "GET" {
                return j(json!(c.sessions(core, pid(&p)?).await?));
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/sessions/:sid", path) {
            if method == "GET" {
                return j(c.history(core, pid(&p)?, &p["sid"]).await?);
            }
            if method == "DELETE" {
                c.trash_session(core, pid(&p)?, &p["sid"]).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/sessions/:sid/title", path) {
            if method == "PUT" {
                let t = str_field(&b, "title").map(|t| t.trim().to_string()).unwrap_or_default();
                if t.is_empty() || js_len(&t) > 200 {
                    return Err(ClaudeError::bad(i18n::t("Session names are 1–200 characters", "ชื่อ session 1–200 ตัวอักษร")));
                }
                c.session_call(core, pid(&p)?, &p["sid"], "renameSession", json!({ "title": t })).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/sessions/:sid/tag", path) {
            if method == "PUT" {
                let tag = match b.get("tag") {
                    Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(s.trim().to_string()),
                    _ => return Err(ClaudeError::bad(i18n::t("Invalid tag", "tag ไม่ถูกต้อง"))),
                };
                if tag.as_deref().is_some_and(|t| js_len(t) > 50) {
                    return Err(ClaudeError::bad(i18n::t("Tags are at most 50 characters", "แท็กยาวไม่เกิน 50 ตัวอักษร")));
                }
                let tag = tag.filter(|t| !t.is_empty());
                c.session_call(core, pid(&p)?, &p["sid"], "tagSession", json!({ "tag": tag })).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/projects/:pid/sessions/:sid/fork", path) {
            if method == "POST" {
                let r = c.session_call(core, pid(&p)?, &p["sid"], "forkSession", json!({})).await?;
                let sid = r.get("sessionId").cloned().unwrap_or(Value::Null);
                return Ok(Response::json(201, json!({ "sessionId": sid })));
            }
        }
        if let Some(p) = matches("/claude/runs/:id", path) {
            if method == "DELETE" {
                c.close_run(core, &p["id"]).await;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/runs/:id/items", path) {
            if method == "GET" {
                return j(json!(c.run_items(&p["id"])?));
            }
        }
        if let Some(p) = matches("/claude/runs/:id/messages", path) {
            if method == "POST" {
                let t = str_field(&b, "text").unwrap_or_default();
                let files = parse_files(b.get("files"))?;
                if (t.is_empty() && files.is_empty()) || js_len(&t) > 100_000 {
                    return Err(ClaudeError::bad(i18n::t("Messages are 1–100000 characters", "ข้อความ 1–100000 ตัวอักษร")));
                }
                return j(c.send(core, &p["id"], &t, &files).await?);
            }
        }
        if let Some(p) = matches("/claude/runs/:id/mode", path) {
            if method == "PUT" {
                let m = parse_mode(b.get("mode"), false)?;
                c.set_mode(core, &p["id"], &m).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/runs/:id/model", path) {
            if method == "PUT" {
                let (m, e) = (parse_model(b.get("model"))?, parse_effort(b.get("effort"))?);
                if m.is_none() && e.is_none() {
                    return Err(ClaudeError::bad(i18n::t("model or effort is required", "ต้องระบุ model หรือ effort")));
                }
                c.set_model(core, &p["id"], m, e).await?;
                return j(ok);
            }
        }
        for (route, redo) in [("/claude/runs/:id/undo", false), ("/claude/runs/:id/redo", true)] {
            if let Some(p) = matches(route, path) {
                if method == "POST" {
                    let t = str_field(&b, "toolId").filter(|t| !t.is_empty() && t.len() <= 200).ok_or_else(|| ClaudeError::bad(i18n::t("toolId is required", "ต้องระบุ toolId")))?;
                    return j(c.undo(core, &p["id"], &t, redo).await?);
                }
            }
        }
        if let Some(p) = matches("/claude/runs/:id/interrupt", path) {
            if method == "POST" {
                c.interrupt(core, &p["id"]).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/runs/:id/tasks/:tid/stop", path) {
            if method == "POST" {
                c.stop_task(core, &p["id"], &p["tid"]).await?;
                return j(ok);
            }
        }
        if let Some(p) = matches("/claude/runs/:id/approvals/:aid", path) {
            if method == "POST" {
                if str_field(&b, "decision").as_deref() == Some("answer") {
                    let answers = b.get("answers").and_then(Value::as_object).ok_or_else(|| ClaudeError::bad(i18n::t("answers is required", "ต้องส่ง answers")))?;
                    c.answer(core, &p["id"], &p["aid"], answers).await?;
                    return j(ok);
                }
                let d = str_field(&b, "decision")
                    .filter(|d| ["allow", "allowSession", "deny"].contains(&d.as_str()))
                    .ok_or_else(|| ClaudeError::bad(i18n::t("decision must be allow, allowSession, deny or answer", "decision ต้องเป็น allow, allowSession, deny หรือ answer")))?;
                c.decide(core, &p["id"], &p["aid"], &d).await?;
                return j(ok);
            }
        }
        Ok(Response::error(404, "not_found"))
    }
    .await;
    Some(r.unwrap_or_else(ClaudeError::response))
}
