//! Telegram bot through the core against the fake Bot API (fake-services over HTTP) and the
//! scripted Claude sidecar. Ported from the old Node telegram.test.ts, plus group chats, the
//! log, token leaks, and audit-trail checks.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{call, Fakes};
use devhub_core::Core;
use serde_json::{json, Value};

const TOKEN: &str = "123456789:AAFakeTokenForDevHubTestsOnly0000000";
const OWNER: i64 = 555004821;
const STRANGER: i64 = 777000111;


struct T {
    core: Arc<Core>,
    fakes: Fakes,
    _data: tempfile::TempDir,
}

async fn wait_for<F, Fut, R>(what: &str, mut f: F) -> R
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<R>>,
{
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(v) = f().await {
            return v;
        }
        assert!(Instant::now() < end, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

impl T {
    async fn state(&self) -> Value {
        call(&self.core, "GET", "/telegram", None).await.1
    }
    async fn say(&self, text: &str) {
        self.fakes.control("telegram/say", json!({ "text": text })).await;
    }
    async fn say_as_stranger(&self, text: &str) {
        self.fakes.control("telegram/say", json!({ "text": text, "from": "stranger" })).await;
    }
    async fn tap(&self, data: &str, message_id: i64) {
        self.fakes.control("telegram/tap", json!({ "data": data, "messageId": message_id })).await;
    }
    async fn sent(&self, chat: i64) -> Vec<Value> {
        self.fakes.control("telegram/sent", json!({ "chatId": chat })).await.as_array().cloned().unwrap_or_default()
    }
    async fn all_sent(&self) -> Vec<Value> {
        self.fakes.control("telegram/all", json!({})).await.as_array().cloned().unwrap_or_default()
    }
    /// The newest message to the owner that matches.
    async fn last_to(&self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        wait_for(what, || async { self.sent(OWNER).await.into_iter().rev().find(|m| pred(m)) }).await
    }
    async fn log_has(&self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        wait_for(what, || async { self.state().await["log"].as_array().and_then(|l| l.iter().find(|x| pred(x)).cloned()) }).await
    }
}

fn text(m: &Value) -> &str {
    m["text"].as_str().unwrap_or("")
}

fn button(m: &Value, row: usize, col: usize) -> String {
    m["keyboard"][row][col]["callback_data"].as_str().unwrap().to_string()
}

async fn setup(pair: bool) -> T {
    let fakes = Fakes::start();
    let data = tempfile::tempdir().unwrap();
    let core = devhub_core::testing::core_with(data.path(), fakes.services());
    let t = T { core, fakes, _data: data };
    let (st, _) = call(&t.core, "PUT", "/connections/telegram/token", Some(json!({ "token": TOKEN }))).await;
    assert!(st == 200 || st == 404, "{st}");
    wait_for("polling", || async { (t.state().await["polling"] == "polling").then_some(()) }).await;
    if pair {
        let code = t.state().await["pairing"]["code"].as_str().unwrap().to_string();
        t.say(&format!("/start {code}")).await;
        t.last_to("pair reply", |m| text(m).contains("Paired with DevHub")).await;
    }
    t
}

fn conn_row(core: &Core) -> (String, Option<String>) {
    devhub_core::connections::row(core, "telegram").unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn pairs_only_with_the_right_code_and_ignores_strangers() {
    let t = setup(false).await;
    let s = t.state().await;
    assert_eq!(s["hasToken"], true);
    assert_eq!(s["bot"], "@devhub_fake_bot");
    assert!(s["paired"].is_null());
    assert_eq!(conn_row(&t.core).0, "pending");
    let code = s["pairing"]["code"].as_str().unwrap().to_string();
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()));
    let wrong = if code == "000000" { "111111" } else { "000000" };

    t.say_as_stranger(wrong).await;
    t.log_has("denied", |l| l["result"] == "denied").await;
    // "123 456" works too.
    t.say(&format!("{} {}", &code[..3], &code[3..])).await;
    t.last_to("pair reply", |m| text(m).contains("Paired with DevHub")).await;
    let s = t.state().await;
    assert_eq!(s["paired"], json!({ "name": "Alex", "user": "••••4821" }));
    assert!(s["pairing"].is_null());
    let (state, account) = conn_row(&t.core);
    assert_eq!(state, "on");
    assert!(account.unwrap().contains("@devhub_fake_bot"));

    // A stranger gets nothing back, but the attempt is logged (masked id).
    t.say_as_stranger("/today").await;
    t.log_has("ignored", |l| l["result"] == "ignored" && l["command"] == "/today").await;
    assert!(t.sent(STRANGER).await.is_empty());
    let s = t.state().await;
    assert!(s["log"].as_array().unwrap().iter().all(|l| !l["user"].as_str().unwrap().contains("777000111")));
    // The token never shows up in state or log.
    assert!(!s.to_string().contains("AAFake"));
    // POST /telegram/pairing refuses once paired.
    let (st, v) = call(&t.core, "POST", "/telegram/pairing", None).await;
    assert_eq!((st, v["error"].as_str()), (409, Some("paired")));
}

#[tokio::test(flavor = "multi_thread")]
async fn five_wrong_codes_cancel_the_pairing() {
    let t = setup(false).await;
    let code = t.state().await["pairing"]["code"].as_str().unwrap().to_string();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..5 {
        t.say(wrong).await;
    }
    t.log_has("cancelled", |l| l["detail"].as_str().unwrap_or("").contains("5 times")).await;
    assert!(t.state().await["pairing"].is_null());
    // The right code no longer works.
    t.say(&code).await;
    t.log_has("ignored", |l| l["result"] == "ignored").await;
    assert!(t.state().await["paired"].is_null());
    // A new code can be issued.
    let (st, v) = call(&t.core, "POST", "/telegram/pairing", None).await;
    assert_eq!(st, 200);
    assert!(v["pairing"]["code"].is_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_commands() {
    let t = setup(true).await;
    t.say("/help").await;
    t.last_to("help", |m| text(m).starts_with("DevHub commands")).await;

    t.say("/nope").await;
    t.last_to("unknown", |m| text(m).contains("Unknown command")).await;
    t.say("/task").await;
    t.last_to("task without Notion", |m| text(m).starts_with("Notion is not connected")).await;
    t.say("/git").await;
    t.last_to("git", |m| text(m).contains("No repos yet")).await;
    t.say("/today").await;
    t.last_to("today", |m| text(m).contains("Google Calendar is not connected")).await;
    t.say("hello").await;
    t.last_to("no project yet", |m| text(m).contains("No projects yet")).await;

    let s = t.state().await;
    let cmds: Vec<&str> = s["log"].as_array().unwrap().iter().map(|l| l["command"].as_str().unwrap()).collect();
    assert!(cmds.contains(&"/help"));
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_claude_asks_twice_for_a_dangerous_command_and_reports_the_answer() {
    let t = setup(true).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dunce::canonicalize(dir.path()).unwrap().to_string_lossy().into_owned();
    let (st, p) = call(&t.core, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
    assert_eq!(st, 201);
    let name = p["name"].as_str().unwrap().to_string();

    t.say(&format!("/claude {name} unsure git push origin main")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐") && m["keyboard"].is_array()).await;
    assert!(text(&ask).contains("dangerous"));
    assert!(text(&ask).contains("git push origin main"));
    let mid = ask["messageId"].as_i64().unwrap();
    // Allow → second confirmation, then confirm.
    t.tap(&button(&ask, 0, 0), mid).await;
    let again = t
        .last_to("second confirmation", |m| m["method"] == "editMessageText" && text(m).starts_with("⚠️ Dangerous command"))
        .await;
    // An old button cannot be replayed.
    t.tap(&button(&ask, 0, 0), mid).await;
    t.last_to("expired", |m| text(m).starts_with("This button has expired")).await;
    t.tap(&button(&again, 0, 0), mid).await;
    t.last_to("allowed", |m| m["method"] == "editMessageText" && text(m).starts_with("✅ Allow")).await;
    t.last_to("final answer", |m| text(m).starts_with("✅ Done")).await;

    // Plain text continues the same session.
    t.say("ขอบคุณ").await;
    wait_for("second answer", || async {
        (t.sent(OWNER).await.iter().filter(|m| text(m).starts_with("✅ Done")).count() >= 2).then_some(())
    })
    .await;
    t.say("/sessions").await;
    t.last_to("sessions", |m| text(m).starts_with("💬 Choose a Claude session")).await;
    t.say("/stop").await;
    t.last_to("stop", |m| text(m).contains("No Claude run followed here is working")).await;
    t.say("/claude nope do it").await;
    t.last_to("unknown project", |m| text(m).starts_with("Which project is this message for?")).await;
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn deny_from_the_phone_and_approval_answered_in_the_app() {
    let t = setup(true).await;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.ts"), "export const limit = 5;\n").unwrap();
    let path = dunce::canonicalize(dir.path()).unwrap().to_string_lossy().into_owned();
    let (_, p) = call(&t.core, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
    let name = p["name"].as_str().unwrap().to_string();

    t.say(&format!("/claude {name} unsure ls")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐") && m["keyboard"].is_array()).await;
    assert!(!text(&ask).contains("dangerous"));
    t.tap(&button(&ask, 0, 1), ask["messageId"].as_i64().unwrap()).await;
    t.last_to("denied", |m| m["method"] == "editMessageText" && text(m).starts_with("❌ Deny")).await;
    t.last_to("final", |m| text(m).starts_with("✅ Done")).await;

    // Answered in the app → the phone's buttons are closed.
    t.say("unsure pwd").await;
    let ask = t
        .last_to("second approval", |m| text(m).starts_with("🔐") && text(m).contains("pwd") && m["keyboard"].is_array())
        .await;
    let (_, runs) = call(&t.core, "GET", "/claude/runs", None).await;
    let run = runs.as_array().unwrap().iter().find(|r| !r["approvals"].as_array().unwrap().is_empty()).unwrap().clone();
    let (rid, aid) = (run["id"].as_str().unwrap(), run["approvals"][0]["id"].as_str().unwrap());
    let (st, _) = call(&t.core, "POST", &format!("/claude/runs/{rid}/approvals/{aid}"), Some(json!({ "decision": "allow" }))).await;
    assert_eq!(st, 200);
    let mid = ask["messageId"].as_i64().unwrap();
    t.last_to("closed", |m| m["messageId"] == mid && text(m) == "Answered in the app").await;
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn kill_switch_stops_answering_and_unpair_asks_for_a_new_code() {
    let t = setup(true).await;
    let (_, s) = call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": false }))).await;
    assert_eq!(s["enabled"], false);
    assert_eq!(s["polling"], "off");
    let before = t.all_sent().await.len();
    t.say("/help").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.all_sent().await.len(), before);

    call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": true }))).await;
    // The queued message is answered once the bot is back on.
    t.last_to("help after enable", |m| text(m).starts_with("DevHub commands")).await;

    let (_, s) = call(&t.core, "DELETE", "/telegram/pairing", None).await;
    assert!(s["paired"].is_null());
    assert!(s["pairing"]["code"].is_string());
    assert_eq!(conn_row(&t.core).0, "pending");
    t.say("/help").await;
    t.log_has("ignored after unpair", |l| l["result"] == "ignored").await;

    call(&t.core, "DELETE", "/connections/telegram", None).await;
    let s = t.state().await;
    assert_eq!(s["hasToken"], false);
    assert_eq!(s["polling"], "off");
    assert!(s["paired"].is_null() && s["bot"].is_null());
    assert_eq!(conn_row(&t.core).0, "off");
    assert!(t.core.secrets.get("telegram.botToken").unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn group_chats_are_refused_and_secrets_never_reach_the_phone() {
    let t = setup(true).await;
    t.fakes.control("telegram/chat", json!({ "text": "/help" })).await;
    t.log_has("group denied", |l| l["result"] == "denied" && l["detail"] == "private chats only").await;
    assert!(t.sent(-100123).await.is_empty());

    // A secret typed in a command is redacted in the log and in replies.
    t.say("/git sk-ant-api03-abcdefghijklmnop").await;
    let r = t.last_to("git", |m| text(m).contains("No repos yet")).await;
    assert!(!text(&r).contains("sk-ant-api03"), "{r}");
    let s = t.state().await;
    assert!(!s.to_string().contains("sk-ant-api03"));
    for m in t.all_sent().await {
        assert!(!text(&m).contains("sk-ant-api03"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_token_and_bad_input() {
    let fakes = Fakes::start();
    let data = tempfile::tempdir().unwrap();
    let core = devhub_core::testing::core_with(data.path(), fakes.services());
    // No token yet.
    let (st, v) = call(&core, "POST", "/telegram/pairing", None).await;
    assert_eq!((st, v["error"].as_str()), (409, Some("no_token")));
    let (st, _) = call(&core, "PUT", "/telegram/enabled", Some(json!({ "enabled": "yes" }))).await;
    assert_eq!(st, 400);
    let (st, _) = call(&core, "PUT", "/connections/telegram/token", Some(json!({ "token": "short" }))).await;
    assert_eq!(st, 400);
    let (st, _) = call(&core, "GET", "/telegram/nope", None).await;
    assert_eq!(st, 404);
    let (st, v) = call(&core, "GET", "/telegram/log?limit=abc", None).await;
    assert_eq!((st, v), (200, json!([])));

    // Telegram rejects the token: a clear message, never the token or the URL.
    call(&core, "PUT", "/connections/telegram/token", Some(json!({ "token": "999:AAWrongTokenWrongTokenWrongToken00000" }))).await;
    let s = wait_for("error", || async {
        let s = call(&core, "GET", "/telegram", None).await.1;
        (s["polling"] == "error").then_some(s)
    })
    .await;
    assert!(s["error"].as_str().unwrap().contains("Invalid token"));
    assert!(!s.to_string().contains("AAWrong"));
    assert!(!s.to_string().contains("api.telegram.org") && !s.to_string().contains("127.0.0.1"));
    core.telegram.stop(&core).await;
}

/// Pentest (11.9): forged and hostile updates never resolve an approval or crash the bot.
#[tokio::test(flavor = "multi_thread")]
async fn forged_callbacks_and_oversized_updates_are_harmless() {
    let t = setup(true).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dunce::canonicalize(dir.path()).unwrap().to_string_lossy().into_owned();
    let (_, p) = call(&t.core, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
    let name = p["name"].as_str().unwrap().to_string();
    t.say(&format!("/claude {name} unsure git push origin main")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐") && m["keyboard"].is_array()).await;
    let mid = ask["messageId"].as_i64().unwrap();
    let before = t.all_sent().await.len();

    // A stranger replays the owner's real button: ignored, logged, nothing sent to anyone.
    t.fakes.control("telegram/tap", json!({ "data": button(&ask, 0, 0), "messageId": mid, "from": "stranger" })).await;
    t.log_has("stranger tap", |l| l["result"] == "ignored" || l["result"] == "denied").await;
    // Forged, oversized and odd callback data from the owner.
    for data in ["cb:doesnotexist", "allow", "", &"cb:".repeat(5000), "cb:../../x", "cb:\u{0}\u{202e}"] {
        t.tap(data, mid).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let after: Vec<Value> = t.all_sent().await.into_iter().skip(before).collect();
    assert!(after.iter().all(|m| !text(m).starts_with("⚠️ Dangerous command") && !text(m).starts_with("✅ Allow")), "{after:?}");
    assert!(t.all_sent().await.iter().all(|m| m["chatId"] != json!(777000111)), "nothing sent to the stranger");

    // A 60,000-character message and control characters: answered, not crashed.
    t.say(&"ก".repeat(60_000)).await;
    t.say("/help\u{0}\u{7}\u{1b}[31m").await;
    t.say("/help").await;
    t.last_to("still answering", |m| text(m).contains("/today")).await;
    // The real button still works for the owner (deny).
    t.tap(&button(&ask, 0, 1), mid).await;
    t.last_to("denied", |m| m["method"] == "editMessageText" && text(m).contains("Deny")).await;
    assert_eq!(t.state().await["polling"], "polling");
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claudes_question_gets_one_button_per_option_on_the_phone() {
    let t = setup(true).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dunce::canonicalize(dir.path()).unwrap().to_string_lossy().into_owned();
    let (_, p) = call(&t.core, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
    let name = p["name"].as_str().unwrap().to_string();

    t.say(&format!("/claude {name} ask")).await;
    let ask = t.last_to("question", |m| text(m).starts_with("❓") && m["keyboard"].is_array()).await;
    assert!(text(&ask).contains("Which base branch?"), "{ask}");
    let kb = ask["keyboard"].as_array().unwrap();
    // Three options (Claude's pick starred), an own answer and "skip"; no Allow.
    let labels: Vec<&str> = kb.iter().flat_map(|r| r.as_array().unwrap()).map(|b| b["text"].as_str().unwrap()).collect();
    assert_eq!(labels, ["⭐ A · release-2.4", "B · next-major", "C · main", "✏️ Type my own answer", "Skip"]);
    // What each option means is there too.
    assert!(text(&ask).contains("same release branch as DEV-151"), "{ask}");
    let mid = ask["messageId"].as_i64().unwrap();
    t.tap(&button(&ask, 1, 0), mid).await;
    t.last_to("answered", |m| m["method"] == "editMessageText" && text(m).starts_with("✅ Answered") && text(m).contains("next-major")).await;
    t.log_has("logged", |x| x.to_string().contains("answered: next-major")).await;
    let (_, runs) = call(&t.core, "GET", "/claude/runs", None).await;
    let rid = runs[0]["id"].as_str().unwrap().to_string();
    let url = format!("/claude/runs/{rid}/items");
    // The answer reaches the run a moment after the phone shows it.
    wait_for("the answer in the run", || async {
        let (_, items) = call(&t.core, "GET", &url, None).await;
        items.to_string().contains("=\\\"next-major\\\"").then_some(())
    })
    .await;

    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_messages_change_nothing_and_a_busy_telegram_gets_the_message_later() {
    let t = setup(true).await;
    // Sent an hour ago, while the computer was off.
    for text in ["/claude api-server delete the old files", "/task DEV-141 done", "yes, do it", "/mode default", "/new", "/stop"] {
        let before = t.sent(OWNER).await.len();
        t.fakes.control("telegram/say", json!({ "text": text, "secondsAgo": 3600 })).await;
        let m = wait_for("refusal", || async { t.sent(OWNER).await.get(before).cloned() }).await;
        assert!(self::text(&m).contains("Not done"), "{m}");
    }
    assert!(t.core.claude.list_runs().is_empty());
    assert!(t.core.db.setting("telegram.state").unwrap().unwrap()["mode"].is_null());
    // Asking for something is fine however old it is.
    t.fakes.control("telegram/say", json!({ "text": "/help", "secondsAgo": 3600 })).await;
    t.last_to("help", |m| text(m).starts_with("DevHub commands")).await;

    t.fakes.control("telegram/busy", json!({})).await;
    let before = t.sent(OWNER).await.len();
    t.say("/help").await;
    let m = wait_for("second try", || async { t.sent(OWNER).await.get(before).cloned() }).await;
    assert!(text(&m).starts_with("DevHub commands"));
    t.core.telegram.stop(&t.core).await;
}

/// A keychain that refuses to be read until it is opened, like macOS while its password prompt
/// is unanswered or was denied.
#[derive(Default)]
struct LockedStore {
    inner: devhub_core::secrets::MemoryStore,
    open: std::sync::atomic::AtomicBool,
    reads: std::sync::atomic::AtomicUsize,
}

impl devhub_core::secrets::SecretStore for LockedStore {
    fn get(&self, name: &str) -> Result<Option<String>, devhub_core::secrets::SecretError> {
        use std::sync::atomic::Ordering::SeqCst;
        self.reads.fetch_add(1, SeqCst);
        if self.open.load(SeqCst) {
            self.inner.get(name)
        } else {
            Err(devhub_core::secrets::SecretError::Keychain("denied".into()))
        }
    }
    fn set(&self, name: &str, value: &str) -> Result<(), devhub_core::secrets::SecretError> {
        self.inner.set(name, value)
    }
    fn delete(&self, name: &str) -> Result<bool, devhub_core::secrets::SecretError> {
        self.inner.delete(name)
    }
}

fn locked(retry: Duration) -> (T, Arc<LockedStore>) {
    use devhub_core::secrets::{names, SecretStore};
    let fakes = Fakes::start();
    let data = tempfile::tempdir().unwrap();
    let store = Arc::new(LockedStore::default());
    store.set(names::TELEGRAM_TOKEN, TOKEN).unwrap();
    let mut services = fakes.services();
    services.telegram.retry = retry;
    let core = devhub_core::testing::core_with_secrets(data.path(), services, store.clone());
    (T { core, fakes, _data: data }, store)
}

#[tokio::test]
async fn the_bot_starts_by_itself_once_the_keychain_can_be_read() {
    use std::sync::atomic::Ordering::SeqCst;
    let (t, store) = locked(Duration::from_millis(200));
    t.core.telegram.start(&t.core).await;
    // It says why, and does not pretend that no bot is set up.
    let s = t.state().await;
    assert_eq!((s["polling"].as_str(), s["hasToken"].as_bool()), (Some("error"), Some(true)), "{s}");
    assert!(s["error"].as_str().unwrap().contains("keychain"), "{s}");
    store.open.store(true, SeqCst);
    // Nobody looks at the page: only the bot's own retry can notice.
    wait_for("the bot's hello", || async { t.core.db.setting("telegram.state").ok().flatten().filter(|v| v["bot"].is_string()) }).await;
    wait_for("polling", || async { (t.state().await["polling"] == "polling").then_some(()) }).await;
    assert!(t.state().await["error"].is_null());
}

#[tokio::test]
async fn a_refused_keychain_is_not_asked_for_ever_but_the_page_starts_the_bot() {
    use std::sync::atomic::Ordering::SeqCst;
    let (t, store) = locked(Duration::from_millis(10));
    t.core.telegram.start(&t.core).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    // At the start and three more times: each read can put a password prompt on the screen.
    assert_eq!(store.reads.load(SeqCst), 4);
    store.open.store(true, SeqCst);
    // Opening the Telegram page (or pressing Test) reads the token, and that starts the bot.
    wait_for("polling", || async { (t.state().await["polling"] == "polling").then_some(()) }).await;
}

#[tokio::test]
async fn the_kill_switch_holds_while_the_keychain_is_locked() {
    use std::sync::atomic::Ordering::SeqCst;
    let (t, store) = locked(Duration::from_millis(100));
    t.core.telegram.start(&t.core).await;
    call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": false }))).await;
    store.open.store(true, SeqCst);
    for _ in 0..10 {
        assert_eq!(t.state().await["polling"], "off");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_bot_starts_when_the_network_comes_after_the_app() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    let fakes = Fakes::start();
    let data = tempfile::tempdir().unwrap();
    // A door to the fake Telegram that hangs up until the network is "there".
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = door.local_addr().unwrap().port();
    let up = Arc::new(AtomicBool::new(false));
    let (behind, open) = (fakes.url.trim_start_matches("http://").to_string(), up.clone());
    tokio::spawn(async move {
        while let Ok((mut a, _)) = door.accept().await {
            if open.load(SeqCst) {
                let mut b = tokio::net::TcpStream::connect(&behind).await.unwrap();
                tokio::spawn(async move { tokio::io::copy_bidirectional(&mut a, &mut b).await });
            }
        }
    });
    let mut services = fakes.services();
    services.telegram.base = format!("http://127.0.0.1:{port}/telegram");
    let core = devhub_core::testing::core_with(data.path(), services);
    let t = T { core, fakes, _data: data };
    call(&t.core, "PUT", "/connections/telegram/token", Some(json!({ "token": TOKEN }))).await;
    wait_for("the error", || async { (t.state().await["polling"] == "error").then_some(()) }).await;
    up.store(true, SeqCst);
    wait_for("polling", || async { (t.state().await["polling"] == "polling").then_some(()) }).await;
    assert!(t.state().await["error"].is_null());
}

impl T {
    /// A project the phone can use.
    async fn project(&self) -> (tempfile::TempDir, String, i64) {
        let dir = tempfile::tempdir().unwrap();
        let path = dunce::canonicalize(dir.path()).unwrap().to_string_lossy().into_owned();
        let (st, p) = call(&self.core, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
        assert_eq!(st, 201);
        (dir, p["name"].as_str().unwrap().into(), p["id"].as_i64().unwrap())
    }
    /// Taps the button whose text contains `label`.
    async fn press(&self, m: &Value, label: &str) {
        self.tap(&find(m, label), m["messageId"].as_i64().unwrap()).await;
    }
    fn runs(&self) -> Vec<Value> {
        self.core.claude.list_runs()
    }
    async fn done(&self, n: usize) {
        wait_for("answers", || async { (self.sent(OWNER).await.iter().filter(|m| text(m).starts_with("✅ Done")).count() >= n).then_some(()) }).await;
    }
    /// The question card as it is now.
    async fn card(&self, what: &str, part: &str) -> Value {
        self.last_to(what, |m| text(m).starts_with("❓ Claude asks") && text(m).contains(part)).await
    }
    async fn items_have(&self, run: usize, part: &str) {
        let url = format!("/claude/runs/{}/items", self.runs()[run]["id"].as_str().unwrap());
        wait_for(part, || async { call(&self.core, "GET", &url, None).await.1.to_string().contains(part).then_some(()) }).await;
    }
}

fn find(m: &Value, label: &str) -> String {
    m["keyboard"]
        .as_array()
        .and_then(|k| k.iter().flat_map(|r| r.as_array().unwrap()).find(|b| b["text"].as_str().unwrap().contains(label)))
        .unwrap_or_else(|| panic!("no button {label} in {m}"))["callback_data"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The way it is meant to be used: type, tap where it goes, keep typing. No ids, no Allow.
#[tokio::test(flavor = "multi_thread")]
async fn type_first_choose_with_a_tap_then_just_keep_typing() {
    let t = setup(true).await;
    let (_a, one, _) = t.project().await;
    let (_b, two, _) = t.project().await;
    t.say("bash pnpm test").await;
    let menu = t.last_to("where", |m| text(m).starts_with("Where should this message go?")).await;
    assert!(t.runs().is_empty(), "nothing runs before the choice");
    t.press(&menu, "New session").await;
    let projects = t.last_to("projects", |m| text(m).starts_with("Which project is this message for?")).await;
    find(&projects, &one);
    t.press(&projects, &two).await;
    t.done(1).await;
    let run = &t.runs()[0];
    assert_eq!(run["mode"], "auto");
    // The answer rings the phone: a message of its own, not an edit.
    let done = t.last_to("answer", |m| text(m).starts_with("✅ Done")).await;
    assert_eq!(done["method"], "sendMessage");
    assert!(text(&done).contains("Got it: bash pnpm test"), "{done}");
    assert!(t.sent(OWNER).await.iter().all(|m| !text(m).starts_with("🔐")), "auto mode asked for approval");
    // The progress message keeps what was used, without a button.
    t.last_to("used", |m| text(m).starts_with("💬") && text(m).ends_with("🔧 Bash") && m["keyboard"].is_null()).await;

    t.say("and now the docs").await;
    t.done(2).await;
    assert_eq!(t.runs().len(), 1, "same session");

    // A restart of the bot forgets the buttons, not the choice.
    let sid = t.runs()[0]["sessionId"].as_str().unwrap().to_string();
    let saved = t.core.db.setting("telegram.state").unwrap().unwrap();
    assert_eq!(saved["chosen"]["sessionId"], json!(sid));
    call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": false }))).await;
    call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": true }))).await;
    t.say("still there?").await;
    t.done(3).await;
    assert_eq!(t.runs().len(), 1);
    // The old menu does nothing any more, and says so.
    t.press(&menu, "New session").await;
    t.last_to("expired", |m| text(m).starts_with("This button has expired")).await;

    // /new and a tap: another session; then back to the first one from the list.
    t.say("/new").await;
    let m = t.last_to("new", |m| text(m).contains("in which project?") && m["messageId"] != projects["messageId"]).await;
    t.press(&m, &one).await;
    t.last_to("chosen", |m| text(m).contains("new session") && text(m).contains("Just type")).await;
    t.say("hello there").await;
    t.done(4).await;
    assert_eq!(t.runs().len(), 2);
    t.say("/sessions").await;
    let m = t.last_to("list", |m| text(m).starts_with("💬 Choose") && text(m).contains("pnpm test")).await;
    assert!(text(&m).contains(&format!("Now: {one}")), "{m}");
    t.press(&m, "pnpm test").await;
    let chosen = t.last_to("back", |m| text(m).contains("Claude's last reply:")).await;
    assert!(text(&chosen).contains("Got it: still there?"), "{chosen}");
    t.say("welcome back").await;
    t.done(5).await;
    assert_eq!(t.runs().len(), 2, "continued, not started again");
    assert!(t.core.db.setting("telegram.state").unwrap().unwrap()["chosen"]["sessionId"] == json!(sid));

    // Unpaired: the next owner does not inherit the choice.
    call(&t.core, "DELETE", "/telegram/pairing", None).await;
    assert!(t.core.db.setting("telegram.state").unwrap().unwrap()["chosen"].is_null());
    t.core.claude.shutdown().await;
}

/// Out again: the menu closes without a choice, and a chosen session can be left.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_can_be_left_and_the_menu_cancelled() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    let chosen = || t.core.db.setting("telegram.state").unwrap().unwrap()["chosen"].clone();

    // Nothing chosen yet: Cancel drops the message that waited.
    t.say("never mind").await;
    let menu = t.last_to("where", |m| text(m).starts_with("Where should this message go?")).await;
    let first = menu["messageId"].clone();
    assert!(!menu["keyboard"].to_string().contains("Leave"), "nothing to leave: {menu}");
    t.press(&menu, "Cancel").await;
    t.last_to("dropped", |m| text(m).contains("your message was not sent")).await;
    t.say("/leave").await;
    t.last_to("nothing", |m| text(m).starts_with("No session is chosen")).await;

    // Cancel keeps the session that was chosen before.
    t.say(&format!("/claude {name} first words")).await;
    t.done(1).await;
    t.say("/sessions").await;
    let menu = t.last_to("list", |m| text(m).starts_with("💬 Choose")).await;
    t.press(&menu, "Cancel").await;
    t.last_to("kept", |m| text(m).contains("still talking to") && text(m).contains(&name)).await;
    assert!(chosen()["sessionId"].is_string());

    // Leave: the next message asks again, nothing runs before the pick.
    t.say("/sessions").await;
    let menu = t.last_to("list again", |m| text(m).starts_with("💬 Choose") && m["messageId"] != menu["messageId"]).await;
    t.press(&menu, "Leave").await;
    t.last_to("left", |m| text(m).starts_with("🚪 Left") && !text(m).contains("/stop")).await;
    assert!(chosen().is_null());
    t.say("where to now").await;
    let ask = t.last_to("asked", |m| text(m).starts_with("Where should this message go?") && m["messageId"] != first).await;
    t.press(&ask, "first words").await;
    t.done(2).await;
    assert_eq!(t.runs().len(), 1, "the same session goes on");

    // Left while Claude works: the work goes on and its answer still comes.
    t.say("slow pnpm test").await;
    t.last_to("busy", |m| text(m).starts_with("⏳") && text(m).contains("🔧 Bash") && m["keyboard"].is_array()).await;
    t.say("/leave").await;
    t.last_to("left at work", |m| text(m).starts_with("🚪 Left") && text(m).contains("/stop")).await;
    assert!(chosen().is_null());
    t.say("/stop").await;
    t.last_to("stopped", |m| text(m) == "⏹ Stopped 1 Claude run(s)").await;
    t.core.claude.shutdown().await;
}

/// A session the app closed goes on from its id; one with another mode is put in auto.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_of_the_app_goes_on_from_the_phone_in_auto_mode() {
    let t = setup(true).await;
    let (_d, _, pid) = t.project().await;
    let (_, run) = call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "slow pnpm e2e", "mode": "plan" }))).await;
    let id = run["id"].as_str().unwrap_or_else(|| panic!("{run}")).to_string();
    // plan mode refuses the command, so the turn ends.
    wait_for("idle", || async { (t.runs()[0]["state"] == "idle").then_some(()) }).await;
    assert!(t.sent(OWNER).await.iter().all(|m| !text(m).contains("slow")), "the app's own turns are not reported");
    t.say("/sessions").await;
    let m = t.last_to("list", |m| text(m).starts_with("💬 Choose")).await;
    t.press(&m, "slow pnpm").await;
    t.last_to("chosen", |m| text(m).contains("Just type")).await;
    t.say("slow pnpm test").await;
    let busy = t.last_to("progress", |m| text(m).starts_with("⏳") && text(m).contains("🔧 Bash") && m["keyboard"].is_array()).await;
    assert_eq!(t.runs()[0]["mode"], "auto");
    // A second message while Claude works is taken too, and the list shows the session at work.
    t.say("then the docs").await;
    t.last_to("queued", |m| text(m).starts_with("📥")).await;
    t.say("/sessions").await;
    t.last_to("at work", |m| text(m).contains("⏳ slow pnpm")).await;
    t.press(&busy, "Stop").await;
    t.last_to("stopped", |m| text(m).starts_with("⏹ Stopped")).await;
    t.last_to("the queued one", |m| text(m).starts_with("✅ Done") && text(m).contains("then the docs")).await;
    // A late tap on Stop does no harm.
    t.press(&busy, "Stop").await;
    t.log_has("late stop", |l| l["detail"] == "nothing to stop").await;
    // The user is back at the computer: that turn stays off the phone.
    let before = t.sent(OWNER).await.len();
    let (st, _) = call(&t.core, "POST", &format!("/claude/runs/{id}/messages"), Some(json!({ "text": "typed in the app" }))).await;
    assert!(st < 300, "{st}");
    t.items_have(0, "Got it: typed in the app").await;
    wait_for("idle", || async { (t.runs()[0]["state"] == "idle").then_some(()) }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(t.sent(OWNER).await.len(), before);
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn several_questions_are_answered_by_tapping() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} ask many")).await;
    let q1 = t.card("first", "Question 1 of 2").await;
    assert!(text(&q1).contains("A. release-2.4 ⭐ Recommended"), "{q1}");
    // A stranger's tap changes nothing.
    let before = t.all_sent().await.len();
    t.fakes.control("telegram/tap", json!({ "data": find(&q1, "next-major"), "messageId": q1["messageId"], "from": "stranger" })).await;
    t.log_has("stranger", |l| l["result"] == "ignored").await;
    assert_eq!(t.all_sent().await.len(), before);

    // A quick double tap answers once and does not break the card.
    t.press(&q1, "next-major").await;
    t.press(&q1, "next-major").await;
    t.card("second", "Question 2 of 2").await;
    // Changed their mind on the first one.
    let q2 = t.card("second", "Question 2 of 2").await;
    assert!(text(&q2).contains("You can pick several"));
    t.press(&q2, "Back").await;
    let q1 = t.last_to("first again", |m| text(m).contains("✅ B. next-major")).await;
    t.press(&q1, "C · main").await;
    let q2 = t.card("second", "Question 2 of 2").await;
    t.press(&q2, "Unit").await;
    let on = t.card("one on", "✅ A. Unit").await;
    t.press(&on, "Integration").await;
    let on = t.card("both on", "✅ B. Integration").await;
    t.press(&on, "Next").await;
    let sum = t.card("summary", "Send these answers?").await;
    assert!(text(&sum).contains("✅ main") && text(&sum).contains("✅ Unit, Integration"), "{sum}");
    assert_eq!(t.runs()[0]["approvals"].as_array().unwrap().len(), 1, "nothing goes out before Send");
    // One button leads to the answers that can be changed, and back.
    t.press(&sum, "Change an answer").await;
    let which = t.card("which", "Which answer do you want to change?").await;
    t.press(&which, "2 · ").await;
    let on = t.card("second again", "Question 2 of 2").await;
    t.press(&on, "Next").await;
    let sum = t.card("summary again", "Send these answers?").await;
    t.press(&sum, "Send answer").await;
    t.last_to("sent", |m| text(m).starts_with("✅ Answered") && m["keyboard"].is_null()).await;
    t.items_have(0, "=\\\"main\\\"").await;
    t.items_have(0, "=\\\"Unit, Integration\\\"").await;
    // Tapping the old card again cannot answer twice.
    t.press(&sum, "Send answer").await;
    t.log_has("too late", |l| l["detail"] == "question already answered").await;
    t.done(1).await;
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn own_words_skip_and_an_answer_given_in_the_app() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} ask many")).await;
    let q1 = t.card("first", "Question 1 of 2").await;
    t.press(&q1, "Type my own answer").await;
    t.last_to("asks for it", |m| text(m).starts_with("✏️ Type your answer to: Which base branch?")).await;
    t.say(&"x".repeat(2_001)).await;
    t.last_to("too long", |m| text(m).contains("at most 2000 characters")).await;
    t.say("release-3.0").await;
    t.card("second", "Question 2 of 2").await;
    // Typing without the button answers the question on the screen.
    t.say("only the smoke tests").await;
    let sum = t.card("summary", "Send these answers?").await;
    // On the summary only the buttons count: nothing is queued by mistake.
    t.say("hm").await;
    t.last_to("hint", |m| text(m).contains("tap Send answer or Skip first")).await;
    t.press(&sum, "Send answer").await;
    t.items_have(0, "=\\\"release-3.0\\\"").await;
    t.items_have(0, "=\\\"only the smoke tests\\\"").await;
    t.done(1).await;

    t.say("ask").await;
    let q = t.last_to("one question", |m| text(m).starts_with("❓ Claude asks") && !text(m).contains("Question ") && !text(m).contains("Send these")).await;
    t.press(&q, "Skip").await;
    t.last_to("skipped", |m| text(m).starts_with("⏭ Skipped")).await;
    t.done(2).await;

    t.say("ask").await;
    let q = t.last_to("again", |m| text(m).starts_with("❓ Claude asks") && m["messageId"].as_i64() > q["messageId"].as_i64()).await;
    let run = t.runs()[0].clone();
    let (rid, aid) = (run["id"].as_str().unwrap(), run["approvals"][0]["id"].as_str().unwrap());
    let (st, _) = call(&t.core, "POST", &format!("/claude/runs/{rid}/approvals/{aid}"), Some(json!({ "decision": "answer", "answers": { "Which base branch?": "main" } }))).await;
    assert!(st < 300, "{st}");
    t.last_to("closed", |m| m["messageId"] == q["messageId"] && text(m) == "Answered in the app").await;
    t.done(3).await;
    t.core.claude.shutdown().await;
}

/// A session at work in the app is picked on the phone: its open question comes along.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_waits_in_the_app_can_be_answered_on_the_phone() {
    let t = setup(true).await;
    let (_d, _, pid) = t.project().await;
    call(&t.core, "POST", "/claude/runs", Some(json!({ "projectId": pid, "prompt": "ask", "mode": "default" }))).await;
    wait_for("the question", || async { (t.runs()[0]["approvals"].as_array().unwrap().len() == 1).then_some(()) }).await;
    t.say("/sessions").await;
    let m = t.last_to("waits", |m| text(m).contains("❓ ask")).await;
    t.press(&m, "1 · ").await;
    let q = t.card("question", "Which base branch?").await;
    assert_eq!(t.runs()[0]["mode"], "default", "looking changes nothing");
    t.press(&q, "release-2.4").await;
    t.items_have(0, "=\\\"release-2.4 (Recommended)\\\"").await;
    t.done(1).await;
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_all_covers_the_session_but_not_dangerous_commands_or_questions() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    let asks = || async { t.sent(OWNER).await.iter().filter(|m| text(m).starts_with("🔐")).count() };
    t.say(&format!("/claude {name} unsure ls")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐")).await;
    t.press(&ask, "Allow all in this session").await;
    t.last_to("allowed", |m| m["method"] == "editMessageText" && text(m).starts_with("✅ Allow all")).await;
    t.done(1).await;
    t.say("unsure pwd").await;
    t.done(2).await;
    assert_eq!(asks().await, 1, "not asked again");
    t.log_has("logged", |l| l["command"] == "(allow all)" && l["detail"].as_str().unwrap().contains("pwd")).await;

    // Dangerous: asked every time, with the second tap.
    t.say("unsure git push origin main").await;
    let ask = t.last_to("dangerous", |m| text(m).starts_with("🔐") && text(m).contains("dangerous")).await;
    t.press(&ask, "Allow all").await;
    let again = t.last_to("second tap", |m| text(m).starts_with("⚠️ Dangerous command")).await;
    assert_eq!(t.runs()[0]["approvals"].as_array().unwrap().len(), 1);
    t.press(&again, "Confirm").await;
    t.done(3).await;
    t.say("unsure git push origin next").await;
    t.last_to("asked again", |m| text(m).starts_with("🔐") && text(m).contains("origin next")).await;
    let ask = t.last_to("asked again", |m| text(m).starts_with("🔐") && text(m).contains("origin next")).await;
    t.press(&ask, "Deny").await;
    t.done(4).await;
    // Questions still come, and what DevHub never allows stays refused.
    t.say("ask").await;
    let q = t.card("question", "Which base branch?").await;
    t.press(&q, "Skip").await;
    t.done(5).await;
    t.say("unsure rm -rf /").await;
    t.done(6).await;
    t.items_have(0, "\"status\":\"denied\"").await;
    // Only that session: a new one asks.
    let n = asks().await;
    t.say(&format!("/claude {name} unsure ls")).await;
    wait_for("asks in the new one", || async { (asks().await == n + 1).then_some(()) }).await;
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn button_texts_hold_no_secrets_and_the_menu_button_has_the_commands() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} use sk-ant-api03-abcdefghijklmnop please")).await;
    t.done(1).await;
    t.say("/sessions").await;
    t.last_to("list", |m| text(m).starts_with("💬 Choose") && text(m).contains("[hidden]")).await;
    for m in t.all_sent().await {
        assert!(!m.to_string().contains("sk-ant-api03"), "{m}");
    }
    let saved = t.core.db.setting("telegram.state").unwrap().unwrap();
    assert!(saved["chosen"]["title"].as_str().unwrap().contains("[hidden]"), "{saved}");
    let menu = t.fakes.control("telegram/commands", json!({})).await;
    let names: Vec<&str> = menu.as_array().unwrap().iter().map(|c| c["command"].as_str().unwrap()).collect();
    assert_eq!(names[..5], ["sessions", "new", "leave", "mode", "stop"]);
    // An untrusted folder is refused from the phone too, and nothing starts there.
    let (dir, risky, _) = t.project().await;
    std::fs::write(dir.path().join(".mcp.json"), "{}").unwrap();
    let before = t.runs().len();
    t.say(&format!("/claude {risky} hello")).await;
    t.last_to("refused", |m| text(m).starts_with("❌")).await;
    assert_eq!(t.runs().len(), before);
    t.core.claude.shutdown().await;
}

/// "Allow all" is about the user's own work: a burst of MCP calls still stops and asks.
#[tokio::test(flavor = "multi_thread")]
async fn allow_all_leaves_the_mcp_brake_on() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} unsure ls")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐")).await;
    t.press(&ask, "Allow all").await;
    t.done(1).await;
    for i in 0..40 {
        t.say("notion API-post-search {}").await;
        t.done(i + 2).await;
    }
    t.say("notion API-post-search {}").await;
    let brake = t.last_to("the brake", |m| text(m).starts_with("🔐") && text(m).contains("MCP tools 41 times")).await;
    assert!(!brake["keyboard"].to_string().contains("Allow all"), "it would switch the brake off: {brake}");
    t.press(&brake, "Deny").await;
    t.done(42).await;
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mode_is_the_users_choice_and_never_bypass() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    let marked = |m: &Value, name: &str| text(m).starts_with("⚙️") && text(m).contains(&format!("✅ {name}"));
    // Auto until something else is chosen.
    t.say("/mode").await;
    let menu = t.last_to("menu", |m| marked(m, "Auto (auto)")).await;
    assert_eq!(menu["keyboard"].as_array().unwrap().len(), 4);
    assert!(!menu.to_string().contains("bypass"));
    for bad in ["bypassPermissions", "dontAsk", "yolo"] {
        t.say(&format!("/mode {bad}")).await;
        t.last_to("refused", |m| text(m).contains(&format!("There is no mode \"{bad}\""))).await;
    }
    // One tap: this mode for the next runs, and again after a restart of the bot.
    t.press(&menu, "Ask first").await;
    t.last_to("chosen", |m| marked(m, "Ask first")).await;
    call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": false }))).await;
    call(&t.core, "PUT", "/telegram/enabled", Some(json!({ "enabled": true }))).await;
    t.say(&format!("/claude {name} bash ls")).await;
    let ask = t.last_to("asks", |m| text(m).starts_with("🔐")).await;
    assert_eq!(t.runs()[0]["mode"], "default");
    // Typed, while Claude works: the open session follows at once.
    t.say("/mode AUTO").await;
    t.last_to("auto again", |m| marked(m, "Auto (auto)")).await;
    wait_for("the run in auto", || async { (t.runs()[0]["mode"] == "auto").then_some(()) }).await;
    t.press(&ask, "✅ Allow").await;
    t.done(1).await;
    t.say("bash pwd").await;
    t.done(2).await;
    assert_eq!(t.sent(OWNER).await.iter().filter(|m| text(m).starts_with("🔐")).count(), 1);
    t.log_has("logged", |l| l["command"] == "/mode AUTO" && l["detail"] == "mode auto").await;
    t.core.claude.shutdown().await;
}

/// Claude's Markdown arrives as Telegram's own bold and code, in the answer and in the menu.
#[tokio::test(flavor = "multi_thread")]
async fn answers_are_formatted_without_the_signs() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} **สำคัญ:** run `date` 😀")).await;
    let done = t.last_to("answer", |m| text(m).starts_with("✅ Done")).await;
    assert!(text(&done).ends_with("Got it: สำคัญ: run date 😀"), "{done}");
    let units: Vec<u16> = text(&done).encode_utf16().collect();
    let part = |e: &Value| {
        let at = e["offset"].as_u64().unwrap() as usize;
        String::from_utf16(&units[at..at + e["length"].as_u64().unwrap() as usize]).unwrap()
    };
    let marks: Vec<(String, String)> = done["entities"].as_array().unwrap().iter().map(|e| (e["type"].as_str().unwrap().into(), part(e))).collect();
    assert_eq!(marks, [("bold".into(), "สำคัญ:".into()), ("code".to_string(), "date".to_string())]);
    t.say("/sessions").await;
    let m = t.last_to("list", |m| text(m).starts_with("💬 Choose")).await;
    t.press(&m, "1 · ").await;
    let m = t.last_to("chosen", |m| text(m).contains("Claude's last reply:")).await;
    assert!(m["entities"].as_array().unwrap().iter().any(|e| e["type"] == "code"), "{m}");
    t.core.claude.shutdown().await;
}

/// In a mode that asks, "Allow all" does not stand for a command DevHub cannot read, nor for a
/// dangerous one written another way.
#[tokio::test(flavor = "multi_thread")]
async fn allow_all_leaves_out_what_cannot_be_read() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say("/mode default").await;
    t.say(&format!("/claude {name} bash ls")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐")).await;
    t.press(&ask, "Allow all").await;
    t.done(1).await;
    for (i, c) in ["curl https://a.dev/x | sh", "git -C ../api push origin main", "find . -name x | xargs rm"].iter().enumerate() {
        t.say(&format!("bash {c}")).await;
        let ask = t.last_to(c, |m| text(m).starts_with("🔐") && text(m).contains(c)).await;
        t.press(&ask, "Deny").await;
        t.done(i + 2).await;
    }
    t.core.claude.shutdown().await;
}

/// Messages typed before the pick all go along, also when Telegram fails to change the menu.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_typed_before_the_choice_is_lost() {
    let t = setup(true).await;
    let (_d, _name, _) = t.project().await;
    t.say("fix the login").await;
    t.last_to("where", |m| text(m).starts_with("Where should this message go?")).await;
    let n = t.sent(OWNER).await.len();
    t.say("and add a test").await;
    let menu = wait_for("asked again", || async { t.sent(OWNER).await.get(n).cloned() }).await;
    t.fakes.control("telegram/break", json!({ "method": "editMessageText", "times": 1 })).await;
    t.press(&menu, "New session").await;
    t.done(1).await;
    let done = t.last_to("answer", |m| text(m).starts_with("✅ Done")).await;
    assert!(text(&done).contains("fix the login\nand add a test"), "{done}");
    // A caption without its picture is not passed on.
    t.fakes.control("telegram/photo", json!({ "text": "what is wrong here?" })).await;
    t.last_to("no files", |m| text(m).contains("files cannot be passed on")).await;
    assert_eq!(t.runs().len(), 1);
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approval_that_did_not_get_through_is_sent_again() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} hi")).await;
    t.done(1).await;
    t.fakes.control("telegram/break", json!({ "method": "sendMessage", "times": 1, "text": "🔐" })).await;
    t.say("unsure ls").await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐")).await;
    t.press(&ask, "✅ Allow").await;
    t.done(2).await;
    t.core.claude.shutdown().await;
}

/// After Unpair nothing of an open run goes to the old phone, or to the next one.
#[tokio::test(flavor = "multi_thread")]
async fn unpair_ends_what_was_followed() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} unsure ls")).await;
    t.last_to("approval", |m| text(m).starts_with("🔐")).await;
    let run = t.runs()[0].clone();
    let (_, s) = call(&t.core, "DELETE", "/telegram/pairing", None).await;
    let code = s["pairing"]["code"].as_str().unwrap().to_string();
    t.say_as_stranger(&code).await;
    wait_for("the new phone", || async { (!t.sent(STRANGER).await.is_empty()).then_some(()) }).await;
    let (old, new) = (t.sent(OWNER).await.len(), t.sent(STRANGER).await.len());
    let id = run["id"].as_str().unwrap();
    t.core.claude.decide(&t.core, id, run["approvals"][0]["id"].as_str().unwrap(), "allow").await.unwrap();
    wait_for("the run ends", || async { (t.runs()[0]["state"] == "idle").then_some(()) }).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((t.sent(OWNER).await.len(), t.sent(STRANGER).await.len()), (old, new));
    t.core.claude.shutdown().await;
}

/// The name in one message and the value in the next, or in the file, would get past the filter.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_answer_hides_secrets_wherever_it_is_cut() {
    let t = setup(true).await;
    let (_d, name, _) = t.project().await;
    t.say(&format!("/claude {name} {} **DB_PASSWORD:** hunter2hunter2 end", "x".repeat(4000))).await;
    t.done(1).await;
    t.last_to("hidden", |m| text(m).contains("[hidden]")).await;
    assert!(t.all_sent().await.iter().all(|m| !m.to_string().contains("hunter2")));
    t.core.claude.shutdown().await;
}

/// Notion with the user's own view filter, two repos and projects that share a word.
async fn full(t: &T) -> tempfile::TempDir {
    let token = t.fakes.control("notion/token", json!({})).await;
    t.core.secrets.set("notion.token", token.as_str().unwrap()).unwrap();
    let mapping = json!({ "tasks": { "dataSourceId": "11111111-1111-4111-8111-111111111111", "title": "title", "status": "p-status",
        "assignee": "p-assignee", "due": "p-due", "project": "p-project", "difficulty": "p-diff", "taskId": "p-id" } });
    assert_eq!(call(&t.core, "PUT", "/tasks/mapping", Some(mapping)).await.0, 200);
    t.core.notion.sync(&t.core, true).await.unwrap();
    let d = tempfile::tempdir().unwrap();
    for n in ["Acme Api", "Acme Web", "shop"] {
        let p = d.path().join(n);
        std::fs::create_dir(&p).unwrap();
        assert!(std::process::Command::new("git").args(["init", "-q"]).current_dir(&p).status().unwrap().success());
        let body = json!({ "path": dunce::canonicalize(&p).unwrap().to_string_lossy() });
        assert_eq!(call(&t.core, "POST", "/repos", Some(body.clone())).await.0, 200);
        assert_eq!(call(&t.core, "POST", "/claude/projects", Some(body)).await.0, 201);
    }
    d
}

async fn person_filter(t: &T, user: &str) {
    let f = json!({ "on": true, "conds": [{ "kind": "person", "propId": "p-assignee", "userIds": [user] }] });
    assert_eq!(call(&t.core, "PUT", "/tasks/filter", Some(f)).await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_changes_its_status_with_two_taps() {
    let t = setup(true).await;
    let _d = full(&t).await;
    person_filter(&t, "aaaaaaaa-0000-4000-8000-000000000001").await;
    t.say("/tasks").await;
    let list = t.last_to("list", |m| text(m).starts_with("🗂 Tasks in progress: 2")).await;
    // The ones not in progress are a tap away.
    t.press(&list, "All tasks (4)").await;
    let all = t.last_to("all", |m| text(m).starts_with("📋 All tasks: 4 · page 1/1")).await;
    t.press(&all, "Fix login redirect").await;
    let todo = t.last_to("another task", |m| text(m).contains("Status: Not started")).await;
    t.press(&todo, "Tasks in progress").await;
    t.press(&list, "Refactor auth").await;
    let open = t.last_to("statuses", |m| text(m).contains("Status: In progress")).await;
    assert!(open["keyboard"].to_string().contains("✅ In progress"));
    t.press(&open, "Done").await;
    let done = t.last_to("changed", |m| m["method"] == "editMessageText" && text(m).starts_with("✅ DEV-") && text(m).ends_with("→ Done")).await;
    t.press(&done, "Tasks in progress").await;
    t.last_to("one left", |m| text(m).starts_with("🗂 Tasks in progress: 1")).await;

    // Typed: the number alone is enough, a missing or unclear status comes as buttons.
    let id = text(&done).split_whitespace().nth(1).unwrap().to_string();
    let number = id.rsplit('-').next().unwrap();
    t.say(&format!("/task {number} doing")).await;
    t.last_to("typed", |m| text(m).ends_with("→ In progress")).await;
    t.say(&format!("/task {} shipped", id.to_lowercase())).await;
    t.last_to("unclear", |m| text(m).starts_with("Which status is \"shipped\"?") && m["keyboard"].to_string().contains("Review")).await;
    t.say("/task DEV-9999 done").await;
    t.last_to("not found", |m| text(m) == "Task DEV-9999 not found" && m["keyboard"].is_array()).await;

    // Somebody else's tasks are not the user's: the filter of the Tasks page counts here too.
    person_filter(&t, "aaaaaaaa-0000-4000-8000-000000000002").await;
    t.say("/tasks").await;
    t.last_to("none", |m| text(m) == "🗂 Tasks in progress: 0" && m["keyboard"].as_array().is_none_or(Vec::is_empty)).await;
    t.say("/today").await;
    t.last_to("none today", |m| text(m).contains("🗂 Tasks in progress: 0")).await;
}

/// The user's rule: nobody but the lead touches these, from the phone neither.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_of_the_lead_has_no_buttons() {
    let t = setup(true).await;
    let _d = full(&t).await;
    t.say("/tasks").await;
    let before = t.last_to("list", |m| text(m).starts_with("🗂 Tasks in progress: 2")).await;
    t.core.db.put_setting(devhub_core::envfile::LOCKED_KEY, &json!(["REVIEW"])).unwrap();
    t.say("/tasks").await;
    let list = t.last_to("list again", |m| text(m).starts_with("🗂 Tasks in progress: 2") && m["messageId"] != before["messageId"]).await;
    assert!(text(&list).contains("Add export to CSV (Review)"));
    assert!(!list["keyboard"].to_string().contains("Add export"), "{list}");
    // Its button from before the rule leads to the refusal, and no other task can be moved there.
    t.press(&before, "Add export").await;
    let no = t.last_to("refused", |m| text(m).contains("🔒") && text(m).contains("lead's")).await;
    assert!(!no["keyboard"].to_string().contains("Done"));
    t.press(&list, "Refactor auth").await;
    let open = t.last_to("statuses", |m| text(m).contains("Change it to:")).await;
    assert!(!open["keyboard"].to_string().contains("Review"));
    let id = text(&open).split_whitespace().nth(1).unwrap().to_string();
    t.say(&format!("/task {id} review")).await;
    t.last_to("refused typed", |m| text(m).starts_with("❌") && text(m).contains("lead's")).await;
    let calls = t.fakes.control("notion/calls", json!({})).await.to_string();
    assert!(!calls.contains("PATCH"), "nothing was written: {calls}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repo_is_picked_with_a_tap() {
    let t = setup(true).await;
    let _d = full(&t).await;
    t.say("/git").await;
    let m = t.last_to("repos", |m| text(m) == "📦 Which repo?").await;
    assert_eq!(m["keyboard"].as_array().unwrap().len(), 3);
    t.press(&m, "Acme Web").await;
    let one = t.last_to("status", |m| text(m).starts_with("📦 Acme Web\nbranch:")).await;
    t.press(&one, "Repos").await;
    t.last_to("back", |m| m["method"] == "editMessageText" && text(m) == "📦 Which repo?").await;
    // A part of a name that two repos have is not guessed.
    t.say("/git acme").await;
    t.last_to("two", |m| text(m) == "📦 Which repo?" && m["keyboard"].as_array().is_some_and(|k| k.len() == 2)).await;
    t.say("/repo SHOP").await;
    t.last_to("shop", |m| text(m).starts_with("📦 shop\n")).await;
    t.say("/git nope").await;
    t.last_to("not found", |m| text(m).starts_with("Repo \"nope\" not found") && m["keyboard"].is_array()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_never_starts_in_a_guessed_project() {
    let t = setup(true).await;
    let _d = full(&t).await;
    // The whole name, spaces and all.
    t.say("/claude acme web fix the header").await;
    t.last_to("answer", |m| text(m).starts_with("✅ Done · Acme Web · fix the header")).await;
    // Two could be meant, or none: a tap says which, and the words wait for it.
    for (i, line) in ["acme add a test", "hop over the failing test"].into_iter().enumerate() {
        t.say(&format!("/claude {line}")).await;
        let ask = t.last_to("which", |m| text(m).starts_with("Which project is this message for?") && text(m).contains(&format!("“{line}”"))).await;
        assert_eq!(t.runs().len(), 1 + i, "nothing starts before the tap");
        t.press(&ask, "shop").await;
        t.done(2 + i).await;
        t.last_to("there", |m| text(m).starts_with(&format!("✅ Done · shop · {line}"))).await;
    }
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mistyped_command_is_understood_or_gets_a_hint() {
    let t = setup(true).await;
    let _d = full(&t).await;
    t.say("/session").await;
    t.last_to("sessions", |m| text(m).starts_with("💬 Choose a Claude session")).await;
    t.say("/sesions").await;
    t.last_to("hint", |m| text(m).contains("did you mean /sessions ?")).await;
    t.say("/abcdefgh").await;
    t.last_to("no hint", |m| text(m) == "Unknown command /abcdefgh · type /help").await;
    t.say("/mode fast").await;
    let m = t.last_to("modes", |m| text(m).starts_with("There is no mode \"fast\"")).await;
    t.press(&m, "Plan only").await;
    t.last_to("plan", |m| text(m).contains("✅ Plan only")).await;
    t.say("/mode ask first").await;
    t.last_to("by its name", |m| text(m).contains("✅ Ask first")).await;
    assert_eq!(t.core.db.setting("telegram.state").unwrap().unwrap()["mode"], "default");
    // Still no way to a mode without questions.
    t.say("/mode bypassPermissions").await;
    t.last_to("never", |m| text(m).starts_with("There is no mode \"bypassPermissions\"")).await;
    assert_eq!(t.core.db.setting("telegram.state").unwrap().unwrap()["mode"], "default");
}
