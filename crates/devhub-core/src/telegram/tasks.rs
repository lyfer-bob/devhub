//! Tasks and repos on the phone: lists with buttons, so no id, status or name has to be typed.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use regex::Regex;
use serde_json::{json, Value};

use super::api::Keyboard;
use super::bot::{get, internal, js_num, reply, unwrap, Callback};
use super::sessions::short;
use super::text::{redact_secrets, TG_MAX_TEXT};
use super::Outcome;
use crate::api::model::js_take;
use crate::notion::lock;
use crate::notion::types::{passes_filter, prop_text, NotionOption, PropValue, PropertyMeta, Task, TaskFilter, TaskMapping};
use crate::{i18n, Body, Core};

/// Task buttons under a list; the text names every task.
const BUTTONS: usize = 20;
/// Tasks per page of the whole list.
const PAGE: usize = 8;

/// What a button of a task list does.
#[derive(Clone, Debug)]
pub enum TaskStep {
    /// The tasks in progress.
    List,
    /// Every task the Tasks page shows with its filter, a page at a time.
    All(usize),
    /// The statuses this task can get (page id).
    Open(String),
    Set { page: String, option: String },
}

pub(super) struct Board {
    pub(super) mapping: Option<TaskMapping>,
    schema: Vec<PropertyMeta>,
    tasks: Vec<Task>,
    filter: Option<TaskFilter>,
    related: HashMap<String, Task>,
}

pub(super) async fn board(core: &Arc<Core>) -> Result<Board, String> {
    let b = core.notion.typed_board(core).await.map_err(|e| e.1)?;
    Ok(match b {
        Some(b) => Board {
            mapping: Some(b.mapping),
            schema: b.schema,
            tasks: b.tasks,
            filter: b.filter,
            related: b.related.into_iter().map(|t| (t.id.clone(), t)).collect(),
        },
        None => Board { mapping: None, schema: vec![], tasks: vec![], filter: None, related: HashMap::new() },
    })
}

impl Board {
    fn status(&self) -> Option<&PropertyMeta> {
        let id = self.mapping.as_ref()?.tasks.status.as_ref()?;
        self.schema.iter().find(|p| p.id == *id)
    }

    fn option_of<'a>(&self, t: &'a Task) -> Option<&'a NotionOption> {
        match t.props.get(&self.status()?.id)? {
            PropValue::Status { option } | PropValue::Select { option } => option.as_ref(),
            _ => None,
        }
    }

    fn id_of(&self, t: &Task) -> String {
        self.mapping.as_ref().and_then(|m| m.tasks.task_id.as_ref()).map(|k| prop_text(t.props.get(k))).unwrap_or_default()
    }

    /// "DEV-142 Rate limit for login API"
    fn name(&self, t: &Task) -> String {
        format!("{} {}", self.id_of(t), t.title).trim().to_string()
    }

    pub(super) fn line(&self, t: &Task) -> String {
        format!("• {}{}", self.name(t), self.option_of(t).map(|o| format!(" ({})", o.name)).unwrap_or_default())
    }

    /// The tasks in progress that the Tasks page shows with its filter.
    pub(super) fn active(&self) -> Vec<&Task> {
        static GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)in progress").unwrap());
        static NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)progress|doing|review").unwrap());
        let Some(meta) = self.status() else {
            return vec![];
        };
        let ids: HashSet<&str> = match meta.groups.as_ref().and_then(|g| g.iter().find(|g| GROUP.is_match(&g.name))) {
            Some(g) => g.option_ids.iter().map(String::as_str).collect(),
            None => meta.options.iter().flatten().filter(|o| NAME.is_match(&o.name)).map(|o| o.id.as_str()).collect(),
        };
        let active = |t: &&Task| self.option_of(t).is_some_and(|o| ids.contains(o.id.as_str()));
        self.shown().into_iter().filter(active).collect()
    }

    /// What the Tasks page shows with its filter.
    fn shown(&self) -> Vec<&Task> {
        self.tasks.iter().filter(|t| passes_filter(t, self.filter.as_ref(), &self.related)).collect()
    }

    /// "DEV-142", "dev-142" or only "142" when one task has that number.
    fn find(&self, id: &str) -> Option<&Task> {
        let id = id.trim_start_matches('#').to_uppercase();
        if let Some(t) = self.tasks.iter().find(|t| self.id_of(t).to_uppercase() == id) {
            return Some(t);
        }
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut same = self.tasks.iter().filter(|t| self.id_of(t).rsplit('-').next() == Some(id.as_str()));
        same.next().filter(|_| same.next().is_none())
    }
}

