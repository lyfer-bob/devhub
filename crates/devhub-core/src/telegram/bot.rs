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
use super::ask::{self, Card, Step};
use super::rich::{render, Rich};
use super::sessions::{self, Chosen, Go};
use super::Outcome;
use crate::api::model::{js_len, js_take};
use crate::claude::chat::INPUT_STRING;
use crate::dates;
use crate::i18n;
use crate::notion::types::{prop_text, PropValue, PropertyMeta, Task, TaskMapping};
use crate::{Body, Core, Request, Response};

/// How long after a failed try an approval is sent again.
const APPROVAL_AGAIN: Duration = Duration::from_secs(5);
const PROGRESS_EVERY: Duration = Duration::from_millis(2500);
/// Permission modes the phone can choose, the first one until it does (user decision 2026-12-25:
/// nobody sits there to allow every command). DevHub's own deny rules hold in each of them.
const MODES: [&str; 4] = ["auto", "default", "acceptEdits", "plan"];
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
pub(crate) enum Callback {
    Approval { run_id: String, approval_id: String, decision: &'static str, confirmed: bool },
    /// The session menu.
    Go(Go),
    /// A question card.
    Ask { run_id: String, approval_id: String, step: Step },
    Stop { run_id: String },
    /// The mode menu; with a name: choose that mode.
    Mode(Option<&'static str>),
}

impl Callback {
    /// Approvals work once. The others only show or change something on the screen, or check
    /// themselves whether they are too late, so a quick double tap must not break the message.
    fn once(&self) -> bool {
        matches!(self, Callback::Approval { .. })
    }
}

pub(crate) struct TrackedRun {
    chat_id: i64,
    /// "project · session title".
    pub(crate) label: String,
    /// The turn is reported here. Off once the user goes on in the app.
    live: bool,
    /// Prompts sent from the phone; any other one was typed in the app.
    prompts: HashSet<String>,
    progress_id: i64,
    /// Data of the Stop button under the progress message.
    stop: String,
    stopped: bool,
    /// Assistant text per chat item id, in order.
    texts: IndexMap<String, String>,
    /// Tool name per chat item id.
    tools: IndexMap<String, String>,
    last_edit: Option<Instant>,
    timer: bool,
    /// Approval id → message id (-1 while sending).
    pub(crate) approvals: IndexMap<String, i64>,
    pub(crate) cards: IndexMap<String, Card>,
    pub(crate) answered: HashSet<String>,
    state: String,
}

impl TrackedRun {
    /// "Bash ×12 · Read ×3"
    fn tool_line(&self) -> String {
        let mut n: IndexMap<&str, usize> = IndexMap::new();
        for t in self.tools.values() {
            *n.entry(t).or_default() += 1;
        }
        let all: Vec<String> = n.iter().map(|(t, n)| if *n > 1 { format!("{t} ×{n}") } else { t.to_string() }).collect();
        if all.is_empty() { String::new() } else { format!("🔧 {}", js_take(&all.join(" · "), 400)) }
    }

    fn stop_button(&self) -> Keyboard {
        vec![vec![(i18n::t("⏹ Stop", "⏹ หยุด").into(), self.stop.clone())]]
    }
}

#[derive(Default)]
pub struct BotState {
    pub(crate) runs: HashMap<String, TrackedRun>,
    callbacks: HashMap<String, (Callback, Instant)>,
    /// The run of the chosen session, per chat (a new session has no id at first).
    pub(crate) run: HashMap<i64, String>,
    /// A message typed before a session was chosen.
    pub(crate) waiting: HashMap<i64, (String, Instant)>,
    /// "Type my own answer" was tapped: run, approval, question.
    pub(crate) typing: HashMap<i64, (String, String, usize)>,
    /// Runs the user tapped "Allow all" for. Gone with the run, a restart or the kill switch.
    allow_all: HashSet<String>,
}

impl BotState {
    pub(crate) fn callback(&mut self, cb: Callback) -> String {
        let mut b = [0u8; 6];
        rand::rngs::OsRng.fill_bytes(&mut b);
        let key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let now = Instant::now();
        self.callbacks.retain(|_, (_, at)| now.duration_since(*at) < CALLBACK_TTL);
        self.callbacks.insert(key.clone(), (cb, now));
        format!("cb:{key}")
    }
}

impl BotState {
    /// A run whose next events are reported in `chat`. Cards still open stay open.
    fn track(&mut self, chat: i64, run_id: &str, label: &str, progress_id: i64) -> TrackedRun {
        let old = self.runs.remove(run_id);
        let stop = self.callback(Callback::Stop { run_id: run_id.to_string() });
        let (approvals, cards, answered, prompts) = old.map(|t| (t.approvals, t.cards, t.answered, t.prompts)).unwrap_or_default();
        TrackedRun {
            chat_id: chat,
            label: label.to_string(),
            live: true,
            prompts,
            progress_id,
            stop,
            stopped: false,
            texts: IndexMap::new(),
            tools: IndexMap::new(),
            last_edit: None,
            timer: false,
            approvals,
            cards,
            answered,
            state: "starting".into(),
        }
    }
}

/// Bash commands that need a second tap before they are allowed from the phone, also where they
/// are only text; `Report::risky` finds the ones that run.
static DANGEROUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bgit\s+push\b|\brm\s|\brmdir\b|\bsudo\b|\bchmod\b|\bchown\b|\bgit\s+reset\s+--hard\b|\bgit\s+clean\b|\bdrop\s+(table|database)\b|\bmkfs\b|\bdd\s").unwrap()
});

