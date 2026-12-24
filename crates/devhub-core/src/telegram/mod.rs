//! Telegram bot. Long polling (no public URL), pairing with a
//! 6-digit code shown only in the app, replies only to the paired user in a private chat, every
//! command logged (masked user id, redacted text), kill switch, secrets redacted from everything
//! sent (security rule 6). Same routes and JSON as the old Node `/telegram` module.

pub mod api;
pub mod bot;
pub mod daily;
pub mod summary;
pub mod text;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::api::model::js_take;
use crate::dates::{iso_ms, now_ms};
use crate::i18n;
use crate::secrets::names;
use crate::{Body, Core, Response};
use api::{Client, Keyboard, TgError};
use text::{mask_id, redact_secrets};

const STATE_KEY: &str = "telegram.state";
const PAIR_TTL_MS: i64 = 10 * 60_000;
const PAIR_MAX_TRIES: u32 = 5;
const LOG_KEEP: i64 = 500;

#[derive(Clone, Debug)]
pub struct TelegramOpts {
    /// Bot API base (tests: the fake-services server).
    pub base: String,
    /// Long-poll seconds (Telegram max 50). The fake answers on its own after a short wait.
    pub poll_timeout: u64,
    /// How often the clock is looked at for the sprint summary.
    pub tick: Duration,
}

impl Default for TelegramOpts {
    fn default() -> Self {
        Self { base: "https://api.telegram.org".into(), poll_timeout: 50, tick: Duration::from_secs(15) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Persisted {
    pub enabled: bool,
    pub bot: Option<String>,
    pub paired_user_id: Option<i64>,
    pub paired_chat_id: Option<i64>,
    pub paired_name: Option<String>,
    pub offset: i64,
}

impl Default for Persisted {
    fn default() -> Self {
        Self { enabled: true, bot: None, paired_user_id: None, paired_chat_id: None, paired_name: None, offset: 0 }
    }
}

struct Pairing {
    code: String,
    expires_ms: i64,
    tries: u32,
}

struct Status {
    polling: &'static str,
    error: Option<String>,
}

struct Running {
    cancel: CancellationToken,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

pub struct Telegram {
    opts: TelegramOpts,
    st: Mutex<Option<Persisted>>,
    pairing: Mutex<Option<Pairing>>,
    status: Mutex<Status>,
    running: tokio::sync::Mutex<Option<Running>>,
    client: Mutex<Option<Client>>,
    pub(crate) bot: Mutex<bot::BotState>,
    clock: summary::State,
    daily_ready: Mutex<Option<daily::Ready>>,
}

/// Outcome of one command, for the audit log.
pub struct Outcome {
    pub result: &'static str,
    pub detail: String,
}

impl Outcome {
    pub fn ok(d: impl Into<String>) -> Self {
        Self { result: "ok", detail: d.into() }
    }
    pub fn error(d: impl Into<String>) -> Self {
        Self { result: "error", detail: d.into() }
    }
}

impl Telegram {
    pub fn new(opts: TelegramOpts) -> Self {
        Self {
            opts,
            st: Mutex::new(None),
            pairing: Mutex::new(None),
            status: Mutex::new(Status { polling: "off", error: None }),
            running: tokio::sync::Mutex::new(None),
            client: Mutex::new(None),
            bot: Mutex::new(bot::BotState::default()),
            clock: summary::State::default(),
            daily_ready: Mutex::new(None),
        }
    }

    // --- persisted state -----------------------------------------------------------------

    pub(crate) fn st(&self, core: &Core) -> Persisted {
        let mut g = self.st.lock().unwrap();
        if g.is_none() {
            let v = core.db.setting(STATE_KEY).ok().flatten().unwrap_or(Value::Null);
            *g = Some(serde_json::from_value(v).unwrap_or_default());
        }
        g.clone().unwrap()
    }

    fn update(&self, core: &Core, f: impl FnOnce(&mut Persisted)) {
        let mut s = self.st(core);
        f(&mut s);
        let _ = core.db.put_setting(STATE_KEY, &serde_json::to_value(&s).unwrap_or_default());
        *self.st.lock().unwrap() = Some(s);
    }

    fn changed(core: &Core) {
        core.events.emit(json!({ "type": "telegram.changed" }));
    }

    fn has_token(core: &Core) -> bool {
        matches!(core.secrets.get(names::TELEGRAM_TOKEN), Ok(Some(_)))
    }

    pub fn state(&self, core: &Core) -> Value {
        let st = self.st(core);
        let has = Self::has_token(core);
        let pairing = {
            let mut p = self.pairing.lock().unwrap();
            if p.as_ref().is_some_and(|p| p.expires_ms < now_ms()) {
                *p = None;
            }
            match (&*p, st.paired_user_id) {
                (Some(p), None) => json!({ "code": p.code, "expiresAt": iso_ms(p.expires_ms) }),
                _ => Value::Null,
            }
        };
        let (polling, error) = {
            let s = self.status.lock().unwrap();
            (s.polling, s.error.clone())
        };
        json!({
            "hasToken": has,
            "enabled": st.enabled,
            "bot": if has { json!(st.bot) } else { Value::Null },
            "paired": match (has, st.paired_user_id) {
                (true, Some(id)) => json!({ "name": st.paired_name.unwrap_or_default(), "user": mask_id(&id.to_string()) }),
                _ => Value::Null,
            },
            "pairing": pairing,
            "polling": if has { polling } else { "off" },
            "error": if has { json!(error) } else { Value::Null },
            "log": Self::log(core, 50),
        })
    }

    pub fn log(core: &Core, limit: i64) -> Vec<Value> {
        let c = core.db.conn();
        let Ok(mut st) = c.prepare("SELECT id, at, user_id, command, result, detail FROM telegram_log ORDER BY id DESC LIMIT ?1") else {
            return vec![];
        };
        st.query_map([limit], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "at": r.get::<_, String>(1)?,
                "user": mask_id(&r.get::<_, String>(2)?),
                "command": r.get::<_, String>(3)?,
                "result": r.get::<_, String>(4)?,
                "detail": r.get::<_, String>(5)?,
            }))
        })
        .and_then(|rows| rows.collect())
        .unwrap_or_default()
    }

