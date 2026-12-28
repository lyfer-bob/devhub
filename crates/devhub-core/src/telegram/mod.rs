//! Telegram bot. Long polling (no public URL), pairing with a
//! 6-digit code shown only in the app, replies only to the paired user in a private chat, every
//! command logged (masked user id, redacted text), kill switch, secrets redacted from everything
//! sent (security rule 6). Same routes and JSON as the old Node `/telegram` module.

pub mod api;
pub mod ask;
pub mod bot;
pub mod daily;
pub mod rich;
pub mod sessions;
pub mod summary;
pub mod tasks;
pub mod text;

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::api::model::js_take;
use crate::dates::{iso_ms, now_ms};
use crate::i18n;
use crate::secrets::{names, SecretError};
use crate::{Body, Core, Response};
use api::{Client, Keyboard, TgError};
use rich::Rich;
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
    /// First wait before the keychain is read again after it refused (then 4 and 16 times this).
    pub retry: Duration,
}

impl Default for TelegramOpts {
    fn default() -> Self {
        Self { base: "https://api.telegram.org".into(), poll_timeout: 50, tick: Duration::from_secs(15), retry: Duration::from_secs(30) }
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
    /// The Claude session plain messages go to.
    pub chosen: Option<sessions::Chosen>,
    /// Permission mode of runs from the phone; none = auto.
    pub mode: Option<String>,
}

impl Default for Persisted {
    fn default() -> Self {
        Self { enabled: true, bot: None, paired_user_id: None, paired_chat_id: None, paired_name: None, offset: 0, chosen: None, mode: None }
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
    /// Goes up with every start and stop, so a start that waited for the keychain knows it is old.
    turn: AtomicU64,
    /// The keychain refused the token: `unlocked` wakes the retry as soon as someone can read it.
    locked: AtomicBool,
    unlocked: tokio::sync::Notify,
    client: Mutex<Option<Client>>,
    pub(crate) bot: Mutex<bot::BotState>,
    clock: summary::State,
    daily_ready: Mutex<Option<daily::Ready>>,
    /// The day being reported, and how often Claude failed to write it.
    daily_tries: Mutex<(String, u32)>,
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
            turn: AtomicU64::new(0),
            locked: AtomicBool::new(false),
            unlocked: tokio::sync::Notify::new(),
            client: Mutex::new(None),
            bot: Mutex::new(bot::BotState::default()),
            clock: summary::State::default(),
            daily_ready: Mutex::new(None),
            daily_tries: Mutex::default(),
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

    pub(crate) fn update(&self, core: &Core, f: impl FnOnce(&mut Persisted)) {
        self.st(core); // read it from the disk first
        // Held to the end: the poll, the event task and the app all write here.
        let mut g = self.st.lock().unwrap();
        let s = g.get_or_insert_with(Persisted::default);
        f(s);
        let _ = core.db.put_setting(STATE_KEY, &serde_json::to_value(&*s).unwrap_or_default());
    }

    fn changed(core: &Core) {
        core.events.emit(json!({ "type": "telegram.changed" }));
    }

    /// The saved token. `Err` = the keychain cannot be read now, which is not "no token".
    fn token(&self, core: &Core) -> Result<Option<String>, SecretError> {
        let r = core.secrets.get(names::TELEGRAM_TOKEN);
        if r.is_ok() && self.locked.load(SeqCst) {
            self.unlocked.notify_one();
        }
        r
    }

    fn has_token(&self, core: &Core) -> bool {
        !matches!(self.token(core), Ok(None))
    }

    pub fn state(&self, core: &Core) -> Value {
        let st = self.st(core);
        let has = self.has_token(core);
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
        let Some(token) = self.token(core).map_err(|_| locked_message())? else {
            return Err(i18n::t("No bot token saved yet", "ยังไม่ได้บันทึก bot token").into());
        };
        let me = Client::new(&self.opts.base, &token).get_me().await.map_err(|e| fatal_message(&e))?;
        Ok(format!("@{}", me["username"].as_str().unwrap_or("bot")))
    }

    /// Starts polling when a token is saved and the kill switch is on. Safe to call repeatedly.
    pub async fn start(&self, core: &Arc<Core>) {
        self.stop(core).await;
        let turn = self.turn.fetch_add(1, SeqCst) + 1;
        // Waits for as long as macOS shows its password prompt.
        let token = read_token(core).await;
        // Held to the end: a stop that comes now waits, then ends what was started here.
        let mut running = self.running.lock().await;
        if self.turn.load(SeqCst) != turn {
            return; // stopped or started again while the prompt was open
        }
        let cancel = CancellationToken::new();
        let token = match token {
            Err(_) if self.st(core).enabled => {
                self.locked.store(true, SeqCst);
                Self::set_status(core, self, "error", Some(locked_message()));
                let retry = tokio::spawn(wait_for_keychain(core.clone(), cancel.clone(), self.opts.retry));
                *running = Some(Running { cancel, tasks: vec![retry] });
                return;
            }
            t => t.ok().flatten(),
        };
        let Some(token) = token.filter(|_| self.st(core).enabled) else {
            Self::set_status(core, self, "off", None);
            return;
        };
        let client = Client::new(&self.opts.base, &token);
        *self.client.lock().unwrap() = Some(client.clone());
        *self.bot.lock().unwrap() = bot::BotState::default();
        Self::set_status(core, self, "starting", None);
        let poll = tokio::spawn(run(core.clone(), client, cancel.clone(), self.opts.poll_timeout));
        let sum = tokio::spawn(summary::run(core.clone(), cancel.clone()));
        let follow = tokio::spawn(bot::follow_events(core.clone(), cancel.clone()));
        *running = Some(Running { cancel, tasks: vec![poll, follow, sum] });
    }

    pub async fn stop(&self, core: &Core) {
        self.turn.fetch_add(1, SeqCst);
        self.locked.store(false, SeqCst);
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
            s.chosen = None;
            s.mode = None;
        });
        // What it followed belonged to the old phone: nothing of it goes there, or to the next one.
        *self.bot.lock().unwrap() = bot::BotState::default();
        if self.has_token(core) {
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
        // A caption without its picture is half a message: `bot::handle` says files do not go through.
        let typed = m.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let msg = bot::Incoming { chat_id: chat, text: typed, sent };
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
                let _ = bot::reply(core, chat, &crate::tr!("✅ Paired with DevHub. Hi {name}\nType /sessions to choose a Claude session, or /help for all commands", "✅ จับคู่กับ DevHub แล้ว สวัสดี {name}\nพิมพ์ /sessions เพื่อเลือก Claude session หรือ /help เพื่อดูคำสั่งทั้งหมด"), None).await;
            }
        }
    }

    // --- chat adapter: everything sent is redacted -------------------------------------------

    pub(crate) async fn send(&self, chat: i64, text: &str, kb: Option<&Keyboard>) -> Result<i64, String> {
        self.send_rich(chat, Rich::plain(text), kb).await
    }

    pub(crate) async fn edit(&self, chat: i64, mid: i64, text: &str, kb: Option<&Keyboard>) -> Result<(), String> {
        self.edit_rich(chat, mid, Rich::plain(text), kb).await
    }

    pub(crate) async fn send_rich(&self, chat: i64, text: Rich, kb: Option<&Keyboard>) -> Result<i64, String> {
        let c = self.client().ok_or(i18n::t("the bot is off", "bot ปิดอยู่"))?;
        let (text, kb) = (text.safe(), safe(kb));
        match c.send_message(chat, &text, kb.as_ref()).await {
            // Looks are not worth losing an answer for.
            Err(e) if e.code == Some(400) && !text.entities.is_empty() => c.send_message(chat, &Rich::plain(text.text), kb.as_ref()).await,
            r => r,
        }
        .map_err(|e| e.message)
    }

    pub(crate) async fn edit_rich(&self, chat: i64, mid: i64, text: Rich, kb: Option<&Keyboard>) -> Result<(), String> {
        let c = self.client().ok_or(i18n::t("the bot is off", "bot ปิดอยู่"))?;
        let (text, kb) = (text.safe(), safe(kb));
        let r = match c.edit_message(chat, mid, &text, kb.as_ref()).await {
            Err(e) if e.code == Some(400) && !text.entities.is_empty() && !e.message.contains("not modified") => c.edit_message(chat, mid, &Rich::plain(text.text), kb.as_ref()).await,
            r => r,
        };
        match r {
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

/// Button texts hold session titles and Claude's words: redacted like every message.
fn safe(kb: Option<&Keyboard>) -> Option<Keyboard> {
    kb.map(|rows| rows.iter().map(|r| r.iter().map(|(t, d)| (redact_secrets(t), d.clone())).collect()).collect())
}

fn locked_message() -> String {
    i18n::t(
        "DevHub cannot read the bot token from the keychain · if the system asks for your password, enter it and choose Always Allow; the bot then starts by itself",
        "DevHub อ่าน bot token จาก Keychain ไม่ได้ · ถ้าระบบถามรหัส ให้ใส่รหัสแล้วเลือก Always Allow แล้ว bot จะเริ่มเอง",
    )
    .into()
}

/// Reads the token off the async threads: macOS can hold the call until its prompt is answered.
async fn read_token(core: &Arc<Core>) -> Result<Option<String>, SecretError> {
    let secrets = core.secrets.clone();
    tokio::task::spawn_blocking(move || secrets.get(names::TELEGRAM_TOKEN))
        .await
        .unwrap_or_else(|e| Err(SecretError::Keychain(e.to_string())))
}

/// Starts the bot once the keychain can be read. Only three tries on its own, further and further
/// apart, because each one can put a password prompt on the screen; after those it waits until
/// the token was read for something else (the Telegram page, the Test button).
///
/// Boxed: it starts the bot, and starting the bot starts it.
fn wait_for_keychain(core: Arc<Core>, cancel: CancellationToken, first: Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> {
    Box::pin(async move {
        let t = &core.telegram;
        let mut waits = [first, first * 4, first * 16].into_iter();
        loop {
            let pause = async {
                match waits.next() {
                    Some(d) => tokio::time::sleep(d).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = t.unlocked.notified() => {}
                _ = pause => {}
            }
            if read_token(&core).await.is_ok() {
                break;
            }
        }
        if !cancel.is_cancelled() {
            // The other cards showed "not connected" while the keychain was closed.
            core.events.emit(json!({ "type": "connections.changed" }));
            // In a task of its own: start() ends this one first.
            let core = core.clone();
            tokio::spawn(async move { core.telegram.start(&core).await });
        }
    })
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
    let mut backoff = Duration::from_secs(1);
    let me = loop {
        let hello = async {
            client.delete_webhook().await?;
            client.get_me().await
        };
        let r = tokio::select! {
            _ = cancel.cancelled() => return,
            r = hello => r,
        };
        match r {
            Ok(me) => break me,
            Err(e) => {
                Telegram::set_status(&core, t, "error", Some(fatal_message(&e)));
                if matches!(e.code, Some(401) | Some(404)) {
                    return;
                }
                // No network yet (the app opened at login, or before the Wi-Fi was back).
                let wait = e.retry_after.map(Duration::from_secs).unwrap_or(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(60));
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = tokio::time::sleep(wait) => {}
                }
            }
        }
    };
    let name = match me["username"].as_str() {
        Some(u) => format!("@{u}"),
        None => me["first_name"].as_str().unwrap_or("bot").to_string(),
    };
    if t.st(&core).bot.as_deref() != Some(&name) {
        t.update(&core, |s| s.bot = Some(name));
    }
    // The phone's menu button: the commands to tap. Not worth failing for.
    let _ = client.set_commands(&text::menu()).await;
    Telegram::set_status(&core, t, "polling", None);
    backoff = Duration::from_secs(1);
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