/// Judged by the core on the full input (`dangerous` on the approval). A command too long to show
/// whole counts too: nobody can check on the phone what they cannot see.
pub fn is_dangerous(input: &serde_json::Map<String, Value>) -> bool {
    input.get("command").and_then(Value::as_str).is_some_and(|c| DANGEROUS.is_match(c) || js_len(c) > INPUT_STRING || crate::claude::shell::check(c).risky)
}

/// JS `String(x ?? '')`.
pub(crate) fn js_string(v: Option<&Value>) -> String {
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
    let acts = command.as_ref().is_none_or(|c| matches!(c.cmd.as_str(), "/claude" | "/task" | "/mode" | "/new" | "/stop"));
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
        let text = m.text.trim();
        if text.is_empty() {
            reply(core, m.chat_id, i18n::t("Send text: files cannot be passed on to Claude from here", "ส่งเป็นข้อความเท่านั้น จากที่นี่ยังส่งไฟล์ให้ Claude ไม่ได้"), None).await?;
            return Ok(Outcome::error(i18n::t("not text", "ไม่ใช่ข้อความ")));
        }
        return prompt(core, m.chat_id, text).await;
    };
    let first = c.args.first().cloned().unwrap_or_default();
    let after_first = || c.rest.get(first.len()..).unwrap_or("").trim().to_string();
    match c.cmd.as_str() {
        "/start" | "/help" => {
            let mut lines = vec![i18n::t("DevHub commands", "คำสั่งของ DevHub").to_string()];
            for (cmd, args, desc) in commands() {
                lines.push(format!("{cmd}{} — {desc}", if args.is_empty() { String::new() } else { format!(" {args}") }));
            }
            lines.push(i18n::t("\nTo talk to Claude: choose a session once, then just type.", "\nคุยกับ Claude: เลือก session ครั้งเดียว แล้วพิมพ์ได้เลย").into());
            let menu = core.telegram.bot.lock().unwrap().callback(Callback::Go(Go::Recent));
            let kb: Keyboard = vec![vec![(i18n::t("💬 Choose a session", "💬 เลือก session").into(), menu)]];
            reply(core, m.chat_id, &lines.join("\n"), Some(&kb)).await?;
            Ok(Outcome::ok("help"))
        }
        "/today" => today(core, m.chat_id).await,
        "/tasks" => tasks(core, m.chat_id).await,
        "/task" => set_task(core, m.chat_id, &c.args).await,
        "/hours" => hours(core, m.chat_id).await,
        "/git" => git(core, m.chat_id, &c.rest).await,
        "/claude" => claude(core, m.chat_id, &first, &after_first()).await,
        "/sessions" => sessions::show(core, m.chat_id, Go::Recent).await,
        "/new" => sessions::new(core, m.chat_id).await,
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

/// `/claude <project> <prompt>`: a new session in one line. Without a prompt it is only chosen,
/// without a project the menu comes.
async fn claude(core: &Arc<Core>, chat: i64, project: &str, text: &str) -> Result<Outcome, String> {
    if project.is_empty() {
        return sessions::show(core, chat, Go::Recent).await;
    }
    let (list, p) = find_project(core, project);
    let Some(p) = p else {
        let names: Vec<&str> = list.iter().map(|x| x.name.as_str()).collect();
        let names = if names.is_empty() { i18n::t("(none yet · add one on the Claude page)", "(ยังไม่มี · เพิ่มในหน้า Claude)").to_string() } else { names.join(", ") };
        return fail(core, chat, &crate::tr!("Project \"{project}\" not found\nProjects: {names}", "ไม่พบโปรเจกต์ \"{project}\"\nโปรเจกต์: {names}")).await;
    };
    let new = Chosen { project_id: p.id, session_id: None, title: String::new() };
    if text.is_empty() {
        return sessions::pick(core, chat, None, new).await;
    }
    core.telegram.bot.lock().unwrap().run.remove(&chat);
    core.telegram.update(core, |s| s.chosen = Some(new));
    prompt(core, chat, text).await
}

/// A plain message: the answer to an open question, else the next prompt of the chosen session.
pub(crate) async fn prompt(core: &Arc<Core>, chat: i64, text: &str) -> Result<Outcome, String> {
    let chosen = core.telegram.st(core).chosen;
    let project = chosen.as_ref().and_then(|c| crate::claude::Claude::project(core, c.project_id).ok());
    let run = chosen.as_ref().and_then(|c| sessions::live_run(core, chat, c));
    let run_id = run.as_ref().and_then(|r| r["id"].as_str()).map(str::to_string);
    if let Some(r) = ask::typed(core, chat, run_id.as_deref(), text).await {
        return r;
    }
    let (Some(chosen), Some(project)) = (chosen, project) else {
        return sessions::ask_where(core, chat, text).await;
    };
    let title = if chosen.title.is_empty() { js_take(&redact_secrets(text), 60) } else { chosen.title.clone() };
    let label = sessions::label(&project.name, &title);
    let done = Outcome::ok(format!("{label}: {}", js_take(text, 120)));
    if let (Some(id), Some(run)) = (run_id, run) {
        let mode = current_mode(core);
        if run["mode"] != mode {
            core.claude.set_mode(core, &id, mode).await.map_err(|e| e.1)?;
        }
        let busy = run["state"] != "idle";
        let note = if busy {
            crate::tr!("📥 Claude reads it as soon as it can · {label}", "📥 Claude จะอ่านทันทีที่ว่าง · {label}")
        } else {
            crate::tr!("⏳ Sent on to Claude · {label}", "⏳ ส่งต่อให้ Claude แล้ว · {label}")
        };
        let followed = core.telegram.bot.lock().unwrap().runs.get(&id).is_some_and(|t| t.live);
        let mid = core.telegram.send(chat, &note, None).await?;
        if busy && followed {
            if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(&id) {
                t.prompts.insert(text.to_string());
            }
        } else if busy {
            follow(core, chat, &id, &label, Some(text)).await?;
        } else {
            let mut b = core.telegram.bot.lock().unwrap();
            let mut t = b.track(chat, &id, &label, mid);
            t.prompts.insert(text.to_string());
            t.state = "running".into();
            b.runs.insert(id.clone(), t);
        }
        core.claude.send(core, &id, text, &[]).await.map_err(|e| e.1)?;
        return Ok(done);
    }
    let progress = core.telegram.send(chat, &crate::tr!("⏳ Starting Claude · {label}", "⏳ เริ่ม Claude · {label}"), None).await?;
    let start = crate::claude::StartRun {
        project_id: project.id,
        session_id: chosen.session_id.clone(),
        fork: false,
        prompt: text.to_string(),
        mode: current_mode(core).into(),
        model: None,
        effort: None,
        files: vec![],
    };
    match core.claude.start_run(core, start, None).await {
        Ok(run) => {
            let id = run["id"].as_str().unwrap_or_default().to_string();
            {
                let mut b = core.telegram.bot.lock().unwrap();
                let mut t = b.track(chat, &id, &label, progress);
                t.prompts.insert(text.to_string());
                b.runs.insert(id.clone(), t);
                b.run.insert(chat, id.clone());
            }
            if chosen.title.is_empty() {
                core.telegram.update(core, |s| s.chosen = Some(Chosen { title, ..chosen }));
            }
            catch_up(core, &id).await;
            Ok(done)
        }
        Err(e) => {
            let _ = core.telegram.edit(chat, progress, &format!("❌ {}", redact_secrets(&e.1)), None).await;
            Ok(Outcome::error(e.1))
        }
    }
}

/// Reports the turn a run is in now, one that was started in the app too.
pub(crate) async fn follow(core: &Arc<Core>, chat: i64, run_id: &str, label: &str, prompt: Option<&str>) -> Result<(), String> {
    let live = core.telegram.bot.lock().unwrap().runs.get(run_id).is_some_and(|t| t.live);
    if live {
        open_approvals(core, run_id).await;
        return Ok(());
    }
    let mid = core.telegram.send(chat, &crate::tr!("⏳ Claude is working · {label}", "⏳ Claude กำลังทำงาน · {label}"), None).await?;
    {
        let mut b = core.telegram.bot.lock().unwrap();
        let mut t = b.track(chat, run_id, label, mid);
        t.prompts.extend(prompt.map(str::to_string));
        b.runs.insert(run_id.to_string(), t);
    }
    catch_up(core, run_id).await;
    Ok(())
}

/// What the run did before it was followed: its events are gone, its state is not. Without this
/// a question asked in that moment would never reach the phone.
async fn catch_up(core: &Arc<Core>, run_id: &str) {
    let items = core.claude.run_items(run_id).unwrap_or_default();
    let turn = items.iter().rposition(|i| i["kind"] == "user").map_or(0, |i| i + 1);
    for i in &items[turn..] {
        on_item(core, run_id, i);
    }
    let run = core.claude.list_runs().into_iter().find(|r| r["id"] == json!(run_id));
    let Some(run) = run else { return };
    for a in run["approvals"].as_array().into_iter().flatten() {
        on_approval(core, run_id, a).await;
    }
    on_run(core, &run).await;
}

async fn stop(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let mine: Vec<String> = {
        let b = core.telegram.bot.lock().unwrap();
        core.claude
            .list_runs()
            .into_iter()
            .filter(|r| {
                let id = r["id"].as_str().unwrap_or("");
                b.runs.get(id).is_some_and(|t| t.chat_id == chat && t.live) && (r["state"] == "running" || r["state"] == "starting")
            })
            .map(|r| r["id"].as_str().unwrap_or("").to_string())
            .collect()
    };
    for id in &mine {
        interrupt(core, id).await;
    }
    let n = mine.len();
    let text = if n > 0 {
        crate::tr!("⏹ Stopped {n} Claude run(s)", "⏹ หยุด Claude แล้ว {n} งาน")
    } else {
        i18n::t("No Claude run followed here is working", "ไม่มี Claude ที่กำลังทำงานจากที่นี่").into()
    };
    reply(core, chat, &text, None).await?;
    Ok(Outcome::ok(format!("stop {n}")))
}

/// The mode of runs started or continued from the phone.
pub(crate) fn current_mode(core: &Core) -> &'static str {
    let saved = core.telegram.st(core).mode;
    MODES.into_iter().find(|m| Some(*m) == saved.as_deref()).unwrap_or(MODES[0])
}