/// The status meant by `word`; none when there is no such status or more than one could be meant.
fn status_option<'a>(meta: &'a PropertyMeta, word: &str) -> Option<&'a NotionOption> {
    let w = word.trim().to_lowercase();
    let opts = meta.options.as_deref().unwrap_or_default();
    if let Some(o) = opts.iter().find(|o| o.name.to_lowercase() == w) {
        return Some(o);
    }
    let alias: [(&str, &str); 4] = [
        (r"^(done|finish(ed)?|เสร็จ|completed?)$", r"(?i)done|complete|เสร็จ"),
        (r"^(doing|progress|in ?progress|กำลังทำ)$", r"(?i)progress|doing|กำลัง"),
        (r"^(todo|to ?do|not ?started|backlog)$", r"(?i)not started|to ?do|backlog|ยังไม่"),
        (r"^(review|รีวิว)$", r"(?i)review|รีวิว"),
    ];
    let one = |hits: Vec<&'a NotionOption>| if hits.len() == 1 { Some(hits[0]) } else { None };
    for (k, re) in alias {
        if Regex::new(k).unwrap().is_match(&w) {
            let re = Regex::new(re).unwrap();
            return one(opts.iter().filter(|o| re.is_match(&o.name)).collect());
        }
    }
    one(opts.iter().filter(|o| o.name.to_lowercase().contains(&w)).collect())
}

fn button(core: &Core, text: String, step: TaskStep) -> (String, String) {
    (text, core.telegram.bot.lock().unwrap().callback(Callback::Task(step)))
}

fn list_button(core: &Core) -> (String, String) {
    button(core, i18n::t("🗂 Tasks in progress", "🗂 งานที่กำลังทำ").into(), TaskStep::List)
}

type Screen = (String, Keyboard);

/// A button for each task that is not the lead's.
fn task_buttons(core: &Core, b: &Board, tasks: &[&Task]) -> Keyboard {
    if b.status().is_none() {
        return vec![];
    }
    let locked = lock::names(core);
    let free = tasks.iter().filter(|t| !b.option_of(t).is_some_and(|o| lock::is_locked(&locked, &o.name)));
    free.take(BUTTONS).map(|t| vec![button(core, short(&b.name(t), 50), TaskStep::Open(t.id.clone()))]).collect()
}

fn tap_hint() -> String {
    i18n::t("\nTap a task to change its status.", "\nแตะที่งานเพื่อเปลี่ยนสถานะ").into()
}

fn all(core: &Core, b: &Board, page: usize) -> Screen {
    let tasks = b.shown();
    let pages = tasks.len().div_ceil(PAGE).max(1);
    let page = page.min(pages - 1);
    let here: Vec<&Task> = tasks.iter().skip(page * PAGE).take(PAGE).copied().collect();
    let mut lines = vec![crate::tr!("📋 All tasks: {} · page {}/{pages}", "📋 งานทั้งหมด {} งาน · หน้า {}/{pages}", tasks.len(), page + 1)];
    lines.extend(here.iter().map(|t| b.line(t)));
    let mut kb = task_buttons(core, b, &here);
    if !kb.is_empty() {
        lines.push(tap_hint());
    }
    let mut turn = vec![];
    if page > 0 {
        turn.push(button(core, i18n::t("‹ Previous", "‹ ก่อนหน้า").into(), TaskStep::All(page - 1)));
    }
    if page + 1 < pages {
        turn.push(button(core, i18n::t("Next ›", "ถัดไป ›").into(), TaskStep::All(page + 1)));
    }
    if !turn.is_empty() {
        kb.push(turn);
    }
    kb.push(vec![list_button(core)]);
    (lines.join("\n"), kb)
}

fn list(core: &Core, b: &Board) -> Screen {
    let act = b.active();
    let mut lines = vec![crate::tr!("🗂 Tasks in progress: {}", "🗂 งานที่กำลังทำ {} งาน", act.len())];
    lines.extend(act.iter().map(|t| b.line(t)));
    let mut kb = task_buttons(core, b, &act);
    if !kb.is_empty() {
        lines.push(tap_hint());
    }
    let n = b.shown().len();
    if n > act.len() {
        kb.push(vec![button(core, crate::tr!("📋 All tasks ({n})", "📋 งานทั้งหมด ({n})"), TaskStep::All(0))]);
    }
    (lines.join("\n"), kb)
}