    /// Every bot command is logged (security rule 6): masked id on read, redacted text.
    pub(crate) fn add_log(core: &Core, user_id: i64, command: &str, o: &Outcome) {
        {
            let c = core.db.conn();
            let r = c.execute(
                "INSERT INTO telegram_log (at, user_id, command, result, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
                (
                    crate::now_iso_ms(),
                    user_id.to_string(),
                    js_take(&redact_secrets(command), 300),
                    o.result,
                    js_take(&redact_secrets(&o.detail), 300),
                ),
            );
            if r.is_ok() {
                let id = c.last_insert_rowid();
                if id > LOG_KEEP {
                    let _ = c.execute("DELETE FROM telegram_log WHERE id < ?1", [id - LOG_KEEP]);
                }
            }
        }
        Self::changed(core);
    }

    fn set_status(core: &Core, t: &Telegram, polling: &'static str, error: Option<String>) {
        *t.status.lock().unwrap() = Status { polling, error };
        Self::changed(core);
    }

    pub(crate) fn client(&self) -> Option<Client> {
        self.client.lock().unwrap().clone()
    }

    // --- lifecycle -----------------------------------------------------------------------

    /// The Test button: asks Telegram who the bot is.
    pub(crate) async fn check(&self, core: &Core) -> Result<String, String> {
        let Some(token) = core.secrets.get(names::TELEGRAM_TOKEN).ok().flatten() else {
            return Err(i18n::t("No bot token saved yet", "ยังไม่ได้บันทึก bot token").into());
        };
        let me = Client::new(&self.opts.base, &token).get_me().await.map_err(|e| fatal_message(&e))?;
        Ok(format!("@{}", me["username"].as_str().unwrap_or("bot")))
    }

