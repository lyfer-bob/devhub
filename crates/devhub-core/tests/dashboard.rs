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
    std::fs::write(dir.join("a.txt"), "0").unwrap();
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
        std::fs::write(dir.join("a.txt"), (i + 1).to_string()).unwrap();
        git(&dir, &["commit", "-qam", &format!("work {i}")], Some(d));
    }
    // Someone else's commits on the branch are not mine.
    std::fs::write(dir.join("a.txt"), "x").unwrap();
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
    std::fs::write(dir.join("a.txt"), "y").unwrap();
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
    assert_eq!(
        hours(day(&ts, "2026-12-04")),
        hm(&[("DEV-141", 4.0), ("DEV-143", 4.0)])
    );
    assert_eq!(day(&ts, "2026-12-05")["kind"], "future");
    let s = &ts["summary"];
    assert_eq!(
        (
            s["totalHours"].as_f64(),
            s["leaveDays"].as_f64(),
            s["otHours"].as_f64()
        ),
        (Some(26.0), Some(1.0), Some(2.0))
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
    assert_eq!(hours(day(&before, "2026-12-04")).len(), 3);
    t.filter_me().await;
    t.c.notion.sync(&t.c, true).await.unwrap();
    let ts = t.ts("2026-12").await;
    assert_eq!(
        hours(day(&ts, "2026-12-04")),
        hm(&[("DEV-141", 4.0), ("DEV-143", 4.0)])
    );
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
        (Some(26.0), Some(24.0), Some(1.0))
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
        (Some(20.0), Some(4.75), Some("notion"))
    );
    // 02/12 had 2 h OT (10 h → 2.5 points): 8 h × 3 vs 2 h × 4.
    assert!(a["why"][1].as_str().unwrap().contains("2 of the day's 2.5 points"), "{a}");
    let c = task(&b, "DEV-143");
    assert_eq!(
        (c["hours"].as_f64(), c["points"].as_f64(), c["days"].as_i64()),
        (Some(6.0), Some(1.75), Some(2))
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
    let t = setup().await;
    // 1 Dec becomes a Break Down day; DEV-141 had commits that day.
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
    assert!(ids.contains(&"DEV-141"), "{bd}");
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
            tx.execute(
                "INSERT INTO notion_pages (id, data_source_id, last_edited, data) VALUES (?1, ?2, '2020-01-01T00:00:00.000Z', ?3)",
                (&id, &ds, v.to_string()),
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
        set(&["Refactor auth middleware", "Add export to CSV", "Shared task"])
    );
    let (_, all) = t.get("/points?person=everyone").await;
    assert_eq!((all["tasks"].as_array().unwrap().len(), all["total"].as_f64()), (3, Some(4.5)));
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
        set(&["Refactor auth middleware", "Add export to CSV", "Shared task"])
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
