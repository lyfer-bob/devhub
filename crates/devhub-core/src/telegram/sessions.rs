//! Which Claude session the phone talks to. The user picks it once with buttons; from then on
//! every plain message goes there, also after a restart. No ids to type.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::api::Keyboard;
use super::bot::{self, Callback};
use super::rich::{render, Rich};
use super::text::{redact_secrets, relative_time, TG_MAX_TEXT};
use super::Outcome;
use crate::api::model::{js_len, js_take};
use crate::claude::{Claude, Project};
use crate::{i18n, Core};

/// Buttons per page.
const PAGE: usize = 6;
/// A message typed before a session was picked waits this long for the pick.
const WAITING_TTL: Duration = Duration::from_secs(10 * 60);

/// The session plain messages go to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chosen {
    pub project_id: i64,
    /// `None`: the next message starts a new session.
    pub session_id: Option<String>,
    pub title: String,
}

/// What a button of the session menu does.
#[derive(Clone, Debug)]
pub enum Go {
    Recent,
    /// The project list; `new`: a tap starts a new session in that project.
    Projects { new: bool },
    Project { id: i64, page: usize },
    Pick(Chosen),
}

struct Row {
    chosen: Chosen,
    project: String,
    at: f64,
}

/// One line without secrets, short enough for a button.
fn short(s: &str, n: usize) -> String {
    let s = redact_secrets(&s.split_whitespace().collect::<Vec<_>>().join(" "));
    if js_len(&s) > n { format!("{}…", js_take(&s, n - 1).trim_end()) } else { s }
}

/// "project · session title", as every message about a session starts.
pub fn label(project: &str, title: &str) -> String {
    if title.is_empty() { project.to_string() } else { format!("{project} · {}", short(title, 50)) }
}

async fn rows(core: &Arc<Core>, projects: &[Project]) -> Vec<Row> {
    let mut out = vec![];
    for p in projects {
        for s in core.claude.sessions(core, p.id).await.unwrap_or_default() {
            let Some(id) = s["id"].as_str().filter(|s| !s.is_empty()) else { continue };
            out.push(Row {
                chosen: Chosen { project_id: p.id, session_id: Some(id.into()), title: redact_secrets(s["title"].as_str().unwrap_or("")) },
                project: p.name.clone(),
                at: s["lastModified"].as_f64().unwrap_or(0.0),
            });
        }
    }
    out.sort_by(|a, b| b.at.total_cmp(&a.at));
    out
}

/// "❓" waits for the user, "⏳" at work, else nothing.
fn mark(runs: &[Value], session: Option<&str>) -> &'static str {
    let run = runs.iter().rev().find(|r| session.is_some() && r["sessionId"].as_str() == session);
    match run {
        Some(r) if r["approvals"].as_array().is_some_and(|a| !a.is_empty()) => "❓ ",
        Some(r) if r["state"] == "running" || r["state"] == "starting" => "⏳ ",
        _ => "",
    }
}

type Screen = (String, Keyboard);

fn go(core: &Core, text: impl Into<String>, to: Go) -> (String, String) {
    (text.into(), core.telegram.bot.lock().unwrap().callback(Callback::Go(to)))
}

/// The numbered sessions: whole titles in the text, a short button for each.
fn list(core: &Core, rows: &[Row], from: usize, with_project: bool, lines: &mut Vec<String>, kb: &mut Keyboard) {
    let now = jiff::Timestamp::now().as_second();
    let runs = core.claude.list_runs();
    for (i, r) in rows.iter().enumerate().skip(from).take(PAGE) {
        let n = i + 1;
        let m = mark(&runs, r.chosen.session_id.as_deref());
        let ago = relative_time((r.at / 1000.0).floor() as i64, now);
        let place = if with_project { format!("{} · ", r.project) } else { String::new() };
        lines.push(format!("{n}. {m}{}\n     {place}{ago}", short(&r.chosen.title, 90)));
        kb.push(vec![go(core, format!("{n} · {m}{}", short(&r.chosen.title, 40)), Go::Pick(r.chosen.clone()))]);
    }
}

