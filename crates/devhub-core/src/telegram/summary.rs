//! The sprint summary: on the last working day of a sprint, at a time the user picks, the bot sends
//! them their own points (the text of "Points summary for your lead"). A moment missed while the
//! computer was off or asleep is made up for as soon as DevHub runs again, once per sprint.
//!
//! The clock here (`run`) also sends the daily report (`daily.rs`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{bot, daily, Outcome, Telegram};
use crate::dates::now_ms;
use crate::i18n;
use crate::Core;

const KEY: &str = "telegram.sprintSummary";
/// Fresh data first, but never wait long for it: the summary has a time to keep.
const REFRESH_MAX: Duration = Duration::from_secs(45);
/// A sleeping computer wakes for some 20 seconds now and then (macOS "Power Nap"). Claude needs
/// longer to write the daily report, so it waits until the computer stays awake.
const AWAKE_MS: i64 = 45_000;
/// A tick this much late: the computer slept.
const LATE_MS: i64 = 10_000;
const RETRY_FIRST_MS: i64 = 60_000;
const RETRY_MAX_MS: i64 = 30 * 60_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub on: bool,
    /// Local time, "HH:MM".
    pub time: String,
    /// When it was turned on ("YYYY-MM-DD HH:MM"): sprints that ended before are not sent.
    since: String,
    /// Numbers of the last sprints sent.
    sent: Vec<i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: false, time: "17:00".into(), since: String::new(), sent: vec![] }
    }
}

/// What was last looked at, so a tick with nothing new costs nothing.
#[derive(Default)]
pub struct Memo {
    /// (day, past the time of day): points are worked out again only when this changes.
    looked: Option<(String, bool)>,
    retry_at: i64,
    wait: i64,
}

#[derive(Default)]
pub struct State {
    sprint: Mutex<Memo>,
    daily: Mutex<Memo>,
    /// One daily report at a time, so a day can never go out twice.
    pub(super) one: tokio::sync::Mutex<()>,
}

impl State {
    /// Look again at the next tick: a setting changed.
    pub(super) fn reset(&self) {
        *self.sprint.lock().unwrap() = Memo::default();
        *self.daily.lock().unwrap() = Memo::default();
    }
}

fn load(core: &Core) -> Settings {
    core.db.setting(KEY).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

fn save(core: &Core, s: &Settings) {
    let _ = core.db.put_setting(KEY, &serde_json::to_value(s).unwrap_or_default());
}

pub(super) fn valid_time(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && s[..2].parse::<u8>().is_ok_and(|h| h < 24 && b[0].is_ascii_digit())
        && s[3..].parse::<u8>().is_ok_and(|m| m < 60 && b[3].is_ascii_digit())
}

/// "YYYY-MM-DD HH:MM" on the user's clock; these compare as text.
pub(super) fn now() -> String {
    let n = crate::dates::now_local();
    format!("{} {:02}:{:02}", crate::local_today(), n.hour(), n.minute())
}

/// When a sprint's summary goes out; none when the user works on no day of it.
fn due(points: &Value, s: &Settings) -> Option<String> {
    Some(format!("{} {}", points["lastWorkDay"].as_str()?, s.time))
}

fn number(points: &Value) -> i64 {
    points["sprint"]["number"].as_i64().unwrap_or(0)
}

pub(super) async fn refresh(core: &Arc<Core>) {
    let c = core.clone();
    // In its own task: a sync that takes too long goes on, the summary does not wait for it.
    let job = tokio::spawn(async move {
        let _ = tokio::join!(c.notion.sync(&c, false), c.calendar.sync(&c, false), crate::dashboard::scan(&c, true));
    });
    let _ = tokio::time::timeout(REFRESH_MAX, job).await;
}

async fn send(core: &Arc<Core>, points: &Value) -> Result<Outcome, String> {
    let chat = core.telegram.st(core).paired_chat_id.ok_or(i18n::t("No phone is paired", "ยังไม่ได้จับคู่มือถือ"))?;
    bot::reply(core, chat, points["summary"].as_str().unwrap_or(""), None).await?;
    Ok(Outcome::ok(format!("Sprint {} · {} pt", number(points), points["total"])))
}

pub(super) fn log(core: &Core, what: &str, o: &Outcome) {
    let user = core.telegram.st(core).paired_user_id.unwrap_or(0);
    Telegram::add_log(core, user, what, o);
}

fn name() -> &'static str {
    i18n::t("(sprint summary)", "(สรุป sprint)")
}

/// Sends every summary whose moment has come and that was not sent yet (this sprint's and, after
/// a weekend with the computer off, the one before).
#[doc(hidden)]
pub async fn check(core: &Arc<Core>, now: &str) -> Result<(), String> {
    let mut fresh = false;
    for offset in [-1, 0] {
        let s = load(core);
        let is_due = |p: &Value| {
            due(p, &s).is_some_and(|d| d.as_str() <= now && d >= s.since) && !s.sent.contains(&number(p))
        };
        let mut p = crate::dashboard::my_points(core, offset).await?;
        if !s.on || !is_due(&p) {
            continue;
        }
        if !fresh {
            refresh(core).await;
            fresh = true;
            p = crate::dashboard::my_points(core, offset).await?;
            // A leave day entered a moment ago can move the last working day.
            if !is_due(&p) {
                continue;
            }
        }
        let o = send(core, &p).await?;
        let mut s = load(core);
        s.sent.push(number(&p));
        let old = s.sent.len().saturating_sub(5);
        s.sent.drain(..old);
        save(core, &s);
        log(core, name(), &o);
    }
    Ok(())
}

