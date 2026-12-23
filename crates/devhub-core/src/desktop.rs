//! What the desktop shell shows outside the page: the next meeting in the tray and a native
//! reminder 5 minutes before a meeting starts, straight from the core. Pure parts are separate so
//! they are tested without Tauri.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use chrono::{Datelike, Local, TimeZone, Timelike};
use serde::Serialize;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::api::model::js_take;
use crate::{Core, Request};

const REMIND_BEFORE_MS: i64 = 5 * 60_000;
const TICK: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrayNext {
    pub id: String,
    pub title: String,
    /// ISO start / end.
    pub start: String,
    pub end: String,
    /// Short text for the menu bar, e.g. "10:00 Daily standup".
    pub label: String,
    /// Only a validated https://meet.google.com link.
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notify {
    pub id: String,
    pub title: String,
    pub body: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Signal {
    Tray(Option<TrayNext>),
    Notify(Notify),
}

#[derive(Debug, Clone)]
struct Ev {
    id: String,
    title: String,
    start: String,
    end: String,
    start_ms: i64,
    end_ms: i64,
    meet: Option<String>,
}

fn ms(iso: &str) -> Option<i64> {
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(iso) {
        return Some(d.timestamp_millis());
    }
    // A bare date (all-day) is UTC midnight, like JS `Date.parse`.
    let d = chrono::NaiveDate::parse_from_str(iso.get(..10)?, "%Y-%m-%d").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

/// Meetings that count: timed, not declined.
fn events(cal: &Value) -> Vec<Ev> {
    if cal["connected"] != Value::Bool(true) {
        return vec![];
    }
    cal["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|e| e["allDay"] != Value::Bool(true) && e["myStatus"] != "declined")
                .filter_map(|e| {
                    let start = e["start"].as_str()?.to_string();
                    let end = e["end"].as_str()?.to_string();
                    Some(Ev {
                        id: e["id"].as_str()?.to_string(),
                        title: e["title"].as_str().unwrap_or("").to_string(),
                        start_ms: ms(&start)?,
                        end_ms: ms(&end)?,
                        start,
                        end,
                        meet: e["meetUrl"].as_str().filter(|u| is_meet_url(u)).map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Only real Google Meet links may be opened from outside the page.
pub fn is_meet_url(u: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)^https://meet\.google\.com/[a-z0-9-]+(\?[\w=&.-]*)?$").unwrap());
    RE.is_match(u)
}

fn one_line(s: &str, max: usize) -> String {
    js_take(s.split_whitespace().collect::<Vec<_>>().join(" ").as_str(), max)
}

fn local(ms: i64) -> chrono::DateTime<Local> {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now)
}

fn hhmm(ms: i64) -> String {
    let d = local(ms);
    format!("{:02}:{:02}", d.hour(), d.minute())
}

/// "In a meeting · X", "10:00 X", "Tomorrow 10:00 X" or "Wed 10:00 X" (local time; Thai when
/// the app language is Thai).
pub fn tray_label(title: &str, start_ms: i64, now_ms: i64) -> String {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const DAYS_TH: [&str; 7] = ["จ.", "อ.", "พ.", "พฤ.", "ศ.", "ส.", "อา."];
    let name = one_line(title, 40);
    if start_ms <= now_ms {
        return crate::tr!("In a meeting · {name}", "กำลังประชุม · {name}");
    }
    let (d, n) = (local(start_ms).date_naive(), local(now_ms).date_naive());
    if d == n {
        return format!("{} {name}", hhmm(start_ms));
    }
    if Some(d) == n.succ_opt() {
        return crate::tr!("Tomorrow {} {name}", "พรุ่งนี้ {} {name}", hhmm(start_ms));
    }
    let days = if crate::i18n::is_th() { DAYS_TH } else { DAYS };
    format!("{} {} {name}", days[local(start_ms).weekday().num_days_from_monday() as usize], hhmm(start_ms))
}

/// The next meeting that has not ended (in progress counts).
fn next(evs: &[Ev], now_ms: i64) -> Option<TrayNext> {
    let e = evs.iter().filter(|e| e.end_ms > now_ms).min_by_key(|e| e.start_ms)?;
    let title = if e.title.is_empty() { crate::i18n::t("(no title)", "(ไม่มีชื่อ)") } else { &e.title };
    Some(TrayNext {
        id: e.id.clone(),
        title: one_line(title, 80),
        start: e.start.clone(),
        end: e.end.clone(),
        label: tray_label(title, e.start_ms, now_ms),
        url: e.meet.clone(),
    })
}

/// Tray and reminder state between ticks.
#[derive(Default)]
pub struct Bridge {
    fired: HashSet<String>,
    last_tray: Option<Option<TrayNext>>,
}

impl Bridge {
    /// What changed since the last tick, from the `GET /calendar/state` JSON.
    pub fn tick(&mut self, cal: &Value, now_ms: i64) -> Vec<Signal> {
        let evs = events(cal);
        let mut out = vec![];
        let tray = next(&evs, now_ms);
        if self.last_tray.as_ref() != Some(&tray) {
            self.last_tray = Some(tray.clone());
            out.push(Signal::Tray(tray));
        }
        for e in &evs {
            let t = e.start_ms - now_ms;
            if t > 0 && t <= REMIND_BEFORE_MS && self.fired.insert(e.id.clone()) {
                let title = if e.title.is_empty() { crate::i18n::t("(no title)", "(ไม่มีชื่อ)") } else { &e.title };
                out.push(Signal::Notify(Notify {
                    id: e.id.clone(),
                    title: crate::i18n::t("Meeting starting soon", "ประชุมกำลังจะเริ่ม").into(),
                    body: crate::tr!("{} starts at {} (in 5 min)", "{} เริ่ม {} (อีก 5 นาที)", one_line(title, 120), hhmm(e.start_ms)),
                    url: e.meet.clone(),
                }));
            }
        }
        out
    }
}

/// Runs the bridge every 20 s and whenever the calendar changes, until `cancel`.
pub fn start(core: &Arc<Core>, cancel: CancellationToken, sink: impl Fn(Signal) + Send + Sync + 'static) {
    let core = core.clone();
    tokio::spawn(async move {
        let mut rx = core.events.subscribe();
        let mut bridge = Bridge::default();
        let mut timer = tokio::time::interval(TICK);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = timer.tick() => {}
                ev = rx.recv() => match ev {
                    Ok(ev) if ev["type"] == "calendar.changed" => {}
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
            }
            let req = Request { method: "GET".into(), path: "/calendar/state".into(), body: Default::default() };
            let r = Box::pin(core.handle(req)).await;
            let Some(cal) = r.json.filter(|_| r.status == 200) else {
                continue;
            };
            for s in bridge.tick(&cal, chrono::Utc::now().timestamp_millis()) {
                sink(s);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn iso(ms: i64) -> String {
        chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339()
    }

    #[test]
    fn next_meeting_and_reminders() {
        let now = Local.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap().timestamp_millis();
        let m = 60_000;
        let cal = json!({ "connected": true, "events": [
            { "id": "allday", "title": "Holiday", "start": "2026-12-16", "end": "2026-12-17", "allDay": true },
            { "id": "declined", "title": "No", "start": iso(now + 2 * m), "end": iso(now + 30 * m), "myStatus": "declined" },
            { "id": "standup", "title": "Daily   standup\n", "start": iso(now + 4 * m), "end": iso(now + 19 * m),
              "meetUrl": "https://meet.google.com/abc-defg-hij" },
            { "id": "later", "title": "Review", "start": iso(now + 90 * m), "end": iso(now + 120 * m),
              "meetUrl": "https://evil.example/meet.google.com/x" },
        ]});
        let mut b = Bridge::default();
        let s = b.tick(&cal, now);
        let Signal::Tray(Some(t)) = &s[0] else { panic!("{s:?}") };
        assert_eq!(t.id, "standup");
        assert_eq!(t.label, "09:04 Daily standup");
        assert_eq!(t.url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));
        let Signal::Notify(n) = &s[1] else { panic!("{s:?}") };
        assert_eq!(n.body, "Daily standup starts at 09:04 (in 5 min)");
        assert_eq!(s.len(), 2);
        // Same state → nothing new; a reminder fires once.
        assert!(b.tick(&cal, now + 1000).is_empty());
        // In progress, then over → the next one, whose bad link is dropped.
        let s = b.tick(&cal, now + 5 * m);
        let Signal::Tray(Some(t)) = &s[0] else { panic!() };
        assert_eq!(t.label, "In a meeting · Daily standup");
        let s = b.tick(&cal, now + 20 * m);
        let Signal::Tray(Some(t)) = &s[0] else { panic!() };
        assert_eq!((t.id.as_str(), t.url.clone()), ("later", None));
        // Disconnected → empty tray.
        assert_eq!(b.tick(&json!({ "connected": false }), now), vec![Signal::Tray(None)]);
    }

    #[test]
    fn labels() {
        let now = Local.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap().timestamp_millis(); // Wednesday
        let at = |d: u32, h: u32| Local.with_ymd_and_hms(2026, 12, d, h, 30, 0).unwrap().timestamp_millis();
        assert_eq!(tray_label("A", at(16, 10), now), "10:30 A");
        assert_eq!(tray_label("A", at(17, 10), now), "Tomorrow 10:30 A");
        assert_eq!(tray_label("A", at(18, 10), now), "Fri 10:30 A");
        assert_eq!(tray_label("A", at(20, 10), now), "Sun 10:30 A");
        assert!(is_meet_url("https://meet.google.com/abc-defg-hij?authuser=0"));
        assert!(!is_meet_url("http://meet.google.com/abc"));
        assert!(!is_meet_url("https://meet.google.com.evil.test/abc"));
    }
}