pub(crate) fn mode_name(mode: &str) -> &'static str {
    match mode {
        "default" => i18n::t("Ask first", "ถามก่อน"),
        "acceptEdits" => i18n::t("Accept edits", "แก้ไฟล์ได้เลย"),
        "plan" => i18n::t("Plan only", "วางแผนอย่างเดียว"),
        _ => "Auto",
    }
}

fn mode_screen(core: &Core) -> (String, Keyboard) {
    let now = current_mode(core);
    let what = |m: &str| match m {
        "default" => i18n::t("asks here before commands and edits", "ถามที่นี่ก่อนรันคำสั่งและแก้ไฟล์"),
        "acceptEdits" => i18n::t("edits files by itself, asks before commands", "แก้ไฟล์เอง แต่ถามก่อนรันคำสั่ง"),
        "plan" => i18n::t("reads and plans, changes nothing", "อ่านและวางแผน ไม่แก้อะไร"),
        _ => i18n::t("works by itself, asks only when unsure", "ทำงานเอง ถามเฉพาะตอนไม่แน่ใจ"),
    };
    let mark = |m: &str| if m == now { "✅ " } else { "" };
    let lines: Vec<String> = MODES.iter().map(|m| format!("{}{} ({m})\n     {}", mark(m), mode_name(m), what(m))).collect();
    let mut b = core.telegram.bot.lock().unwrap();
    let kb = MODES.iter().map(|m| vec![(format!("{}{}", mark(m), mode_name(m)), b.callback(Callback::Mode(Some(m))))]).collect();
    (format!("{}\n\n{}", i18n::t("⚙️ Mode of Claude from the phone", "⚙️ mode ของ Claude เมื่อสั่งจากมือถือ"), lines.join("\n")), kb)
}