pub async fn run(core: Arc<Core>, cancel: CancellationToken) {
    let clock = &core.telegram.clock;
    clock.reset();
    let mut woke = 0;
    loop {
        let before = now_ms();
        // Short sleeps on purpose: a long one would not notice that the computer slept.
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(core.telegram.opts.tick) => {}
        }
        woke = woke_at(woke, before, core.telegram.opts.tick.as_millis() as i64, now_ms());
        if core.telegram.st(&core).paired_chat_id.is_none() {
            continue;
        }
        let now = now();
        let s = load(&core);
        if s.on && worth_a_look(&clock.sprint, &now, &s.time) {
            tokio::select! {
                _ = cancel.cancelled() => return,
                r = check(&core, &now) => done(&core, &clock.sprint, &now, &s.time, name(), r),
            }
        }
        let d = daily::load(&core);
        if d.on && now_ms() - woke >= AWAKE_MS && worth_a_look(&clock.daily, &now, &d.time) {
            tokio::select! {
                _ = cancel.cancelled() => return,
                r = daily::check(&core, &now) => done(&core, &clock.daily, &now, &d.time, daily::name(), r),
            }
        }
    }
}

/// When the computer last woke up, after a tick from `before` to `now`.
fn woke_at(last: i64, before: i64, tick: i64, now: i64) -> i64 {
    if now - before > tick + LATE_MS {
        now
    } else {
        last
    }
}

fn worth_a_look(memo: &Mutex<Memo>, now: &str, time: &str) -> bool {
    let m = memo.lock().unwrap();
    m.looked.as_ref() != Some(&(now[..10].to_string(), &now[11..] >= time)) && m.retry_at <= now_ms()
}

/// Remembers how a look went. A failed one is tried again, less and less often; the log says it once.
fn done(core: &Core, memo: &Mutex<Memo>, now: &str, time: &str, what: &str, r: Result<(), String>) {
    let first = {
        let mut m = memo.lock().unwrap();
        let first = m.wait == 0;
        if r.is_ok() {
            *m = Memo { looked: Some((now[..10].to_string(), &now[11..] >= time)), ..Default::default() };
        } else {
            m.wait = (m.wait * 2).clamp(RETRY_FIRST_MS, RETRY_MAX_MS);
            m.retry_at = now_ms() + m.wait;
        }
        first
    };
    if let (true, Err(e)) = (first, r) {
        log(core, what, &Outcome::error(e));
    }
}

/// What the Telegram page shows: the switch, and when the next summary goes out.
pub async fn view(core: &Core) -> Value {
    let s = load(core);
    let now = now();
    let (mut next, mut problem) = (Value::Null, Value::Null);
    for offset in [0, 1] {
        match crate::dashboard::my_points(core, offset).await {
            Ok(p) => {
                let waiting = due(&p, &s).filter(|d| *d > now && !s.sent.contains(&number(&p)));
                if waiting.is_some() {
                    next = json!({ "sprint": number(&p), "date": p["lastWorkDay"] });
                    break;
                }
            }
            Err(e) => {
                problem = json!(e);
                break;
            }
        }
    }
    json!({ "on": s.on, "time": s.time, "next": next, "problem": problem })
}

pub async fn put(core: &Core, body: &Value) -> Option<Value> {
    let (on, time) = (body["on"].as_bool()?, body["time"].as_str().filter(|t| valid_time(t))?);
    let mut s = load(core);
    if on && !s.on {
        s.since = now();
    }
    s.on = on;
    s.time = time.into();
    save(core, &s);
    core.telegram.clock.reset();
    Some(view(core).await)
}

/// "Send now": this sprint's points so far. The one on the last working day still comes.
pub async fn send_now(core: &Arc<Core>) -> Result<(), String> {
    refresh(core).await;
    let r = async { send(core, &crate::dashboard::my_points(core, 0).await?).await }.await;
    let o = r.as_ref().map_or_else(|e| Outcome::error(e.clone()), |o| Outcome::ok(o.detail.clone()));
    log(core, name(), &o);
    r.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_tick_means_the_computer_slept() {
        assert_eq!(woke_at(0, 1_000, 15_000, 16_300), 0);
        assert_eq!(woke_at(0, 1_000, 15_000, 900_000), 900_000);
        assert_eq!(woke_at(900_000, 900_000, 15_000, 915_000), 900_000);
    }

    #[test]
    fn times() {
        for ok in ["00:00", "17:00", "23:59"] {
            assert!(valid_time(ok), "{ok}");
        }
        for bad in ["", "24:00", "17:60", "7:00", "17:0", "+7:00", "17:+1", "17-00", "17:00:00", "ก:00", "1ก:0"] {
            assert!(!valid_time(bad), "{bad}");
        }
    }
}
