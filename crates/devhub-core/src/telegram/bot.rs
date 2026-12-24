//! Commands from the paired user (the service has already checked who sent them), approval
//! buttons, and Claude run progress on the phone. Reads go through the core's own routes, so the
//! bot sees exactly what the app shows.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use base64::Engine;
use jiff::ZonedDateTime;
use indexmap::IndexMap;
use rand::RngCore;
use regex::Regex;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::api::Keyboard;
use super::text::{commands, parse_command, redact_secrets, relative_time, split_message, TG_MAX_TEXT};
use super::Outcome;
use crate::api::model::{js_len, js_take};
use crate::claude::chat::INPUT_STRING;
use crate::dates;
use crate::i18n;
use crate::notion::types::{prop_text, PropValue, PropertyMeta, Task, TaskMapping};
use crate::{Body, Core, Request, Response};

const PROGRESS_EVERY: Duration = Duration::from_millis(2500);
const SAFE_MODES: [&str; 3] = ["default", "acceptEdits", "plan"];
/// A message that changes something is not acted on when it arrives later than this (the computer
/// was off or asleep): by then the user no longer expects it.
const STALE_AFTER_S: i64 = 10 * 60;
const CALLBACK_TTL: Duration = Duration::from_secs(24 * 3600);

pub struct Incoming {
    pub chat_id: i64,
    pub text: String,
    /// When it was sent (Unix seconds), if Telegram said so.
    pub sent: Option<i64>,
}

#[derive(Clone, Debug)]
enum Callback {
    Approval { run_id: String, approval_id: String, decision: &'static str, confirmed: bool },
    Mode { mode: String },
    /// Option `option` of a one-question, single-choice AskUserQuestion.
    Answer { run_id: String, approval_id: String, option: usize },
}

struct TrackedRun {
    chat_id: i64,
    project: String,
    progress_id: i64,
    /// Assistant text per chat item id, in order.
    texts: IndexMap<String, String>,
    tools: Vec<String>,
    last_edit: Option<Instant>,
    timer: bool,
    /// Approval id → message id (-1 while sending).
    approvals: IndexMap<String, i64>,
    answered: HashSet<String>,
    state: String,
}

#[derive(Default)]
pub struct BotState {
    runs: HashMap<String, TrackedRun>,
    callbacks: HashMap<String, (Callback, Instant)>,
    /// Last Telegram-started run per chat: plain messages continue it.
    last_run: HashMap<i64, String>,
    mode: Option<String>,
}

impl BotState {
    fn mode(&self) -> String {
        self.mode.clone().unwrap_or_else(|| "default".into())
    }

    fn callback(&mut self, cb: Callback) -> String {
        let mut b = [0u8; 6];
        rand::rngs::OsRng.fill_bytes(&mut b);
        let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let now = Instant::now();
        self.callbacks.retain(|_, (_, at)| now.duration_since(*at) < CALLBACK_TTL);
        self.callbacks.insert(key.clone(), (cb, now));
        format!("cb:{key}")
    }
}

/// Bash commands that need a second tap before they are allowed from the phone.
static DANGEROUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bgit\s+push\b|\brm\s|\brmdir\b|\bsudo\b|\bchmod\b|\bchown\b|\bgit\s+reset\s+--hard\b|\bgit\s+clean\b|\bdrop\s+(table|database)\b|\bmkfs\b|\bdd\s").unwrap()
});

/// Judged by the core on the full input (`dangerous` on the approval). A command too long to show
/// whole counts too: nobody can check on the phone what they cannot see.
pub fn is_dangerous(input: &serde_json::Map<String, Value>) -> bool {
    input.get("command").and_then(Value::as_str).is_some_and(|c| DANGEROUS.is_match(c) || js_len(c) > INPUT_STRING)
}

/// JS `String(x ?? '')`.
fn js_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// A number as JS prints it (168, 167.5).
fn js_num(v: &Value) -> String {
    match v.as_f64() {
        Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{}", f as i64),
        Some(f) => format!("{f}"),
        None => js_string(Some(v)),
    }
}

/// The last `n` UTF-16 units of `s` (JS `s.slice(-n)`).
fn js_tail(s: &str, n: usize) -> String {
    let len = js_len(s);
    if len <= n {
        return s.to_string();
    }
    let skip = len - n;
    let mut used = 0;
    let mut out = String::new();
    for c in s.chars() {
        if used >= skip {
            out.push(c);
        }
        used += c.len_utf16();
    }
    out
}

/// The core's own router (boxed: the bot runs inside requests the router also serves).
fn internal<'a>(core: &'a Arc<Core>, method: &str, path: &str, body: Body) -> Pin<Box<dyn Future<Output = Response> + Send + 'a>> {
    let req = Request { method: method.into(), path: path.into(), body };
    Box::pin(async move { core.handle(req).await })
}

async fn get(core: &Arc<Core>, path: &str) -> Result<Value, String> {
    unwrap(internal(core, "GET", path, Body::None).await)
}

fn unwrap(r: Response) -> Result<Value, String> {
    let status = r.status;
    let v = r.into_value();
    if (200..300).contains(&status) {
        Ok(v)
    } else {
        Err(v["message"].as_str().or(v["error"].as_str()).unwrap_or(i18n::t("Error", "ผิดพลาด")).to_string())
    }
}

fn parse_local(iso: &str) -> Option<ZonedDateTime> {
    if let Some(t) = dates::parse_instant(iso) {
        return Some(dates::to_local(t));
    }
    // A bare date means local midnight (JS `new Date("2026-12-15")` is UTC midnight; all-day
    // events are filtered out before this matters).
    dates::local_midnight(dates::leading_day(iso)?)
}

fn hhmm(iso: &str) -> String {
    parse_local(iso).map(|d| format!("{:02}:{:02}", d.hour(), d.minute())).unwrap_or_default()
}

// --- sending -----------------------------------------------------------------------------------

/// Redacts, then sends; long text is split (more than 3 parts → a .md file).
pub async fn reply(core: &Arc<Core>, chat: i64, text: &str, kb: Option<&Keyboard>) -> Result<i64, String> {
    let t = &core.telegram;
    let safe = redact_secrets(text);
    let parts = split_message(&safe, TG_MAX_TEXT);
    if parts.len() > 3 {
        t.send_file(chat, "devhub-reply.md", safe.into_bytes(), Some(i18n::t("Long message, sent as a file", "ข้อความยาว ส่งเป็นไฟล์"))).await?;
        return Ok(0);
    }
    let mut id = 0;
    let n = parts.len();
    for (i, p) in parts.iter().enumerate() {
        id = t.send(chat, p, if i == n - 1 { kb } else { None }).await?;
    }
    Ok(id)
}

