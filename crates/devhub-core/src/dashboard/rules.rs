//! Timesheet + points engines (same rules and JSON as packages/shared/src/timesheet.ts).
//! Pure functions: the service gathers the inputs, the UI only displays. Nothing goes to Notion.

use std::collections::{BTreeMap, HashMap};

use crate::dates::{days_since_epoch, parse_day, plus_days, EPOCH};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize, Serializer};

pub const DAY_HOURS: f64 = 8.0;

/// Whole numbers as integers in JSON (like JS), others as floats.
pub fn ser_num<S: Serializer>(n: &f64, s: S) -> Result<S::Ok, S::Error> {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        s.serialize_i64(*n as i64)
    } else {
        s.serialize_f64(*n)
    }
}

pub fn num(n: f64) -> serde_json::Value {
    serde_json::to_value(Num(n)).unwrap_or_default()
}

#[derive(Serialize)]
struct Num(#[serde(serialize_with = "ser_num")] f64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TsRecord {
    pub date: String,
    /// Notion page id (None for leave rows / unknown).
    pub page_id: Option<String>,
    pub task_id: String,
    #[serde(default)]
    pub title: String,
    pub project_name: String,
    pub project_code: String,
    #[serde(serialize_with = "ser_num")]
    pub man_hour: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsDay {
    pub date: String,
    /// 0 = Sunday … 6 = Saturday.
    pub dow: u32,
    pub kind: &'static str,
    pub label: String,
    pub records: Vec<TsRecord>,
    #[serde(serialize_with = "ser_num")]
    pub total: f64,
    #[serde(serialize_with = "ser_num")]
    pub ot_hours: f64,
    pub overridden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bd: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInfo {
    pub page_id: String,
    pub task_id: String,
    pub title: String,
    pub project_name: String,
    pub project_code: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Leave {
    pub kind: String,
    pub half: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Ot {
    pub hours: f64,
    pub page_id: Option<String>,
    /// The user's rows that name a task: (task page, hours).
    pub tasks: Vec<(String, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct DayInput {
    /// Activity weight per task page id.
    pub weights: HashMap<String, f64>,
    pub leave: Option<Leave>,
    pub holiday: Option<String>,
    pub bd: Option<String>,
    pub ot: Option<Ot>,
    pub override_: Option<Vec<TsRecord>>,
}

#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub day_hours: f64,
    pub half_day_hours: f64,
    pub ot_cap: Option<f64>,
}

pub const DEFAULT_RULES: Rules = Rules {
    day_hours: DAY_HOURS,
    half_day_hours: 4.0,
    ot_cap: None,
};

pub fn dow(date: &str) -> u32 {
    parse_day(date)
        .map(|d| d.weekday().to_sunday_zero_offset() as u32)
        .unwrap_or(0)
}

pub fn is_weekday(date: &str) -> bool {
    !matches!(dow(date), 0 | 6)
}

/// Every day from `from` to `to` (inclusive, YYYY-MM-DD).
pub fn each_day(from: &str, to: &str) -> Vec<String> {
    let (Some(mut d), Some(end)) = (parse_day(from), parse_day(to)) else {
        return vec![];
    };
    let mut out = Vec::new();
    while d <= end {
        out.push(d.to_string());
        let Ok(next) = d.tomorrow() else { break };
        d = next;
    }
    out
}

pub fn add_days(date: &str, n: i64) -> String {
    parse_day(date)
        .map(|d| plus_days(d, n).to_string())
        .unwrap_or_else(|| date.to_string())
}

/// Split `hours` by weight in 0.5 h steps so the parts add up to exactly `hours` (largest
/// remainder; ties → bigger weight, then input order). Zero parts are dropped.
pub fn split_hours(weights: &[(String, f64)], hours: f64) -> Vec<(String, f64)> {
    let list: Vec<&(String, f64)> = weights.iter().filter(|x| x.1 > 0.0).collect();
    if list.is_empty() || hours <= 0.0 {
        return vec![];
    }
    let units = (hours * 2.0).round() as i64;
    let sum: f64 = list.iter().map(|x| x.1).sum();
    struct P {
        w: f64,
        i: usize,
        u: i64,
        rem: f64,
    }
    let mut parts: Vec<P> = list
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let raw = x.1 / sum * units as f64;
            P {
                w: x.1,
                i,
                u: raw.floor() as i64,
                rem: raw - raw.floor(),
            }
        })
        .collect();
    let mut left = units - parts.iter().map(|p| p.u).sum::<i64>();
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|&a, &b| {
        let (pa, pb) = (&parts[a], &parts[b]);
        pb.rem
            .partial_cmp(&pa.rem)
            .unwrap()
            .then(pb.w.partial_cmp(&pa.w).unwrap())
            .then(pa.i.cmp(&pb.i))
    });
    for k in order {
        if left <= 0 {
            break;
        }
        parts[k].u += 1;
        left -= 1;
    }
    parts
        .iter()
        .filter(|p| p.u > 0)
        .map(|p| (list[p.i].0.clone(), p.u as f64 / 2.0))
        .collect()
}

fn to_records(
    date: &str,
    parts: &[(String, f64)],
    tasks: &HashMap<String, TaskInfo>,
) -> Vec<TsRecord> {
    parts
        .iter()
        .map(|(id, h)| {
            let t = tasks.get(id);
            TsRecord {
                date: date.to_string(),
                page_id: Some(id.clone()),
                task_id: t
                    .map(|t| t.task_id.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "—".into()),
                title: t.map(|t| t.title.clone()).unwrap_or_default(),
                project_name: t
                    .map(|t| t.project_name.clone())
                    .unwrap_or_else(|| "—".into()),
                project_code: t
                    .map(|t| t.project_code.clone())
                    .unwrap_or_else(|| "—".into()),
                man_hour: *h,
            }
        })
        .collect()
}

fn weight_list(w: &HashMap<String, f64>) -> Vec<(String, f64)> {
    let mut v: Vec<(String, f64)> = w.iter().map(|(k, v)| (k.clone(), *v)).collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap().then_with(|| a.0.cmp(&b.0)));
    v
}

fn sum(r: &[TsRecord]) -> f64 {
    r.iter().map(|x| x.man_hour).sum()
}

fn merge_records(list: Vec<TsRecord>) -> Vec<TsRecord> {
    let mut out: IndexMap<String, TsRecord> = IndexMap::new();
    for r in list {
        let k = r.page_id.clone().unwrap_or_else(|| r.task_id.clone());
        match out.get_mut(&k) {
            Some(prev) => prev.man_hour += r.man_hour,
            None => {
                out.insert(k, r);
            }
        }
    }
    out.into_values().collect()
}

/// One day by the rules in CLAUDE.md. `date` is a local YYYY-MM-DD.
pub fn compute_day(
    date: &str,
    input: &DayInput,
    tasks: &HashMap<String, TaskInfo>,
    today: &str,
    rules: Rules,
) -> TsDay {
    let dow = dow(date);
    let weekend = dow == 0 || dow == 6;
    let base = |kind: &'static str, label: String, records: Vec<TsRecord>| TsDay {
        date: date.to_string(),
        dow,
        kind,
        label,
        total: sum(&records),
        records,
        ot_hours: 0.0,
        overridden: false,
        bd: None,
    };

    if let Some(ov) = &input.override_ {
        let records: Vec<TsRecord> = ov
            .iter()
            .map(|r| TsRecord {
                date: date.to_string(),
                ..r.clone()
            })
            .collect();
        let kind = if weekend {
            if sum(&records) > 0.0 {
                "ot"
            } else {
                "off"
            }
        } else {
            "work"
        };
        return TsDay {
            overridden: true,
            ..base(kind, crate::i18n::t("Edited", "แก้เอง").into(), records)
        };
    }
    let full_leave = input.leave.as_ref().is_some_and(|l| !l.half);
    let half_leave = input.leave.as_ref().is_some_and(|l| l.half);
    // BD (break down) = an office day: the whole day goes to one "BD" record. Planned ones show
    // too. Holidays and full-day leave win.
    if let Some(bd) = &input.bd {
        if !weekend && input.holiday.is_none() && !full_leave {
            let hours = if half_leave {
                rules.half_day_hours
            } else {
                rules.day_hours
            };
            let rec = TsRecord {
                date: date.to_string(),
                page_id: None,
                task_id: "BD".into(),
                title: bd.clone(),
                project_name: "Break Down".into(),
                project_code: String::new(),
                man_hour: hours,
            };
            return base("bd", "Break Down".into(), vec![rec]);
        }
    }
    // Holidays and full-day leave show ahead of time too (planned), like Break Down.
    if !weekend {
        if let Some(h) = &input.holiday {
            return base("holiday", h.clone(), vec![]);
        }
        if let (true, Some(l)) = (full_leave, &input.leave) {
            return TsDay {
                bd: input.bd.as_ref().map(|_| true),
                ..base("leave", l.kind.clone(), vec![])
            };
        }
    }
    if date > today {
        return base("future", String::new(), vec![]);
    }

    let ws = weight_list(&input.weights);
    let ot_h = input
        .ot
        .as_ref()
        .map(|o| {
            (match rules.ot_cap {
                None => o.hours,
                Some(c) => o.hours.min(c),
            })
            .max(0.0)
        })
        .unwrap_or(0.0);
    let ot_records = || -> Vec<TsRecord> {
        if ot_h == 0.0 {
            return vec![];
        }
        let parts = match input.ot.as_ref().and_then(|o| o.page_id.clone()) {
            Some(target) => vec![(target, ot_h)],
            None => split_hours(&ws, ot_h),
        };
        if parts.is_empty() {
            return to_records(date, &[("__ot".into(), ot_h)], tasks);
        }
        to_records(date, &parts, tasks)
    };

    if weekend {
        if ot_h == 0.0 {
            return base("off", String::new(), vec![]);
        }
        return TsDay {
            ot_hours: ot_h,
            ..base("ot", "OT".into(), ot_records())
        };
    }

    let hours = if half_leave {
        rules.half_day_hours
    } else {
        rules.day_hours
    };
    let work = to_records(date, &split_hours(&ws, hours), tasks);
    let has_work = !work.is_empty();
    let mut all = work;
    all.extend(ot_records()); // weekday OT comes on top of the normal day
    let merged = merge_records(all);
    let half_label = input.leave.as_ref().map(|l| crate::tr!("{} (half day)", "{} (ครึ่งวัน)", l.kind));
    if !has_work {
        let label = if half_leave {
            half_label.unwrap()
        } else {
            crate::i18n::t("No work found", "ไม่พบงาน").into()
        };
        return TsDay {
            ot_hours: ot_h,
            ..base(if half_leave { "half" } else { "empty" }, label, merged)
        };
    }
    let (kind, label) = if half_leave {
        ("half", half_label.unwrap())
    } else {
        (
            "work",
            if ot_h > 0.0 {
                "OT".into()
            } else {
                String::new()
            },
        )
    };
    TsDay {
        ot_hours: ot_h,
        ..base(kind, label, merged)
    }
}

