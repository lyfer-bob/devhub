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
async fn answers_commands_and_refuses_bypass() {
    let t = setup(true).await;
    t.say("/help").await;
    t.last_to("help", |m| text(m).starts_with("DevHub commands")).await;

    t.say("/mode bypassPermissions").await;
    t.last_to("mode refused", |m| text(m).contains("DevHub never allows bypassPermissions")).await;
    t.say("/mode plan").await;
    let ask = t.last_to("mode confirm", |m| m["keyboard"].is_array() && text(m).contains("plan")).await;
    t.tap(&button(&ask, 0, 0), ask["messageId"].as_i64().unwrap()).await;
    t.last_to("mode set", |m| m["method"] == "editMessageText" && text(m).contains("permission mode = plan")).await;

    t.say("/nope").await;
    t.last_to("unknown", |m| text(m).contains("Unknown command")).await;
    t.say("/task").await;
    t.last_to("task usage", |m| text(m).starts_with("Usage: /task")).await;
    t.say("/git").await;
    t.last_to("git", |m| text(m).contains("No repos yet")).await;
    t.say("/today").await;
    t.last_to("today", |m| text(m).contains("Google Calendar is not connected")).await;
    t.say("hello").await;
    t.last_to("plain", |m| text(m) == "Type /help to see the commands").await;

    let log = t.log_has("mode log", |l| l["command"] == "/mode bypassPermissions").await;
    assert_eq!(log["result"], "error");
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

    t.say(&format!("/claude {name} bash git push origin main")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐") && m["keyboard"].is_array()).await;
    assert!(text(&ask).contains("dangerous"));
    assert!(text(&ask).contains("git push origin main"));
    // Bash has no "allow for the session" button.
    assert_eq!(ask["keyboard"].as_array().unwrap().len(), 1);
    let mid = ask["messageId"].as_i64().unwrap();
    // Allow → second confirmation, then confirm.
    t.tap(&button(&ask, 0, 0), mid).await;
    let again = t
        .last_to("second confirmation", |m| m["method"] == "editMessageText" && text(m).starts_with("⚠️ Dangerous command"))
        .await;
    // An old button cannot be replayed.
    t.tap(&button(&ask, 0, 0), mid).await;
    t.last_to("expired", |m| text(m) == "This button has expired").await;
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
    t.last_to("sessions", |m| text(m).starts_with("Latest Claude sessions")).await;
    t.say("/stop").await;
    t.last_to("stop", |m| text(m).contains("No Claude run started from Telegram is working")).await;
    t.say("/claude nope do it").await;
    t.last_to("unknown project", |m| text(m).contains("Project \"nope\" not found")).await;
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

    t.say(&format!("/claude {name} bash ls")).await;
    let ask = t.last_to("approval", |m| text(m).starts_with("🔐") && m["keyboard"].is_array()).await;
    assert!(!text(&ask).contains("dangerous"));
    t.tap(&button(&ask, 0, 1), ask["messageId"].as_i64().unwrap()).await;
    t.last_to("denied", |m| m["method"] == "editMessageText" && text(m).starts_with("❌ Deny")).await;
    t.last_to("final", |m| text(m).starts_with("✅ Done")).await;

    // Answered in the app → the phone's buttons are closed.
    t.say("bash pwd").await;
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
    t.say(&format!("/claude {name} bash git push origin main")).await;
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
    // Three options (Claude's pick starred) and "skip"; no Allow.
    assert_eq!(kb.len(), 4, "{ask}");
    assert_eq!(kb[0][0]["text"], "⭐ release-2.4");
    assert_eq!(kb[1][0]["text"], "next-major");
    assert_eq!(kb[3][0]["text"], "Skip");
    assert!(!ask.to_string().contains("Allow"));
    let mid = ask["messageId"].as_i64().unwrap();
    t.tap(&button(&ask, 1, 0), mid).await;
    t.last_to("answered", |m| m["method"] == "editMessageText" && text(m).starts_with("✅ next-major")).await;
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

    // Several questions can't be answered with one tap: the phone says so and offers skip only.
    t.say("ask many").await;
    let many = t.last_to("question 2", |m| text(m).contains("several questions") && m["keyboard"].is_array()).await;
    assert_eq!(many["keyboard"].as_array().unwrap().len(), 1);
    assert_eq!(many["keyboard"][0][0]["text"], "Skip");
    t.core.claude.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_messages_change_nothing_and_a_busy_telegram_gets_the_message_later() {
    let t = setup(true).await;
    // Sent an hour ago, while the computer was off.
    for text in ["/claude api-server delete the old files", "/resume abcdef12 go on", "/task DEV-141 done", "yes, do it"] {
        let before = t.sent(OWNER).await.len();
        t.fakes.control("telegram/say", json!({ "text": text, "secondsAgo": 3600 })).await;
        let m = wait_for("refusal", || async { t.sent(OWNER).await.get(before).cloned() }).await;
        assert!(self::text(&m).contains("Not done"), "{m}");
    }
    assert!(t.core.claude.list_runs().is_empty());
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