async fn fail(core: &Arc<Core>, chat: i64, text: &str) -> Result<Outcome, String> {
    reply(core, chat, text, None).await?;
    Ok(Outcome::error(js_take(text, 200)))
}

// --- messages ----------------------------------------------------------------------------------

pub async fn handle(core: &Arc<Core>, m: &Incoming) -> Result<Outcome, String> {
    let command = parse_command(&m.text);
    let acts = command.as_ref().is_none_or(|c| matches!(c.cmd.as_str(), "/claude" | "/resume" | "/task"));
    let now_s = jiff::Timestamp::now().as_second();
    if let Some(at) = m.sent.filter(|at| acts && now_s - at > STALE_AFTER_S) {
        let ago = relative_time(at, now_s);
        reply(core, m.chat_id, &crate::tr!(
            "⏰ Not done: this message was sent while DevHub was off ({ago}). Send it again if you still want it.",
            "⏰ ไม่ได้ทำ: ข้อความนี้ส่งมาตอน DevHub ปิดอยู่ ({ago}) ถ้ายังต้องการ ให้ส่งใหม่อีกครั้ง"
        ), None).await?;
        return Ok(Outcome { result: "denied", detail: i18n::t("arrived too late", "มาถึงช้าเกินไป").into() });
    }
    let Some(c) = command else {
        // Plain text continues the last Claude run started from Telegram.
        let run_id = core.telegram.bot.lock().unwrap().last_run.get(&m.chat_id).cloned();
        let run = run_id.and_then(|id| core.claude.list_runs().into_iter().find(|r| r["id"] == json!(id)));
        let text = m.text.trim();
        if let Some(run) = run.filter(|r| r["state"] == "idle" && !text.is_empty()) {
            let id = run["id"].as_str().unwrap_or_default().to_string();
            core.claude.send(core, &id, text, &[]).await.map_err(|e| e.1)?;
            let project = {
                let mut b = core.telegram.bot.lock().unwrap();
                b.runs.get_mut(&id).map(|t| {
                    t.texts.clear();
                    t.tools.clear();
                    t.project.clone()
                })
            };
            if let Some(p) = project {
                let pid = core.telegram.send(m.chat_id, &crate::tr!("⏳ Sent on to Claude · {p}", "⏳ ส่งต่อให้ Claude แล้ว · {p}"), None).await?;
                if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(&id) {
                    t.progress_id = pid;
                }
            }
            return Ok(Outcome::ok(i18n::t("sent on to Claude", "ส่งต่อให้ Claude")));
        }
        reply(core, m.chat_id, i18n::t("Type /help to see the commands", "พิมพ์ /help เพื่อดูคำสั่ง"), None).await?;
        return Ok(Outcome::ok(i18n::t("plain message", "ข้อความทั่วไป")));
    };
    let first = c.args.first().cloned().unwrap_or_default();
    let after_first = || c.rest.get(first.len()..).unwrap_or("").trim().to_string();
    match c.cmd.as_str() {
        "/start" | "/help" => {
            let mut lines = vec![i18n::t("DevHub commands", "คำสั่งของ DevHub").to_string()];
            for (cmd, args, desc) in commands() {
                lines.push(format!("{cmd}{} — {desc}", if args.is_empty() { String::new() } else { format!(" {args}") }));
            }
            reply(core, m.chat_id, &lines.join("\n"), None).await?;
            Ok(Outcome::ok("help"))
        }
        "/today" => today(core, m.chat_id).await,
        "/tasks" => tasks(core, m.chat_id).await,
        "/task" => set_task(core, m.chat_id, &c.args).await,
        "/hours" => hours(core, m.chat_id).await,
        "/git" => git(core, m.chat_id, &c.rest).await,
        "/claude" => claude(core, m.chat_id, &first, &after_first(), None).await,
        "/sessions" => sessions(core, m.chat_id).await,
        "/resume" => resume(core, m.chat_id, &first, &after_first()).await,
        "/mode" => mode(core, m.chat_id, &first).await,
        "/stop" => stop(core, m.chat_id).await,
        other => {
            reply(core, m.chat_id, &crate::tr!("Unknown command {other} · type /help", "ไม่รู้จักคำสั่ง {other} · พิมพ์ /help"), None).await?;
            Ok(Outcome::error(i18n::t("unknown command", "ไม่รู้จักคำสั่ง")))
        }
    }
}

// --- tasks / calendar / hours --------------------------------------------------------------

struct Board {
    mapping: Option<TaskMapping>,
    schema: Vec<PropertyMeta>,
    tasks: Vec<Task>,
}

async fn board(core: &Arc<Core>) -> Result<Board, String> {
    let b = core.notion.typed_board(core).await.map_err(|e| e.1)?;
    Ok(match b {
        Some(b) => Board { mapping: Some(b.mapping), schema: b.schema, tasks: b.tasks },
        None => Board { mapping: None, schema: vec![], tasks: vec![] },
    })
}

fn option_id(v: Option<&PropValue>) -> Option<String> {
    match v? {
        PropValue::Status { option } | PropValue::Select { option } => option.as_ref().map(|o| o.id.clone()),
        _ => None,
    }
}

fn active_tasks(b: &Board) -> Vec<&Task> {
    static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)in progress").unwrap());
    static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)progress|doing|review").unwrap());
    let Some(status) = b.mapping.as_ref().and_then(|m| m.tasks.status.clone()) else {
        return vec![];
    };
    let meta = b.schema.iter().find(|p| p.id == status);
    let ids: HashSet<String> = match meta.and_then(|m| m.groups.as_ref()?.iter().find(|g| GROUP.is_match(&g.name))) {
        Some(g) => g.option_ids.iter().cloned().collect(),
        None => meta
            .and_then(|m| m.options.as_ref())
            .map(|o| o.iter().filter(|o| NAME.is_match(&o.name)).map(|o| o.id.clone()).collect())
            .unwrap_or_default(),
    };
    b.tasks.iter().filter(|t| option_id(t.props.get(&status)).is_some_and(|id| ids.contains(&id))).collect()
}

