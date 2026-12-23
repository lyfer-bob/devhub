//! Leave and BD days read from Google Calendar (same rules as
//! packages/shared/src/calendar-leave.ts): events like "Bob - Leave" or "Sick leave (half day)"
//! that belong to the user (their name in the title, or an event they created themselves).

use std::sync::LazyLock;

use jiff::ZonedDateTime;
use regex::Regex;
use serde_json::Value;

use super::rules::DayMap;
use crate::dates;

pub struct Me {
    /// Signed-in Google account(s).
    pub emails: Vec<String>,
    /// Names / nicknames the team writes in leave events, e.g. "Bob".
    pub names: Vec<String>,
    /// Look at the names only: another person's leave in the user's calendar.
    pub titles_only: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CalLeave {
    pub kind: String,
    pub half: bool,
    pub title: String,
}

// JS `\b` is ASCII-only: `(?-u:\b)` keeps the same meaning next to Thai letters.
static LEAVE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)leave(?-u:\b)|(?-u:\b)day[ -]?off(?-u:\b)|(?-u:\b)wfh-?leave(?-u:\b)|ลา(ป่วย|กิจ|พักร้อน|งาน|คลอด|บวช)|วันลา").unwrap()
});
static HALF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)half(?-u:\b)|ครึ่ง|(?-u:\b)morning(?-u:\b)|(?-u:\b)afternoon(?-u:\b)|ช่วงเช้า|ช่วงบ่าย|(?-u:\b)(am|pm)(?-u:\b)").unwrap()
});
static BD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b)BD(?-u:\b)").unwrap());
static BREAK_DOWN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)break[ -]?down(?-u:\b)").unwrap());
static SICK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)sick|ป่วย").unwrap());
static ANNUAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)annual|vacation|holiday|พักร้อน").unwrap());
static PERSONAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)personal|business|errand|กิจ").unwrap());
/// A timed leave this long or shorter counts as half a day.
const HALF_MAX_H: f64 = 5.0;

/// "Bob" matches "Bob - Leave" and "bob leave" but not "Bobby leave".
pub fn title_names(title: &str, names: &[String]) -> bool {
    names
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .any(|n| {
            Regex::new(&format!(
                r"(?i)(^|[^\p{{L}}\p{{N}}]){}($|[^\p{{L}}\p{{N}}])",
                regex::escape(n)
            ))
            .is_ok_and(|re| re.is_match(title))
        })
}

fn s<'a>(e: &'a Value, k: &str) -> &'a str {
    e[k].as_str().unwrap_or("")
}

/// The user owns an event: they organise it, or it has no guests (their own calendar).
fn owned_by_me(e: &Value, me: &Me) -> bool {
    let att = e["attendees"].as_array().cloned().unwrap_or_default();
    if att.is_empty() {
        return true;
    }
    let emails: Vec<String> = me.emails.iter().map(|x| x.to_lowercase()).collect();
    att.iter().any(|a| {
        a["organizer"] == true
            && (a["self"] == true
                || a["email"]
                    .as_str()
                    .is_some_and(|m| emails.contains(&m.to_lowercase())))
    })
}

pub fn leave_type(title: &str) -> &'static str {
    if SICK.is_match(title) {
        "Sick leave"
    } else if ANNUAL.is_match(title) {
        "Annual leave"
    } else if PERSONAL.is_match(title) {
        "Personal leave"
    } else {
        "Leave"
    }
}

fn instant(v: &str, all_day: bool) -> Option<ZonedDateTime> {
    if all_day {
        dates::local_midnight(dates::leading_day(v)?)
    } else {
        dates::parse_instant(v).map(dates::to_local)
    }
}