async fn screen(core: &Arc<Core>, chat: i64, to: &Go) -> Result<Screen, String> {
    let projects = Claude::projects(core).map_err(|e| e.1)?;
    if projects.is_empty() {
        return Err(i18n::t("No projects yet: add one on the Claude page of DevHub", "ยังไม่มีโปรเจกต์: เพิ่มในหน้า Claude ของ DevHub").into());
    }
    let one = (projects.len() == 1).then(|| projects[0].id);
    let fresh = |id: i64| Go::Pick(Chosen { project_id: id, session_id: None, title: String::new() });
    let mut lines = vec![];
    let mut kb: Keyboard = vec![];
    match to {
        Go::Projects { new } => {
            lines.push(if *new { i18n::t("➕ New session: in which project?", "➕ session ใหม่: ในโปรเจกต์ไหน?") } else { i18n::t("📁 Projects", "📁 โปรเจกต์") }.to_string());
            for p in &projects {
                let next = if *new { fresh(p.id) } else { Go::Project { id: p.id, page: 0 } };
                kb.push(vec![go(core, short(&p.name, 40), next)]);
            }
            kb.push(vec![go(core, i18n::t("‹ Back", "‹ กลับ"), Go::Recent)]);
        }
        Go::Project { id, page } => {
            let p: Vec<Project> = projects.iter().filter(|p| p.id == *id).cloned().collect();
            let name = p.first().map(|p| p.name.clone()).ok_or(i18n::t("Project not found", "ไม่พบโปรเจกต์"))?;
            let all = rows(core, &p).await;
            lines.push(format!("📁 {name}"));
            if all.is_empty() {
                lines.push(i18n::t("No sessions yet", "ยังไม่มี session").into());
            }
            list(core, &all, page * PAGE, false, &mut lines, &mut kb);
            let mut turn = vec![];
            if *page > 0 {
                turn.push(go(core, i18n::t("‹ Newer", "‹ ใหม่กว่า"), Go::Project { id: *id, page: page - 1 }));
            }
            if all.len() > (page + 1) * PAGE {
                turn.push(go(core, i18n::t("Older ›", "เก่ากว่า ›"), Go::Project { id: *id, page: page + 1 }));
            }
            if !turn.is_empty() {
                kb.push(turn);
            }
            kb.push(vec![go(core, i18n::t("➕ New session", "➕ session ใหม่"), fresh(*id)), go(core, i18n::t("‹ Back", "‹ กลับ"), Go::Recent)]);
        }
        Go::Recent | Go::Pick(_) => {
            if waiting(core, chat, false).is_some() {
                lines.push(i18n::t("Where should this message go?", "ส่งข้อความนี้ไปที่ session ไหน?").into());
            } else {
                lines.push(i18n::t("💬 Choose a Claude session", "💬 เลือก Claude session").into());
            }
            if let Some(c) = core.telegram.st(core).chosen {
                if let Some(p) = projects.iter().find(|p| p.id == c.project_id) {
                    let title = if c.session_id.is_none() { i18n::t("new session", "session ใหม่") } else { &c.title };
                    lines.push(crate::tr!("Now: {}", "ตอนนี้: {}", label(&p.name, title)));
                }
            }
            lines.push(String::new());
            let all = rows(core, &projects).await;
            list(core, &all, 0, one.is_none(), &mut lines, &mut kb);
            let new = one.map(fresh).unwrap_or(Go::Projects { new: true });
            let more = one.map(|id| Go::Project { id, page: 0 }).unwrap_or(Go::Projects { new: false });
            kb.push(vec![go(core, i18n::t("➕ New session", "➕ session ใหม่"), new), go(core, i18n::t("📁 All sessions", "📁 ดูทั้งหมด"), more)]);
        }
    }
    Ok((js_take(&lines.join("\n"), TG_MAX_TEXT), kb))
}

/// Sends a screen of the menu as a new message.
pub async fn show(core: &Arc<Core>, chat: i64, to: Go) -> Result<Outcome, String> {
    let (text, kb) = screen(core, chat, &to).await?;
    core.telegram.send(chat, &text, Some(&kb)).await?;
    Ok(Outcome::ok(i18n::t("session menu", "เมนู session")))
}

/// `/new`: straight to a new session when there is only one project.
pub async fn new(core: &Arc<Core>, chat: i64) -> Result<Outcome, String> {
    let projects = Claude::projects(core).map_err(|e| e.1)?;
    if projects.len() != 1 {
        return show(core, chat, Go::Projects { new: true }).await;
    }
    pick(core, chat, None, Chosen { project_id: projects[0].id, session_id: None, title: String::new() }).await
}

/// A message typed while nothing is chosen: ask where it goes; the pick sends it.
pub async fn ask_where(core: &Arc<Core>, chat: i64, text: &str) -> Result<Outcome, String> {
    // Another one before the pick goes along: Telegram itself cuts a long message in two.
    let all = waiting(core, chat, true).map_or(text.to_string(), |first| format!("{first}\n{text}"));
    core.telegram.bot.lock().unwrap().waiting.insert(chat, (all, Instant::now()));
    show(core, chat, Go::Recent).await?;
    Ok(Outcome { result: "pending", detail: i18n::t("waiting for a session to be chosen", "รอเลือก session").into() })
}