fn task_line(t: &Task, m: &TaskMapping) -> String {
    let id = m.tasks.task_id.as_ref().map(|k| prop_text(t.props.get(k))).unwrap_or_default();
    let st = m.tasks.status.as_ref().map(|k| prop_text(t.props.get(k))).unwrap_or_default();
    format!(
        "• {}{}{}",
        if id.is_empty() { String::new() } else { format!("{id} ") },
        t.title,
        if st.is_empty() { String::new() } else { format!(" ({st})") }
    )
}

async fn today(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let mut lines: Vec<String> = vec![];
    let cal = get(core, "/calendar/state").await?;
    if cal["connected"] == json!(true) {
        let day = dates::now_local().date();
        let empty = vec![];
        let mut evs: Vec<&Value> = cal["events"]
            .as_array()
            .unwrap_or(&empty)
            .iter()
            .filter(|e: &&Value| {
                e["allDay"] != json!(true)
                    && e["myStatus"] != json!("declined")
                    && parse_local(e["start"].as_str().unwrap_or("")).is_some_and(|d| d.date() == day)
            })
            .collect();
        evs.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
        lines.push(crate::tr!("📅 Meetings today: {}", "📅 ประชุมวันนี้ {} นัด", evs.len()));
        for e in evs {
            let meet = e["meetUrl"].as_str().filter(|s| !s.is_empty()).map(|u| format!(" · {u}")).unwrap_or_default();
            lines.push(format!(
                "• {}–{} {}{meet}",
                hhmm(e["start"].as_str().unwrap_or("")),
                hhmm(e["end"].as_str().unwrap_or("")),
                e["title"].as_str().unwrap_or("")
            ));
        }
    } else {
        lines.push(i18n::t("📅 Google Calendar is not connected", "📅 ยังไม่ได้เชื่อม Google Calendar").into());
    }
    let b = board(core).await?;
    if let Some(m) = &b.mapping {
        let act = active_tasks(&b);
        lines.push(String::new());
        lines.push(crate::tr!("🗂 Tasks in progress: {}", "🗂 งานที่กำลังทำ {} งาน", act.len()));
        lines.extend(act.iter().take(10).map(|t| task_line(t, m)));
    } else {
        lines.push(String::new());
        lines.push(i18n::t("🗂 Notion is not connected", "🗂 ยังไม่ได้เชื่อม Notion").into());
    }
    reply(core, chat, &lines.join("\n"), None).await?;
    Ok(Outcome::ok("today"))
}

async fn tasks(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let b = board(core).await?;
    let Some(m) = &b.mapping else {
        return fail(core, chat, i18n::t("Notion is not connected / no task database chosen", "ยังไม่ได้เชื่อม Notion / เลือก database ของงาน")).await;
    };
    let act = active_tasks(&b);
    let mut lines = vec![crate::tr!("🗂 Tasks in progress: {}", "🗂 งานที่กำลังทำ {} งาน", act.len())];
    lines.extend(act.iter().map(|t| task_line(t, m)));
    let text = lines.join("\n")
        + i18n::t(
            "\n\nChange status: /task <ID> <status>, e.g. /task DEV-142 done",
            "\n\nเปลี่ยนสถานะ: /task <ID> <สถานะ> เช่น /task DEV-142 done",
        );
    reply(core, chat, &text, None).await?;
    Ok(Outcome::ok(crate::tr!("{} tasks", "{} งาน", act.len())))
}

fn status_option<'a>(meta: &'a PropertyMeta, word: &str) -> Option<&'a crate::notion::types::NotionOption> {
    let w = word.trim().to_lowercase();
    let opts = meta.options.as_deref().unwrap_or_default();
    if let Some(o) = opts.iter().find(|o| o.name.to_lowercase() == w) {
        return Some(o);
    }
    let alias: [(&str, &str); 4] = [
        (r"^(done|เสร็จ|complete[d]?)$", r"(?i)done|complete|เสร็จ"),
        (r"^(doing|progress|in ?progress|กำลังทำ)$", r"(?i)progress|doing|กำลัง"),
        (r"^(todo|to ?do|not ?started|backlog)$", r"(?i)not started|to ?do|backlog|ยังไม่"),
        (r"^(review|รีวิว)$", r"(?i)review|รีวิว"),
    ];
    for (k, re) in alias {
        if Regex::new(k).unwrap().is_match(&w) {
            let re = Regex::new(re).unwrap();
            return opts.iter().find(|o| re.is_match(&o.name));
        }
    }
    opts.iter().find(|o| o.name.to_lowercase().contains(&w))
}

async fn set_task(core: &Arc<Core>, chat: i64, args: &[String]) -> Result<Outcome, String> {
    let (Some(id), true) = (args.first(), args.len() > 1) else {
        return fail(core, chat, i18n::t("Usage: /task DEV-142 done", "ใช้แบบนี้: /task DEV-142 done")).await;
    };
    let words = args[1..].join(" ");
    let b = board(core).await?;
    let Some((status, id_prop)) = b.mapping.as_ref().and_then(|m| Some((m.tasks.status.clone()?, m.tasks.task_id.clone()?))) else {
        return fail(core, chat, i18n::t("Set the status / task ID properties on the Tasks page first", "ยังไม่ได้ตั้งค่า property สถานะ / รหัสงาน ในหน้า Tasks")).await;
    };
    let Some(t) = b.tasks.iter().find(|x| prop_text(x.props.get(&id_prop)).to_uppercase() == id.to_uppercase()) else {
        return fail(core, chat, &crate::tr!("Task {id} not found", "ไม่พบงาน {id}")).await;
    };
    let Some(meta) = b.schema.iter().find(|p| p.id == status) else {
        return fail(core, chat, i18n::t("Status property not found", "ไม่พบ property สถานะ")).await;
    };
    let Some(opt) = status_option(meta, &words) else {
        let names: Vec<&str> = meta.options.as_deref().unwrap_or_default().iter().map(|o| o.name.as_str()).collect();
        return fail(core, chat, &crate::tr!("Unknown status \"{words}\" · available: {}", "ไม่รู้จักสถานะ \"{words}\" · ที่มี: {}", names.join(", "))).await;
    };
    let kind = if meta.kind == "select" { "select" } else { "status" };
    let body = json!({ "propId": meta.id, "value": { "type": kind, "option": opt } });
    unwrap(internal(core, "PATCH", &format!("/tasks/pages/{}", t.id), Body::Json(body)).await)?;
    reply(core, chat, &format!("✅ {} {} → {}", id.to_uppercase(), t.title, opt.name), None).await?;
    Ok(Outcome::ok(format!("{id} → {}", opt.name)))
}

