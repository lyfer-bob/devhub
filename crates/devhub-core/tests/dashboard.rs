//! Dashboard: integration tests on the fake Notion,
//! a real git repo and an injected calendar. Today is Friday 4 Dec 2026 (DEVHUB_TODAY). Fake
//! Notion: sick leave Thu 3rd, 2 h OT on Wed 2nd (DEV-143).

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use common::{call, Fakes};
use devhub_core::Core;
use serde_json::{json, Value};

const TASKS_DS: &str = "11111111-1111-4111-8111-111111111111";
const PROJECTS_DS: &str = "22222222-2222-4222-8222-222222222222";
const LEAVE_DS: &str = "33333333-3333-4333-8333-333333333333";
const OT_DS: &str = "44444444-4444-4444-8444-444444444444";
const ME: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const COLLEAGUE: &str = "aaaaaaaa-0000-4000-8000-000000000002";

fn git(dir: &Path, args: &[&str], date: Option<&str>) {
    let mut c = Command::new("git");
    c.args(args).current_dir(dir);
    if let Some(d) = date {
        c.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
    }
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo_with_commits(root: &Path) -> String {
    let dir = root.join("repo");
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"], None);
    git(&dir, &["config", "user.email", "dev@example.com"], None);
    git(&dir, &["config", "user.name", "Dev"], None);
    git(&dir, &["config", "commit.gpgsign", "false"], None);
    std::fs::write(dir.join("a.ts"), "0").unwrap();
    git(&dir, &["add", "."], None);
    git(
        &dir,
        &["commit", "-qm", "init"],
        Some("2026-11-20T10:00:00"),
    );
    git(
        &dir,
        &["switch", "-qc", "feature/DEV-141-refactor-auth"],
        None,
    );
    for (i, d) in [
        "2026-12-01T10:00:00",
        "2026-12-01T14:00:00",
        "2026-12-02T11:00:00",
    ]
    .iter()
    .enumerate()
    {
        std::fs::write(dir.join("a.ts"), (i + 1).to_string()).unwrap();
        git(&dir, &["commit", "-qam", &format!("work {i}")], Some(d));
    }
    // Someone else's commits on the branch are not mine.
    std::fs::write(dir.join("a.ts"), "x").unwrap();
    git(
        &dir,
        &[
            "-c",
            "user.name=Other",
            "-c",
            "user.email=other@example.com",
            "commit",
            "-qam",
            "theirs",
        ],
        Some("2026-11-30T10:00:00"),
    );
    std::fs::write(dir.join("a.ts"), "y").unwrap();
    git(
        &dir,
        &[
            "-c",
            "user.name=other-dev",
            "-c",
            "user.email=",
            "commit",
            "-qam",
            "theirs too",
        ],
        Some("2026-11-27T10:00:00"),
    );
    git(&dir, &["switch", "-q", "main"], None);
    // Like the user's real repos: a name but no email in the repo config.
    git(&dir, &["config", "--unset", "user.email"], None);
    dunce::canonicalize(&dir)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

struct T {
    f: Fakes,
    c: Arc<Core>,
    _d: tempfile::TempDir,
}

async fn setup() -> T {
    std::env::set_var("DEVHUB_TODAY", "2026-12-04");
    let f = Fakes::start();
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_with(d.path(), f.services());
    let token = f.control("notion/token", json!({})).await;
    c.secrets
        .set("notion.token", token.as_str().unwrap())
        .unwrap();
    let mapping = json!({
        "tasks": { "dataSourceId": TASKS_DS, "title": "title", "status": "p-status", "assignee": "p-assignee",
                   "due": "p-due", "project": "p-project", "difficulty": "p-diff", "taskId": "p-id" },
        "projects": PROJECTS_DS, "leave": LEAVE_DS, "ot": OT_DS,
    });
    let (s, b) = call(&c, "PUT", "/tasks/mapping", Some(mapping)).await;
    assert_eq!(s, 200, "{b}");
    c.notion.sync(&c, true).await.unwrap();
    let path = repo_with_commits(d.path());
    let (s, b) = call(&c, "POST", "/repos", Some(json!({ "path": path }))).await;
    assert_eq!(s, 200, "{b}");
    T { f, c, _d: d }
}

impl T {
    async fn get(&self, path: &str) -> (u16, Value) {
        call(&self.c, "GET", &format!("/dashboard{path}"), None).await
    }
    async fn ts(&self, month: &str) -> Value {
        let (s, b) = self.get(&format!("/timesheet?month={month}")).await;
        assert_eq!(s, 200, "{b}");
        b
    }
    async fn filter_me(&self) {
        let body = json!({ "on": true, "conds": [{ "kind": "person", "propId": "p-assignee", "userIds": [ME] }] });
        let (s, b) = call(&self.c, "PUT", "/tasks/filter", Some(body)).await;
        assert_eq!(s, 200, "{b}");
    }
}

fn day<'a>(ts: &'a Value, date: &str) -> &'a Value {
    ts["days"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["date"] == date)
        .unwrap()
}

fn hours(d: &Value) -> BTreeMap<String, f64> {
    d["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["taskId"].as_str().unwrap().to_string(),
                r["manHour"].as_f64().unwrap(),
            )
        })
        .collect()
}