fn waiting(core: &Core, chat: i64, take: bool) -> Option<String> {
    let mut b = core.telegram.bot.lock().unwrap();
    if b.waiting.get(&chat).is_some_and(|(_, at)| at.elapsed() > WAITING_TTL) {
        b.waiting.remove(&chat);
    }
    if take { b.waiting.remove(&chat).map(|(t, _)| t) } else { b.waiting.get(&chat).map(|(t, _)| t.clone()) }
}

/// The run of the chosen session that is still open in DevHub, started there or here.
pub fn live_run(core: &Core, chat: i64, c: &Chosen) -> Option<Value> {
    let last = core.telegram.bot.lock().unwrap().run.get(&chat).cloned();
    core.claude.list_runs().into_iter().rev().find(|r| {
        let same = match &c.session_id {
            Some(s) => r["sessionId"].as_str() == Some(s),
            None => last.is_some() && r["id"].as_str() == last.as_deref(),
        };
        same && r["state"] != "ended" && r["state"] != "error"
    })
}

/// What Claude said last, so the user knows where the session stands.
async fn last_reply(core: &Arc<Core>, c: &Chosen) -> Option<Rich> {
    let sid = c.session_id.as_deref()?;
    let h = core.claude.history(core, c.project_id, sid).await.ok()?;
    let t = h["items"].as_array()?.iter().rev().find(|i| i["kind"] == "assistant" && i["text"].as_str().is_some_and(|t| !t.trim().is_empty()))?;
    let t = render(t["text"].as_str()?.trim()).safe();
    Some(if t.units() > 700 { t.slice(0, 700).join(Rich::plain("…")) } else { t })
}

/// Makes `c` the session plain messages go to. `mid`: the menu message to turn into the note.
pub async fn pick(core: &Arc<Core>, chat: i64, mid: Option<i64>, c: Chosen) -> Result<Outcome, String> {
    let project = Claude::project(core, c.project_id).map_err(|e| e.1)?.name;
    {
        let mut b = core.telegram.bot.lock().unwrap();
        b.run.remove(&chat);
        b.typing.remove(&chat);
    }
    core.telegram.update(core, |s| s.chosen = Some(c.clone()));
    let send = waiting(core, chat, true);
    let title = if c.session_id.is_none() { i18n::t("new session", "session ใหม่").to_string() } else { c.title.clone() };
    let name = label(&project, &title);
    let mut text = Rich::plain(format!("💬 {name}"));
    if let Some(r) = last_reply(core, &c).await {
        text = text.join(Rich::plain(format!("\n\n{}\n", i18n::t("Claude's last reply:", "คำตอบล่าสุดของ Claude:")))).join(r);
    }
    if send.is_none() {
        text = text.join(Rich::plain(i18n::t("\n\nJust type: your messages now go to this session.", "\n\nพิมพ์ได้เลย ข้อความของคุณจะไปที่ session นี้")));
    }
    let kb: Keyboard = vec![vec![go(core, i18n::t("🔁 Another session", "🔁 เปลี่ยน session"), Go::Recent), {
        let data = core.telegram.bot.lock().unwrap().callback(Callback::Mode(None));
        (format!("⚙️ {}", bot::mode_name(bot::current_mode(core))), data)
    }]];
    // The session is chosen whether or not this note gets through: the waiting message goes on.
    let edited = match mid {
        Some(m) => core.telegram.edit_rich(chat, m, text.clone(), Some(&kb)).await.is_ok(),
        None => false,
    };
    if !edited {
        let _ = core.telegram.send_rich(chat, text, Some(&kb)).await;
    }
    if let Some(r) = live_run(core, chat, &c) {
        // Already at work in the app: follow it here too, with whatever it waits for.
        if r["state"] != "idle" {
            let _ = bot::follow(core, chat, r["id"].as_str().unwrap_or(""), &name, None).await;
        }
    }
    if let Some(p) = send {
        return bot::prompt(core, chat, &p).await;
    }
    Ok(Outcome::ok(crate::tr!("chose {name}", "เลือก {name}")))
}

/// A tap in the menu.
pub async fn tap(core: &Arc<Core>, chat: i64, mid: i64, to: Go) -> Result<Outcome, String> {
    if let Go::Pick(c) = to {
        return pick(core, chat, Some(mid), c).await;
    }
    let (text, kb) = screen(core, chat, &to).await?;
    core.telegram.edit(chat, mid, &text, Some(&kb)).await?;
    Ok(Outcome::ok(i18n::t("session menu", "เมนู session")))
}