async fn hours(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let month = dates::now_local().strftime("%Y-%m").to_string();
    let r = async {
        let ts = get(core, &format!("/dashboard/timesheet?month={month}")).await?;
        let pts = crate::dashboard::my_points(core, 0).await?;
        Ok::<_, String>((ts, pts))
    }
    .await;
    let (ts, pts) = match r {
        Ok(v) => v,
        Err(e) => return fail(core, chat, &e).await,
    };
    let s = &ts["summary"];
    let tasks = pts["tasks"].as_array().cloned().unwrap_or_default();
    let mut lines = vec![
        crate::tr!(
            "⏱ Man-hours {month}: {} h ({} work days · leave {} · OT {} h)",
            "⏱ Man-hour {month}: {} ชม. (ทำงาน {} วัน · ลา {} · OT {} ชม.)",
            js_num(&s["totalHours"]),
            js_num(&s["workDays"]),
            js_num(&s["leaveDays"]),
            js_num(&s["otHours"])
        ),
        crate::tr!(
            "🎯 Sprint {}: {} / {} points from {} tasks",
            "🎯 Sprint {}: {} / {} point จาก {} งาน",
            js_num(&pts["sprint"]["number"]),
            js_num(&pts["total"]),
            js_num(&pts["capacity"]["points"]),
            tasks.len()
        ),
    ];
    for t in tasks.iter().take(5) {
        lines.push(crate::tr!("• {} {} pt ({} h)", "• {} {} pt ({} ชม.)", js_string(t.get("taskId")), js_num(&t["points"]), js_num(&t["hours"])));
    }
    reply(core, chat, &lines.join("\n"), None).await?;
    Ok(Outcome::ok(crate::tr!("{} h · {} pt", "{} ชม. · {} pt", js_num(&s["totalHours"]), js_num(&pts["total"]))))
}

async fn git(core: &Arc<Core>, chat: i64, name: &str) -> Result<Outcome, String> {
    let repos = get(core, "/repos").await?.as_array().cloned().unwrap_or_default();
    if repos.is_empty() {
        return fail(core, chat, i18n::t("No repos yet: add one on the Git Viewer page", "ยังไม่ได้เพิ่ม repo ในหน้า Git Viewer")).await;
    }
    let q = name.trim().to_lowercase();
    let rname = |r: &Value| r["name"].as_str().unwrap_or("").to_lowercase();
    let repo = if q.is_empty() {
        None
    } else {
        repos.iter().find(|r| rname(r) == q).or_else(|| repos.iter().find(|r| rname(r).contains(&q)))
    };
    let Some(repo) = repo else {
        let list: Vec<String> = repos.iter().map(|r| format!("• {}", r["name"].as_str().unwrap_or(""))).collect();
        let head = if q.is_empty() { String::new() } else { crate::tr!("Repo \"{name}\" not found\n", "ไม่พบ repo \"{name}\"\n") };
        reply(core, chat, &crate::tr!("{head}Repos:\n{}\nUsage: /git <repo>", "{head}repo ที่มี:\n{}\nใช้: /git <repo>", list.join("\n")), None).await?;
        return Ok(Outcome { result: if q.is_empty() { "ok" } else { "error" }, detail: "list repos".into() });
    };
    let refs = get(core, &format!("/repos/{}/refs", js_num(&repo["id"]))).await?;
    let cur = refs["refs"].as_array().and_then(|a| a.iter().find(|r| r["kind"] == "head" && r["current"] == json!(true))).cloned();
    let dir = std::path::PathBuf::from(repo["path"].as_str().unwrap_or(""));
    let last = crate::git::exec::run(&dir, &["log", "-1", "--format=%h %s (%cr)"]).await.unwrap_or_default();
    let dirty = crate::git::exec::run(&dir, &["status", "--porcelain"]).await.unwrap_or_default().lines().filter(|l| !l.is_empty()).count();
    let upstream = cur.as_ref().and_then(|c| c["upstream"].as_str().filter(|s| !s.is_empty()).map(str::to_string));
    let mut lines = vec![
        format!("📦 {}", repo["name"].as_str().unwrap_or("")),
        format!(
            "branch: {}{}",
            refs["headBranch"].as_str().unwrap_or("(detached)"),
            upstream.map(|u| format!(" → {u}")).unwrap_or_else(|| i18n::t(" (not pushed)", " (ยังไม่ push)").into())
        ),
    ];
    if let Some(c) = &cur {
        let (a, b) = (c["ahead"].as_i64().unwrap_or(0), c["behind"].as_i64().unwrap_or(0));
        if a != 0 || b != 0 {
            lines.push(format!("↑ {a} · ↓ {b}"));
        }
    }
    let last = last.trim();
    lines.push(crate::tr!("Latest: {}", "ล่าสุด: {}", if last.is_empty() { "—" } else { last }));
    lines.push(crate::tr!("Uncommitted files: {dirty}", "ไฟล์ที่ยังไม่ commit: {dirty}"));
    reply(core, chat, &lines.join("\n"), None).await?;
    Ok(Outcome::ok(repo["name"].as_str().unwrap_or("").to_string()))
}

// --- Claude ----------------------------------------------------------------------------------

fn find_project(core: &Core, name: &str) -> (Vec<crate::claude::Project>, Option<crate::claude::Project>) {
    let list = crate::claude::Claude::projects(core).unwrap_or_default();
    let q = name.to_lowercase();
    let p = list
        .iter()
        .find(|p| p.name.to_lowercase() == q)
        .or_else(|| list.iter().find(|p| p.name.to_lowercase().contains(&q)))
        .cloned();
    (list, p)
}