/// `/mode`: the choices as buttons. `/mode auto`: at once.
async fn mode(core: &Arc<Core>, chat: i64, name: &str) -> Result<Outcome, String> {
    let chosen = MODES.into_iter().find(|m| m.eq_ignore_ascii_case(name));
    if chosen.is_none() && !name.is_empty() {
        return fail(core, chat, &crate::tr!("There is no mode \"{name}\". Choose one of: {}", "ไม่มี mode \"{name}\" เลือกได้: {}", MODES.join(", "))).await;
    }
    if let Some(m) = chosen {
        set_mode(core, chat, m).await?;
    }
    let (text, kb) = mode_screen(core);
    core.telegram.send(chat, &text, Some(&kb)).await?;
    Ok(Outcome::ok(format!("mode {}", current_mode(core))))
}

/// Kept for every later message, and at once in the chosen session if it is open in DevHub.
async fn set_mode(core: &Arc<Core>, chat: i64, mode: &'static str) -> Result<(), String> {
    core.telegram.update(core, |s| s.mode = Some(mode.into()));
    let run = core.telegram.st(core).chosen.and_then(|c| sessions::live_run(core, chat, &c));
    if let Some(r) = run.filter(|r| r["mode"] != mode) {
        core.claude.set_mode(core, r["id"].as_str().unwrap_or(""), mode).await.map_err(|e| e.1)?;
    }
    Ok(())
}

async fn interrupt(core: &Arc<Core>, id: &str) {
    if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(id) {
        t.stopped = true;
    }
    let _ = core.claude.interrupt(core, id).await;
}

// --- callbacks (inline buttons) ----------------------------------------------------------------