    /// Starts polling when a token is saved and the kill switch is on. Safe to call repeatedly.
    pub async fn start(&self, core: &Arc<Core>) {
        self.stop(core).await;
        let st = self.st(core);
        let token = core.secrets.get(names::TELEGRAM_TOKEN).ok().flatten();
        let Some(token) = token.filter(|_| st.enabled) else {
            Self::set_status(core, self, "off", None);
            return;
        };
        let client = Client::new(&self.opts.base, &token);
        *self.client.lock().unwrap() = Some(client.clone());
        *self.bot.lock().unwrap() = bot::BotState::default();
        let cancel = CancellationToken::new();
        Self::set_status(core, self, "starting", None);
        let poll = tokio::spawn(run(core.clone(), client, cancel.clone(), self.opts.poll_timeout));
        let sum = tokio::spawn(summary::run(core.clone(), cancel.clone()));
        let follow = tokio::spawn(bot::follow_events(core.clone(), cancel.clone()));
        *self.running.lock().await = Some(Running { cancel, tasks: vec![poll, follow, sum] });
    }

    pub async fn stop(&self, core: &Core) {
        let r = self.running.lock().await.take();
        if let Some(r) = r {
            r.cancel.cancel();
            for t in r.tasks {
                let _ = tokio::time::timeout(Duration::from_secs(5), t).await;
            }
        }
        *self.client.lock().unwrap() = None;
        *self.bot.lock().unwrap() = bot::BotState::default();
        let (was_on, error) = {
            let s = self.status.lock().unwrap();
            (s.polling != "off", s.error.clone())
        };
        if was_on {
            Self::set_status(core, self, "off", error);
        }
    }

    /// Kill switch.
    pub async fn set_enabled(&self, core: &Arc<Core>, enabled: bool) -> Value {
        self.update(core, |s| s.enabled = enabled);
        if enabled {
            self.start(core).await;
        } else {
            self.stop(core).await;
            *self.pairing.lock().unwrap() = None;
        }
        Self::changed(core);
        self.state(core)
    }

    /// After a new token is saved: forget the old bot and pairing, then start pairing.
    pub async fn token_saved(&self, core: &Arc<Core>) {
        let enabled = self.st(core).enabled;
        self.update(core, |s| *s = Persisted { enabled, ..Default::default() });
        *self.pairing.lock().unwrap() = None;
        self.start(core).await;
        if enabled {
            self.new_pairing_code(core);
        }
        Self::changed(core);
    }

    pub async fn disconnected(&self, core: &Core) {
        self.stop(core).await;
        let enabled = self.st(core).enabled;
        *self.pairing.lock().unwrap() = None;
        self.update(core, |s| *s = Persisted { enabled, ..Default::default() });
        self.status.lock().unwrap().error = None;
        Self::changed(core);
    }

    pub fn unpair(&self, core: &Core) -> Value {
        self.update(core, |s| {
            s.paired_user_id = None;
            s.paired_chat_id = None;
            s.paired_name = None;
        });
        if Self::has_token(core) {
            let _ = crate::connections::upsert(
                core,
                "telegram",
                crate::connections::Patch { state: Some("pending"), verified: Some(false), ..Default::default() },
            );
            core.events.emit(json!({ "type": "connections.changed" }));
            self.new_pairing_code(core);
        }
        Self::changed(core);
        self.state(core)
    }

    /// 6 random digits, valid 10 minutes, shown only in the app.
    pub fn new_pairing_code(&self, core: &Core) {
        let code = format!("{:06}", rand::rngs::OsRng.gen_range(0..1_000_000));
        *self.pairing.lock().unwrap() = Some(Pairing { code, expires_ms: now_ms() + PAIR_TTL_MS, tries: 0 });
        Self::changed(core);
    }

    fn is_owner(&self, core: &Core, id: i64) -> bool {
        self.st(core).paired_user_id == Some(id)
    }

    // --- updates -------------------------------------------------------------------------