async fn claude(core: &Arc<Core>, chat: i64, project: &str, prompt: &str, session: Option<String>) -> Result<Outcome, String> {
    let (list, p) = find_project(core, project);
    let Some(p) = p.filter(|_| !project.is_empty()) else {
        let names: Vec<&str> = list.iter().map(|x| x.name.as_str()).collect();
        let names = if names.is_empty() { i18n::t("(none yet · add one on the Claude page)", "(ยังไม่มี · เพิ่มในหน้า Claude)").to_string() } else { names.join(", ") };
        let head = if project.is_empty() { String::new() } else { crate::tr!("Project \"{project}\" not found\n", "ไม่พบโปรเจกต์ \"{project}\"\n") };
        return fail(core, chat, &crate::tr!("{head}Usage: /claude <project> <prompt>\nProjects: {names}", "{head}ใช้: /claude <project> <คำสั่ง>\nโปรเจกต์: {names}")).await;
    };
    if prompt.is_empty() {
        return fail(
            core,
            chat,
            i18n::t(
                "Add a prompt after it, e.g. /claude api-server add tests for login",
                "ใส่คำสั่งต่อท้ายด้วย เช่น /claude api-server เพิ่ม test ให้ login",
            ),
        ).await;
    }
    let progress_id = core.telegram.send(chat, &crate::tr!("⏳ Starting Claude · {}", "⏳ เริ่ม Claude · {}", p.name), None).await?;
    let mode = core.telegram.bot.lock().unwrap().mode();
    let start = crate::claude::StartRun { project_id: p.id, session_id: session, fork: false, prompt: prompt.to_string(), mode, model: None, effort: None, files: vec![] };
    // Track before starting: the first events can arrive before start_run returns.
    let started = core.claude.start_run(core, start, None).await;
    match started {
        Ok(run) => {
            let id = run["id"].as_str().unwrap_or_default().to_string();
            let mut b = core.telegram.bot.lock().unwrap();
            b.runs.entry(id.clone()).or_insert_with(|| TrackedRun {
                chat_id: chat,
                project: p.name.clone(),
                progress_id,
                texts: IndexMap::new(),
                tools: vec![],
                last_edit: None,
                timer: false,
                approvals: IndexMap::new(),
                answered: HashSet::new(),
                state: run["state"].as_str().unwrap_or("starting").to_string(),
            });
            b.last_run.insert(chat, id);
            Ok(Outcome::ok(format!("{}: {}", p.name, js_take(prompt, 120))))
        }
        Err(e) => {
            let _ = core.telegram.edit(chat, progress_id, &format!("❌ {}", redact_secrets(&e.1)), None).await;
            Ok(Outcome::error(e.1))
        }
    }
}

async fn all_sessions(core: &Arc<Core>) -> Vec<(String, String, String, f64)> {
    let mut all = vec![];
    for p in crate::claude::Claude::projects(core).unwrap_or_default() {
        for s in core.claude.sessions(core, p.id).await.unwrap_or_default() {
            all.push((
                s["id"].as_str().unwrap_or("").to_string(),
                s["title"].as_str().unwrap_or("").to_string(),
                p.name.clone(),
                s["lastModified"].as_f64().unwrap_or(0.0),
            ));
        }
    }
    all
}

async fn sessions(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let mut all = all_sessions(core).await;
    all.sort_by(|a, b| b.3.partial_cmp(&a.3).unwrap_or(std::cmp::Ordering::Equal));
    if all.is_empty() {
        return fail(core, chat, i18n::t("No Claude sessions yet", "ยังไม่มี Claude session")).await;
    }
    let now_s = jiff::Timestamp::now().as_second();
    let mut lines = vec![i18n::t("Latest Claude sessions", "Claude session ล่าสุด").to_string()];
    for (id, title, project, at) in all.iter().take(8) {
        lines.push(format!(
            "• {} · {} · {project} · {}",
            js_take(id, 8),
            js_take(title, 60),
            relative_time((at / 1000.0).floor() as i64, now_s)
        ));
    }
    lines.push(String::new());
    lines.push(i18n::t("Continue: /resume <first 8 chars of id> <prompt>", "ทำต่อ: /resume <id 8 ตัวแรก> <คำสั่ง>").into());
    reply(core, chat, &lines.join("\n"), None).await?;
    Ok(Outcome::ok(format!("{} sessions", all.len())))
}

async fn resume(core: &Arc<Core>, chat: i64, prefix: &str, prompt: &str) -> Result<Outcome, String> {
    if js_len(prefix) < 6 {
        return fail(
            core,
            chat,
            i18n::t(
                "Usage: /resume <id, at least 6 chars> <prompt> (ids from /sessions)",
                "ใช้: /resume <id อย่างน้อย 6 ตัว> <คำสั่ง> (ดู id จาก /sessions)",
            ),
        ).await;
    }
    let p = prefix.to_lowercase();
    let hits: Vec<_> = all_sessions(core).await.into_iter().filter(|s| s.0.starts_with(&p)).collect();
    if hits.len() != 1 {
        let msg = if hits.is_empty() { crate::tr!("Session {prefix} not found", "ไม่พบ session {prefix}")
        } else {
            i18n::t("That id matches several sessions, type more of it", "id ซ้ำกันหลาย session ใส่ให้ยาวขึ้น").into()
        };
        return fail(core, chat, &msg).await;
    }
    let (id, _, project, _) = hits.into_iter().next().unwrap();
    let prompt = if prompt.is_empty() { i18n::t("Continue where you left off", "ทำต่อจากเดิม") } else { prompt };
    claude(core, chat, &project, prompt, Some(id)).await
}

async fn stop(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let mine: Vec<String> = {
        let b = core.telegram.bot.lock().unwrap();
        core.claude
            .list_runs()
            .into_iter()
            .filter(|r| {
                let id = r["id"].as_str().unwrap_or("");
                b.runs.get(id).is_some_and(|t| t.chat_id == chat) && (r["state"] == "running" || r["state"] == "starting")
            })
            .map(|r| r["id"].as_str().unwrap_or("").to_string())
            .collect()
    };
    for id in &mine {
        let _ = core.claude.interrupt(core, id).await;
    }
    let n = mine.len();
    let text = if n > 0 {
        crate::tr!("⏹ Stopped {n} Claude run(s)", "⏹ หยุด Claude แล้ว {n} งาน")
    } else {
        i18n::t("No Claude run started from Telegram is working", "ไม่มี Claude ที่กำลังทำงานจาก Telegram").into()
    };
    reply(core, chat, &text, None).await?;
    Ok(Outcome::ok(format!("stop {n}")))
}

async fn mode(core: &Arc<Core>, chat: i64, mode: &str) -> Result<Outcome, String> {
    if mode == "bypassPermissions" {
        return fail(
            core,
            chat,
            i18n::t(
                "⛔ DevHub never allows bypassPermissions",
                "⛔ DevHub ไม่อนุญาต bypassPermissions ในทุกกรณี",
            ),
        ).await;
    }
    let current = core.telegram.bot.lock().unwrap().mode();
    if !SAFE_MODES.contains(&mode) {
        return fail(core, chat, &crate::tr!("Usage: /mode {} (now: {current})", "ใช้: /mode {} (ตอนนี้: {current})", SAFE_MODES.join(" | "))).await;
    }
    let data = core.telegram.bot.lock().unwrap().callback(Callback::Mode { mode: mode.into() });
    let kb: Keyboard = vec![vec![(crate::tr!("Confirm {mode}", "ยืนยัน {mode}"), data)]];
    reply(core, chat, &crate::tr!(
            "⚠️ Change the permission mode of runs started from Telegram to {mode}?",
            "⚠️ เปลี่ยน permission mode ของงานที่สั่งจาก Telegram เป็น {mode}?"
        ), Some(&kb)).await?;
    Ok(Outcome { result: "pending", detail: crate::tr!("mode {mode} awaiting confirmation", "mode {mode} รอยืนยัน") })
}