/// Weekdays (local) covered by an event; all-day end dates are exclusive.
fn weekdays(e: &Value) -> Vec<String> {
    let all_day = e["allDay"] == true;
    let (Some(start), Some(end)) = (
        instant(s(e, "start"), all_day),
        instant(s(e, "end"), all_day),
    ) else {
        return vec![];
    };
    let end = end.datetime();
    let midnight = |d: jiff::civil::Date| d.at(0, 0, 0, 0);
    let mut out = Vec::new();
    let mut d = start.date();
    for _ in 0..60 {
        if !(midnight(d) < end || out.is_empty()) {
            break;
        }
        let wd = d.weekday().to_sunday_zero_offset();
        if wd != 0 && wd != 6 {
            out.push(d.to_string());
        }
        let Ok(next) = d.tomorrow() else { break };
        d = next;
        if !all_day && midnight(d) >= end {
            break;
        }
    }
    out
}

/// Date → the user's leave, from calendar events. Declined events are ignored.
pub fn calendar_leave(events: &[Value], me: &Me) -> DayMap<CalLeave> {
    let mut out: DayMap<CalLeave> = DayMap::new();
    for e in events {
        let title = s(e, "title");
        if !LEAVE_RE.is_match(title) || e["myStatus"] == "declined" {
            continue;
        }
        if !title_names(title, &me.names) && (me.titles_only || !owned_by_me(e, me)) {
            continue;
        }
        let all_day = e["allDay"] == true;
        let hours = match (instant(s(e, "start"), false), instant(s(e, "end"), false)) {
            (Some(a), Some(b)) if !all_day => b.duration_since(&a).as_millis() as f64 / 3_600_000.0,
            _ => 24.0,
        };
        let half = HALF_RE.is_match(title) || (!all_day && hours <= HALF_MAX_H);
        for day in weekdays(e) {
            // A full day wins over a half day on the same date.
            if out.get(&day).is_some_and(|p| !p.half) {
                continue;
            }
            out.insert(
                day,
                CalLeave {
                    kind: leave_type(title).into(),
                    half,
                    title: title.into(),
                },
            );
        }
    }
    out
}

/// Is this meeting title a Break Down day? With no keywords: "BD" or "Break Down" in it.
/// With keywords (DEVHUB_BD_KEYWORDS, e.g. the team's product): "BD" plus one of them.
pub fn is_bd(title: &str, keywords: &[String]) -> bool {
    let words: Vec<String> =
        keywords.iter().map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()).collect();
    if words.is_empty() {
        return BD_RE.is_match(title) || BREAK_DOWN_RE.is_match(title);
    }
    let lower = title.to_lowercase();
    BD_RE.is_match(title) && words.iter().any(|w| lower.contains(w.as_str()))
}