/// The statuses of a task as buttons. The lead's own statuses are not among them.
fn statuses(core: &Core, b: &Board, t: &Task, note: Option<String>) -> Screen {
    let locked = lock::names(core);
    let now = b.option_of(t);
    let head = |s: String| note.iter().cloned().chain([format!("🗂 {}", b.name(t)), s]).collect::<Vec<_>>().join("\n");
    if let Some(o) = now.filter(|o| lock::is_locked(&locked, &o.name)) {
        return (head(format!("🔒 {}", lock::refused(&o.name))), vec![vec![list_button(core)]]);
    }
    let free = b.status().and_then(|m| m.options.as_deref()).unwrap_or_default().iter().filter(|o| !lock::is_locked(&locked, &o.name));
    let all: Vec<_> = free
        .map(|o| {
            let mark = if now.is_some_and(|n| n.id == o.id) { "✅ " } else { "" };
            button(core, format!("{mark}{}", short(&o.name, 30)), TaskStep::Set { page: t.id.clone(), option: o.id.clone() })
        })
        .collect();
    let mut kb: Keyboard = all.chunks(2).map(<[_]>::to_vec).collect();
    kb.push(vec![list_button(core)]);
    let now = now.map_or("—", |o| o.name.as_str());
    (head(crate::tr!("Status: {now}\n\nChange it to:", "สถานะ: {now}\n\nเปลี่ยนเป็น:")), kb)
}

async fn set(core: &Arc<Core>, b: &Board, t: &Task, o: &NotionOption) -> Result<(Screen, Outcome), String> {
    let meta = b.status().ok_or(i18n::t("Status property not found", "ไม่พบ property สถานะ"))?;
    let kind = if meta.kind == "select" { "select" } else { "status" };
    let body = json!({ "propId": meta.id, "value": { "type": kind, "option": o } });
    unwrap(internal(core, "PATCH", &format!("/tasks/pages/{}", t.id), Body::Json(body)).await)?;
    let again = button(core, i18n::t("✏️ Change again", "✏️ เปลี่ยนอีกครั้ง").into(), TaskStep::Open(t.id.clone()));
    let id = b.id_of(t);
    let log = format!("{} → {}", if id.is_empty() { &t.title } else { &id }, o.name);
    Ok(((format!("✅ {} → {}", b.name(t), o.name), vec![vec![again], vec![list_button(core)]]), Outcome::ok(log)))
}

fn not_connected() -> &'static str {
    i18n::t("Notion is not connected / no task database chosen", "ยังไม่ได้เชื่อม Notion / เลือก database ของงาน")
}

/// `/tasks`
pub(super) async fn show(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let b = board(core).await?;
    if b.mapping.is_none() {
        return super::bot::fail(core, chat, not_connected()).await;
    }
    let (text, kb) = list(core, &b);
    reply(core, chat, &text, Some(&kb)).await?;
    Ok(Outcome::ok(crate::tr!("{} tasks", "{} งาน", b.active().len())))
}

/// `/task DEV-142 done`. What is missing or not clear comes back as buttons.
pub(super) async fn command(core: &Arc<Core>, chat: i64, args: &[String]) -> Result<Outcome, String> {
    let Some(id) = args.first() else {
        return show(core, chat).await;
    };
    let b = board(core).await?;
    let Some(m) = &b.mapping else {
        return super::bot::fail(core, chat, not_connected()).await;
    };
    if m.tasks.task_id.is_none() || b.status().is_none() {
        return super::bot::fail(core, chat, i18n::t("Set the status / task ID properties on the Tasks page first", "ยังไม่ได้ตั้งค่า property สถานะ / รหัสงาน ในหน้า Tasks")).await;
    }
    let Some(t) = b.find(id) else {
        let text = crate::tr!("Task {id} not found", "ไม่พบงาน {id}");
        reply(core, chat, &text, Some(&vec![vec![list_button(core)]])).await?;
        return Ok(Outcome::error(text));
    };
    let words = args[1..].join(" ");
    let ((text, kb), o) = match b.status().and_then(|m| status_option(m, &words)).filter(|_| !words.is_empty()) {
        Some(o) => set(core, &b, t, o).await?,
        None => {
            let note = (!words.is_empty()).then(|| crate::tr!("Which status is \"{words}\"?", "\"{words}\" คือสถานะไหน?"));
            (statuses(core, &b, t, note), Outcome::ok(i18n::t("choosing a status", "กำลังเลือกสถานะ")))
        }
    };
    reply(core, chat, &text, Some(&kb)).await?;
    Ok(o)
}

/// A tap in a task list: the same message shows what comes next.
pub(super) async fn tap(core: &Arc<Core>, chat: i64, mid: i64, step: TaskStep) -> Result<Outcome, String> {
    let b = board(core).await?;
    if b.mapping.is_none() {
        return Err(not_connected().into());
    }
    let find = |page: &str| b.tasks.iter().find(|t| t.id == page).ok_or(i18n::t("This task is gone", "ไม่พบงานนี้แล้ว"));
    let ((text, kb), o) = match step {
        TaskStep::List => (list(core, &b), Outcome::ok(i18n::t("task list", "รายการงาน"))),
        TaskStep::All(page) => (all(core, &b, page), Outcome::ok(i18n::t("task list", "รายการงาน"))),
        TaskStep::Open(page) => (statuses(core, &b, find(&page)?, None), Outcome::ok(i18n::t("choosing a status", "กำลังเลือกสถานะ"))),
        TaskStep::Set { page, option } => {
            let o = b.status().and_then(|m| m.options.as_ref()?.iter().find(|o| o.id == option)).ok_or(i18n::t("This status is gone", "ไม่มีสถานะนี้แล้ว"))?;
            set(core, &b, find(&page)?, o).await?
        }
    };
    core.telegram.edit(chat, mid, &js_take(&redact_secrets(&text), TG_MAX_TEXT), Some(&kb)).await?;
    Ok(o)
}