// --- callbacks (inline buttons) ----------------------------------------------------------------

/// A question card the phone can answer with one tap: one question, pick one.
fn one_tap(a: &Value) -> Option<&Value> {
    let qs = a["questions"].as_array()?;
    (a["kind"] == "question" && qs.len() == 1 && qs[0]["multiSelect"] != true).then(|| &qs[0])
}

fn describe(a: &Value) -> String {
    if a["kind"] == "question" {
        let qs = a["questions"].as_array().cloned().unwrap_or_default();
        let lines: Vec<String> = qs
            .iter()
            .map(|q| {
                let opts: Vec<String> = q["options"]
                    .as_array()
                    .map(|o| o.iter().map(|o| format!("• {}{}", js_string(o.get("label")), if o["recommended"] == true { i18n::t(" ⭐ Recommended", " ⭐ แนะนำ") } else { "" })).collect())
                    .unwrap_or_default();
                format!("{}\n{}", js_take(&js_string(q.get("question")), 600), opts.join("\n"))
            })
            .collect();
        return format!("{}\n{}", a["title"].as_str().unwrap_or(""), lines.join("\n\n"));
    }
    let input = &a["input"];
    // JS `a ?? b ?? c ?? ''`: the first that is not null/undefined.
    let cmd = ["command", "file_path", "path"].iter().find_map(|k| input.get(*k).filter(|v| !v.is_null()));
    let cmd = js_string(cmd);
    let title = a["title"].as_str().unwrap_or("");
    let mut text = title.to_string();
    if !cmd.is_empty() {
        // The core cuts it at INPUT_STRING and says how long it was; one message holds that.
        text += &format!("\n{}", js_take(&cmd, INPUT_STRING + 100));
    }
    if let Some(why) = a["reason"].as_str() {
        text += &format!("\n⚠️ {}", js_take(why, 400));
    }
    text
}

/// Returns the toast for answerCallbackQuery and the log outcome.
pub async fn handle_callback(core: &Arc<Core>, chat: i64, mid: i64, data: &str) -> (String, Outcome) {
    let t = &core.telegram;
    let key = data.strip_prefix("cb:").unwrap_or("");
    let entry = {
        let mut b = t.bot.lock().unwrap();
        b.callbacks.remove(key).filter(|(_, at)| at.elapsed() < CALLBACK_TTL).map(|(cb, _)| cb)
    };
    let Some(cb) = entry else {
        let _ = t.edit(chat, mid, i18n::t("This button has expired", "ปุ่มนี้หมดอายุแล้ว"), None).await;
        return (i18n::t("Expired", "หมดอายุแล้ว").into(), Outcome::error(i18n::t("button expired", "ปุ่มหมดอายุ")));
    };
    match cb {
        Callback::Mode { mode } => {
            let tracked: HashSet<String> = {
                let mut b = t.bot.lock().unwrap();
                b.mode = Some(mode.clone());
                b.runs.keys().cloned().collect()
            };
            for r in core.claude.list_runs() {
                let id = r["id"].as_str().unwrap_or("");
                if tracked.contains(id) && r["state"] != "ended" {
                    let _ = core.claude.set_mode(core, id, &mode).await;
                }
            }
            let _ = t.edit(chat, mid, &format!("✅ permission mode = {mode}"), None).await;
            (i18n::t("Changed", "เปลี่ยนแล้ว").into(), Outcome::ok(format!("mode {mode}")))
        }
        Callback::Answer { run_id, approval_id, option } => {
            let run = core.claude.list_runs().into_iter().find(|r| r["id"] == json!(run_id));
            let ap = run.as_ref().and_then(|r| r["approvals"].as_array()?.iter().find(|a| a["id"] == json!(approval_id)).cloned());
            let picked = ap.as_ref().and_then(one_tap).and_then(|q| Some((q["question"].as_str()?.to_string(), q["options"].get(option)?.clone())));
            let Some((question, opt)) = picked else {
                let _ = t.edit(chat, mid, i18n::t("This question has already been answered", "คำถามนี้ตอบไปแล้ว"), None).await;
                return (i18n::t("Already answered", "ตอบไปแล้ว").into(), Outcome::error(i18n::t("approval gone", "approval หมดแล้ว")));
            };
            if let Some(tr) = t.bot.lock().unwrap().runs.get_mut(&run_id) {
                tr.answered.insert(approval_id.clone());
            }
            let mut answers = serde_json::Map::new();
            answers.insert(question.clone(), opt["value"].clone());
            if let Err(e) = core.claude.answer(core, &run_id, &approval_id, &answers).await {
                let _ = t.edit(chat, mid, i18n::t("This question has already been answered", "คำถามนี้ตอบไปแล้ว"), None).await;
                return (i18n::t("Already answered", "ตอบไปแล้ว").into(), Outcome::error(e.1));
            }
            let label = js_string(opt.get("label"));
            let _ = t.edit(chat, mid, &redact_secrets(&format!("✅ {label}\n{}", js_take(&question, 600))), None).await;
            (i18n::t("Answered", "ตอบแล้ว").into(), Outcome::ok(crate::tr!("answered: {label}", "ตอบคำถาม: {label}")))
        }
        Callback::Approval { run_id, approval_id, decision, confirmed } => {
            let run = core.claude.list_runs().into_iter().find(|r| r["id"] == json!(run_id));
            let ap = run.as_ref().and_then(|r| r["approvals"].as_array()?.iter().find(|a| a["id"] == json!(approval_id)).cloned());
            let Some(ap) = ap else {
                let _ = t.edit(chat, mid, i18n::t("This request has already been answered", "คำขอนี้ตอบไปแล้ว"), None).await;
                return (i18n::t("Already answered", "ตอบไปแล้ว").into(), Outcome::error(i18n::t("approval gone", "approval หมดแล้ว")));
            };
            let title = ap["title"].as_str().unwrap_or("").to_string();
            // Dangerous commands need a second tap.
            if decision != "deny" && ap["dangerous"] == true && !confirmed {
                let (yes, no) = {
                    let mut b = t.bot.lock().unwrap();
                    let yes = b.callback(Callback::Approval { run_id: run_id.clone(), approval_id: approval_id.clone(), decision, confirmed: true });
                    let no = b.callback(Callback::Approval { run_id: run_id.clone(), approval_id: approval_id.clone(), decision: "deny", confirmed: true });
                    (yes, no)
                };
                let kb: Keyboard = vec![vec![(i18n::t("⚠️ Confirm Allow", "⚠️ ยืนยัน Allow").into(), yes), ("Deny".into(), no)]];
                let _ = t.edit(chat, mid, &crate::tr!("⚠️ Dangerous command, confirm again\n{}", "⚠️ คำสั่งอันตราย ยืนยันอีกครั้ง\n{}", redact_secrets(&describe(&ap))), Some(&kb)).await;
                return (
                    i18n::t("Confirm again", "ยืนยันอีกครั้ง").into(),
                    Outcome { result: "pending", detail: crate::tr!("confirm again: {title}", "ยืนยันซ้ำ: {title}") },
                );
            }
            if let Some(tr) = t.bot.lock().unwrap().runs.get_mut(&run_id) {
                tr.answered.insert(approval_id.clone());
            }
            if let Err(e) = core.claude.decide(core, &run_id, &approval_id, decision).await {
                let _ = t.edit(chat, mid, i18n::t("This request has already been answered", "คำขอนี้ตอบไปแล้ว"), None).await;
                return (i18n::t("Already answered", "ตอบไปแล้ว").into(), Outcome::error(e.1));
            }
            let label = match decision {
                "deny" => "❌ Deny",
                "allowSession" => i18n::t("✅ Allow for the session", "✅ Allow ทั้ง session"),
                _ => "✅ Allow",
            };
            let _ = t.edit(chat, mid, &format!("{label} · {}", redact_secrets(&describe(&ap))), None).await;
            (label.into(), Outcome::ok(format!("{label} {title}")))
        }
    }
}