fn describe(a: &Value) -> String {
    let input = &a["input"];
    // JS `a ?? b ?? c ?? ''`: the first that is not null/undefined.
    let cmd = ["command", "file_path", "path"].iter().find_map(|k| input.get(*k).filter(|v| !v.is_null()));
    let cmd = js_string(cmd);
    let title = a["title"].as_str().unwrap_or("");
    let mut text = title.to_string();
    if !cmd.is_empty() {
        // The core cuts it at INPUT_STRING and says how long it was; one message holds that.
        text += &format!("\n{}", js_take(&cmd, INPUT_STRING + 100));
    } else if a["tool"].as_str().is_some_and(crate::claude::mcp::is_mcp) {
        // What it would change: a tool's name alone is nothing to decide on.
        text += &format!("\n{}", js_take(&input.to_string(), INPUT_STRING + 100));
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
        let found = b.callbacks.get(key).filter(|(_, at)| at.elapsed() < CALLBACK_TTL).map(|(cb, _)| cb.clone());
        if found.as_ref().is_some_and(Callback::once) {
            b.callbacks.remove(key);
        }
        found
    };
    let Some(cb) = entry else {
        let _ = t.edit(chat, mid, i18n::t("This button has expired", "ปุ่มนี้หมดอายุแล้ว"), None).await;
        return (i18n::t("Expired", "หมดอายุแล้ว").into(), Outcome::error(i18n::t("button expired", "ปุ่มหมดอายุ")));
    };
    match cb {
        Callback::Go(to) => match sessions::tap(core, chat, mid, to).await {
            Ok(o) => (String::new(), o),
            Err(e) => {
                let _ = reply(core, chat, &format!("❌ {e}"), None).await;
                (String::new(), Outcome::error(e))
            }
        },
        Callback::Ask { run_id, approval_id, step } => ask::tap(core, chat, mid, &run_id, &approval_id, step).await,
        Callback::Mode(to) => {
            if let Some(m) = to {
                if let Err(e) = set_mode(core, chat, m).await {
                    let _ = reply(core, chat, &format!("❌ {e}"), None).await;
                    return (String::new(), Outcome::error(e));
                }
            }
            let (text, kb) = mode_screen(core);
            let _ = t.edit(chat, mid, &text, Some(&kb)).await;
            let now = current_mode(core);
            (mode_name(now).into(), Outcome::ok(format!("mode {now}")))
        }
        Callback::Stop { run_id } => {
            let busy = core.claude.list_runs().into_iter().any(|r| r["id"] == json!(run_id) && (r["state"] == "running" || r["state"] == "starting"));
            if !busy {
                return (i18n::t("Already finished", "จบไปแล้ว").into(), Outcome::ok(i18n::t("nothing to stop", "ไม่มีอะไรให้หยุด")));
            }
            interrupt(core, &run_id).await;
            (i18n::t("Stopped", "หยุดแล้ว").into(), Outcome::ok("stop"))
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
            let all = decision == "allowAll";
            // A command never becomes a rule of Claude Code's own ("Bash(git:*)"): DevHub allows
            // the next ones itself, so the dangerous ones still come back here.
            let sent = match (all, ap["input"]["command"].is_null()) {
                (true, true) => "allowSession",
                (true, false) => "allow",
                _ => decision,
            };
            if let Err(e) = core.claude.decide(core, &run_id, &approval_id, sent).await {
                let _ = t.edit(chat, mid, i18n::t("This request has already been answered", "คำขอนี้ตอบไปแล้ว"), None).await;
                return (i18n::t("Already answered", "ตอบไปแล้ว").into(), Outcome::error(e.1));
            }
            let label = match decision {
                "deny" => "❌ Deny",
                "allowAll" => i18n::t("✅ Allow all in this session", "✅ Allow ทั้งหมดใน session นี้"),
                _ => "✅ Allow",
            };
            let _ = t.edit(chat, mid, &format!("{label} · {}", redact_secrets(&describe(&ap))), None).await;
            if all {
                t.bot.lock().unwrap().allow_all.insert(run_id.clone());
                // The others that wait already, their cards too.
                for a in run.iter().flat_map(|r| r["approvals"].as_array().into_iter().flatten()).filter(|a| a["id"] != json!(approval_id) && covered(a)) {
                    let card = t.bot.lock().unwrap().runs.get(&run_id).and_then(|t| t.approvals.get(a["id"].as_str()?).copied());
                    allow_quietly(core, &run_id, a).await;
                    if let Some(m) = card.filter(|m| *m > 0) {
                        let _ = t.edit(chat, m, &format!("{label} · {}", redact_secrets(&describe(a))), None).await;
                    }
                }
            }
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
        let lagged = matches!(ev, Err(tokio::sync::broadcast::error::RecvError::Lagged(_)));
        let ev = match ev {
            Ok(ev) => ev,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => Value::Null,
            Err(_) => return,
        };
        let st = core.telegram.st(&core);
        if st.paired_user_id.is_none() || !st.enabled {
            continue;
        }
        if lagged {
            resume_after_lag(&core).await;
        }
        match ev["type"].as_str() {
            Some("claude.item") => on_item(&core, ev["runId"].as_str().unwrap_or(""), &ev["item"]),
            Some("claude.approval") => on_approval(&core, ev["runId"].as_str().unwrap_or(""), &ev["approval"]).await,
            Some("claude.run") => on_run(&core, &ev["run"]).await,
            _ => {}
        }
    }
}

/// Too many events came at once and some are lost: look at the followed runs themselves, or an
/// approval or the answer would never reach the phone.
async fn resume_after_lag(core: &Arc<Core>) {
    let over = |s: &str| matches!(s, "idle" | "ended" | "error");
    let runs = core.claude.list_runs();
    let behind: Vec<String> = {
        let b = core.telegram.bot.lock().unwrap();
        // One that was over and still is has nothing new; its old answer must not come again.
        let new = |r: &&Value| b.runs.get(r["id"].as_str().unwrap_or("")).is_some_and(|t| t.live && !(over(&t.state) && over(r["state"].as_str().unwrap_or(""))));
        runs.iter().filter(new).filter_map(|r| r["id"].as_str().map(str::to_string)).collect()
    };
    for id in behind {
        catch_up(core, &id).await;
    }
}

/// The approvals of a run that are not on the phone yet.
async fn open_approvals(core: &Arc<Core>, run_id: &str) {
    let run = core.claude.list_runs().into_iter().find(|r| r["id"] == json!(run_id));
    for a in run.iter().flat_map(|r| r["approvals"].as_array().into_iter().flatten()) {
        on_approval(core, run_id, a).await;
    }
}

/// An approval did not get through (no network, Telegram busy): again a little later, for as long
/// as Claude waits. Boxed: sending one again can end up here again.
fn approvals_later(core: &Arc<Core>, run_id: &str) {
    let (core, run_id) = (core.clone(), run_id.to_string());
    let again: Pin<Box<dyn Future<Output = ()> + Send>> = Box::pin(async move {
        tokio::time::sleep(APPROVAL_AGAIN).await;
        open_approvals(&core, &run_id).await;
    });
    tokio::spawn(again);
}

fn on_item(core: &Arc<Core>, run_id: &str, item: &Value) {
    let schedule = {
        let mut b = core.telegram.bot.lock().unwrap();
        let Some(t) = b.runs.get_mut(run_id) else {
            return;
        };
        match item["kind"].as_str() {
            // Typed in the app: the user is at the computer, the phone stays quiet from here on.
            Some("user") => {
                let text = item["text"].as_str().unwrap_or("").trim();
                if !t.prompts.contains(text) {
                    t.live = false;
                }
                return;
            }
            _ if !t.live => return,
            Some("notice") if item["error"] == true => {
                t.texts.insert(item["id"].as_str().unwrap_or("").to_string(), format!("⚠️ {}", item["text"].as_str().unwrap_or("")));
            }
            Some("assistant") => {
                t.texts.insert(item["id"].as_str().unwrap_or("").to_string(), item["text"].as_str().unwrap_or("").to_string());
            }
            Some("tool") => {
                t.tools.insert(item["id"].as_str().unwrap_or("").to_string(), item["name"].as_str().unwrap_or("tool").to_string());
            }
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
            if !t.live || matches!(t.state.as_str(), "idle" | "ended" | "error") {
                return;
            }
            let text = t.texts.values().cloned().collect::<Vec<_>>().join("\n\n");
            let tools = t.tool_line();
            let head = crate::tr!(
                "⏳ Claude is working · {}\n{}{}",
                "⏳ Claude กำลังทำงาน · {}\n{}{}",
                t.label,
                if tools.is_empty() { String::new() } else { format!("\n{tools}\n") },
                if text.is_empty() { "" } else { "\n" }
            );
            // Checked whole: a cut could part a secret from its name.
            let text = render(&text).safe();
            let end = text.units();
            (t.chat_id, t.progress_id, Rich::plain(head).join(text.slice(end.saturating_sub(1500), end)), t.stop_button())
        };
        let _ = core.telegram.edit_rich(edit.0, edit.1, edit.2, Some(&edit.3)).await;
    });
}