    async fn handle(&self, core: &Arc<Core>, u: &Value) {
        if let Some(q) = u.get("callback_query") {
            let from = q.pointer("/from/id").and_then(Value::as_i64).unwrap_or(0);
            let qid = q["id"].as_str().unwrap_or("").to_string();
            let client = self.client();
            if !self.is_owner(core, from) {
                Self::add_log(core, from, i18n::t("(button)", "(ปุ่ม)"), &Outcome { result: "ignored", detail: i18n::t("not the paired user", "ไม่ใช่ผู้ใช้ที่จับคู่ไว้").into() });
                if let Some(c) = client {
                    let _ = c.answer_callback(&qid, None).await;
                }
                return;
            }
            let chat = q.pointer("/message/chat/id").and_then(Value::as_i64).or(self.st(core).paired_chat_id).unwrap_or(from);
            let mid = q.pointer("/message/message_id").and_then(Value::as_i64).unwrap_or(0);
            let (toast, outcome) = bot::handle_callback(core, chat, mid, q["data"].as_str().unwrap_or("")).await;
            if let Some(c) = client {
                let _ = c.answer_callback(&qid, Some(&toast)).await;
            }
            Self::add_log(core, from, i18n::t("(button)", "(ปุ่ม)"), &outcome);
            return;
        }
        let Some(m) = u.get("message") else {
            return;
        };
        let Some(from) = m.get("from").filter(|f| f["is_bot"] != json!(true)) else {
            return;
        };
        let from_id = from["id"].as_i64().unwrap_or(0);
        // JS `(m.text ?? m.caption ?? '')`.
        let text = m.get("text").and_then(Value::as_str).or(m.get("caption").and_then(Value::as_str)).unwrap_or("").trim().to_string();
        if self.st(core).paired_user_id.is_none() {
            return self.try_pair(core, m, from, &text).await;
        }
        let shown = if text.is_empty() { i18n::t("(file)", "(ไฟล์)").to_string() } else { text.clone() };
        if !self.is_owner(core, from_id) {
            // Strangers get no answer at all (the bot does not reveal it is alive).
            Self::add_log(core, from_id, &shown, &Outcome { result: "ignored", detail: i18n::t("not the paired user", "ไม่ใช่ผู้ใช้ที่จับคู่ไว้").into() });
            return;
        }
        if m.pointer("/chat/type").and_then(Value::as_str) != Some("private") {
            Self::add_log(core, from_id, &text, &Outcome { result: "denied", detail: i18n::t("private chats only", "ใช้ได้เฉพาะแชตส่วนตัว").into() });
            return;
        }
        let chat = m.pointer("/chat/id").and_then(Value::as_i64).unwrap_or(from_id);
        let sent = m["date"].as_i64().filter(|d| *d > 0);
        let msg = bot::Incoming { chat_id: chat, text: text.clone(), sent };
        let outcome = match bot::handle(core, &msg).await {
            Ok(o) => o,
            Err(e) => {
                let t = redact_secrets(&e);
                let _ = bot::reply(core, chat, &format!("❌ {t}"), None).await;
                Outcome::error(t)
            }
        };
        Self::add_log(core, from_id, &shown, &outcome);
    }