// --- Claude run progress (from the event stream) -------------------------------------------------

/// Follows Claude events while the bot is running; only a paired, enabled bot reports them.
pub async fn follow_events(core: Arc<Core>, cancel: CancellationToken) {
    let mut rx = core.events.subscribe();
    loop {
        let ev = tokio::select! {
            _ = cancel.cancelled() => return,
            ev = rx.recv() => ev,
        };
        let ev = match ev {
            Ok(ev) => ev,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(_) => return,
        };
        let st = core.telegram.st(&core);
        if st.paired_user_id.is_none() || !st.enabled {
            continue;
        }
        match ev["type"].as_str() {
            Some("claude.item") => on_item(&core, ev["runId"].as_str().unwrap_or(""), &ev["item"]),
            Some("claude.approval") => on_approval(&core, ev["runId"].as_str().unwrap_or(""), &ev["approval"]).await,
            Some("claude.run") => on_run(&core, &ev["run"]).await,
            _ => {}
        }
    }
}

fn on_item(core: &Arc<Core>, run_id: &str, item: &Value) {
    let schedule = {
        let mut b = core.telegram.bot.lock().unwrap();
        let Some(t) = b.runs.get_mut(run_id) else {
            return;
        };
        match item["kind"].as_str() {
            Some("assistant") => {
                t.texts.insert(item["id"].as_str().unwrap_or("").to_string(), item["text"].as_str().unwrap_or("").to_string());
            }
            Some("tool") => t.tools.push(item["name"].as_str().unwrap_or("tool").to_string()),
            _ => return,
        }
        if t.timer {
            None
        } else {
            t.timer = true;
            Some(t.last_edit.map(|at| (at + PROGRESS_EVERY).saturating_duration_since(Instant::now())).unwrap_or_default())
        }
    };
    let Some(wait) = schedule else {
        return;
    };
    let core = core.clone();
    let run_id = run_id.to_string();
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        let edit = {
            let mut b = core.telegram.bot.lock().unwrap();
            let Some(t) = b.runs.get_mut(&run_id) else {
                return;
            };
            t.timer = false;
            t.last_edit = Some(Instant::now());
            if matches!(t.state.as_str(), "idle" | "ended" | "error") {
                return;
            }
            let text = t.texts.values().cloned().collect::<Vec<_>>().join("\n\n");
            let tools: Vec<String> = t.tools.iter().rev().take(5).rev().map(|x| format!("🔧 {x}")).collect();
            let tools = tools.join("\n");
            let body = crate::tr!(
                "⏳ Claude is working · {}\n{}{}",
                "⏳ Claude กำลังทำงาน · {}\n{}{}",
                t.project,
                if tools.is_empty() { String::new() } else { format!("\n{tools}\n") },
                if text.is_empty() { String::new() } else { format!("\n{}", js_tail(&text, 1500)) }
            );
            (t.chat_id, t.progress_id, js_take(&redact_secrets(&body), TG_MAX_TEXT))
        };
        let _ = core.telegram.edit(edit.0, edit.1, &edit.2, None).await;
    });
}