// --- repos -------------------------------------------------------------------------------------

async fn repos(core: &Arc<Core>) -> Result<Vec<Value>, String> {
    Ok(get(core, "/repos").await?.as_array().cloned().unwrap_or_default())
}

fn repo_name(r: &Value) -> &str {
    r["name"].as_str().unwrap_or("")
}

fn repo_buttons(core: &Core, list: &[&Value]) -> Keyboard {
    let mut b = core.telegram.bot.lock().unwrap();
    list.iter().map(|r| vec![(format!("📦 {}", short(repo_name(r), 40)), b.callback(Callback::Repo(r["id"].as_i64())))]).collect()
}

fn which_repo() -> &'static str {
    i18n::t("📦 Which repo?", "📦 ดู repo ไหน?")
}

/// `/git`, `/git api`: one repo at once, several as buttons.
pub(super) async fn git(core: &Arc<Core>, chat: i64, name: &str) -> Result<Outcome, String> {
    let all = repos(core).await?;
    if all.is_empty() {
        return super::bot::fail(core, chat, i18n::t("No repos yet: add one on the Git Viewer page", "ยังไม่ได้เพิ่ม repo ในหน้า Git Viewer")).await;
    }
    let q = name.trim().to_lowercase();
    let same: Vec<&Value> = all.iter().filter(|r| repo_name(r).to_lowercase() == q).collect();
    let hits: Vec<&Value> = if same.is_empty() { all.iter().filter(|r| repo_name(r).to_lowercase().contains(&q)).collect() } else { same };
    if let [one] = hits[..] {
        reply(core, chat, &repo_text(core, one).await?, None).await?;
        return Ok(Outcome::ok(repo_name(one)));
    }
    let missing = hits.is_empty();
    let head = if missing { crate::tr!("Repo \"{name}\" not found\n", "ไม่พบ repo \"{name}\"\n") } else { String::new() };
    let kb = repo_buttons(core, &if missing { all.iter().collect() } else { hits });
    reply(core, chat, &format!("{head}{}", which_repo()), Some(&kb)).await?;
    Ok(Outcome { result: if missing { "error" } else { "ok" }, detail: i18n::t("list of repos", "รายการ repo").into() })
}

pub(super) async fn repo_tap(core: &Arc<Core>, chat: i64, mid: i64, id: Option<i64>) -> Result<Outcome, String> {
    let all = repos(core).await?;
    let Some(id) = id else {
        let kb = repo_buttons(core, &all.iter().collect::<Vec<_>>());
        core.telegram.edit(chat, mid, which_repo(), Some(&kb)).await?;
        return Ok(Outcome::ok(i18n::t("list of repos", "รายการ repo")));
    };
    let r = all.iter().find(|r| r["id"].as_i64() == Some(id)).ok_or(i18n::t("This repo is no longer in DevHub", "repo นี้ไม่อยู่ใน DevHub แล้ว"))?;
    let text = js_take(&redact_secrets(&repo_text(core, r).await?), TG_MAX_TEXT);
    let back = core.telegram.bot.lock().unwrap().callback(Callback::Repo(None));
    core.telegram.edit(chat, mid, &text, Some(&vec![vec![(i18n::t("‹ Repos", "‹ repo ทั้งหมด").into(), back)]])).await?;
    Ok(Outcome::ok(repo_name(r)))
}

async fn repo_text(core: &Arc<Core>, repo: &Value) -> Result<String, String> {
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
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_that_is_not_clear_is_never_guessed() {
        let options = ["Not started", "In progress", "Wait test dev", "Wait test sandbox", "Done"].map(|n| json!({ "id": n, "name": n, "color": "gray" }));
        let meta: PropertyMeta = serde_json::from_value(json!({ "id": "s", "name": "Status", "type": "status", "options": options })).unwrap();
        let of = |w: &str| status_option(&meta, w).map(|o| o.name.clone());
        assert_eq!(of("done").as_deref(), Some("Done"));
        assert_eq!(of("เสร็จ").as_deref(), Some("Done"));
        assert_eq!(of("doing").as_deref(), Some("In progress"));
        assert_eq!(of("sandbox").as_deref(), Some("Wait test sandbox"));
        assert_eq!(of("wait test"), None);
        assert_eq!(of("shipped"), None);
    }
}