/// Hours of one day that the points decide on, and the day's activity hours per task.
pub struct Slot {
    pub hours: f64,
    pub activity: HashMap<String, f64>,
}

/// Lays the hours each task has earned over the days, with as few tasks a day as possible: a task
/// with a full day's worth gets that whole day (the one it was worked on most), the rest follow
/// each other in the order they were worked on. Every slot is filled exactly; when the needs add
/// up to something else (hours typed by hand), they are scaled. Nothing needed: empty.
pub fn fill_days(needs: &[(String, f64)], slots: &[Slot]) -> Vec<Vec<(String, f64)>> {
    const EPS: f64 = 1e-6;
    let (want, room) = (needs.iter().map(|n| n.1).sum::<f64>(), slots.iter().map(|s| s.hours).sum::<f64>());
    if want <= EPS || room <= EPS {
        return vec![];
    }
    let scale = if (want - room).abs() > EPS { room / want } else { 1.0 };
    let mut left: Vec<f64> = needs.iter().map(|n| n.1 * scale).collect();
    let on = |t: usize, s: usize| slots[s].activity.get(&needs[t].0).copied().unwrap_or(0.0);
    let mut out: Vec<Vec<(String, f64)>> = vec![vec![]; slots.len()];
    // Whole days first.
    loop {
        let mut best: Option<(f64, f64, usize, usize)> = None;
        for (t, l) in left.iter().enumerate() {
            for (s, slot) in slots.iter().enumerate().filter(|(s, _)| out[*s].is_empty()) {
                let c = (on(t, s), *l, t, s);
                if *l + EPS >= slot.hours && best.is_none_or(|b| (c.0, c.1) > (b.0, b.1)) {
                    best = Some(c);
                }
            }
        }
        let Some((_, _, t, s)) = best else { break };
        out[s].push((needs[t].0.clone(), slots[s].hours));
        left[t] = (left[t] - slots[s].hours).max(0.0);
    }
    // Then the rest, by the middle of the days each task was worked on (no activity: last).
    let middle = |t: usize| {
        let all: f64 = (0..slots.len()).map(|s| on(t, s)).sum();
        if all > 0.0 { (0..slots.len()).map(|s| s as f64 * on(t, s)).sum::<f64>() / all } else { f64::MAX }
    };
    let mut order: Vec<(f64, usize)> = (0..needs.len()).map(|t| (middle(t), t)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| needs[a.1].0.cmp(&needs[b.1].0)));
    let mut rest = order.into_iter().map(|x| x.1).filter(|t| left[*t] > EPS).collect::<Vec<_>>().into_iter().peekable();
    for (s, slot) in slots.iter().enumerate().filter(|(s, _)| out[*s].is_empty()).collect::<Vec<_>>() {
        let mut free = slot.hours;
        while let Some(&t) = rest.peek().filter(|_| free > EPS) {
            let h = left[t].min(free);
            out[s].push((needs[t].0.clone(), h));
            left[t] -= h;
            free -= h;
            if left[t] <= EPS {
                rest.next();
            }
        }
        // Half-hour steps that still add up to the day.
        out[s] = split_hours(&out[s], slot.hours);
    }
    out
}