/// What "Allow all" stands for: every request but a question, a dangerous command (always
/// confirmed one by one), one DevHub cannot read, and a burst of MCP calls (the sign that something
/// else gives the orders).
fn covered(a: &Value) -> bool {
    a["kind"] != "question" && a["dangerous"] != true && a["unread"] != true && a["burst"] != true
}

/// Lets a request through because of "Allow all". It is in the command log like a tap.
async fn allow_quietly(core: &Arc<Core>, run_id: &str, a: &Value) {
    let aid = a["id"].as_str().unwrap_or("");
    if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(run_id) {
        t.answered.insert(aid.to_string());
    }
    let o = match core.claude.decide(core, run_id, aid, "allow").await {
        Ok(()) => Outcome::ok(describe(a)),
        Err(e) => Outcome::error(e.1),
    };
    let user = core.telegram.st(core).paired_user_id.unwrap_or(0);
    super::Telegram::add_log(core, user, i18n::t("(allow all)", "(allow ทั้งหมด)"), &o);
}

async fn on_approval(core: &Arc<Core>, run_id: &str, a: &Value) {
    let aid = a["id"].as_str().unwrap_or("").to_string();
    let (chat, label) = {
        let mut b = core.telegram.bot.lock().unwrap();
        let Some(t) = b.runs.get_mut(run_id) else {
            return;
        };
        if !t.live || t.approvals.contains_key(&aid) {
            return;
        }
        t.approvals.insert(aid.clone(), -1);
        (t.chat_id, t.label.clone())
    };
    if core.telegram.bot.lock().unwrap().allow_all.contains(run_id) && covered(a) {
        return allow_quietly(core, run_id, a).await;
    }
    let sent = if a["kind"] == "question" {
        ask::send(core, chat, run_id, a, &label).await
    } else {
        let kb = {
            let mut b = core.telegram.bot.lock().unwrap();
            let mut cb = |d: &'static str| b.callback(Callback::Approval { run_id: run_id.to_string(), approval_id: aid.clone(), decision: d, confirmed: false });
            let mut kb: Keyboard = vec![vec![("✅ Allow".into(), cb("allow")), ("❌ Deny".into(), cb("deny"))]];
            // Not on a burst: it would let that MCP tool go on without the brake.
            if a["burst"] != true {
                kb.push(vec![(i18n::t("✅ Allow all in this session", "✅ Allow ทั้งหมดใน session นี้").into(), cb("allowAll"))]);
            }
            kb
        };
        let danger = if a["dangerous"] == true { i18n::t(" · ⚠️ dangerous", " · ⚠️ อันตราย") } else { "" };
        let head = crate::tr!("🔐 Claude asks for approval · {label}{danger}", "🔐 Claude ขออนุมัติ · {label}{danger}");
        core.telegram.send(chat, &js_take(&redact_secrets(&format!("{head}\n{}", describe(a))), TG_MAX_TEXT), Some(&kb)).await
    };
    let mut b = core.telegram.bot.lock().unwrap();
    let Some(t) = b.runs.get_mut(run_id) else { return };
    match sent {
        // Answered in the app while it was being sent: `on_run` closes it by this id.
        Ok(id) => {
            t.approvals.insert(aid, id);
        }
        Err(_) => {
            t.approvals.shift_remove(&aid);
            t.cards.shift_remove(&aid);
            approvals_later(core, run_id);
        }
    }
}