    async fn try_pair(&self, core: &Arc<Core>, m: &Value, from: &Value, text: &str) {
        static CODE: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"^(?:/start\s+)?(\d{3}\s?\d{3})$").unwrap());
        let from_id = from["id"].as_i64().unwrap_or(0);
        let code = CODE.captures(text).map(|c| c[1].split_whitespace().collect::<String>());
        let private = m.pointer("/chat/type").and_then(Value::as_str) == Some("private");
        let verdict = {
            let mut p = self.pairing.lock().unwrap();
            match (&code, p.as_mut()) {
                (Some(code), Some(pp)) if pp.expires_ms >= now_ms() && private => {
                    if *code == pp.code {
                        *p = None;
                        Ok(())
                    } else {
                        pp.tries += 1;
                        let gone = pp.tries >= PAIR_MAX_TRIES;
                        if gone {
                            *p = None;
                        }
                        Err(Some(if gone {
                            i18n::t("Wrong code 5 times, this code is cancelled", "ใส่รหัสผิดเกิน 5 ครั้ง ยกเลิกรหัสนี้แล้ว")
                        } else {
                            i18n::t("Wrong code", "รหัสไม่ถูกต้อง")
                        }))
                    }
                }
                _ => Err(None),
            }
        };
        match verdict {
            Err(None) => {
                let shown = js_take(text, 40);
                let shown = if shown.is_empty() { i18n::t("(file)", "(ไฟล์)").to_string() } else { shown };
                Self::add_log(core, from_id, &shown, &Outcome { result: "ignored", detail: i18n::t("not paired yet", "ยังไม่ได้จับคู่").into() });
            }
            Err(Some(why)) => Self::add_log(core, from_id, i18n::t("(pairing code)", "(รหัสจับคู่)"), &Outcome { result: "denied", detail: why.into() }),
            Ok(()) => {
                let first = from["first_name"].as_str().unwrap_or("");
                let last = from["last_name"].as_str().unwrap_or("");
                let mut name = [first, last].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
                if name.is_empty() {
                    name = from["username"].as_str().unwrap_or("user").to_string();
                }
                let chat = m.pointer("/chat/id").and_then(Value::as_i64).unwrap_or(from_id);
                let n = name.clone();
                self.update(core, |s| {
                    s.paired_user_id = Some(from_id);
                    s.paired_chat_id = Some(chat);
                    s.paired_name = Some(n);
                });
                let bot_name = self.st(core).bot.unwrap_or_else(|| "bot".into());
                crate::connections::mark_verified(core, "telegram", &format!("{bot_name} · {name} ({})", mask_id(&from_id.to_string())));
                Self::add_log(core, from_id, i18n::t("(pairing code)", "(รหัสจับคู่)"), &Outcome::ok(crate::tr!("paired with {name}", "จับคู่กับ {name}")));
                let _ = bot::reply(core, chat, &crate::tr!("✅ Paired with DevHub. Hi {name}\nType /help to see the commands", "✅ จับคู่กับ DevHub แล้ว สวัสดี {name}\nพิมพ์ /help เพื่อดูคำสั่ง"), None).await;
            }
        }
    }

    // --- chat adapter: everything sent is redacted -------------------------------------------

    pub(crate) async fn send(&self, chat: i64, text: &str, kb: Option<&Keyboard>) -> Result<i64, String> {
        let c = self.client().ok_or(i18n::t("the bot is off", "bot ปิดอยู่"))?;
        c.send_message(chat, &redact_secrets(text), kb).await.map_err(|e| e.message)
    }

    pub(crate) async fn edit(&self, chat: i64, mid: i64, text: &str, kb: Option<&Keyboard>) -> Result<(), String> {
        let c = self.client().ok_or(i18n::t("the bot is off", "bot ปิดอยู่"))?;
        match c.edit_message(chat, mid, &redact_secrets(text), kb).await {
            // Same text again is not an error worth reporting.
            Err(e) if e.message.to_lowercase().contains("not modified") => Ok(()),
            r => r.map_err(|e| e.message),
        }
    }

    pub(crate) async fn send_file(&self, chat: i64, name: &str, bytes: Vec<u8>, caption: Option<&str>) -> Result<(), String> {
        let c = self.client().ok_or(i18n::t("the bot is off", "bot ปิดอยู่"))?;
        c.send_document(chat, name, bytes, caption).await.map_err(|e| e.message)
    }

}

fn fatal_message(e: &TgError) -> String {
    if matches!(e.code, Some(401) | Some(404)) {
        i18n::t(
            "Invalid token (Telegram answered Unauthorized) · paste a new token on the Connections page",
            "token ไม่ถูกต้อง (Telegram ตอบ Unauthorized) · วาง token ใหม่ในหน้า Connections",
        )
        .into()
    } else {
        redact_secrets(&e.message)
    }
}