/// The same day with these hours on it.
pub fn with_hours(day: &TsDay, parts: &[(String, f64)], tasks: &HashMap<String, TaskInfo>) -> TsDay {
    let mut records = merge_records(to_records(&day.date, parts, tasks));
    records.sort_by(|a, b| b.man_hour.total_cmp(&a.man_hour).then_with(|| a.task_id.cmp(&b.task_id)));
    let (kind, label) = match day.kind {
        "empty" => ("work", if day.ot_hours > 0.0 { "OT".into() } else { String::new() }),
        k => (k, day.label.clone()),
    };
    TsDay { kind, label, total: sum(&records), records, ..day.clone() }
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectHours {
    pub name: String,
    pub code: String,
    #[serde(serialize_with = "ser_num")]
    pub hours: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TsSummary {
    #[serde(serialize_with = "ser_num")]
    pub total_hours: f64,
    pub work_days: usize,
    pub weekdays: usize,
    #[serde(serialize_with = "ser_num")]
    pub leave_days: f64,
    pub leave_by_type: IndexMap<String, serde_json::Value>,
    pub holidays: usize,
    pub bd_days: usize,
    #[serde(serialize_with = "ser_num")]
    pub ot_hours: f64,
    pub empty_days: usize,
    pub by_project: Vec<ProjectHours>,
}

pub fn summarize(days: &[TsDay]) -> TsSummary {
    let mut leave_by_type: IndexMap<String, f64> = IndexMap::new();
    let mut proj: IndexMap<String, ProjectHours> = IndexMap::new();
    let mut leave_days = 0.0;
    for d in days {
        if d.kind == "leave" {
            leave_days += 1.0;
            *leave_by_type.entry(d.label.clone()).or_default() += 1.0;
        }
        if d.kind == "half" {
            leave_days += 0.5;
            let t = d
                .label
                .strip_suffix(" (half day)")
                .or_else(|| d.label.strip_suffix(" (ครึ่งวัน)"))
                .unwrap_or(&d.label)
                .to_string();
            *leave_by_type.entry(t).or_default() += 0.5;
        }
        for r in &d.records {
            if r.man_hour == 0.0 {
                continue;
            }
            let k = format!("{}|{}", r.project_code, r.project_name);
            proj.entry(k)
                .or_insert_with(|| ProjectHours {
                    name: r.project_name.clone(),
                    code: r.project_code.clone(),
                    hours: 0.0,
                })
                .hours += r.man_hour;
        }
    }
    let mut by_project: Vec<ProjectHours> = proj.into_values().collect();
    by_project.sort_by(|a, b| b.hours.partial_cmp(&a.hours).unwrap());
    let count = |f: &dyn Fn(&TsDay) -> bool| days.iter().filter(|d| f(d)).count();
    TsSummary {
        total_hours: days.iter().map(|d| d.total).sum(),
        work_days: count(&|d| matches!(d.kind, "work" | "half" | "bd")),
        weekdays: count(&|d| d.dow != 0 && d.dow != 6),
        leave_days,
        leave_by_type: leave_by_type
            .into_iter()
            .map(|(k, v)| (k, num(v)))
            .collect(),
        holidays: count(&|d| d.kind == "holiday"),
        bd_days: count(&|d| d.kind == "bd"),
        ot_hours: days.iter().map(|d| d.ot_hours).sum(),
        empty_days: count(&|d| d.kind == "empty"),
        by_project,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    S(String),
    N(f64),
}

/// Rows for CSV / Excel: one per record, leave days as a row with 0 h.
pub fn export_rows(days: &[TsDay]) -> Vec<Vec<Cell>> {
    let s = |x: &str| Cell::S(x.to_string());
    let mut rows = vec![vec![
        s("Date"),
        s("Task ID"),
        s("Project name"),
        s("Project code"),
        s("Man-hour"),
    ]];
    for d in days {
        if d.kind == "leave" || d.kind == "holiday" {
            rows.push(vec![
                s(&d.date),
                Cell::S(format!("— ({})", d.label)),
                s("—"),
                s("—"),
                Cell::N(0.0),
            ]);
        }
        for r in &d.records {
            rows.push(vec![
                s(&d.date),
                s(&r.task_id),
                s(&r.project_name),
                s(&r.project_code),
                Cell::N(r.man_hour),
            ]);
        }
    }
    rows
}

pub fn to_csv(rows: &[Vec<Cell>]) -> String {
    let cell = |v: &Cell| -> String {
        let (txt, is_str) = match v {
            Cell::S(s) => (s.clone(), true),
            Cell::N(n) => (crate::export::js_num(*n), false),
        };
        // Quote, and neutralise spreadsheet formulas from untrusted text.
        let safe = if is_str && txt.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            format!("'{txt}")
        } else {
            txt
        };
        if safe.contains(['"', ',', '\n']) {
            format!("\"{}\"", safe.replace('"', "\"\""))
        } else {
            safe
        }
    };
    let body: Vec<String> = rows
        .iter()
        .map(|r| r.iter().map(cell).collect::<Vec<_>>().join(","))
        .collect();
    // BOM so Excel opens Thai text as UTF-8.
    format!("\u{feff}{}\r\n", body.join("\r\n"))
}

// --- Points ------------------------------------------------------------------------------

fn d_diff() -> i64 {
    3
}
fn d_sprint_days() -> i64 {
    14
}
fn d_anchor() -> String {
    "2026-11-30".into()
}
fn d_point_statuses() -> Vec<String> {
    Vec::new()
}
fn d_day_points() -> f64 {
    2.0
}
fn d_anchor_number() -> i64 {
    24
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PointsConfig {
    #[serde(default = "d_diff")]
    pub default_difficulty: i64,
    #[serde(default = "d_sprint_days")]
    pub sprint_days: i64,
    /// First day of some sprint (local YYYY-MM-DD); others follow every `sprint_days`.
    #[serde(default = "d_anchor")]
    pub sprint_anchor: String,
    /// Number shown for the anchor sprint.
    #[serde(default = "d_anchor_number")]
    pub sprint_anchor_number: i64,
    /// Points for one full working day (8 h). Half-day leave gets half; OT hours count at the
    /// same rate per hour. Break Down, leave, holidays and weekends get none.
    #[serde(default = "d_day_points", serialize_with = "ser_num")]
    pub day_points: f64,
    /// Task statuses (Notion names, any case) that count in the current sprint. Ignored when
    /// none of them exist on the board.
    #[serde(default = "d_point_statuses")]
    pub point_statuses: Vec<String>,
}

impl Default for PointsConfig {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({})).unwrap()
    }
}

impl PointsConfig {
    /// Same checks as the zod schema.
    pub fn parse(v: &serde_json::Value) -> Result<Self, String> {
        let c: Self = serde_json::from_value(v.clone())
            .map_err(|e| e.to_string().chars().take(160).collect::<String>())?;
        if !(1..=5).contains(&c.default_difficulty) {
            return Err("defaultDifficulty: 1–5".into());
        }
        if !(1..=60).contains(&c.sprint_days) {
            return Err("sprintDays: 1–60".into());
        }
        let ok_anchor = c.sprint_anchor.len() == 10
            && c.sprint_anchor.chars().enumerate().all(|(i, ch)| {
                if i == 4 || i == 7 {
                    ch == '-'
                } else {
                    ch.is_ascii_digit()
                }
            });
        if !ok_anchor || parse_day(&c.sprint_anchor).is_none() {
            return Err("sprintAnchor: YYYY-MM-DD".into());
        }
        if c.point_statuses.len() > 50 || c.point_statuses.iter().any(|s| s.len() > 100) {
            return Err("pointStatuses: too long".into());
        }
        if !(c.day_points.is_finite() && (POINT_STEP..=20.0).contains(&c.day_points)) {
            return Err("dayPoints: 0.25–20".into());
        }
        Ok(c)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Difficulty {
    pub value: i64,
    /// "notion" (mapped property), "estimated" (activity signals) or "default".
    pub source: &'static str,
    pub why: String,
}

static RE_NUM: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(\d+(?:\.\d+)?)").unwrap());

/// Difficulty from a Notion value (number, or text like "3", "Hard", "ยาก" (Thai for hard)).
pub fn difficulty_from_text(text: &str) -> Option<i64> {
    let t = text.trim().to_lowercase();
    if t.is_empty() {
        return None;
    }
    if let Some(m) = RE_NUM.captures(&t) {
        let n: f64 = m[1].parse().ok()?;
        return Some(js_round(n).clamp(1, 5));
    }
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["very easy", "veryeasy", "trivial", "ง่ายมาก"]) {
        return Some(1);
    }
    if has(&["very hard", "veryhard", "epic", "ยากมาก"]) {
        return Some(5);
    }
    if has(&["easy", "low", "small", "ง่าย", "ต่ำ"]) {
        return Some(2);
    }
    if has(&["hard", "high", "large", "ยาก", "สูง"]) {
        return Some(4);
    }
    if has(&["medium", "normal", "mid", "กลาง"]) {
        return Some(3);
    }
    None
}

/// `Math.round`: halves go up.
pub fn js_round(n: f64) -> i64 {
    (n + 0.5).floor() as i64
}

/// No mapped property: estimate from commits and Claude sessions (no data → default).
pub fn estimate_difficulty(commits: usize, sessions: usize, cfg: &PointsConfig) -> Difficulty {
    if commits == 0 && sessions == 0 {
        return Difficulty {
            value: cfg.default_difficulty,
            source: "default",
            why: crate::i18n::t("No data; using the default", "ไม่มีข้อมูล ใช้ค่าเริ่มต้น").into(),
        };
    }
    let v = 1
        + (commits > 3) as i64
        + (commits > 10) as i64
        + (sessions > 2) as i64
        + (sessions > 5) as i64;
    Difficulty {
        value: v.clamp(1, 5),
        source: "estimated",
        why: crate::tr!("Estimated from {commits} commits and {sessions} Claude sessions", "ประเมินจาก {commits} commit และ {sessions} Claude session"),
    }
}

/// Task points move in steps of 0.25, and every task worked on a day gets at least one step.
pub const POINT_STEP: f64 = 0.25;

/// Nearest step of 0.25.
pub fn to_step(n: f64) -> f64 {
    (n / POINT_STEP).round() * POINT_STEP
}

/// What one day can hold, from its timesheet kind: `(normal, ot)`. A full working day (also one
/// still ahead: it counts in the capacity, not in the points so far) gets `day_points`, half-day leave half of it; Break Down, leave, holidays and
/// weekends none. Reported OT adds hours at the same rate (8 h = `day_points`).
pub fn day_capacity(day: &TsDay, cfg: &PointsConfig) -> (f64, f64) {
    let weekday = (1..=5).contains(&day.dow);
    let normal = match day.kind {
        "work" | "empty" | "future" if weekday => cfg.day_points,
        "half" if weekday => cfg.day_points / 2.0,
        _ => 0.0,
    };
    // A weekend day filled in by hand is OT.
    let ot_hours = if day.kind == "ot" && day.overridden {
        day.total
    } else {
        day.ot_hours
    };
    (normal, to_step(ot_hours * cfg.day_points / DAY_HOURS))
}

/// Split `budget` points between tasks by `weights` in steps of 0.25: each task gets at least
/// one step and the parts add up to exactly `budget` (rounded to a step). With more tasks than
/// steps, the heaviest ones get a step each and the rest none.
pub fn split_points(budget: f64, weights: &[f64]) -> Vec<f64> {
    let n = weights.len();
    let units = (budget / POINT_STEP).round().max(0.0) as i64;
    let mut out = vec![0i64; n];
    if n == 0 || units == 0 {
        return vec![0.0; n];
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        weights[b]
            .partial_cmp(&weights[a])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(&b))
    });
    if units < n as i64 {
        for &i in order.iter().take(units as usize) {
            out[i] = 1;
        }
    } else {
        let total: f64 = weights.iter().map(|w| w.max(0.0)).sum();
        let share: Vec<f64> = (0..n)
            .map(|i| {
                if total > 0.0 {
                    units as f64 * weights[i].max(0.0) / total
                } else {
                    units as f64 / n as f64
                }
            })
            .collect();
        for i in 0..n {
            out[i] = (share[i].floor() as i64).max(1);
        }
        let mut sum: i64 = out.iter().sum();
        // The one-step minimum can overshoot: take back from whoever is furthest above its share.
        while sum > units {
            let i = order
                .iter()
                .copied()
                .filter(|&i| out[i] > 1)
                .max_by(|&a, &b| {
                    (out[a] as f64 - share[a])
                        .partial_cmp(&(out[b] as f64 - share[b]))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap();
            out[i] -= 1;
            sum -= 1;
        }
        // Largest remainders get the steps left over (ties: heavier task first).
        while sum < units {
            let i = order
                .iter()
                .copied()
                .max_by(|&a, &b| {
                    (share[a] - out[a] as f64)
                        .partial_cmp(&(share[b] - out[b] as f64))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(weights[a].partial_cmp(&weights[b]).unwrap_or(std::cmp::Ordering::Equal))
                        .then(b.cmp(&a))
                })
                .unwrap();
            out[i] += 1;
            sum += 1;
        }
    }
    out.iter().map(|u| *u as f64 * POINT_STEP).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sprint {
    pub number: i64,
    pub start: String,
    /// Inclusive.
    pub end: String,
}

/// Sprint containing `date` (local YYYY-MM-DD) from the anchor and length.
pub fn sprint_of(date: &str, cfg: &PointsConfig) -> Sprint {
    let day = |s: &str| parse_day(s).map(days_since_epoch).unwrap_or(0);
    let anchor = day(&cfg.sprint_anchor);
    let idx = (day(date) - anchor).div_euclid(cfg.sprint_days);
    let start = anchor + idx * cfg.sprint_days;
    let iso = |n: i64| plus_days(EPOCH, n).to_string();
    Sprint {
        number: cfg.sprint_anchor_number + idx,
        start: iso(start),
        end: iso(start + cfg.sprint_days - 1),
    }
}

/// Deterministic order for maps keyed by day.
pub type DayMap<T> = BTreeMap<String, T>;

#[cfg(test)]
mod tests {
    use super::*;

    fn t(page: &str, id: &str, code: &str) -> (String, TaskInfo) {
        (
            page.into(),
            TaskInfo {
                page_id: page.into(),
                task_id: id.into(),
                title: id.into(),
                project_name: format!("Project {code}"),
                project_code: code.into(),
            },
        )
    }
    fn tasks() -> HashMap<String, TaskInfo> {
        [
            t("a", "DEV-142", "PRJ-A"),
            t("b", "DEV-150", "PRJ-B"),
            t("c", "DEV-151", "PRJ-A"),
        ]
        .into_iter()
        .collect()
    }
    fn w(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }
    fn day_at(date: &str, input: DayInput, today: &str) -> TsDay {
        compute_day(date, &input, &tasks(), today, DEFAULT_RULES)
    }
    fn day(date: &str, input: DayInput) -> TsDay {
        day_at(date, input, "2026-12-31")
    }
    fn hours(d: &TsDay) -> BTreeMap<String, f64> {
        d.records
            .iter()
            .map(|r| (r.task_id.clone(), r.man_hour))
            .collect()
    }
    fn hm(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }
    fn sp(pairs: &[(&str, f64)]) -> Vec<(String, f64)> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }
    fn leave(kind: &str, half: bool) -> Option<Leave> {
        Some(Leave {
            kind: kind.into(),
            half,
        })
    }

    #[test]
    fn split_hours_adds_up() {
        assert_eq!(
            split_hours(&sp(&[("a", 5.0), ("b", 3.0)]), 8.0),
            sp(&[("a", 5.0), ("b", 3.0)])
        );
        let three = split_hours(&sp(&[("a", 1.0), ("b", 1.0), ("c", 1.0)]), 8.0);
        assert_eq!(
            three.iter().map(|x| x.1).collect::<Vec<_>>(),
            [3.0, 2.5, 2.5]
        );
        assert_eq!(
            split_hours(&sp(&[("a", 100.0), ("b", 1.0)]), 8.0),
            sp(&[("a", 8.0)])
        );
        assert!(split_hours(&[], 8.0).is_empty());
    }

    #[test]
    fn timesheet_rules() {
        let d = day(
            "2026-12-01",
            DayInput {
                weights: w(&[("a", 1.0)]),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.total), ("work", 8.0));
        assert_eq!(
            (
                d.records[0].task_id.as_str(),
                d.records[0].project_name.as_str(),
                d.records[0].project_code.as_str()
            ),
            ("DEV-142", "Project PRJ-A", "PRJ-A")
        );
        let d = day(
            "2026-12-02",
            DayInput {
                weights: w(&[("a", 3.0), ("b", 1.0)]),
                ..Default::default()
            },
        );
        assert_eq!(hours(&d), hm(&[("DEV-142", 6.0), ("DEV-150", 2.0)]));
        // Weekend → 0 h unless OT.
        let d = day(
            "2026-12-05",
            DayInput {
                weights: w(&[("a", 4.0)]),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.total, d.records.len()), ("off", 0.0, 0));
        let ot = |h: f64, p: Option<&str>| {
            Some(Ot {
                hours: h,
                page_id: p.map(str::to_string),
                ..Default::default()
            })
        };
        let d = day(
            "2026-12-06",
            DayInput {
                weights: w(&[("a", 1.0)]),
                ot: ot(5.0, None),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.total, d.ot_hours), ("ot", 5.0, 5.0));
        assert_eq!(hours(&d), hm(&[("DEV-142", 5.0)]));
        let d = day(
            "2026-12-06",
            DayInput {
                ot: ot(3.0, Some("b")),
                ..Default::default()
            },
        );
        assert_eq!(hours(&d), hm(&[("DEV-150", 3.0)]));
        // OT uncapped by default, can be capped.
        assert_eq!(
            day(
                "2026-12-05",
                DayInput {
                    weights: w(&[("a", 1.0)]),
                    ot: ot(12.0, None),
                    ..Default::default()
                }
            )
            .total,
            12.0
        );
        let capped = compute_day(
            "2026-12-05",
            &DayInput {
                weights: w(&[("a", 1.0)]),
                ot: ot(12.0, None),
                ..Default::default()
            },
            &tasks(),
            "2026-12-31",
            Rules {
                day_hours: 8.0,
                half_day_hours: 4.0,
                ot_cap: Some(6.0),
            },
        );
        assert_eq!(capped.total, 6.0);
        // Weekday OT on top of 8 h.
        let d = day(
            "2026-12-03",
            DayInput {
                weights: w(&[("a", 1.0), ("b", 1.0)]),
                ot: ot(2.0, Some("b")),
                ..Default::default()
            },
        );
        assert_eq!(d.total, 10.0);
        assert_eq!(hours(&d), hm(&[("DEV-142", 4.0), ("DEV-150", 6.0)]));
        // Leave, half day, holiday, empty, future.
        let d = day(
            "2026-12-04",
            DayInput {
                weights: w(&[("a", 1.0)]),
                leave: leave("Sick leave", false),
                ..Default::default()
            },
        );
        assert_eq!(
            (d.kind, d.label.as_str(), d.total, d.records.len()),
            ("leave", "Sick leave", 0.0, 0)
        );
        let d = day(
            "2026-12-04",
            DayInput {
                weights: w(&[("a", 1.0)]),
                leave: leave("Annual leave", true),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.total), ("half", 4.0));
        let d = day(
            "2026-12-10",
            DayInput {
                weights: w(&[("a", 1.0)]),
                holiday: Some("วันรัฐธรรมนูญ".into()),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.label.as_str()), ("holiday", "วันรัฐธรรมนูญ"));
        assert_eq!(day("2026-12-07", DayInput::default()).kind, "empty");
        assert_eq!(
            day_at(
                "2026-12-20",
                DayInput {
                    weights: w(&[("a", 1.0)]),
                    ..Default::default()
                },
                "2026-12-15"
            )
            .kind,
            "future"
        );
        let rec = TsRecord {
            date: "x".into(),
            page_id: Some("b".into()),
            task_id: "DEV-150".into(),
            title: String::new(),
            project_name: "Project PRJ-B".into(),
            project_code: "PRJ-B".into(),
            man_hour: 8.0,
        };
        let o = day(
            "2026-12-01",
            DayInput {
                weights: w(&[("a", 1.0)]),
                override_: Some(vec![rec]),
                ..Default::default()
            },
        );
        assert!(o.overridden);
        assert_eq!((o.total, o.records[0].date.as_str()), (8.0, "2026-12-01"));
    }

    #[test]
    fn half_day_leave_without_work_is_still_half_a_day() {
        let d = day("2026-12-08", DayInput { leave: leave("Annual leave", true), ..Default::default() });
        assert_eq!((d.kind, d.total), ("half", 0.0));
        assert_eq!(day_capacity(&d, &PointsConfig::default()), (1.0, 0.0));
    }

    #[test]
    fn points_fill_the_days() {
        let slot = |hours: f64, a: &[(&str, f64)]| Slot { hours, activity: w(a) };
        // 2 points are a whole day, and it is the day the task was worked on most.
        let days = [slot(8.0, &[("a", 1.0), ("b", 7.0)]), slot(8.0, &[("a", 5.0), ("c", 3.0)]), slot(8.0, &[])];
        let out = fill_days(&sp(&[("a", 8.0), ("b", 6.0), ("c", 10.0)]), &days);
        assert_eq!(out[1], sp(&[("a", 8.0)]));
        for (o, s) in out.iter().zip(&days) {
            assert_eq!(o.iter().map(|x| x.1).sum::<f64>(), s.hours, "{out:?}");
        }
        for (id, h) in [("a", 8.0), ("b", 6.0), ("c", 10.0)] {
            let got: f64 = out.iter().flatten().filter(|x| x.0 == id).map(|x| x.1).sum();
            assert_eq!(got, h, "{id} {out:?}");
        }
        // Half a day, and needs that add up to something else: every day is still full.
        let days = [slot(8.0, &[]), slot(4.0, &[]), slot(8.0, &[])];
        let out = fill_days(&sp(&[("a", 1.0), ("b", 7.0), ("c", 5.0)]), &days);
        assert_eq!(out.iter().map(|d| d.iter().map(|x| x.1).sum::<f64>()).collect::<Vec<_>>(), [8.0, 4.0, 8.0], "{out:?}");
        assert!(fill_days(&[], &days).is_empty() && fill_days(&sp(&[("a", 0.0)]), &days).is_empty());
        assert!(fill_days(&sp(&[("a", 8.0)]), &[]).is_empty());
    }

    #[test]
    fn a_sample_month_adds_up() {
        let mut days = Vec::new();
        for d in 1..=31 {
            let date = format!("2026-12-{d:02}");
            let mut input = DayInput {
                weights: if d == 31 {
                    w(&[])
                } else if d % 2 == 1 {
                    w(&[("a", 1.0)])
                } else {
                    w(&[("a", 1.0), ("b", 1.0)])
                },
                ..Default::default()
            };
            match d {
                10 => input.holiday = Some("วันรัฐธรรมนูญ".into()),
                4 => input.leave = leave("Sick leave", false),
                18 => input.leave = leave("Annual leave", true),
                12 => {
                    input.ot = Some(Ot {
                        hours: 4.0,
                        page_id: Some("c".into()),
                        ..Default::default()
                    })
                }
                _ => {}
            }
            days.push(day(&date, input));
        }
        let s = summarize(&days);
        assert_eq!(
            (
                s.weekdays,
                s.holidays,
                s.leave_days,
                s.empty_days,
                s.work_days,
                s.ot_hours
            ),
            (23, 1, 1.5, 1, 20, 4.0)
        );
        assert_eq!(
            serde_json::to_value(&s.leave_by_type).unwrap(),
            serde_json::json!({ "Sick leave": 1, "Annual leave": 0.5 })
        );
        assert_eq!(s.total_hours, 19.0 * 8.0 + 4.0 + 4.0);
        assert_eq!(
            s.by_project.iter().map(|p| p.hours).sum::<f64>(),
            s.total_hours
        );
        let rows = export_rows(&days);
        assert!(rows.contains(&vec![
            Cell::S("2026-12-04".into()),
            Cell::S("— (Sick leave)".into()),
            Cell::S("—".into()),
            Cell::S("—".into()),
            Cell::N(0.0)
        ]));
        assert!(to_csv(&rows).starts_with("\u{feff}Date,Task ID"));
        assert!(
            to_csv(&[vec![Cell::S("=HYPERLINK(\"x\")".into()), Cell::N(1.0)]])
                .contains("\"'=HYPERLINK(\"\"x\"\")\"")
        );
        // JSON numbers like JS.
        let j = serde_json::to_value(&days[0]).unwrap();
        assert_eq!(j["total"], serde_json::json!(8));
        assert!(j.get("bd").is_none());
    }

    #[test]
    fn points() {
        let cfg = PointsConfig::default();
        assert_eq!(difficulty_from_text("4"), Some(4));
        assert_eq!(difficulty_from_text("Level 7"), Some(5));
        assert_eq!(difficulty_from_text("Hard"), Some(4));
        assert_eq!(difficulty_from_text("ง่าย"), Some(2));
        assert_eq!(difficulty_from_text("???"), None);
        let d = estimate_difficulty(0, 0, &cfg);
        assert_eq!((d.value, d.source), (3, "default"));
        let d = estimate_difficulty(12, 3, &cfg);
        assert_eq!((d.value, d.source), (4, "estimated"));
        assert_eq!(
            sprint_of("2026-12-04", &cfg),
            Sprint {
                number: 24,
                start: "2026-11-30".into(),
                end: "2026-12-13".into()
            }
        );
        assert_eq!(sprint_of("2026-12-14", &cfg).number, 25);
        assert_eq!(
            (
                sprint_of("2026-11-29", &cfg).number,
                sprint_of("2026-11-29", &cfg).start
            ),
            (23, "2026-11-16".to_string())
        );
        // Config JSON matches the zod defaults.
        assert_eq!(
            serde_json::to_value(&cfg).unwrap(),
            serde_json::json!({ "defaultDifficulty": 3, "sprintDays": 14, "sprintAnchor": "2026-11-30", "sprintAnchorNumber": 24, "dayPoints": 2,
                "pointStatuses": [] })
        );
        // Settings saved by older versions may still hold keys that are gone.
        assert!(PointsConfig::parse(&serde_json::json!({ "fibonacci": { "2": 1 }, "timeThresholds": [1, 2, 3, 4] })).is_ok());
        assert!(PointsConfig::parse(&serde_json::json!({ "sprintDays": 0 })).is_err());
        assert!(PointsConfig::parse(&serde_json::json!({ "defaultDifficulty": 2.5 })).is_err());
        assert!(PointsConfig::parse(&serde_json::json!({ "sprintAnchor": "2026-1-1" })).is_err());
    }

    #[test]
    fn bd_days() {
        let bd = |s: &str| Some(s.to_string());
        let d = day(
            "2026-12-07",
            DayInput {
                weights: w(&[("a", 3.0), ("b", 1.0)]),
                bd: bd("BD Northwind Ann"),
                ..Default::default()
            },
        );
        assert_eq!(
            (d.kind, d.label.as_str(), d.total, d.records.len()),
            ("bd", "Break Down", 8.0, 1)
        );
        assert_eq!(
            (
                d.records[0].task_id.as_str(),
                d.records[0].project_name.as_str()
            ),
            ("BD", "Break Down")
        );
        assert_eq!(
            day_at(
                "2026-12-21",
                DayInput {
                    bd: bd("BD"),
                    ..Default::default()
                },
                "2026-12-15"
            )
            .total,
            8.0
        );
        assert_eq!(
            day(
                "2026-12-07",
                DayInput {
                    bd: bd("BD"),
                    holiday: bd("วันพ่อ"),
                    ..Default::default()
                }
            )
            .kind,
            "holiday"
        );
        let d = day(
            "2026-12-07",
            DayInput {
                bd: bd("BD"),
                leave: leave("Annual Leave", false),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.bd), ("leave", Some(true)));
        assert_eq!(
            day(
                "2026-12-08",
                DayInput {
                    leave: leave("Annual Leave", false),
                    ..Default::default()
                }
            )
            .bd,
            None
        );
        let d = day_at(
            "2026-12-21",
            DayInput {
                bd: bd("BD"),
                leave: leave("Annual Leave", false),
                ..Default::default()
            },
            "2026-12-01",
        );
        assert_eq!((d.kind, d.bd), ("leave", Some(true)));
        assert_eq!(
            day_at("2026-12-22", DayInput::default(), "2026-12-01").kind,
            "future"
        );
        let d = day(
            "2026-12-07",
            DayInput {
                bd: bd("BD"),
                leave: leave("Annual Leave", true),
                ..Default::default()
            },
        );
        assert_eq!((d.kind, d.total), ("bd", 4.0));
        let d = day(
            "2026-12-07",
            DayInput {
                weights: w(&[("a", 1.0)]),
                bd: bd("BD"),
                ..Default::default()
            },
        );
        let s = summarize(std::slice::from_ref(&d));
        assert_eq!((s.bd_days, s.work_days, s.total_hours), (1, 1, 8.0));
        assert_eq!(
            export_rows(&[d])[1..],
            [vec![
                Cell::S("2026-12-07".into()),
                Cell::S("BD".into()),
                Cell::S("Break Down".into()),
                Cell::S(String::new()),
                Cell::N(8.0)
            ]]
        );
    }

    #[test]
    fn day_points_split_in_quarters() {
        // One task gets the whole day.
        assert_eq!(split_points(2.0, &[5.0]), vec![2.0]);
        // A 5 h (weight 5) and a 3 h (weight 3) task.
        assert_eq!(split_points(2.0, &[5.0, 3.0]), vec![1.25, 0.75]);
        // Three equal tasks: 8 steps → 3, 3, 2 (first ones win the tie).
        assert_eq!(split_points(2.0, &[2.0, 2.0, 2.0]), vec![0.75, 0.75, 0.5]);
        // 8 h × 3 vs 2 h × 4 on a 2.5-point OT day: 7.5 / 2.5 steps, the tie goes to the heavier.
        assert_eq!(split_points(2.5, &[24.0, 8.0]), vec![2.0, 0.5]);
        assert_eq!(split_points(2.5, &[8.0, 24.0]), vec![0.5, 2.0]);
        // A tiny task still gets the 0.25 minimum, taken from the big one.
        assert_eq!(split_points(2.0, &[13.0, 0.1]), vec![1.75, 0.25]);
        // More tasks than steps: only the heaviest get one.
        let many = split_points(1.0, &[1.0, 5.0, 2.0, 3.0, 4.0]);
        assert_eq!(many, vec![0.0, 0.25, 0.25, 0.25, 0.25]);
        assert_eq!(split_points(0.0, &[1.0]), vec![0.0]);
        assert!(split_points(2.0, &[]).is_empty());
        for w in [vec![1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0], vec![8.0, 1.0, 1.0], vec![0.0, 0.0]] {
            let p = split_points(2.0, &w);
            assert_eq!(p.iter().sum::<f64>(), 2.0, "{w:?} → {p:?}");
            assert!(p.iter().all(|x| *x >= 0.25), "{w:?} → {p:?}");
        }
    }

    #[test]
    fn capacity_of_a_day() {
        let cfg = PointsConfig::default();
        let d = |date: &str, kind: &'static str, ot: f64| TsDay {
            date: date.into(),
            dow: dow(date),
            kind,
            label: String::new(),
            records: vec![],
            total: 0.0,
            ot_hours: ot,
            overridden: false,
            bd: None,
        };
        assert_eq!(day_capacity(&d("2026-12-14", "work", 0.0), &cfg), (2.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-14", "future", 0.0), &cfg), (2.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-14", "half", 0.0), &cfg), (1.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-14", "bd", 0.0), &cfg), (0.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-14", "leave", 0.0), &cfg), (0.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-14", "holiday", 0.0), &cfg), (0.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-14", "work", 3.0), &cfg), (2.0, 0.75));
        // Days ahead on a weekend, and weekend OT.
        assert_eq!(day_capacity(&d("2026-12-19", "future", 0.0), &cfg), (0.0, 0.0));
        assert_eq!(day_capacity(&d("2026-12-19", "ot", 4.0), &cfg), (0.0, 1.0));
        // A normal sprint: 10 weekdays × 2 − one Break Down day = 18.
        let sprint = |kinds: &[&'static str]| -> f64 {
            let mut date = "2026-11-30".to_string();
            let mut sum = 0.0;
            let mut k = kinds.iter();
            for _ in 0..14 {
                let kind = if is_weekday(&date) { *k.next().unwrap() } else { "off" };
                sum += day_capacity(&d(&date, kind, 0.0), &cfg).0;
                date = add_days(&date, 1);
            }
            sum
        };
        let w = "work";
        assert_eq!(sprint(&[w, w, w, w, "bd", w, w, w, w, w]), 18.0);
        // Sprint 103: 3 days leave (Break Down fell on one of them), 2 holidays → 5 days × 2.
        assert_eq!(sprint(&["leave", "leave", "leave", "holiday", "holiday", w, w, w, w, w]), 10.0);
        assert!(PointsConfig::parse(&serde_json::json!({ "dayPoints": 0 })).is_err());
        assert_eq!(PointsConfig::parse(&serde_json::json!({ "dayPoints": 3 })).unwrap().day_points, 3.0);
    }
}