async fn on_run(core: &Arc<Core>, run: &Value) {
    let run_id = run["id"].as_str().unwrap_or("").to_string();
    let live_ids: HashSet<String> = run["approvals"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_str().map(str::to_string)).collect()).unwrap_or_default();
    let state = run["state"].as_str().unwrap_or("").to_string();
    // A new session got its id: from now on it is the chosen one, also after a restart.
    if let Some(sid) = run["sessionId"].as_str() {
        let st = core.telegram.st(core);
        let mine = st.paired_chat_id.is_some_and(|c| core.telegram.bot.lock().unwrap().run.get(&c) == Some(&run_id));
        if mine && st.chosen.as_ref().is_some_and(|c| c.session_id.as_deref() != Some(sid)) {
            core.telegram.update(core, |s| {
                // Only if nothing else was chosen in the meantime.
                if let Some(c) = s.chosen.as_mut().filter(|c| Some(&**c) == st.chosen.as_ref()) {
                    c.session_id = Some(sid.to_string());
                }
            });
        }
    }
    let over = |s: &str| matches!(s, "idle" | "ended" | "error");
    // Answered in the app: close the buttons on the phone.
    let (chat, closed, prev, label, progress, answer, tools, live, stopped) = {
        let mut b = core.telegram.bot.lock().unwrap();
        let Some(t) = b.runs.get_mut(&run_id) else {
            return;
        };
        let gone: Vec<(String, i64)> = t.approvals.iter().filter(|(aid, mid)| **mid > 0 && !live_ids.contains(*aid)).map(|(a, m)| (a.clone(), *m)).collect();
        let mut closed = vec![];
        for (aid, mid) in gone {
            t.approvals.shift_remove(&aid);
            t.cards.shift_remove(&aid);
            if !t.answered.contains(&aid) {
                closed.push(mid);
            }
        }
        let prev = std::mem::replace(&mut t.state, state.clone());
        let answer = t.texts.values().cloned().collect::<Vec<_>>().join("\n\n");
        let out = (t.chat_id, closed, prev.clone(), t.label.clone(), t.progress_id, answer, t.tool_line(), t.live, t.stopped);
        if prev != state && over(&state) {
            t.texts.clear();
            t.tools.clear();
            t.stopped = false;
        }
        out
    };
    let tg = &core.telegram;
    for mid in closed {
        let why = if stopped { i18n::t("⏹ Stopped", "⏹ หยุดแล้ว") } else { i18n::t("Answered in the app", "ตอบแล้วในแอป") };
        let _ = tg.edit(chat, mid, why, None).await;
    }
    if prev == state {
        return;
    }
    if !over(&state) {
        // Claude goes on by itself (a background command ended, or a message waited its turn).
        if live && prev == "idle" {
            if let Ok(mid) = tg.send(chat, &crate::tr!("⏳ Claude goes on · {label}", "⏳ Claude ทำต่อ · {label}"), None).await {
                if let Some(t) = tg.bot.lock().unwrap().runs.get_mut(&run_id) {
                    t.progress_id = mid;
                }
            }
        }
        return;
    }
    // A run that is over is never continued: drop its texts.
    if state != "idle" {
        let mut b = tg.bot.lock().unwrap();
        b.runs.remove(&run_id);
        b.allow_all.remove(&run_id);
    }
    if !live {
        return;
    }
    let end = match state.as_str() {
        "error" => crate::tr!("❌ Claude error · {label}", "❌ Claude error · {label}"),
        _ if stopped => crate::tr!("⏹ Stopped · {label}", "⏹ หยุดแล้ว · {label}"),
        _ => crate::tr!("✅ Done · {label}", "✅ เสร็จแล้ว · {label}"),
    };
    // The progress message only keeps what was used: an edit rings no phone, so the answer is a
    // message of its own.
    let used = if tools.is_empty() { format!("💬 {label}") } else { format!("💬 {label}\n{tools}") };
    let _ = tg.edit(chat, progress, &used, None).await;
    if state == "error" {
        let _ = tg.send(chat, &js_take(&redact_secrets(&format!("{end}\n{}", run["error"].as_str().unwrap_or(""))), TG_MAX_TEXT), None).await;
        return;
    }
    let answer = if answer.trim().is_empty() { i18n::t("(no reply text)", "(ไม่มีข้อความตอบกลับ)") } else { answer.trim() };
    // Checked whole, before it is cut into messages: a cut could part a secret from its name.
    let shown = render(answer);
    let clean = shown.clone().safe();
    let hidden = clean.text != shown.text;
    let parts = Rich::plain(format!("{end}\n\n")).join(clean.clone()).split(TG_MAX_TEXT);
    if parts.len() <= 3 {
        for p in parts {
            let _ = tg.send_rich(chat, p, None).await;
        }
    } else {
        let _ = tg.send(chat, &crate::tr!("{end} (long answer, sent as a file)", "{end} (คำตอบยาว ส่งเป็นไฟล์)"), None).await;
        // The Markdown as Claude wrote it, unless something in it had to be hidden.
        let file = if hidden { clean.text } else { redact_secrets(answer) };
        let _ = tg.send_file(chat, "claude-answer.md", file.into_bytes(), None).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_mcp_approval_says_what_it_would_do() {
        let a = |tool: &str| describe(&json!({ "tool": tool, "title": "Claude wants to use it", "input": { "title": "Weekly notes" } }));
        assert!(a("mcp__notion__API-patch-page").contains(r#"{"title":"Weekly notes"}"#));
        assert_eq!(a("WebFetch"), "Claude wants to use it");
    }

    #[test]
    fn flags_dangerous_bash() {
        let bash = |c: &str| is_dangerous(json!({ "command": c }).as_object().unwrap());
        assert!(bash("git push --force origin main"));
        assert!(bash("rm -rf dist"));
        assert!(bash("sudo ls"));
        assert!(bash("git reset --hard HEAD~1"));
        assert!(bash("DROP TABLE users"));
        // Judged on what runs, not on how it is written.
        for c in [
            "git -C ../api push origin main", "git -c a.b=c push", "find . -name '*.log' | xargs rm", "find . -delete",
            "git branch -D old", "git reset -q --hard", "cd x && 'rm' a", "bash -c 'git -C x clean -fd'", "x=rm; $x a",
        ] {
            assert!(bash(c), "{c}");
        }
        for c in ["git -C ../api status", "git branch -d done", "git log --grep push", "find . -name x", "echo hi | xargs ls"] {
            assert!(!bash(c), "{c}");
        }
        assert!(!bash("pnpm test"));
        assert!(!is_dangerous(json!({ "file_path": "rm x" }).as_object().unwrap()));
        assert!(bash(&format!("{}\nsudo reboot", "echo hi\n".repeat(400))));
        assert!(bash(&"echo hi\n".repeat(400)));
    }

    #[test]
    fn js_helpers() {
        assert_eq!(js_num(&json!(168.0)), "168");
        assert_eq!(js_num(&json!(167.5)), "167.5");
        assert_eq!(describe(&json!({ "title": "t", "input": { "command": "ls" } })), "t\nls");
        assert_eq!(describe(&json!({ "title": "t", "input": { "command": "", "file_path": "x" } })), "t");
        assert_eq!(describe(&json!({ "title": "t", "input": { "file_path": "a.ts" } })), "t\na.ts");
    }
}