/// Date → title of a Break Down meeting that day (not declined).
pub fn calendar_bd(events: &[Value], keywords: &[String]) -> DayMap<String> {
    let mut out = DayMap::new();
    for e in events {
        let title = s(e, "title");
        if !is_bd(title, keywords) || e["myStatus"] == "declined" {
            continue;
        }
        for day in weekdays(e) {
            out.entry(day).or_insert_with(|| title.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn me() -> Me {
        Me {
            emails: vec!["me@example.com".into()],
            names: vec!["Bob".into()],
            titles_only: false,
        }
    }
    fn local(d: i8, h: i8) -> String {
        let at = jiff::civil::date(2026, 12, d).at(h, 0, 0, 0);
        at.to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string()
    }
    fn ev(title: &str, start: &str, end: &str, extra: Value) -> Value {
        let mut e = json!({ "id": format!("{title}{start}"), "title": title, "start": start, "end": end,
            "allDay": !start.contains('T'), "attendees": [], "myStatus": null });
        for (k, v) in extra.as_object().unwrap() {
            e[k] = v.clone();
        }
        e
    }
    fn guests(org: &str) -> Value {
        json!({ "attendees": [
            { "name": org, "email": org, "status": "accepted", "organizer": true, "self": false },
            { "name": "Developer team", "email": "dev@example.com", "status": "needsAction" } ] })
    }
    fn keys<T>(m: &DayMap<T>) -> Vec<&str> {
        m.keys().map(String::as_str).collect()
    }

    #[test]
    fn named_and_own_leave() {
        let m = calendar_leave(
            &[ev(
                "Bob - Leave",
                "2026-12-08",
                "2026-12-09",
                guests("hr@example.com"),
            )],
            &me(),
        );
        assert_eq!(
            m["2026-12-08"],
            CalLeave {
                kind: "Leave".into(),
                half: false,
                title: "Bob - Leave".into()
            }
        );
        let m = calendar_leave(
            &[
                ev(
                    "Vacation leave",
                    "2026-12-10",
                    "2026-12-11",
                    guests("ME@example.com"),
                ),
                ev(
                    "Sam (Sammy) Leave",
                    "2026-12-15",
                    "2026-12-16",
                    guests("sam@example.com"),
                ),
                ev(
                    "Bobby leave",
                    "2026-12-16",
                    "2026-12-17",
                    guests("x@example.com"),
                ),
            ],
            &me(),
        );
        assert_eq!(keys(&m), ["2026-12-10"]);
        assert_eq!(m["2026-12-10"].kind, "Annual leave");
    }

    #[test]
    fn half_days_ranges_and_declined() {
        let m = calendar_leave(
            &[
                ev(
                    "Bob leave (half day)",
                    "2026-12-01",
                    "2026-12-02",
                    json!({}),
                ),
                ev("Bob - Leave", &local(2, 13), &local(2, 17), json!({})),
                ev("Bob sick leave", &local(3, 9), &local(3, 18), json!({})),
            ],
            &me(),
        );
        assert!(m["2026-12-01"].half && m["2026-12-02"].half);
        assert_eq!(
            (m["2026-12-03"].half, m["2026-12-03"].kind.as_str()),
            (false, "Sick leave")
        );
        let m = calendar_leave(
            &[
                ev("Bob leave", "2026-12-18", "2026-12-22", json!({})),
                ev(
                    "Bob leave",
                    "2026-12-24",
                    "2026-12-25",
                    json!({ "myStatus": "declined" }),
                ),
                ev("Bob 1:1", &local(23, 10), &local(23, 11), json!({})),
            ],
            &me(),
        );
        assert_eq!(keys(&m), ["2026-12-18", "2026-12-21"]);
        let m = calendar_leave(
            &[
                ev("Bob leave morning", &local(7, 9), &local(7, 12), json!({})),
                ev("Bob leave", "2026-12-07", "2026-12-08", json!({})),
            ],
            &me(),
        );
        assert!(!m["2026-12-07"].half);
    }

    #[test]
    fn helpers_and_bd() {
        assert!(title_names("bob-Leave", &["Bob".into()]));
        assert!(!title_names("Bobby leave", &["Bob".into()]));
        assert!(!title_names("Leave", &[" ".into()]));
        assert_eq!(leave_type("ลาป่วย"), "Sick leave");
        assert_eq!(leave_type("Bob - Leave"), "Leave");
        let events = [
            ev("BD Northwind Ann", &local(7, 11), &local(7, 12), json!({})),
            ev("BD Northwind Ben", &local(7, 11), &local(7, 12), json!({})),
            ev("Evening Call: NW Dev", &local(8, 17), &local(8, 18), json!({})),
            ev("BD Northwind", &local(9, 11), &local(9, 12), json!({ "myStatus": "declined" })),
            ev("bd nw sync", &local(10, 11), &local(10, 12), json!({})),
            ev("BD Contoso", &local(11, 11), &local(11, 12), json!({})),
        ];
        let kw = ["northwind".to_string(), " nw ".to_string()];
        assert_eq!(
            calendar_bd(&events, &kw).into_iter().collect::<Vec<_>>(),
            [("2026-12-07".to_string(), "BD Northwind Ann".to_string())]
        );
        // No keywords: any "BD" / "Break Down" title.
        assert_eq!(calendar_bd(&events, &[]).len(), 2);
        assert!(is_bd("Sprint break-down", &[]));
        assert!(!is_bd("BDay party", &[]));
    }
}