fn hm(p: &[(&str, f64)]) -> BTreeMap<String, f64> {
    p.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[tokio::test]
async fn builds_the_month_from_commits_statuses_leave_and_ot() {
    let t = setup().await;
    let ts = t.ts("2026-12").await;
    assert_eq!(ts["days"].as_array().unwrap().len(), 31);
    let d1 = day(&ts, "2026-12-01");
    assert_eq!(
        (d1["kind"].as_str(), d1["total"].as_f64()),
        (Some("work"), Some(8.0))
    );
    let r = &d1["records"][0];
    assert_eq!(
        (
            r["taskId"].as_str(),
            r["projectName"].as_str(),
            r["projectCode"].as_str(),
            r["manHour"].as_f64()
        ),
        (
            Some("DEV-141"),
            Some("Customer Portal"),
            Some("CP-01"),
            Some(8.0)
        )
    );
    let d2 = day(&ts, "2026-12-02");
    assert_eq!(
        (d2["total"].as_f64(), d2["otHours"].as_f64()),
        (Some(10.0), Some(2.0))
    );
    assert_eq!(hours(d2), hm(&[("DEV-141", 8.0), ("DEV-143", 2.0)]));
    let d3 = day(&ts, "2026-12-03");
    assert_eq!(
        (
            d3["kind"].as_str(),
            d3["label"].as_str(),
            d3["total"].as_f64()
        ),
        (Some("leave"), Some("Sick leave"), Some(0.0))
    );
    // Both tasks are in progress on Friday, but that alone is no work on them.
    assert_eq!(hours(day(&ts, "2026-12-04")), hm(&[]));
    assert_eq!(day(&ts, "2026-12-05")["kind"], "future");
    let s = &ts["summary"];
    assert_eq!(
        (
            s["totalHours"].as_f64(),
            s["leaveDays"].as_f64(),
            s["otHours"].as_f64()
        ),
        (Some(18.0), Some(1.0), Some(2.0))
    );
    assert!(ts["sources"]["leave"].as_str().unwrap().contains("Type"));
    assert!(ts["sources"]["ot"].as_str().unwrap().contains("Hours"));
    // Whole numbers stay integers in JSON, like the old server.
    assert_eq!(d1["total"], json!(8));
}

fn ev(title: &str, start: &str, end: &str, extra: Value) -> Value {
    let mut e = json!({ "id": format!("{title}{start}"), "title": title, "start": start, "end": end, "allDay": !start.contains('T'),
        "location": null, "description": "", "meetUrl": null, "htmlLink": null,
        "attendees": [{ "name": "HR", "email": "hr@example.com", "status": "accepted", "organizer": true }],
        "myStatus": null, "attachments": [] });
    for (k, v) in extra.as_object().unwrap() {
        e[k] = v.clone();
    }
    e
}

fn set_events(c: &Core, events: &[Value]) {
    *c.dashboard.test_calendar.lock().unwrap() = Some(
        json!({ "hasClient": true, "connected": true, "account": "me@example.com",
        "events": events, "syncedAt": null, "error": null, "signingIn": false }),
    );
}

#[tokio::test]
async fn takes_my_leave_from_google_calendar() {
    let t = setup().await;
    let mut events = vec![
        ev("Bob - Leave", "2026-12-01", "2026-12-02", json!({})),
        ev(
            "Bob leave (afternoon)",
            "2026-12-02T13:00:00+07:00",
            "2026-12-02T17:00:00+07:00",
            json!({}),
        ),
        ev("Fuse (Kote) Leave", "2026-12-04", "2026-12-05", json!({})),
        ev(
            "BD Northwind Ann",
            "2026-12-01T11:30:00+07:00",
            "2026-12-01T12:30:00+07:00",
            json!({}),
        ),
        ev(
            "BD Northwind Ben",
            "2026-12-07T11:30:00+07:00",
            "2026-12-07T12:30:00+07:00",
            json!({}),
        ),
    ];
    set_events(&t.c, &events);
    let ts = t.ts("2026-12").await;
    assert!(ts["sources"]["leave"]
        .as_str()
        .unwrap()
        .contains("Google Calendar"));
    assert_eq!(ts["leaveNames"], json!([]));
    let d1 = day(&ts, "2026-12-01");
    assert_eq!(
        (
            d1["kind"].as_str(),
            d1["label"].as_str(),
            d1["total"].as_f64()
        ),
        (Some("bd"), Some("Break Down"), Some(8.0))
    );
    assert_eq!(hours(d1), hm(&[("BD", 8.0)]));
    assert_eq!(day(&ts, "2026-12-07")["kind"], "bd");
    assert_eq!(ts["summary"]["bdDays"], 2);

    let (_, put) = call(
        &t.c,
        "PUT",
        "/dashboard/timesheet/leave-names",
        Some(json!({ "names": [" Bob ", ""] })),
    )
    .await;
    assert_eq!(put, json!({ "names": ["Bob"] }));
    let ts = t.ts("2026-12").await;
    let d1 = day(&ts, "2026-12-01");
    assert_eq!(
        (
            d1["kind"].as_str(),
            d1["label"].as_str(),
            d1["total"].as_f64()
        ),
        (Some("leave"), Some("Leave"), Some(0.0))
    );
    let d2 = day(&ts, "2026-12-02");
    assert_eq!(
        (
            d2["kind"].as_str(),
            d2["total"].as_f64(),
            d2["otHours"].as_f64()
        ),
        (Some("half"), Some(6.0), Some(2.0))
    );
    assert_ne!(day(&ts, "2026-12-04")["kind"], "leave");
    assert_eq!(day(&ts, "2026-12-03")["label"], "Sick leave");
    // The BD on a leave day shows as a tag.
    assert_eq!(d1["bd"], true);

    events.push(ev(
        "Vacation leave",
        "2026-12-04",
        "2026-12-05",
        json!({ "attendees": [] }),
    ));
    set_events(&t.c, &events);
    let ts = t.ts("2026-12").await;
    assert_eq!(
        (
            day(&ts, "2026-12-04")["kind"].as_str(),
            day(&ts, "2026-12-04")["label"].as_str()
        ),
        (Some("leave"), Some("Annual leave"))
    );

    events
        .retain(|e| e["title"] != "Bob - Leave" && !e["title"].as_str().unwrap().starts_with("BD"));
    set_events(&t.c, &events);
    let ts = t.ts("2026-12").await;
    assert_eq!(day(&ts, "2026-12-01")["kind"], "work");
    assert_eq!(day(&ts, "2026-12-07")["kind"], "future");

    // Disconnected: the stored days stay.
    *t.c.dashboard.test_calendar.lock().unwrap() =
        Some(json!({ "connected": false, "events": [] }));
    let ts = t.ts("2026-12").await;
    assert_eq!(day(&ts, "2026-12-04")["kind"], "leave");
    // Bad input.
    assert_eq!(
        call(
            &t.c,
            "PUT",
            "/dashboard/timesheet/leave-names",
            Some(json!({ "names": ["x".repeat(41)] }))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        call(
            &t.c,
            "PUT",
            "/dashboard/timesheet/leave-names",
            Some(json!({ "names": "Bob" }))
        )
        .await
        .0,
        400
    );
}

async fn add_leave(t: &T, date: &str, kind: &str, who: &[&str], half: bool) {
    let props = json!({
        "Name": { "title": [{ "type": "text", "text": { "content": "Leave" }, "plain_text": "Leave" }] },
        "Date": { "date": { "start": date, "end": null } },
        "Type": { "select": { "id": kind } },
        "Half day": { "checkbox": half },
        "Person": { "people": who.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() },
    });
    t.f.control("notion/add", json!({ "ds": LEAVE_DS, "props": props }))
        .await;
}

#[tokio::test]
async fn a_team_leave_calendar_counts_only_my_rows() {
    let t = setup().await;
    add_leave(&t, "2026-12-01", "lv-annual", &[COLLEAGUE], false).await;
    add_leave(&t, "2026-12-02", "lv-annual", &[ME], true).await;
    add_leave(&t, "2026-11-30", "lv-outing", &[], false).await;
    add_leave(&t, "2026-11-27", "lv-holiday", &[COLLEAGUE], false).await;
    t.c.notion.sync(&t.c, true).await.unwrap();
    t.filter_me().await;
    let ts = t.ts("2026-12").await;
    assert_eq!(day(&ts, "2026-12-01")["kind"], "work");
    assert_eq!(
        (
            day(&ts, "2026-12-02")["kind"].as_str(),
            day(&ts, "2026-12-02")["label"].as_str()
        ),
        (Some("half"), Some("Annual leave (half day)"))
    );
    assert_eq!(
        (
            day(&ts, "2026-12-03")["kind"].as_str(),
            day(&ts, "2026-12-03")["label"].as_str()
        ),
        (Some("leave"), Some("Sick leave"))
    );
    assert!(ts["sources"]["leave"].as_str().unwrap().contains("Person"));
    let nov = t.ts("2026-11").await;
    assert_eq!(
        (
            day(&nov, "2026-11-30")["kind"].as_str(),
            day(&nov, "2026-11-30")["label"].as_str()
        ),
        (Some("holiday"), Some("Outing"))
    );
    assert_eq!(
        (
            day(&nov, "2026-11-27")["kind"].as_str(),
            day(&nov, "2026-11-27")["label"].as_str()
        ),
        (Some("holiday"), Some("Company holiday"))
    );
}

#[tokio::test]
async fn counts_only_my_tasks() {
    let t = setup().await;
    let props = json!({
        "Name": { "title": [{ "type": "text", "text": { "content": "Their task" }, "plain_text": "Their task" }] },
        "Status": { "status": { "id": "st-doing" } },
        "Assignee": { "people": [{ "id": COLLEAGUE }] },
    });
    t.f.control("notion/add", json!({ "ds": TASKS_DS, "props": props }))
        .await;
    t.c.notion.sync(&t.c, true).await.unwrap();
    let before = t.ts("2026-12").await;
    assert_eq!(hours(day(&before, "2026-12-04")), hm(&[]), "in progress is no work");
    t.filter_me().await;
    t.c.notion.sync(&t.c, true).await.unwrap();
    let ts = t.ts("2026-12").await;
    // Only mine, and as many hours as their points stand for: Friday goes with Wednesday's code.
    assert_eq!(hours(day(&ts, "2026-12-04")), hm(&[("DEV-141", 8.0)]));
}

/// Hours per task over some days of the timesheet.
fn sheet(ts: &Value, from: &str, to: &str) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    for d in ts["days"].as_array().unwrap().iter().filter(|d| (from..=to).contains(&d["date"].as_str().unwrap())) {
        for (k, h) in hours(d) {
            *out.entry(k).or_insert(0.0) += h;
        }
    }
    out
}

fn points_as_hours(p: &Value) -> BTreeMap<String, f64> {
    let of = |x: &Value| (x["taskId"].as_str().unwrap().to_string(), x["points"].as_f64().unwrap() * 4.0);
    p["tasks"].as_array().unwrap().iter().map(of).collect()
}

#[tokio::test]
async fn the_timesheet_follows_the_points() {
    let t = team().await;
    let me = format!("/points?person={ME}");
    // Sprint 103: Tue 1 Dec is its Break Down day, Wed 2 h OT on DEV-143, Thu sick leave, today is Fri.
    let (_, p) = t.get(&me).await;
    let ts = t.ts("2026-12").await;
    assert_eq!(p["total"], 4.5);
    assert_eq!(sheet(&ts, "2026-12-02", "2026-12-04"), points_as_hours(&p), "{p}");
    for x in p["tasks"].as_array().unwrap() {
        assert_eq!(x["hours"].as_f64().unwrap(), x["points"].as_f64().unwrap() * 4.0, "{x}");
    }
    assert_eq!(day(&ts, "2026-12-02")["total"], 10);
    assert_eq!(day(&ts, "2026-12-04")["total"], 8);
    assert!(hours(day(&ts, "2026-12-02"))["DEV-143"] >= 2.0, "overtime stays on its task and day");
    assert_eq!(day(&ts, "2026-12-03")["total"], 0);

    // A status that earns no points has no hours either: DEV-143 (In review) keeps only its OT.
    let (_, mut cfg) = t.get("/config").await;
    cfg["pointStatuses"] = json!(["in progress"]);
    assert_eq!(call(&t.c, "PUT", "/dashboard/config", Some(cfg.clone())).await.0, 200);
    let ts = t.ts("2026-12").await;
    assert_eq!(hours(day(&ts, "2026-12-02"))["DEV-143"], 2.0);
    assert!(!hours(day(&ts, "2026-12-04")).contains_key("DEV-143"));
    cfg["pointStatuses"] = json!([]);
    assert_eq!(call(&t.c, "PUT", "/dashboard/config", Some(cfg)).await.0, 200);

    // Hours typed by hand stay; the other days still add up.
    let page = day(&ts, "2026-12-02")["records"].as_array().unwrap().iter().find(|r| r["taskId"] == "DEV-141").unwrap()["pageId"].clone();
    let rec = json!({ "date": "2026-12-04", "pageId": page, "taskId": "DEV-141", "title": "", "projectName": "Customer Portal", "projectCode": "CP-01", "manHour": 8 });
    let put = call(&t.c, "PUT", "/dashboard/timesheet/overrides/2026-12-04", Some(json!({ "records": [rec] }))).await;
    assert_eq!(put.0, 200);
    let (_, p) = t.get(&me).await;
    let ts = t.ts("2026-12").await;
    assert_eq!(hours(day(&ts, "2026-12-04")), hm(&[("DEV-141", 8.0)]));
    assert_eq!(sheet(&ts, "2026-12-02", "2026-12-04"), points_as_hours(&p), "{p}");
}

#[tokio::test]
async fn overview() {
    let t = setup().await;
    let (s, o) = t.get("/overview").await;
    assert_eq!(s, 200, "{o}");
    assert_eq!(o["today"], "2026-12-04");
    let titles: Vec<&str> = o["sprint"]["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"Refactor auth middleware"));
    assert!(!titles.contains(&"Upgrade Node to 24"));
    assert_eq!(o["sprint"]["tasks"][0]["group"], "doing");
    assert!(o["sprint"]["daysLeft"].as_i64().unwrap() > 0);
    let due: Vec<&str> = o["due"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["title"].as_str().unwrap())
        .collect();
    assert_eq!(due, ["Refactor auth middleware"]);
    assert_eq!(o["due"][0]["overdue"], false);
    assert_eq!(o["month"]["month"], "2026-12");
    assert_eq!(
        (
            o["month"]["hours"].as_f64(),
            o["month"]["target"].as_f64(),
            o["month"]["leaveDays"].as_f64()
        ),
        (Some(18.0), Some(24.0), Some(1.0))
    );
    assert_eq!(
        o["leaveYear"],
        json!([{ "type": "Sick leave", "taken": 1, "planned": 0 }])
    );
    let commits = o["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 14);
    assert_eq!(commits.last().unwrap()["date"], "2026-12-04");
    assert!(
        commits
            .iter()
            .map(|c| c["count"].as_i64().unwrap())
            .sum::<i64>()
            > 0
    );
}

#[tokio::test]
async fn drops_commits_that_are_not_mine() {
    let t = setup().await;
    let ts = t.ts("2026-12").await;
    let page = day(&ts, "2026-12-01")["records"][0]["pageId"]
        .as_str()
        .unwrap()
        .to_string();
    t.c.db
        .conn()
        .execute("INSERT INTO activity (date, page_id, kind, ref) VALUES ('2026-11-30', ?1, 'commit', 'deadbeef')", [&page])
        .unwrap();
    assert_eq!(call(&t.c, "POST", "/dashboard/rescan", None).await.0, 200);
    let nov = t.ts("2026-11").await;
    assert_eq!(day(&nov, "2026-11-30")["kind"], "empty");
    assert_eq!(day(&nov, "2026-11-27")["kind"], "empty");
    assert_eq!(day(&nov, "2026-11-28")["kind"], "off");
}

#[tokio::test]
async fn manual_override_and_exports() {
    let t = setup().await;
    let rec = json!({ "date": "2026-12-01", "pageId": null, "taskId": "MEETING", "title": "", "projectName": "Internal Tools", "projectCode": "IT-07", "manHour": 8 });
    let (s, _) = call(
        &t.c,
        "PUT",
        "/dashboard/timesheet/overrides/2026-12-01",
        Some(json!({ "records": [rec] })),
    )
    .await;
    assert_eq!(s, 200);
    let ts = t.ts("2026-12").await;
    assert_eq!(
        (
            day(&ts, "2026-12-01")["overridden"].as_bool(),
            day(&ts, "2026-12-01")["total"].as_f64()
        ),
        (Some(true), Some(8.0))
    );
    assert_eq!(hours(day(&ts, "2026-12-01")), hm(&[("MEETING", 8.0)]));
    let mut bad = rec.clone();
    bad["manHour"] = json!(3.3);
    assert_eq!(
        call(
            &t.c,
            "PUT",
            "/dashboard/timesheet/overrides/2026-12-01",
            Some(json!({ "records": [bad] }))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        call(
            &t.c,
            "PUT",
            "/dashboard/timesheet/overrides/12-01",
            Some(json!({ "records": [] }))
        )
        .await
        .0,
        400
    );
    call(
        &t.c,
        "DELETE",
        "/dashboard/timesheet/overrides/2026-12-01",
        None,
    )
    .await;
    let ts = t.ts("2026-12").await;
    assert_eq!(day(&ts, "2026-12-01")["overridden"], false);

    let r =
        t.c.handle(devhub_core::Request {
            method: "GET".into(),
            path: "/dashboard/timesheet/export?month=2026-12&format=csv".into(),
            body: Default::default(),
        })
        .await;
    let raw = r.raw.unwrap();
    assert!(raw.content_type.contains("text/csv"));
    assert!(raw.disposition.unwrap().contains("timesheet-2026-12.csv"));
    use base64::Engine;
    let text = String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(raw.data)
            .unwrap(),
    )
    .unwrap();
    assert!(
        text.contains("2026-12-01,DEV-141,Customer Portal,CP-01,8"),
        "{text}"
    );
    let r =
        t.c.handle(devhub_core::Request {
            method: "GET".into(),
            path: "/dashboard/timesheet/export?month=2026-12&format=xlsx".into(),
            body: Default::default(),
        })
        .await;
    let buf = base64::engine::general_purpose::STANDARD
        .decode(r.raw.unwrap().data)
        .unwrap();
    assert_eq!(&buf[..2], b"PK");
    assert!(buf.windows(24).any(|w| w == b"xl/worksheets/sheet2.xml"));
    assert_eq!(t.get("/timesheet?month=2026-13").await.0, 400);
}

#[tokio::test]
async fn without_a_mapping_it_says_so() {
    let d = tempfile::tempdir().unwrap();
    let c = devhub_core::testing::core_in(d.path());
    let (s, b) = call(&c, "GET", "/dashboard/timesheet?month=2026-12", None).await;
    assert_eq!(s, 404);
    assert_eq!(b["error"], "not_found");
    assert_eq!(call(&c, "GET", "/dashboard/nope", None).await.0, 404);
}

#[tokio::test]
async fn points_with_reasons_and_configurable_thresholds() {
    let t = setup().await;
    let (_, b) = t.get("/points").await;
    assert_eq!(
        (
            b["sprint"]["number"].as_i64(),
            b["sprint"]["start"].as_str()
        ),
        (Some(24), Some("2026-11-30"))
    );
    assert_eq!(b["isCurrent"], true);
    let task = |b: &Value, id: &str| {
        b["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["taskId"] == id)
            .cloned()
            .unwrap()
    };
    let a = task(&b, "DEV-141");
    assert_eq!(
        (
            a["hours"].as_f64(),
            a["points"].as_f64(),
            a["difficulty"]["source"].as_str()
        ),
        (Some(24.0), Some(6.0), Some("notion"))
    );
    // 02/12 had 2 h OT (10 h → 2.5 points): 8 h × 3 vs 2 h × 4.
    assert!(a["why"][1].as_str().unwrap().contains("2 of the day's 2.5 points"), "{a}");
    let c = task(&b, "DEV-143");
    assert_eq!(
        (c["hours"].as_f64(), c["points"].as_f64(), c["days"].as_i64()),
        (Some(2.0), Some(0.5), Some(1))
    );
    // So far: Monday is the Break Down day, Thursday sick leave; Tue, Wed, Fri = 3 × 2 + 2 h OT ÷ 4.
    // The days ahead give nothing yet.
    assert_eq!(b["total"], 6.5);
    assert_eq!((b["capacity"]["soFar"].as_f64(), b["capacity"]["daysSoFar"].as_i64()), (Some(6.5), Some(3)));
    // The whole sprint: 10 weekdays − Break Down − 1 leave day = 8 × 2, plus the OT.
    assert_eq!(
        (
            b["capacity"]["normal"].as_f64(),
            b["capacity"]["ot"].as_f64(),
            b["capacity"]["points"].as_f64(),
            b["capacity"]["leaveDays"].as_i64()
        ),
        (Some(16.0), Some(0.5), Some(16.5), Some(1))
    );
    // A day never holds more than its points: each day's tasks add up to at most 2 (+ OT).
    assert!(b["total"].as_f64() <= b["capacity"]["points"].as_f64());
    assert_eq!(b["history"].as_array().unwrap().len(), 5);
    assert_eq!(
        (
            b["history"][4]["number"].as_i64(),
            b["history"][4]["points"].as_f64()
        ),
        (Some(24), Some(6.5))
    );
    assert_eq!(b["history"][0]["capacity"], 18);
    let (_, prev) = t.get("/points?sprint=-1").await;
    assert_eq!(
        (prev["sprint"]["number"].as_i64(), prev["total"].as_f64()),
        (Some(23), Some(0.0))
    );

    let (_, mut cfg) = t.get("/config").await;
    cfg["dayPoints"] = json!(4);
    assert_eq!(
        call(&t.c, "PUT", "/dashboard/config", Some(cfg)).await.0,
        200
    );
    let (_, b) = t.get("/points").await;
    assert_eq!((b["total"].as_f64(), b["capacity"]["normal"].as_f64()), (Some(13.0), Some(32.0)));
    assert_eq!(
        call(
            &t.c,
            "PUT",
            "/dashboard/config",
            Some(json!({ "sprintDays": 0 }))
        )
        .await
        .0,
        400
    );
}

#[tokio::test]
async fn points_count_only_the_sprints_tasks_in_the_chosen_statuses() {
    let t = setup().await;
    // Tasks view follows Notion's Sprint relation → sprint numbers and dates come from Notion:
    // Sprint 103 started 1 Dec (3 days before "today", 4 Dec).
    let body = json!({ "on": true, "conds": [
        { "kind": "related", "propId": "p-sprint", "targetPropId": "p-sprint-status", "optionIds": ["sp-current"] }] });
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(body)).await.0, 200);
    t.c.notion.sync(&t.c, true).await.unwrap();
    let (_, mut cfg) = t.get("/config").await;
    cfg["pointStatuses"] = json!(["in progress"]);
    assert_eq!(call(&t.c, "PUT", "/dashboard/config", Some(cfg.clone())).await.0, 200);
    let (_, b) = t.get("/points").await;
    assert_eq!((b["sprint"]["number"].as_i64(), b["sprint"]["start"].as_str()), (Some(103), Some("2026-12-01")));
    let ids: Vec<&str> = b["tasks"].as_array().unwrap().iter().map(|x| x["taskId"].as_str().unwrap()).collect();
    // DEV-143 is in Review: left out, and DEV-141 (In progress) gets those days' points.
    assert_eq!(ids, ["DEV-141"], "{b}");
    assert_eq!(b["total"], 4.5);
    assert_eq!(b["capacity"]["unassigned"], 0);

    // No task in the chosen statuses: the days' points are shown as not on any task.
    cfg["pointStatuses"] = json!(["Not started"]); // only a Sprint 102 task is "Not started"
    assert_eq!(call(&t.c, "PUT", "/dashboard/config", Some(cfg.clone())).await.0, 200);
    let (_, b) = t.get("/points").await;
    assert_eq!((b["total"].as_f64(), b["capacity"]["unassigned"].as_f64()), (Some(0.0), Some(4.5)));

    // Statuses that don't exist on the board are ignored.
    cfg["pointStatuses"] = json!(["Doing", "Testing"]);
    assert_eq!(call(&t.c, "PUT", "/dashboard/config", Some(cfg.clone())).await.0, 200);
    let (_, b) = t.get("/points").await;
    assert_eq!(b["tasks"].as_array().unwrap().len(), 2);
    // None chosen (the default): the same.
    cfg["pointStatuses"] = json!([]);
    assert_eq!(call(&t.c, "PUT", "/dashboard/config", Some(cfg)).await.0, 200);
    let (_, b) = t.get("/points").await;
    // …so every Sprint 103 task counts; the ones nobody worked on yet have no points.
    assert_eq!(b["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(b["total"], 4.5);
}

#[tokio::test]
async fn break_down_days_earn_nothing_but_list_what_was_done() {
    let t = team().await;
    // 1 Dec becomes a Break Down day; DEV-141 had commits that day, of DEV-143 only the status moved.
    t.c.db
        .conn()
        .execute(
            "INSERT INTO activity (date, page_id, kind, ref) SELECT '2026-12-01', id, 'status', 'x' FROM notion_pages WHERE data LIKE '%Add export to CSV%'",
            [],
        )
        .unwrap();
    set_events(
        &t.c,
        &[ev("BD Northwind Ann", "2026-12-01T11:30:00+07:00", "2026-12-01T12:30:00+07:00", json!({}))],
    );
    let (_, b) = t.get("/points").await;
    assert_eq!(b["capacity"]["bdDays"], 1);
    assert_eq!(b["capacity"]["normal"], 16, "the BD day holds no points");
    let bd = &b["breakdown"][0];
    assert_eq!(bd["date"], "2026-12-01");
    assert!(bd["label"].as_str().unwrap().contains("BD"), "{bd}");
    let ids: Vec<&str> = bd["tasks"].as_array().unwrap().iter().map(|x| x["taskId"].as_str().unwrap()).collect();
    assert_eq!(ids, ["DEV-141"], "{bd}");
    // No task's reasons mention 1 Dec: nothing from that day was counted.
    for task in b["tasks"].as_array().unwrap() {
        assert!(!task["why"].to_string().contains("01/12"), "{task}");
    }
}

#[tokio::test]
async fn a_big_board_is_parsed_once_and_follows_changes() {
    let t = setup().await;
    // 10,000 more tasks in the Notion cache (the user's real board has ~11,000).
    {
        let c = t.c.db.conn();
        let (ds, data): (String, String) = c
            .query_row("SELECT data_source_id, data FROM notion_pages WHERE data LIKE '%Refactor auth%'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        let tx = c.unchecked_transaction().unwrap();
        for i in 0..10_000 {
            let id = format!("eeeeeeee-0000-4000-8000-{i:012}");
            let mut v: Value = serde_json::from_str(&data).unwrap();
            v["id"] = json!(id);
            v["title"] = json!(format!("Old task {i}"));
            let v = v.to_string().replace("DEV-141", &format!("DEV-9{i:05}"));
            tx.execute(
                "INSERT INTO notion_pages (id, data_source_id, last_edited, data) VALUES (?1, ?2, '2020-01-01T00:00:00.000Z', ?3)",
                (&id, &ds, v),
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    let time = |label: &'static str| {
        let c = t.c.clone();
        async move {
            let at = std::time::Instant::now();
            let (s, b) = call(&c, "GET", "/dashboard/timesheet?month=2026-12", None).await;
            assert_eq!(s, 200, "{label}: {b}");
            at.elapsed()
        }
    };
    let first = time("first").await;
    let second = time("second").await;
    // The board is parsed once and reused: later loads skip the 10,000-task parse.
    assert!(second * 2 < first, "first {first:?}, second {second:?}");

    // A change in Notion's cache (here a renamed task) is seen at once, not after a restart.
    t.c.db
        .conn()
        .execute(
            "UPDATE notion_pages SET data = replace(data, 'Refactor auth middleware', 'Refactor auth v2') WHERE data LIKE '%Refactor auth middleware%' AND id NOT LIKE 'eeeeeeee%'",
            [],
        )
        .unwrap();
    let (_, b) = t.get("/points").await;
    assert!(b.to_string().contains("Refactor auth v2"), "{b}");
    // The picker of a manual edit has every task; the month itself does not carry them.
    let (st, list) = t.get("/timesheet/tasks").await;
    assert_eq!(st, 200);
    assert!(list.as_array().unwrap().len() > 10_000);
    assert!(list[0]["taskId"].is_string() && list[0]["projectCode"].is_string());
    let (_, month) = t.get("/timesheet?month=2026-12").await;
    assert_eq!(month["tasks"], Value::Null);
}

/// A colleague's task in Sprint 103 (`sprint` is the Notion page of that sprint).
async fn add_their_task(t: &T, title: &str, status: &str, diff: &str, sprint: &Value, who: &[&str]) -> Value {
    let props = json!({
        "Name": { "title": [{ "type": "text", "text": { "content": title }, "plain_text": title }] },
        "Status": { "status": { "id": status } },
        "Assignee": { "people": who.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() },
        "Difficulty": { "select": { "id": diff } },
        "Sprint": { "relation": [sprint] },
    });
    let page = t.f.control("notion/add", json!({ "ds": TASKS_DS, "props": props })).await;
    assert!(page["id"].is_string(), "{page}");
    page
}

/// The Tasks filter follows Notion's current sprint and holds only my tasks; the colleague has
/// two tasks of their own in it and one with me.
async fn team() -> T {
    let t = setup().await;
    let mine: String =
        t.c.db
            .conn()
            .query_row("SELECT data FROM notion_pages WHERE data LIKE '%Refactor auth%'", [], |r| r.get(0))
            .unwrap();
    let id = serde_json::from_str::<Value>(&mine).unwrap()["id"].as_str().unwrap().to_string();
    let page = t.f.control("notion/page", json!({ "id": id })).await;
    let sprint = page["properties"]["Sprint"]["relation"][0].clone();
    assert!(sprint["id"].is_string(), "{page}");
    add_their_task(&t, "Their big task", "st-doing", "df-4", &sprint, &[COLLEAGUE]).await;
    add_their_task(&t, "Their small task", "st-review", "df-2", &sprint, &[COLLEAGUE]).await;
    add_their_task(&t, "Shared task", "st-doing", "df-3", &sprint, &[ME, COLLEAGUE]).await;
    // Saving the filter starts a sync too, so the tasks are there first.
    let body = json!({ "on": true, "conds": [
        { "kind": "person", "propId": "p-assignee", "userIds": [ME] },
        { "kind": "related", "propId": "p-sprint", "targetPropId": "p-sprint-status", "optionIds": ["sp-current"] }] });
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(body)).await.0, 200);
    t.c.notion.sync(&t.c, true).await.unwrap();
    t
}

fn titles(rows: &Value) -> std::collections::BTreeSet<String> {
    rows.as_array().unwrap().iter().map(|x| x["title"].as_str().unwrap().to_string()).collect()
}

fn set(names: &[&str]) -> std::collections::BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn the_person_filter_lists_who_has_tasks() {
    let t = team().await;
    let (s, b) = t.get("/people").await;
    assert_eq!(s, 200, "{b}");
    assert_eq!(b["property"], "Assignee");
    let list = b["people"].as_array().unwrap();
    // The user first, then by name; each person once however many tasks they have.
    assert_eq!(list.len(), 2, "{b}");
    assert_eq!((list[0]["id"].as_str(), list[0]["me"].as_bool()), (Some(ME), Some(true)));
    assert_eq!(list[1], json!({ "id": COLLEAGUE, "name": "Fuse", "me": false }));
    assert_eq!(b["filtered"], json!([list[0]["name"]]));
}

#[tokio::test]
async fn points_are_worked_out_again_for_the_picked_person() {
    let t = team().await;
    let person = |id: &str| format!("/points?person={id}");
    let (_, unset) = t.get("/points").await;
    // Nobody picked: the Tasks filter names me, so only my tasks share my points.
    assert_eq!(unset["person"], Value::Null);
    assert_eq!(
        titles(&unset["tasks"]),
        set(&["Refactor auth middleware", "Add export to CSV"])
    );
    let (_, all) = t.get("/points?person=everyone").await;
    assert_eq!((all["tasks"].as_array().unwrap().len(), all["total"].as_f64()), (2, Some(4.5)));
    let (s, theirs) = t.get(&person(COLLEAGUE)).await;
    assert_eq!(s, 200, "{theirs}");
    assert_eq!((theirs["person"]["name"].as_str(), theirs["own"].as_bool()), (Some("Fuse"), Some(false)));
    assert_eq!(titles(&theirs["tasks"]), set(&["Their big task", "Their small task", "Shared task"]));
    // My sick leave and OT are not theirs. The sprint started on Tuesday (Break Down) and today is
    // Friday: Wed, Thu, Fri = 3 man-days × 2 = 6, of the 18 the whole sprint can give.
    assert_eq!(theirs["capacity"]["points"], 18, "{}", theirs["capacity"]);
    assert_eq!((theirs["capacity"]["leaveDays"].as_i64(), theirs["total"].as_f64()), (Some(0), Some(6.0)));
    assert_eq!(theirs["capacity"]["daysSoFar"], 3);
    assert_eq!(theirs["history"][4]["points"], 6);
    assert_eq!(theirs["totalTasks"], 3);

    let (_, mine) = t.get(&person(ME)).await;
    assert_eq!(mine["own"], true);
    assert_eq!(
        titles(&mine["tasks"]),
        set(&["Refactor auth middleware", "Add export to CSV"])
    );
    assert_eq!((mine["capacity"]["leaveDays"].as_i64(), mine["total"].as_f64()), (Some(1), Some(4.5)));

    // Their leave: a Notion row with their name, and a calendar event with their name.
    add_leave(&t, "2026-12-07", "lv-annual", &[COLLEAGUE], false).await;
    t.c.notion.sync(&t.c, true).await.unwrap();
    set_events(
        &t.c,
        &[
            ev("Fuse (Kote) Leave", "2026-12-08", "2026-12-09", json!({})),
            ev("Vacation leave", "2026-12-09", "2026-12-10", json!({ "attendees": [] })), // mine
        ],
    );
    let (_, theirs) = t.get(&person(COLLEAGUE)).await;
    assert_eq!((theirs["capacity"]["leaveDays"].as_i64(), theirs["total"].as_f64()), (Some(2), Some(6.0)));
    assert_eq!(theirs["capacity"]["points"], 14, "leave ahead lowers what the sprint can give, not the points so far");
    let (_, mine) = t.get(&person(ME)).await;
    assert_eq!((mine["capacity"]["leaveDays"].as_i64(), mine["total"].as_f64()), (Some(2), Some(4.5)));
    // A leave day that has passed does take its 2 points away.
    set_events(&t.c, &[ev("Fuse Leave", "2026-12-02", "2026-12-03", json!({}))]);
    let (_, theirs) = t.get(&person(COLLEAGUE)).await;
    assert_eq!((theirs["capacity"]["daysSoFar"].as_i64(), theirs["total"].as_f64()), (Some(2), Some(4.0)));

    // Someone without tasks: nothing on a task, and no error.
    let (s, none) = t.get(&person("aaaaaaaa-0000-4000-8000-00000000ffff")).await;
    assert_eq!((s, none["tasks"].as_array().unwrap().len(), none["total"].as_f64()), (200, 0, Some(0.0)));
    // Not an id.
    for bad in ["a%20b", "x%27--", &"a".repeat(65)] {
        assert_eq!(t.get(&person(bad)).await.0, 400, "{bad}");
    }
}

#[tokio::test]
async fn overview_follows_the_person_and_keeps_my_own_work_mine() {
    let t = team().await;
    let get = |who: &'static str| {
        let t = &t;
        async move { t.get(&format!("/overview?person={who}")).await.1 }
    };
    let (_, unset) = t.get("/overview").await;
    assert_eq!(
        titles(&unset["sprint"]["tasks"]),
        set(&["Refactor auth middleware", "Add export to CSV", "Upgrade Node to 24", "Shared task"])
    );
    let theirs = get(COLLEAGUE).await;
    assert_eq!(titles(&theirs["sprint"]["tasks"]), set(&["Their big task", "Their small task", "Shared task"]));
    assert_eq!((theirs["own"].as_bool(), theirs["leaveYear"].clone()), (Some(false), json!([])));
    let commits = |o: &Value| o["commits"].as_array().unwrap().iter().map(|c| c["count"].as_i64().unwrap()).sum::<i64>();
    assert_eq!(commits(&theirs), 0, "commits on this computer are mine");
    assert!(commits(&get(ME).await) > 0);
    assert_eq!(get("everyone").await["sprint"]["tasks"].as_array().unwrap().len(), 6);

    // Looking at someone else never changes my timesheet, and their marks are not mine.
    let (_, ts) = t.get("/timesheet?month=2026-12").await;
    assert!(!ts["days"].to_string().contains("Their big task"), "{ts}");
}

#[tokio::test]
async fn until_the_user_says_who_they_are_nobody_gets_their_work() {
    let t = team().await;
    assert_eq!(call(&t.c, "PUT", "/tasks/filter", Some(json!({ "on": true, "conds": [] }))).await.0, 200);
    let mine = format!("/overview?person={ME}");
    let (_, o) = t.get(&mine).await;
    assert_eq!(o["own"], false);
    let (_, b) = t.get("/people").await;
    assert!(b["people"].as_array().unwrap().iter().all(|p| p["me"] == false), "{b}");
    // "This is me".
    let set = json!({ "personFilter": { "me": ME, "pages": {} } });
    assert_eq!(call(&t.c, "PATCH", "/settings", Some(set)).await.0, 200);
    let (_, o) = t.get(&mine).await;
    assert_eq!((o["own"].as_bool(), o["leaveYear"][0]["type"].as_str()), (Some(true), Some("Sick leave")));
    let (_, theirs) = t.get(&format!("/overview?person={COLLEAGUE}")).await;
    assert_eq!(theirs["own"], false);
}

// --- the sprint summary the Telegram bot sends --------------------------------------------------

const OWNER: i64 = 555004821;

async fn pair_phone(t: &T) {
    let token = "123456789:AAFakeTokenForDevHubTestsOnly0000000";
    call(&t.c, "PUT", "/connections/telegram/token", Some(json!({ "token": token }))).await;
    let mut said = false;
    for _ in 0..500 {
        let s = call(&t.c, "GET", "/telegram", None).await.1;
        if !s["paired"].is_null() {
            return;
        }
        if let Some(code) = s["pairing"]["code"].as_str().filter(|_| !said && s["polling"] == "polling") {
            t.f.control("telegram/say", json!({ "text": code })).await;
            said = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("not paired");
}

/// The summaries the phone got, oldest first.
async fn summaries(t: &T) -> Vec<String> {
    let sent = t.f.control("telegram/sent", json!({ "chatId": OWNER })).await;
    let texts = sent.as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string());
    texts.filter(|x| x.starts_with("Sprint ")).collect()
}

async fn switch(t: &T, on: bool, time: &str) -> Value {
    let (s, b) = call(&t.c, "PUT", "/telegram/summary", Some(json!({ "on": on, "time": time }))).await;
    assert_eq!(s, 200, "{b}");
    b
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bot_sends_my_points_once_on_my_last_working_day() {
    use devhub_core::telegram::summary::check;
    let t = team().await;
    pair_phone(&t).await;
    let last = |offset: i64| {
        let c = t.c.clone();
        async move {
            let b = call(&c, "GET", &format!("/dashboard/points?sprint={offset}&person={ME}"), None).await.1;
            b["lastWorkDay"].as_str().unwrap().to_string()
        }
    };
    let end = last(0).await;
    let prev = last(-1).await;
    assert!(prev.as_str() < "2026-12-04" && end.as_str() > "2026-12-04", "{prev} {end}");

    // Off until the user turns it on.
    let (_, v) = call(&t.c, "GET", "/telegram/summary", None).await;
    assert_eq!((v["on"].as_bool(), v["time"].as_str(), v["next"]["date"].as_str()), (Some(false), Some("17:00"), Some(end.as_str())));
    check(&t.c, &format!("{end} 18:00")).await.unwrap();
    assert!(summaries(&t).await.is_empty());

    // On: not before its time, and never a sprint that ended before it was turned on.
    assert_eq!(switch(&t, true, "17:00").await["next"]["date"], json!(end));
    check(&t.c, "2026-12-04 23:59").await.unwrap();
    check(&t.c, &format!("{end} 16:59")).await.unwrap();
    assert!(summaries(&t).await.is_empty());

    // At its time: my points only, and once.
    check(&t.c, &format!("{end} 17:00")).await.unwrap();
    check(&t.c, &format!("{end} 17:01")).await.unwrap();
    check(&t.c, "2026-12-31 09:00").await.unwrap();
    let got = summaries(&t).await;
    assert_eq!(got.len(), 1, "{got:?}");
    let mine = t.get(&format!("/points?person={ME}")).await.1;
    assert_eq!(json!(got[0]), mine["summary"]);
    assert!(got[0].contains("(total 4.5 points)") && !got[0].contains("Fuse"), "{}", got[0]);
    let log = call(&t.c, "GET", "/telegram", None).await.1["log"][0].clone();
    assert_eq!((log["command"].as_str(), log["result"].as_str()), (Some("(sprint summary)"), Some("ok")));

    // Send now: another one, whenever.
    assert_eq!(call(&t.c, "POST", "/telegram/summary/send", None).await.0, 200);
    assert_eq!(summaries(&t).await.len(), 2);
    t.c.telegram.stop(&t.c).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missed_summary_is_sent_later_and_leave_moves_it() {
    use devhub_core::telegram::summary::check;
    let t = team().await;
    pair_phone(&t).await;
    let view = switch(&t, true, "17:00").await;
    let end = view["next"]["date"].as_str().unwrap().to_string();
    // Leave on the last day: the working day before it.
    let next = devhub_core::dates::plus_days(end.parse().unwrap(), 1).to_string();
    set_events(&t.c, &[ev("Vacation leave", &end, &next, json!({ "attendees": [] }))]);
    let moved = call(&t.c, "GET", "/telegram/summary", None).await.1["next"]["date"].as_str().unwrap().to_string();
    assert!(moved < end, "{moved} {end}");

    // No phone to send to: nothing is marked as sent, so it goes out once there is one again.
    t.c.telegram.stop(&t.c).await;
    assert!(check(&t.c, &format!("{moved} 17:00")).await.is_err());
    t.c.telegram.start(&t.c).await;
    check(&t.c, &format!("{next} 08:30")).await.unwrap();
    check(&t.c, &format!("{next} 17:00")).await.unwrap();
    assert_eq!(summaries(&t).await.len(), 1);

    for bad in [json!({ "on": true }), json!({ "on": true, "time": "25:00" }), json!({ "on": "yes", "time": "17:00" })] {
        assert_eq!(call(&t.c, "PUT", "/telegram/summary", Some(bad)).await.0, 400);
    }
    t.c.telegram.stop(&t.c).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_summary_while_devhub_does_not_know_who_i_am() {
    use devhub_core::telegram::summary::check;
    let t = setup().await;
    pair_phone(&t).await;
    let v = switch(&t, true, "17:00").await;
    assert!(v["problem"].as_str().unwrap().contains("This is me"), "{v}");
    assert!(check(&t.c, "2026-12-31 17:00").await.is_err());
    assert_eq!(call(&t.c, "POST", "/telegram/summary/send", None).await.0, 502);
    assert!(summaries(&t).await.is_empty());
    t.c.telegram.stop(&t.c).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_clock_sends_the_summary_by_itself() {
    let t = team().await;
    pair_phone(&t).await;
    // On leave for the rest of the sprint: today is the last working day.
    set_events(&t.c, &[ev("Vacation leave", "2026-12-05", "2026-12-20", json!({ "attendees": [] }))]);
    switch(&t, true, "23:59").await;
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    let n = devhub_core::dates::now_local();
    let time = format!("{:02}:{:02}", n.hour(), n.minute());
    if time == "23:59" {
        return; // the one minute of the day in which "later today" does not exist
    }
    assert!(summaries(&t).await.is_empty());
    switch(&t, true, &time).await;
    for _ in 0..200 {
        if !summaries(&t).await.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    assert_eq!(summaries(&t).await.len(), 1);
    t.c.telegram.stop(&t.c).await;
}

/// Everything the phone got that starts like a report, oldest first.
async fn reports(t: &T) -> Vec<String> {
    let sent = t.f.control("telegram/sent", json!({ "chatId": OWNER })).await;
    let texts = sent.as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string());
    texts.filter(|x| x.starts_with("📋")).collect()
}

/// A commit on a task branch that changes `file`.
fn commit(t: &T, branch: &str, file: &str, msg: &str, at: &str) {
    let dir = t._d.path().join("repo");
    let _ = Command::new("git").args(["branch", branch, "main"]).current_dir(&dir).output();
    git(&dir, &["switch", "-q", branch], None);
    let f = dir.join(file);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, format!("{msg} {at}")).unwrap();
    git(&dir, &["add", "-A"], None);
    git(&dir, &["-c", "user.email=dev@example.com", "commit", "-q", "-m", msg], Some(at));
}
/// Claude Code's folder, one for all tests here (it comes from the environment); each test has its
/// own project in it.
fn claude_dir() -> std::path::PathBuf {
    static DIR: std::sync::LazyLock<tempfile::TempDir> = std::sync::LazyLock::new(|| {
        let d = tempfile::tempdir().unwrap();
        std::env::set_var("CLAUDE_CONFIG_DIR", d.path());
        d
    });
    DIR.path().to_path_buf()
}
const IMAGE_BLOCK: &str = "eeeeeeee-0000-4000-8000-000000000001";
const AUTH: &str = "feature/DEV-141-refactor-auth";

async fn daily(t: &T, lang: &str, since: &str) -> Value {
    let (s, b) = call(&t.c, "PUT", "/telegram/daily", Some(json!({ "on": true, "time": "17:00", "lang": lang }))).await;
    assert_eq!(s, 200, "{b}");
    // The bot's own clock looks once (nothing is due since just now); from here the test decides.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let mut v = t.c.db.setting("telegram.dailyReport").unwrap().unwrap();
    v["since"] = json!(since);
    t.c.db.put_setting("telegram.dailyReport", &v).unwrap();
    b
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bot_reports_my_day_once_after_each_working_day() {
    use devhub_core::telegram::daily::check;
    let t = team().await;
    commit(&t, AUTH, "a.ts", "friday", "2026-12-04T10:00:00");
    pair_phone(&t).await;
    let v = daily(&t, "en", "2026-11-01 00:00").await;
    assert_eq!((v["on"].as_bool(), v["lang"].as_str(), v["problem"].as_str()), (Some(true), Some("en"), None), "{v}");

    // Thursday was sick leave, so before Friday's time the last one due is Wednesday's.
    check(&t.c, "2026-12-04 16:59").await.unwrap();
    assert!(reports(&t).await[0].starts_with("📋 Daily report · 02/12/2026"), "{:?}", reports(&t).await);
    check(&t.c, "2026-12-04 17:00").await.unwrap();
    check(&t.c, "2026-12-04 17:01").await.unwrap();
    // Nothing on the weekend.
    check(&t.c, "2026-12-06 18:00").await.unwrap();
    let got = reports(&t).await;
    assert_eq!(got.len(), 2, "{got:?}");
    let today = &got[1];
    assert!(today.starts_with("📋 Today's work · 04/12/2026"), "{today}");
    // The id and title come from Notion, the words from Claude; a colleague's task is not in it.
    assert!(today.contains("DEV-141 · Refactor auth middleware") && today.contains("Done\n• Work on 1"), "{today}");
    assert!(today.contains("Problem\n• ") && !today.contains("Their"), "{today}");
    let log = call(&t.c, "GET", "/telegram", None).await.1["log"][0].clone();
    assert_eq!((log["command"].as_str(), log["result"].as_str()), (Some("(daily report)"), Some("ok")));

    // Thai, now.
    daily(&t, "th", "2026-11-01 00:00").await;
    assert_eq!(call(&t.c, "POST", "/telegram/daily/send", None).await.0, 200);
    assert!(reports(&t).await[2].starts_with("📋 สรุปงานวันนี้ · 04/12/2026"));
    for bad in [json!({ "on": true, "time": "17:00" }), json!({ "on": true, "time": "17:00", "lang": "xx" }), json!({ "on": true, "time": "5pm", "lang": "th" })] {
        assert_eq!(call(&t.c, "PUT", "/telegram/daily", Some(bad)).await.0, 400);
    }
    t.c.telegram.stop(&t.c).await;
}

/// A report Claude refuses to write: nothing goes out until the third try.
async fn insist(t: &T, now: &str) {
    use devhub_core::telegram::daily::check;
    let before = reports(t).await.len();
    for _ in 0..2 {
        assert!(check(&t.c, now).await.unwrap_err().contains("Claude"));
    }
    assert_eq!(reports(t).await.len(), before);
    check(&t.c, now).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_holds_coding_in_work_hours_and_named_overtime_only() {
    let t = team().await;
    let claude = claude_dir();
    let (export, node) = ("feature/DEV-143-export", "feature/DEV-144-node");
    // DEV-143 has 2 h overtime on Wednesday the 2nd; nothing says the evening of the 4th is.
    // "FAIL": Claude refuses, so the report lists the commits themselves.
    commit(&t, export, "b.ts", "wednesday noon FAIL", "2026-12-02T12:00:00");
    commit(&t, export, "b.ts", "wednesday overtime", "2026-12-02T19:00:00");
    commit(&t, AUTH, "a.ts", "wednesday for free", "2026-12-02T21:00:00");
    commit(&t, AUTH, "a.ts", "too early", "2026-12-04T08:29:00");
    commit(&t, AUTH, "a.ts", "friday morning FAIL", "2026-12-04T08:30:00");
    commit(&t, AUTH, "docs/plan.md", "friday document", "2026-12-04T11:00:00");
    commit(&t, AUTH, "a.ts", "friday night", "2026-12-04T20:00:00");
    commit(&t, node, "README.md", "only a document", "2026-12-04T10:00:00");
    commit(&t, node, "c.ts", "only at night", "2026-12-04T23:00:00");
    assert_eq!(call(&t.c, "POST", "/dashboard/rescan", None).await.0, 200);
    let page = |title: &str| -> String {
        t.c.db.conn().query_row("SELECT id FROM notion_pages WHERE data LIKE ?1", [format!("%\"{title}%")], |r| r.get(0)).unwrap()
    };
    let log = |page: &str, kind: &str, r: &str| {
        t.c.db.conn().execute("INSERT INTO activity (date, page_id, kind, ref) VALUES ('2026-12-04', ?1, ?2, ?3)", [page, kind, r]).unwrap();
    };
    // Only a new status: no coding.
    log(&page("Fix login redirect"), "status", "st-review");
    // Code Claude edited, not committed yet.
    let dir = dunce::canonicalize(t._d.path().join("repo")).unwrap().to_string_lossy().into_owned();
    assert_eq!(call(&t.c, "POST", "/claude/projects", Some(json!({ "path": dir }))).await.0, 201);
    let folder: String = dir.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let folder = claude.join("projects").join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let edit = |file: &str, hm: &str| {
        let at = format!("2026-12-04T{hm}:00").parse::<jiff::civil::DateTime>().unwrap().to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp();
        json!({ "type": "assistant", "timestamp": at.to_string(), "message": { "content": [
            { "type": "tool_use", "name": "Edit", "input": { "file_path": format!("{dir}/{file}") } }] } }).to_string() + "\n"
    };
    std::fs::write(folder.join("s-code.jsonl"), edit("src/x.ts", "14:00")).unwrap();
    std::fs::write(folder.join("s-doc.jsonl"), edit("docs/x.md", "14:00") + &edit("src/x.ts", "19:00")).unwrap();
    log(&page("Shared task"), "session", "s-code");
    log(&page("Fix login redirect"), "session", "s-doc");
    pair_phone(&t).await;
    daily(&t, "en", "2026-11-01 00:00").await;

    // Wednesday's own report: its evening is not in it, and the overtime comes with the next one.
    insist(&t, "2026-12-04 09:00").await;
    let wed = reports(&t).await.pop().unwrap();
    assert!(wed.starts_with("📋 Daily report · 02/12/2026") && wed.contains("• wednesday noon"), "{wed}");
    assert!(!wed.contains("overtime") && !wed.contains("for free") && !wed.contains("OT:"), "{wed}");

    insist(&t, "2026-12-04 17:00").await;
    let fri = reports(&t).await.pop().unwrap();
    assert!(fri.contains("• friday morning") && !fri.contains("friday night") && !fri.contains("too early"), "{fri}");
    assert!(fri.contains("Shared task\nStatus: In progress\n\nCode edited, not committed yet"), "{fri}");
    assert!(fri.contains("DEV-143 · Add export to CSV") && fri.contains("OT: 02/12/2026 · 2 h\n\n• wednesday overtime"), "{fri}");
    for x in ["wednesday noon", "for free", "only at night", "document", "Upgrade Node", "Fix login redirect loop"] {
        assert!(!fri.contains(x), "{x}: {fri}");
    }

    // Other work hours, other report.
    let put = |b: Value| {
        let c = t.c.clone();
        async move { call(&c, "PUT", "/telegram/daily", Some(b)).await }
    };
    let (s, v) = put(json!({ "on": true, "time": "23:30", "lang": "en", "from": "08:00", "to": "23:15" })).await;
    assert_eq!((s, v["from"].as_str(), v["to"].as_str()), (200, Some("08:00"), Some("23:15")), "{v}");
    // The bot's own clock looks once after a change; it must not take one of the tries below.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert_eq!(call(&t.c, "POST", "/telegram/daily/send", None).await.0, 200);
    let late = reports(&t).await.pop().unwrap();
    for x in ["too early", "friday night", "only at night", "Fix login redirect loop"] {
        assert!(late.contains(x), "{x}: {late}");
    }
    // A task in a status only the lead sets is not reported, whatever was done on it.
    t.c.db.put_setting(devhub_core::envfile::LOCKED_KEY, &json!(["in progress"])).unwrap();
    assert_eq!(call(&t.c, "POST", "/telegram/daily/send", None).await.0, 200);
    let rest = reports(&t).await.pop().unwrap();
    assert!(!rest.contains("Refactor auth") && !rest.contains("Shared task") && rest.contains("Fix login redirect loop"), "{rest}");
    for (from, to) in [("17:00", "08:30"), ("09:00", "09:00"), ("9", "17:00")] {
        assert_eq!(put(json!({ "on": true, "time": "17:00", "lang": "en", "from": from, "to": to })).await.0, 400);
    }
    // A report sent after work holds that evening's overtime; the next one does not repeat it.
    t.c.db.put_setting(devhub_core::envfile::LOCKED_KEY, &json!([])).unwrap();
    // Again the bot's own clock looks once first: after 21:30 it would take one of the tries.
    assert_eq!(put(json!({ "on": true, "time": "21:30", "lang": "en", "from": "08:30", "to": "17:00" })).await.0, 200);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let mut v = t.c.db.setting("telegram.dailyReport").unwrap().unwrap();
    for (k, x) in [("sent", ""), ("since", "2026-11-01 00:00")] {
        v[k] = json!(x);
    }
    t.c.db.put_setting("telegram.dailyReport", &v).unwrap();
    insist(&t, "2026-12-04 09:00").await;
    let wed = reports(&t).await.pop().unwrap();
    assert!(wed.contains("OT: 02/12/2026 · 2 h\n\n• wednesday overtime"), "{wed}");
    insist(&t, "2026-12-04 21:30").await;
    let fri = reports(&t).await.pop().unwrap();
    assert!(fri.contains("04/12/2026") && fri.contains("• friday morning") && !fri.contains("wednesday"), "{fri}");
    t.c.telegram.stop(&t.c).await;
}

/// Changes the fake Notion got: not GET, and not a search or query.
async fn notion_writes(t: &T) -> usize {
    let calls = t.f.control("notion/calls", json!({})).await;
    calls.as_array().unwrap().iter().filter(|c| {
        let c = c.to_string();
        c.contains("PATCH") || c.contains("DELETE") || (c.contains("POST") && !c.contains("query") && !c.contains("search"))
    }).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_only_the_lead_changes_is_never_touched() {
    let t = team().await;
    let page = |title: &str| -> String {
        t.c.db.conn().query_row("SELECT id FROM notion_pages WHERE data LIKE ?1", [format!("%\"{title}%")], |r| r.get(0)).unwrap()
    };
    let (auth, export) = (page("Refactor auth"), page("Add export"));
    t.c.db.put_setting(devhub_core::envfile::LOCKED_KEY, &json!(["REVIEW"])).unwrap();
    let board = call(&t.c, "GET", "/tasks/board", None).await.1;
    assert_eq!(board["lockedOptionIds"], json!(["st-review"]));
    // Another task may change, but not to that status.
    let status = |o: &str| json!({ "propId": "p-status", "value": { "type": "status", "option": { "id": o, "name": "x", "color": "gray" } } });
    assert_eq!(call(&t.c, "PATCH", &format!("/tasks/pages/{auth}"), Some(status("st-todo"))).await.0, 200);
    let before = notion_writes(&t).await;
    // The lead moves it in Notion; DevHub has not synced since.
    t.f.control("notion/touch", json!({ "id": auth, "props": { "Status": { "status": { "id": "st-review" } } } })).await;

    let pid = {
        let dir = t._d.path().join("repo");
        call(&t.c, "POST", "/claude/projects", Some(json!({ "path": dir }))).await.1["id"].as_i64().unwrap()
    };
    let fix = page("Fix login redirect");
    for (method, path, body) in [
        ("PATCH", format!("/tasks/pages/{export}"), status("st-todo")),
        ("PATCH", format!("/tasks/pages/{auth}"), status("st-todo")),
        ("PATCH", format!("/tasks/pages/{fix}"), status("st-review")),
        ("PATCH", format!("/tasks/pages/{export}"), json!({ "propId": "p-diff", "value": { "type": "number", "number": 1 } })),
        ("POST", format!("/tasks/pages/{export}/comments"), json!({ "text": "hi" })),
        ("POST", format!("/tasks/pages/{export}/start"), json!({ "claudeProjectId": pid })),
        ("POST", "/tasks/pages".into(), json!({ "title": "New", "statusOptionId": "st-review" })),
    ] {
        let (s, b) = call(&t.c, method, &path, Some(body)).await;
        assert!(matches!(s, 400 | 409), "{method} {path}: {s} {b}");
        if s == 400 {
            assert!(path.contains(&export), "{b}"); // the difficulty here is a select
        }
    }
    assert_eq!(notion_writes(&t).await, before, "nothing reached Notion");

    // Claude in DevHub, in Auto mode.
    let mut rx = t.c.events.subscribe();
    let mut run = String::new();
    for (prompt, allowed) in [
        (format!(r#"notion API-patch-page {{"page_id":"{fix}","properties":{{"Difficulty":1}}}}"#), true),
        (format!(r#"notion API-retrieve-a-page {{"page_id":"{export}"}}"#), true),
        (format!(r#"notion API-patch-page {{"page_id":"{export}","properties":{{"Difficulty":1}}}}"#), false),
        (format!(r#"notion API-patch-page {{"page_id":"{}","archived":true}}"#, auth.replace('-', "")), false),
        (format!(r#"notion API-patch-page {{"page_id":"{fix}","properties":{{"Status":{{"status":{{"name":"Review"}}}}}}}}"#), false),
        (format!(r#"notion API-patch-page {{"page_id":"{fix}","properties":{{"Status":{{"status":{{"id":"st-review"}}}}}}}}"#), false),
        (format!(r#"notion API-create-a-comment {{"parent":{{"page_id":"{export}"}}}}"#), false),
        (format!(r#"bash curl -X PATCH https://api.notion.com/v1/pages/{export} -d x"#), false),
        (r#"notion API-update-a-block {"block_id":"BLOCK"}"#.replace("BLOCK", IMAGE_BLOCK), false),
    ] {
        let (path, body) = if run.is_empty() {
            ("/claude/runs".to_string(), json!({ "projectId": pid, "prompt": prompt, "mode": "auto" }))
        } else {
            (format!("/claude/runs/{run}/messages"), json!({ "text": prompt }))
        };
        let (s, b) = call(&t.c, "POST", &path, Some(body)).await;
        assert!(s < 300, "{b}");
        if run.is_empty() {
            run = b["id"].as_str().unwrap().into();
        }
        let end = std::time::Duration::from_secs(20);
        let got = tokio::time::timeout(end, async {
            loop {
                let Ok(e) = rx.recv().await else { continue };
                let st = e["item"]["status"].as_str().unwrap_or("").to_string();
                if e["type"] == "claude.item" && e["item"]["kind"] == "tool" && matches!(st.as_str(), "ok" | "denied" | "error") {
                    return st;
                }
            }
        }).await.expect("a finished tool call");
        assert_eq!(got, if allowed { "ok" } else { "denied" }, "{prompt}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_goes_out_without_claude_and_after_telegram_failed() {
    use devhub_core::telegram::daily::check;
    let t = team().await;
    // "FAIL" makes the scripted Claude refuse.
    commit(&t, AUTH, "a.ts", "FAIL on purpose", "2026-12-04T10:00:00");
    pair_phone(&t).await;
    daily(&t, "en", "2026-12-04 00:00").await;
    // Claude is asked again before the commits stand in for its words.
    for _ in 0..2 {
        assert!(check(&t.c, "2026-12-04 17:00").await.unwrap_err().contains("Claude"));
    }
    assert!(reports(&t).await.is_empty());
    t.c.telegram.stop(&t.c).await;
    assert!(check(&t.c, "2026-12-04 17:00").await.is_err());
    t.c.telegram.start(&t.c).await;
    check(&t.c, "2026-12-04 17:05").await.unwrap();
    let got = reports(&t).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].contains("Claude could not summarise") && got[0].contains("Refactor auth middleware"), "{}", got[0]);
    t.c.telegram.stop(&t.c).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_holiday_from_the_settings_file_is_no_working_day() {
    let t = team().await;
    let last = || async { call(&t.c, "GET", &format!("/dashboard/points?sprint=0&person={ME}"), None).await.1 };
    let before = last().await;
    let day = before["lastWorkDay"].as_str().unwrap().to_string();
    t.c.db.put_setting(devhub_core::envfile::HOLIDAYS_KEY, &json!({ day.clone(): "New Year" })).unwrap();
    let after = last().await;
    assert!(after["lastWorkDay"].as_str().unwrap() < day.as_str(), "{after}");
    let pts = |v: &Value| v["capacity"]["points"].as_f64().unwrap();
    assert_eq!(pts(&before) - pts(&after), 2.0);
}

/// Tasks cut from each other's branches, all done in one long Claude session: every commit and every
/// day of the session counts for its own task only.
#[tokio::test(flavor = "multi_thread")]
async fn stacked_branches_and_one_long_session_count_for_the_right_task() {
    let t = team().await;
    let claude = claude_dir();
    let (export, node) = ("feature/DEV-143-export", "feature/DEV-144-node");
    let dir = t._d.path().join("repo");
    commit(&t, AUTH, "a.ts", "no task named", "2026-12-02T10:00:00");
    git(&dir, &["branch", export, AUTH], None);
    commit(&t, export, "b.ts", "task DEV-143 - export", "2026-12-02T14:00:00");
    git(&dir, &["branch", node, export], None);
    commit(&t, node, "c.ts", "task DEV-144 - node", "2026-12-04T20:00:00");

    let path = dunce::canonicalize(&dir).unwrap().to_string_lossy().into_owned();
    let (_, p) = call(&t.c, "POST", "/claude/projects", Some(json!({ "path": path }))).await;
    // The fake Claude has one session per project.
    let list = call(&t.c, "GET", &format!("/claude/projects/{}/sessions", p["id"]), None).await.1;
    let sid = list[0]["id"].as_str().unwrap().to_string();
    let folder = claude.join("projects").join(path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>());
    std::fs::create_dir_all(&folder).unwrap();
    let at = |d: &str, hm: &str| {
        let t: jiff::civil::DateTime = format!("2026-12-{d}T{hm}:00").parse().unwrap();
        t.to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string()
    };
    // The branch in the transcript is the last one all along, like after a compaction.
    let say = |d: &str, hm: &str, text: &str| json!({ "type": "user", "uuid": format!("{d}{hm}"), "sessionId": sid, "cwd": path, "gitBranch": node,
        "timestamp": at(d, hm), "message": { "role": "user", "content": text } }).to_string() + "\n";
    let edit = |d: &str, hm: &str, file: &str| json!({ "type": "assistant", "timestamp": at(d, hm), "message": { "content": [
        { "type": "tool_use", "name": "Edit", "input": { "file_path": format!("{path}/{file}") } }] } }).to_string() + "\n";
    // On the 2nd "go on" comes before a named task: the day is the named one's.
    let text = say("01", "10:00", "do DEV-141 step by step") + &say("02", "11:00", "go on") + &say("02", "13:00", "do DEV-143 now")
        + &say("04", "09:00", "do DEV-143, the rest") + &edit("04", "09:10", "src/export.ts")
        + &say("04", "09:30", "now DEV-144") + &edit("04", "09:40", "docs/node.md");
    std::fs::write(folder.join(format!("{sid}.jsonl")), text).unwrap();

    let id_of = |page: &str| -> String {
        let data: String = t.c.db.conn().query_row("SELECT data FROM notion_pages WHERE id = ?1", [page], |r| r.get(0)).unwrap();
        ["DEV-141", "DEV-143", "DEV-144"].into_iter().find(|k| data.contains(&format!("\"{}\"", &k[4..])) || data.contains(k)).unwrap_or("?").to_string()
    };
    let rows = |kind: &str| -> Vec<(String, String)> {
        let list: Vec<(String, String)> = t.c.db.conn()
            .prepare("SELECT date, page_id FROM activity WHERE kind = ?1 AND date >= '2026-12-01' ORDER BY date").unwrap()
            .query_map([kind], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap();
        let mut v: Vec<_> = list.into_iter().map(|(d, p)| (d[8..].to_string(), id_of(&p))).collect();
        v.sort();
        v
    };
    // Twice: a scan replaces what an older one got wrong, and doing it again changes nothing.
    let wrong: String = t.c.db.conn().query_row("SELECT id FROM notion_pages WHERE data LIKE '%Refactor auth%'", [], |r| r.get(0)).unwrap();
    t.c.db.conn().execute("INSERT INTO activity (date, page_id, kind, ref) VALUES ('2026-12-04', ?1, 'session', ?2)", [&wrong, &sid]).unwrap();
    for _ in 0..2 {
        assert_eq!(call(&t.c, "POST", "/dashboard/rescan", None).await.0, 200);
        let own = |l: &[(&str, &str)]| l.iter().map(|x| (x.0.to_string(), x.1.to_string())).collect::<Vec<_>>();
        assert_eq!(rows("commit"), own(&[("01", "DEV-141"), ("01", "DEV-141"), ("02", "DEV-141"), ("02", "DEV-141"), ("02", "DEV-143"), ("04", "DEV-144")]));
        assert_eq!(rows("session"), own(&[("01", "DEV-141"), ("02", "DEV-143"), ("04", "DEV-143"), ("04", "DEV-144")]));
    }
    // The daily report: Claude wrote code for DEV-143 only, for DEV-144 a document.
    pair_phone(&t).await;
    daily(&t, "en", "2026-11-01 00:00").await;
    t.c.db.conn().execute("DELETE FROM activity WHERE kind = 'commit'", []).unwrap();
    devhub_core::telegram::daily::check(&t.c, "2026-12-04 17:00").await.unwrap();
    let r = reports(&t).await.pop().unwrap();
    assert!(r.contains("04/12/2026") && r.contains("DEV-143") && !r.contains("DEV-144"), "{r}");
    t.c.telegram.stop(&t.c).await;

    // A session linked to a task ("Start this task") is that task's, whatever is named in it.
    t.c.db.conn().execute("INSERT INTO task_links (page_id, session_id, updated_at) VALUES (?1, ?2, '2026-12-04')", [&wrong, &sid]).unwrap();
    assert_eq!(call(&t.c, "POST", "/dashboard/rescan", None).await.0, 200);
    let days = |d: &str| (d.to_string(), "DEV-141".to_string());
    assert_eq!(rows("session"), [days("01"), days("02"), days("04")]);
}

/// Points and hours need code committed that day (user rule 2026-12-30): a status change, "in
/// progress", a Claude session or a commit of documents is no work on a task.
#[tokio::test(flavor = "multi_thread")]
async fn only_code_committed_that_day_counts() {
    let t = team().await;
    let csv = "feature/DEV-143-export";
    commit(&t, AUTH, "a.ts", "task DEV-141 - fix", "2026-12-04T10:00:00");
    commit(&t, csv, "README.md", "task DEV-143 - docs", "2026-12-04T11:00:00");
    let page: String = t.c.db.conn().query_row("SELECT id FROM notion_pages WHERE data LIKE '%Add export to CSV%'", [], |r| r.get(0)).unwrap();
    for kind in ["session", "status", "active"] {
        t.c.db.conn().execute("INSERT OR IGNORE INTO activity (date, page_id, kind, ref) VALUES ('2026-12-04', ?1, ?2, 'x')", [&page, kind]).unwrap();
    }
    let rescan = || async { assert_eq!(call(&t.c, "POST", "/dashboard/rescan", None).await.0, 200) };
    rescan().await;
    let read = || async { (t.ts("2026-12").await, t.get(&format!("/points?person={ME}")).await.1) };
    let (ts, p) = read().await;
    assert_eq!(hours(day(&ts, "2026-12-04")), hm(&[("DEV-141", 8.0)]));
    // DEV-143 has only its reported overtime of the 2nd.
    assert_eq!(points_as_hours(&p), hm(&[("DEV-141", 16.0), ("DEV-143", 2.0)]), "{p}");
    let why = p["tasks"].to_string();
    assert!(!why.to_lowercase().contains("session"), "{why}");

    // Code for both that day: the points are shared, and the day shows both.
    commit(&t, csv, "csv.ts", "task DEV-143 - export", "2026-12-04T12:00:00");
    rescan().await;
    let (ts, p) = read().await;
    assert_eq!(hours(day(&ts, "2026-12-04")).keys().collect::<Vec<_>>(), ["DEV-141", "DEV-143"]);
    assert_eq!(sheet(&ts, "2026-12-02", "2026-12-04"), points_as_hours(&p), "{p}");
}

/// A working day without code goes with the next code of the sprint, else with the last one.
#[tokio::test(flavor = "multi_thread")]
async fn a_day_without_code_goes_with_the_next_code() {
    let t = team().await;
    // Friday (today) has none: it goes with Wednesday's.
    let ts = t.ts("2026-12").await;
    assert_eq!(hours(day(&ts, "2026-12-04")), hm(&[("DEV-141", 8.0)]));
}

/// The text of a task changed in Notion (test results, a new scope) is work on it; a change of its
/// status alone is not (user rule 2026-12-30).
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_task_text_counts_and_a_status_does_not() {
    const BOT: &str = "bbbbbbbb-0000-4000-8000-000000000001";
    let t = team().await;
    let id = |title: &str| -> String {
        t.c.db.conn().query_row("SELECT id FROM notion_pages WHERE data LIKE ?1", [format!("%\"{title}\"%")], |r| r.get(0)).unwrap()
    };
    let (csv, shared) = (id("Add export to CSV"), id("Shared task"));
    let body = |id: &str, by: &str, at: &str| {
        let b = json!({ "id": id, "by": by, "at": at });
        async { t.f.control("notion/body", b).await }
    };
    let rescan = || async {
        t.c.notion.sync(&t.c, false).await.unwrap();
        assert_eq!(call(&t.c, "POST", "/dashboard/rescan", None).await.0, 200);
        t.ts("2026-12").await
    };
    commit(&t, AUTH, "a.ts", "task DEV-141 - fix", "2026-12-04T10:00:00");

    // Only the status moves, and somebody else writes in the shared task: nothing changes.
    t.f.control("notion/touch", json!({ "id": csv, "props": { "Status": { "status": { "id": "st-review" } } } })).await;
    body(&shared, COLLEAGUE, "2026-12-04T04:00:00.000Z").await;
    let ts = rescan().await;
    assert_eq!(hours(day(&ts, "2026-12-04")), hm(&[("DEV-141", 8.0)]));

    // Claude writes the test results through the integration: the task shares the day.
    body(&csv, BOT, "2026-12-04T05:00:00.000Z").await;
    let ts = rescan().await;
    let h = hours(day(&ts, "2026-12-04"));
    assert_eq!(h.keys().collect::<Vec<_>>(), ["DEV-141", "DEV-143"], "{h:?}");
    assert_eq!(h.values().sum::<f64>(), 8.0);
    let (_, p) = t.get(&format!("/points?person={ME}")).await;
    assert_eq!(sheet(&ts, "2026-12-02", "2026-12-04"), points_as_hours(&p), "{p}");

    // The user's own edit counts the same.
    body(&shared, ME, "2026-12-04T06:00:00.000Z").await;
    assert_eq!(hours(day(&rescan().await, "2026-12-04")).len(), 3);

    // The text is read again only after a change.
    let calls = || async { t.f.control("notion/calls", json!({})).await.as_array().unwrap().iter().filter(|c| c.as_str().unwrap().contains("/children")).count() };
    let before = calls().await;
    rescan().await;
    assert_eq!(calls().await, before);
}