async fn on_approval(core: &Arc<Core>, run_id: &str, a: &Value) {
    let aid = a["id"].as_str().unwrap_or("").to_string();
    let (chat, project, kb) = {
        let mut b = core.telegram.bot.lock().unwrap();
        let Some(t) = b.runs.get_mut(run_id) else {
            return;
        };
        if t.approvals.contains_key(&aid) {
            return;
        }
        t.approvals.insert(aid.clone(), -1);
        let (chat, project) = (t.chat_id, t.project.clone());
        let cb = |b: &mut BotState, d: &'static str| {
            b.callback(Callback::Approval { run_id: run_id.to_string(), approval_id: aid.clone(), decision: d, confirmed: false })
        };
        let mut kb: Keyboard = vec![vec![("✅ Allow".into(), cb(&mut b, "allow")), ("❌ Deny".into(), cb(&mut b, "deny"))]];
        if a["kind"] == "question" {
            // One button per option when one tap answers it; otherwise answer in the app.
            kb = one_tap(a)
                .and_then(|q| q["options"].as_array())
                .map(|opts| {
                    opts.iter()
                        .enumerate()
                        .map(|(i, o)| {
                            let star = if o["recommended"] == true { "⭐ " } else { "" };
                            let label = js_take(&format!("{star}{}", js_string(o.get("label"))), 60);
                            vec![(label, b.callback(Callback::Answer { run_id: run_id.to_string(), approval_id: aid.clone(), option: i }))]
                        })
                        .collect()
                })
                .unwrap_or_default();
            kb.push(vec![(i18n::t("Skip", "ข้าม").into(), cb(&mut b, "deny"))]);
        } else if a["input"]["command"].is_null() {
            kb.push(vec![(i18n::t("Allow for the session", "Allow ทั้ง session").into(), cb(&mut b, "allowSession"))]);
        }
        (chat, project, kb)
    };
    let danger = if a["dangerous"] == true { i18n::t(" · ⚠️ dangerous", " · ⚠️ อันตราย") } else { "" };
    let head = match (a["kind"] == "question", one_tap(a).is_some()) {
        (true, true) => crate::tr!("❓ Claude asks · {project}", "❓ Claude ถาม · {project}"),
        (true, false) => crate::tr!(
            "❓ Claude asks · {project} (several questions: answer in the DevHub app)",
            "❓ Claude ถาม · {project} (หลายข้อ: ตอบในแอป DevHub)"
        ),
        _ => crate::tr!("🔐 Claude asks for approval · {project}{danger}", "🔐 Claude ขออนุมัติ · {project}{danger}"),
    };
    let text = js_take(&redact_secrets(&format!("{head}\n{}", describe(a))), TG_MAX_TEXT);
    if let Ok(id) = core.telegram.send(chat, &text, Some(&kb)).await {
        if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(run_id) {
            t.approvals.insert(aid, id);
        }
    }
}

async fn on_run(core: &Arc<Core>, run: &Value) {
    let run_id = run["id"].as_str().unwrap_or("").to_string();
    let live: HashSet<String> = run["approvals"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    let state = run["state"].as_str().unwrap_or("").to_string();
    // Answered in the app: close the buttons on the phone.
    let (chat, closed, prev, project, progress, answer) = {
        let mut b = core.telegram.bot.lock().unwrap();
        let Some(t) = b.runs.get_mut(&run_id) else {
            return;
        };
        let gone: Vec<(String, i64)> = t.approvals.iter().filter(|(aid, mid)| **mid > 0 && !live.contains(*aid)).map(|(a, m)| (a.clone(), *m)).collect();
        let mut closed = vec![];
        for (aid, mid) in gone {
            t.approvals.shift_remove(&aid);
            if !t.answered.contains(&aid) {
                closed.push(mid);
            }
        }
        let prev = std::mem::replace(&mut t.state, state.clone());
        let answer = t.texts.values().cloned().collect::<Vec<_>>().join("\n\n");
        (t.chat_id, closed, prev, t.project.clone(), t.progress_id, answer)
    };
    let tg = &core.telegram;
    for mid in closed {
        let _ = tg.edit(chat, mid, i18n::t("Answered in the app", "ตอบแล้วในแอป"), None).await;
    }
    if prev == state || !matches!(state.as_str(), "idle" | "ended" | "error") {
        return;
    }
    // A run that is over is never continued: drop its texts.
    if state != "idle" {
        tg.bot.lock().unwrap().runs.remove(&run_id);
    }
    if state == "error" {
        let err = run["error"].as_str().unwrap_or("");
        let _ = tg.edit(chat, progress, &redact_secrets(&format!("❌ Claude error · {project}\n{err}")), None).await;
        return;
    }
    let answer = redact_secrets(answer.trim());
    let answer = if answer.is_empty() { i18n::t("(no reply text)", "(ไม่มีข้อความตอบกลับ)").to_string() } else { answer };
    let head = crate::tr!("✅ Done · {project}\n\n", "✅ เสร็จแล้ว · {project}\n\n");
    if js_len(&head) + js_len(&answer) <= TG_MAX_TEXT {
        let full = format!("{head}{answer}");
        if tg.edit(chat, progress, &full, None).await.is_err() {
            let _ = tg.send(chat, &full, None).await;
        }
    } else {
        let parts = split_message(&answer, TG_MAX_TEXT);
        if parts.len() <= 3 {
            let note = crate::tr!(
                "✅ Done · {project} ({} characters, sent as {} messages)",
                "✅ เสร็จแล้ว · {project} (ยาว {} ตัวอักษร แบ่งส่ง {} ข้อความ)",
                js_len(&answer),
                parts.len()
            );
            let _ = tg.edit(chat, progress, &note, None).await;
            for p in parts {
                let _ = tg.send(chat, &p, None).await;
            }
        } else {
            let _ = tg.edit(chat, progress, &crate::tr!("✅ Done · {project} (long answer, sent as a file)", "✅ เสร็จแล้ว · {project} (คำตอบยาว ส่งเป็นไฟล์)"), None).await;
            let _ = tg.send_file(chat, "claude-answer.md", answer.into_bytes(), None).await;
        }
    }
    if state == "idle" {
        let _ = tg.send(
            chat,
            i18n::t(
                "Type a message to keep talking to Claude in this session, or /stop",
                "พิมพ์ข้อความต่อเพื่อคุยกับ Claude ต่อใน session นี้ หรือ /stop",
            ),
            None,
        ).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_dangerous_bash() {
        let bash = |c: &str| is_dangerous(json!({ "command": c }).as_object().unwrap());
        assert!(bash("git push --force origin main"));
        assert!(bash("rm -rf dist"));
        assert!(bash("sudo ls"));
        assert!(bash("git reset --hard HEAD~1"));
        assert!(bash("DROP TABLE users"));
        assert!(!bash("pnpm test"));
        assert!(!is_dangerous(json!({ "file_path": "rm x" }).as_object().unwrap()));
        assert!(bash(&format!("{}\nsudo reboot", "echo hi\n".repeat(400))));
        assert!(bash(&"echo hi\n".repeat(400)));
    }

    #[test]
    fn js_helpers() {
        assert_eq!(js_num(&json!(168.0)), "168");
        assert_eq!(js_num(&json!(167.5)), "167.5");
        assert_eq!(js_tail("abcdef", 3), "def");
        assert_eq!(js_tail("ab", 3), "ab");
        assert_eq!(describe(&json!({ "title": "t", "input": { "command": "ls" } })), "t\nls");
        assert_eq!(describe(&json!({ "title": "t", "input": { "command": "", "file_path": "x" } })), "t");
        assert_eq!(describe(&json!({ "title": "t", "input": { "file_path": "a.ts" } })), "t\na.ts");
    }
}