/// The long-polling loop.
async fn run(core: Arc<Core>, client: Client, cancel: CancellationToken, poll_timeout: u64) {
    let t = &core.telegram;
    let hello = async {
        client.delete_webhook().await?;
        client.get_me().await
    };
    let me = tokio::select! {
        _ = cancel.cancelled() => return,
        r = hello => r,
    };
    match me {
        Ok(me) => {
            let name = match me["username"].as_str() {
                Some(u) => format!("@{u}"),
                None => me["first_name"].as_str().unwrap_or("bot").to_string(),
            };
            if t.st(&core).bot.as_deref() != Some(&name) {
                t.update(&core, |s| s.bot = Some(name));
            }
        }
        Err(e) => return Telegram::set_status(&core, t, "error", Some(fatal_message(&e))),
    }
    Telegram::set_status(&core, t, "polling", None);
    let mut backoff = Duration::from_secs(1);
    loop {
        let offset = t.st(&core).offset;
        let r = tokio::select! {
            _ = cancel.cancelled() => return,
            r = client.get_updates(offset, poll_timeout) => r,
        };
        let updates = match r {
            Ok(u) => {
                backoff = Duration::from_secs(1);
                if t.status.lock().unwrap().error.is_some() {
                    Telegram::set_status(&core, t, "polling", None);
                }
                u
            }
            Err(e) => {
                if matches!(e.code, Some(401) | Some(404)) {
                    return Telegram::set_status(&core, t, "error", Some(fatal_message(&e)));
                }
                let msg = if e.code == Some(409) {
                    i18n::t(
                        "Another program is using this token (stop the old bot first)",
                        "มีโปรแกรมอื่นใช้ token นี้อยู่ (ปิดบอทตัวเก่าก่อน)",
                    )
                    .to_string()
                } else {
                    redact_secrets(&e.message)
                };
                Telegram::set_status(&core, t, "error", Some(msg));
                let wait = e.retry_after.map(Duration::from_secs).unwrap_or(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(60));
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = tokio::time::sleep(wait) => {}
                }
                continue;
            }
        };
        for u in &updates {
            if cancel.is_cancelled() {
                return;
            }
            let id = u["update_id"].as_i64().unwrap_or(0);
            t.update(&core, |s| s.offset = id + 1);
            t.handle(&core, u).await;
        }
    }
}

// --- routes ----------------------------------------------------------------------------------

/// `/telegram…` routes. `None` when the path is not ours.
pub async fn route(core: &Arc<Core>, method: &str, path: &str, q: &str, body: &Body) -> Option<Response> {
    if path != "/telegram" && !path.starts_with("/telegram/") {
        return None;
    }
    let t = &core.telegram;
    let ok = |v: Value| Response::json(200, v);
    Some(match (method, path) {
        ("GET", "/telegram") => ok(t.state(core)),
        ("POST", "/telegram/pairing") => {
            let st = t.state(core);
            if st["hasToken"] != json!(true) {
                Response::json(409, json!({ "error": "no_token", "message": i18n::t("Paste the bot token first", "วาง bot token ก่อน") }))
            } else if !st["paired"].is_null() {
                Response::json(409, json!({ "error": "paired", "message": i18n::t("Already paired", "จับคู่แล้ว") }))
            } else {
                t.new_pairing_code(core);
                ok(t.state(core))
            }
        }
        ("PUT", "/telegram/enabled") => match body {
            Body::Json(v) if v.get("enabled").is_some_and(Value::is_boolean) => {
                ok(t.set_enabled(core, v["enabled"].as_bool().unwrap()).await)
            }
            _ => Response::error(400, "bad_request"),
        },
        ("GET", "/telegram/summary") => ok(summary::view(core).await),
        ("PUT", "/telegram/summary") => match body {
            Body::Json(v) => match summary::put(core, v).await {
                Some(v) => ok(v),
                None => Response::error(400, "bad_request"),
            },
            _ => Response::error(400, "bad_request"),
        },
        ("POST", "/telegram/summary/send") => match summary::send_now(core).await {
            Ok(()) => ok(json!({ "ok": true })),
            Err(e) => Response::json(502, json!({ "error": "not_sent", "message": redact_secrets(&e) })),
        },
        ("GET", "/telegram/daily") => ok(daily::view(core).await),
        ("PUT", "/telegram/daily") => match body {
            Body::Json(v) => match daily::put(core, v).await {
                Some(v) => ok(v),
                None => Response::error(400, "bad_request"),
            },
            _ => Response::error(400, "bad_request"),
        },
        ("POST", "/telegram/daily/send") => match daily::send_now(core).await {
            Ok(()) => ok(json!({ "ok": true })),
            Err(e) => Response::json(502, json!({ "error": "not_sent", "message": redact_secrets(&e) })),
        },
        ("DELETE", "/telegram/pairing") => ok(t.unpair(core)),
        ("GET", "/telegram/log") => {
            let n = crate::route::query(q).get("limit").and_then(|s| s.parse::<f64>().ok()).filter(|n| *n != 0.0 && n.is_finite()).unwrap_or(100.0);
            ok(json!(Telegram::log(core, n.clamp(1.0, 500.0) as i64)))
        }
        _ => Response::error(404, "not_found"),
    })
}
