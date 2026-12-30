//! Dashboard: timesheet (8 h/day, following the points), points, overview and exports. Inputs come
//! from the Notion cache, git, Claude sessions and Google Calendar; nothing is written to Notion.

pub mod leave;
pub mod rules;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use jiff::{Timestamp, ZonedDateTime};
use indexmap::IndexMap;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::Instant;

use crate::claude::files::{self, PromptDays};
use crate::dates::{self, parse_day};
use crate::http::Body;
use crate::notion::types::{
    NotionUser,
    passes_filter, prop_text, FilterCond, PropValue, PropertyMeta, Task, TaskFilter, TaskMapping,
};
use crate::notion::Notion;
use crate::{Core, Response};
use rules::*;

const SCAN_EVERY: Duration = Duration::from_secs(5 * 60);
const CONFIG_KEY: &str = "dashboard.config";
const LEAVE_NAMES_KEY: &str = "timesheet.leaveNames";
const CAL_LEAVE_KEY: &str = "timesheet.calendarLeave";
const BD_KEYWORDS_KEY: &str = "timesheet.bdKeywords";
const CAL_BD_KEY: &str = "timesheet.calendarBd";
fn no_mapping() -> &'static str {
    crate::i18n::t("Notion is not connected / no tasks database selected", "ยังไม่ได้เชื่อม Notion / เลือก database ของงาน")
}

#[derive(Debug)]
pub struct DashError(pub u16, pub String);

impl DashError {
    fn bad(m: impl Into<String>) -> Self {
        Self(400, m.into())
    }
}

impl From<crate::notion::TasksError> for DashError {
    fn from(e: crate::notion::TasksError) -> Self {
        Self(e.0, e.1)
    }
}

impl From<rusqlite::Error> for DashError {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("[dashboard] db: {e}");
        Self(500, "internal".into())
    }
}

impl From<crate::db::DbError> for DashError {
    fn from(e: crate::db::DbError) -> Self {
        eprintln!("[dashboard] db: {e}");
        Self(500, "internal".into())
    }
}

type R<T> = Result<T, DashError>;

/// Per-core state: when commits / sessions were last scanned.
#[derive(Default)]
pub struct Dashboard {
    last_scan: tokio::sync::Mutex<Option<Instant>>,
    /// The parsed board and the `board_gen` counter it was built at (thousands of tasks take
    /// ~200 ms to parse; most requests read the board several times).
    board: Mutex<Option<(i64, std::sync::Arc<Board>)>>,
    /// The app scans in the background (see `start_background`), so pages never wait for it.
    background: std::sync::atomic::AtomicBool,
    /// Held while the board is parsed, so requests that arrive together share one parse.
    parsing: tokio::sync::Mutex<()>,
    /// Tests: calendar state to use instead of the Google cache.
    #[doc(hidden)]
    pub test_calendar: Mutex<Option<Value>>,
}

/// "Now" in local time (DEVHUB_TODAY pins the date in tests and E2E, at noon).
fn now_local() -> ZonedDateTime {
    if let Ok(d) = std::env::var("DEVHUB_TODAY") {
        let noon = parse_day(&d).map(|d| d.at(12, 0, 0, 0));
        if let Some(t) = noon.and_then(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()) {
            return t;
        }
    }
    dates::now_local()
}

fn ci(re: &str) -> Regex {
    Regex::new(&format!("(?i){re}")).unwrap()
}

// --- board -------------------------------------------------------------------------------

struct Board {
    mapping: TaskMapping,
    schema: Vec<PropertyMeta>,
    tasks: Vec<Task>,
    filter: Option<TaskFilter>,
    related: HashMap<String, Task>,
}

async fn board(core: &Core) -> R<Option<std::sync::Arc<Board>>> {
    let gen_now = || core.db.conn().query_row("SELECT n FROM board_gen WHERE id = 1", [], |r| r.get(0)).unwrap_or(-1i64);
    let cached = |gen: i64| match core.dashboard.board.lock().unwrap().as_ref() {
        Some((g, b)) if gen >= 0 && *g == gen => Some(b.clone()),
        _ => None,
    };
    if let Some(b) = cached(gen_now()) {
        return Ok(Some(b));
    }
    let _parsing = core.dashboard.parsing.lock().await;
    let gen = gen_now();
    if let Some(b) = cached(gen) {
        return Ok(Some(b));
    }
    let Some(b) = parse_board(core).await? else {
        return Ok(None);
    };
    let b = std::sync::Arc::new(b);
    if gen >= 0 {
        *core.dashboard.board.lock().unwrap() = Some((gen, b.clone()));
    }
    Ok(Some(b))
}

async fn parse_board(core: &Core) -> R<Option<Board>> {
    Ok(core.notion.typed_board(core).await?.map(|b| Board {
        mapping: b.mapping,
        schema: b.schema,
        tasks: b.tasks,
        filter: b.filter,
        related: b.related.into_iter().map(|t| (t.id.clone(), t)).collect(),
    }))
}

fn option_of(t: &Task, prop: Option<&String>) -> Option<(String, String)> {
    match prop.and_then(|p| t.props.get(p)) {
        Some(PropValue::Status { option: Some(o) })
        | Some(PropValue::Select { option: Some(o) }) => Some((o.id.clone(), o.name.clone())),
        _ => None,
    }
}

/// The Tasks view filter minus its status condition (so moving a task to Done is still seen).
/// `any_person` also drops its Assignee condition: the person filter decides that instead.
fn sprint_filter(b: &Board, any_person: bool) -> Option<TaskFilter> {
    let f = b.filter.as_ref().filter(|f| f.on)?;
    let status = b.mapping.tasks.status.as_deref();
    let assignee = b.mapping.tasks.assignee.as_deref().filter(|_| any_person);
    Some(TaskFilter {
        on: true,
        conds: f
            .conds
            .iter()
            .filter(|c| !matches!(c, FilterCond::Option { prop_id, .. } if Some(prop_id.as_str()) == status))
            .filter(|c| !matches!(c, FilterCond::Person { prop_id, .. } if Some(prop_id.as_str()) == assignee))
            .cloned()
            .collect(),
    })
}

fn leave_names(core: &Core) -> Vec<String> {
    core.db
        .setting(LEAVE_NAMES_KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Words that must sit next to "BD" in a Break Down meeting's title (none: "BD" alone).
fn bd_keywords(core: &Core) -> Vec<String> {
    core.db
        .setting(BD_KEYWORDS_KEY)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// The user's Notion user ids: people picked in the Tasks filter (e.g. Assignee = me), plus
/// workspace users whose name matches a leave name ("Alex").
fn my_notion_ids(core: &Core, b: &Board) -> HashSet<String> {
    let mut ids = named_as_me(core, b);
    for c in b.filter.iter().flat_map(|f| f.conds.iter()) {
        if let FilterCond::Person { user_ids, .. } = c {
            ids.extend(user_ids.iter().cloned());
        }
    }
    ids
}

/// The Notion user the user said they are ("This is me"), else the workspace users whose name
/// matches one of their leave names.
fn named_as_me(core: &Core, b: &Board) -> HashSet<String> {
    let mut ids = HashSet::new();
    let said = core.db.setting("personFilter").ok().flatten();
    if let Some(id) = said.as_ref().and_then(|v| v["me"].as_str()) {
        return HashSet::from([id.to_string()]);
    }
    let names: Vec<String> = leave_names(core).iter().map(|n| n.to_lowercase()).collect();
    if !names.is_empty() {
        for t in &b.tasks {
            for v in t.props.values() {
                if let PropValue::People { people } = v {
                    for u in people {
                        let lower = u.name.to_lowercase();
                        let words: Vec<&str> = lower.split_whitespace().collect();
                        if names.iter().any(|n| words.contains(&n.as_str())) {
                            ids.insert(u.id.clone());
                        }
                    }
                }
            }
        }
    }
    ids
}

/// Tasks assigned to the user (None = unknown who the user is, or no assignee mapping).
fn my_task_ids(core: &Core, b: &Board) -> Option<HashSet<String>> {
    b.mapping.tasks.assignee.as_ref()?;
    let me = my_notion_ids(core, b);
    if me.is_empty() {
        return None;
    }
    Some(assigned_to(b, &me))
}

/// The people in a task's Assignee property.
fn assignees<'a>(b: &Board, t: &'a Task) -> &'a [NotionUser] {
    match b.mapping.tasks.assignee.as_ref().and_then(|p| t.props.get(p)) {
        Some(PropValue::People { people }) => people,
        _ => &[],
    }
}

fn assigned_to(b: &Board, ids: &HashSet<String>) -> HashSet<String> {
    b.tasks
        .iter()
        .filter(|t| assignees(b, t).iter().any(|u| ids.contains(&u.id)))
        .map(|t| t.id.clone())
        .collect()
}

/// The people the saved Tasks filter narrows the Assignee to.
fn filter_people(b: &Board) -> HashSet<String> {
    let assignee = b.mapping.tasks.assignee.as_ref();
    let conds = b.filter.iter().filter(|f| f.on && assignee.is_some()).flat_map(|f| &f.conds);
    conds
        .filter_map(|c| match c {
            FilterCond::Person { prop_id, user_ids } if Some(prop_id) == assignee => Some(user_ids),
            _ => None,
        })
        .flatten()
        .cloned()
        .collect()
}

/// The person filter of a request (`?person=`).
enum Pick {
    /// Never chosen: the user's own days, tasks of the people the Tasks filter names (if any).
    Unset,
    Everyone,
    /// A Notion user id.
    Person(String),
}

impl Pick {
    fn parse(v: Option<&String>) -> R<Self> {
        match v.map(String::as_str) {
            None | Some("") => Ok(Self::Unset),
            Some("everyone") => Ok(Self::Everyone),
            Some(id) if id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => Ok(Self::Person(id.into())),
            Some(_) => Err(DashError::bad("person: a Notion user id")),
        }
    }
}

/// Whose tasks and days a page shows. Commits, Claude sessions, manual hours and the calendar on
/// this computer are the user's own, so they never count for another person.
struct Who {
    person: Option<NotionUser>,
    everyone: bool,
    /// The user (or nobody picked): their own activity counts.
    own: bool,
    /// Notion ids whose leave rows count.
    ids: HashSet<String>,
    /// Only these tasks count (`None`: everyone's).
    tasks: Option<HashSet<String>>,
}

impl Who {
    fn new(core: &Core, b: &Board, pick: &Pick) -> Self {
        let id = match pick {
            Pick::Person(id) if b.mapping.tasks.assignee.is_some() => Some(id),
            _ => None,
        };
        let Some(id) = id else {
            let everyone = matches!(pick, Pick::Everyone);
            let named = if everyone { HashSet::new() } else { filter_people(b) };
            return Self {
                person: None,
                everyone,
                own: true,
                ids: my_notion_ids(core, b),
                tasks: (!named.is_empty()).then(|| assigned_to(b, &named)),
            };
        };
        // The user's name (from the leave names) says best who they are; the Tasks filter may hold
        // several people.
        let mut me = named_as_me(core, b);
        if me.is_empty() {
            me = my_notion_ids(core, b);
        }
        let ids = HashSet::from([id.clone()]);
        let name = b.tasks.iter().flat_map(|t| assignees(b, t)).find(|u| u.id == *id).map(|u| u.name.clone());
        Self {
            person: Some(NotionUser { id: id.clone(), name: name.unwrap_or_default() }),
            everyone: false,
            // While nobody is known to be the user, their work is not credited to a guess.
            own: me.contains(id),
            tasks: Some(assigned_to(b, &ids)),
            ids,
        }
    }

    fn has(&self, task: &str) -> bool {
        self.tasks.as_ref().is_none_or(|t| t.contains(task))
    }

    /// Names to look for in the titles of leave events: the full name and the first name.
    fn names(&self) -> Vec<String> {
        let Some(p) = &self.person else { return vec![] };
        let first = p.name.split_whitespace().next().unwrap_or("");
        let mut out = vec![p.name.trim().to_string()];
        if first.chars().count() >= 2 && first != out[0] {
            out.push(first.into());
        }
        out.retain(|n| !n.is_empty());
        out
    }
}

/// Everyone with a task assigned to them, for the person filter: the user first, then by name.
async fn people(core: &Core) -> R<Value> {
    let Some(b) = board(core).await? else {
        return Err(DashError(404, no_mapping().into()));
    };
    let mut seen: HashMap<&str, &str> = HashMap::new();
    for u in b.tasks.iter().flat_map(|t| assignees(&b, t)) {
        seen.insert(&u.id, &u.name);
    }
    let mut me = named_as_me(core, &b);
    if me.is_empty() {
        me = my_notion_ids(core, &b);
    }
    let mut list: Vec<(bool, String, &str, &str)> =
        seen.into_iter().map(|(id, name)| (!me.contains(id), name.to_lowercase(), id, name)).collect();
    list.sort();
    let assignee = b.mapping.tasks.assignee.as_ref();
    // People the saved Tasks filter already narrows to (shown until a person is picked).
    let named = filter_people(&b);
    let filtered: Vec<&str> = list.iter().filter(|p| named.contains(p.2)).map(|p| p.3).collect();
    Ok(json!({
        "property": assignee.and_then(|id| b.schema.iter().find(|p| &p.id == id)).map(|p| &p.name),
        "people": list.iter().map(|(other, _, id, name)| json!({ "id": id, "name": name, "me": !other })).collect::<Vec<_>>(),
        "filtered": filtered,
    }))
}

fn log(core: &Core, date: &str, page: &str, kind: &str, r: &str) -> R<()> {
    Ok(log_all(&core.db.conn(), kind, [(date, page, r)])?)
}

/// Logs `(date, page, ref)` rows that are not there yet, in one transaction. The rows are looked
/// up first: an ignored insert still writes the AUTOINCREMENT counter to disk, and a scan sees
/// thousands of commits that are already logged.
fn log_all<'a>(
    c: &rusqlite::Connection,
    kind: &str,
    rows: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>,
) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    {
        let mut has = tx.prepare(
            "SELECT 1 FROM activity WHERE date = ?1 AND page_id = ?2 AND kind = ?3 AND ref = ?4",
        )?;
        let mut add = tx.prepare(
            "INSERT OR IGNORE INTO activity (date, page_id, kind, ref) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (date, page, r) in rows {
            if !has.exists((date, page, kind, r))? {
                add.execute((date, page, kind, r))?;
            }
        }
    }
    tx.commit()
}

/// After each Notion sync: log status changes, and mark tasks that are in an "In progress"-group
/// status today. Only the user's sprint tasks count as their activity; the rest of the sprint is
/// kept apart (`their-…`) for the person filter.
pub async fn snapshot(core: &Core) -> R<()> {
    let Some(b) = board(core).await? else {
        return Ok(());
    };
    let Some(status) = b.mapping.tasks.status.clone() else {
        return Ok(());
    };
    let meta = b.schema.iter().find(|p| p.id == status);
    let in_progress = ci("in progress");
    let active_re = ci("progress|doing|review");
    let active: HashSet<String> = match meta.and_then(|m| {
        m.groups
            .as_ref()?
            .iter()
            .find(|g| in_progress.is_match(&g.name))
    }) {
        Some(g) => g.option_ids.iter().cloned().collect(),
        None => meta
            .and_then(|m| m.options.as_ref())
            .into_iter()
            .flatten()
            .filter(|o| active_re.is_match(&o.name))
            .map(|o| o.id.clone())
            .collect(),
    };
    let today = crate::local_today();
    let prev: HashMap<String, Option<String>> = {
        let c = core.db.conn();
        let mut st = c.prepare("SELECT page_id, option_id FROM task_status")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        rows
    };
    let sprint = sprint_filter(&b, false);
    let team = sprint_filter(&b, true);
    let mine = my_task_ids(core, &b);
    let mut moved: Vec<(&str, Option<String>)> = vec![];
    let mut rows: HashMap<&str, Vec<(&str, String)>> = HashMap::new(); // kind → (page, ref)
    for t in &b.tasks {
        let opt = option_of(t, Some(&status)).map(|o| o.0);
        let changed = prev.get(&t.id) != Some(&opt);
        let is_active = opt.as_ref().is_some_and(|o| active.contains(o));
        if changed || is_active {
            let in_team = passes_filter(t, team.as_ref(), &b.related);
            let counts = match &sprint {
                Some(f) => in_team && passes_filter(t, Some(f), &b.related),
                None => mine.as_ref().is_none_or(|m| m.contains(&t.id)),
            };
            if in_team {
                if let Some(o) = opt.clone().filter(|_| changed && prev.contains_key(&t.id)) {
                    rows.entry(if counts { "status" } else { "their-status" }).or_default().push((&t.id, o));
                }
                if is_active {
                    rows.entry(if counts { "active" } else { "their-active" }).or_default().push((&t.id, "in-progress".into()));
                }
            }
        }
        if changed {
            moved.push((&t.id, opt));
        }
    }
    let c = core.db.conn();
    for (kind, list) in &rows {
        log_all(&c, kind, list.iter().map(|(p, r)| (today.as_str(), *p, r.as_str())))?;
    }
    if !moved.is_empty() {
        let tx = c.unchecked_transaction()?;
        {
            let mut put = tx.prepare(
                "INSERT INTO task_status (page_id, option_id, since) VALUES (?1, ?2, ?3)
                 ON CONFLICT(page_id) DO UPDATE SET option_id = excluded.option_id, since = excluded.since",
            )?;
            for (page, opt) in &moved {
                put.execute((page, opt, &today))?;
            }
        }
        tx.commit()?;
    }
    Ok(())
}

// --- commits and Claude sessions ---------------------------------------------------------

/// "DEV-142" → page id.
fn page_ids(b: &Board) -> HashMap<String, String> {
    let Some(p) = &b.mapping.tasks.task_id else { return HashMap::new() };
    let ids = b.tasks.iter().map(|t| (prop_text(t.props.get(p)).to_uppercase(), t.id.clone()));
    ids.filter(|x| !x.0.is_empty()).collect()
}

/// The first of `keys` that is a task of the board.
fn first_task(id_of: &HashMap<String, String>, keys: &[String]) -> Option<String> {
    keys.iter().find_map(|k| id_of.get(k).cloned())
}

/// A commit's day, subject, and the task branches that hold it (commits on the branch, page).
type Held = (String, String, Vec<(usize, String)>);

/// The one task a commit was made for: the one its subject names, else the smallest branch that
/// holds it (the others were cut from there later).
fn commit_task(id_of: &HashMap<String, String>, subject: &str, on: Vec<(usize, String)>) -> Option<String> {
    let named = files::task_keys(subject).into_iter().filter_map(|k| id_of.get(&k)).find(|p| on.iter().any(|o| o.1 == **p));
    named.cloned().or_else(|| on.into_iter().min().map(|o| o.1))
}

/// Which tasks a session worked on, per day someone typed into it. A prompt that names a task starts
/// work on it, and "go on" stays with it, also on the next day. A task counts when Claude did at
/// least a tenth of what it did for the busiest one that day, so "set DEV-1 to done" on the side does
/// not. With no task named so far, the branches of that day tell. None: nothing tells.
fn session_tasks(days: &PromptDays, id_of: &HashMap<String, String>, branch_task: impl Fn(&str) -> Option<String>) -> Vec<(String, Option<Vec<String>>)> {
    let mut now: Option<String> = None;
    let mut out = vec![];
    for (day, d) in days.iter().filter(|d| d.1.typed) {
        let mut done: BTreeMap<String, u32> = now.iter().map(|p| (p.clone(), 0)).collect();
        let before = now.clone();
        for (keys, tools) in &d.named {
            now = first_task(id_of, keys).or(now);
            if let Some(p) = &now {
                *done.entry(p.clone()).or_default() += tools;
            }
        }
        let most = done.values().max().copied().unwrap_or(0);
        if most == 0 && done.len() > 1 {
            // Only talk: about the tasks named that day.
            let again = |p: &String| d.named.iter().any(|k| first_task(id_of, &k.0).as_ref() == Some(p));
            done.retain(|p, _| Some(p) != before.as_ref() || again(p));
        }
        let mut pages: Vec<String> = done.into_iter().filter(|x| x.1 * 10 >= most).map(|x| x.0).collect();
        if pages.is_empty() {
            pages = d.branches.iter().filter_map(|b| branch_task(b)).collect();
            pages.sort();
            pages.dedup();
        }
        out.push((day.clone(), (!pages.is_empty() || !d.branches.is_empty()).then_some(pages)));
    }
    out
}

fn ms_day(ms: f64) -> Option<String> {
    Timestamp::from_millisecond(ms as i64).ok().map(dates::day_of)
}

/// Prompt days of a session's transcript, re-read only when the file changes.
fn prompt_days_of(core: &Core, project_path: &str, sid: &str) -> Option<PromptDays> {
    let config = files::config_dir()?;
    let file = files::session_files(&config, project_path, sid).into_iter().next()?;
    read_prompt_days(|| core.db.conn(), &file)
}

/// Prompt days of one transcript, reading only the bytes added since the last call. The database is
/// not held while reading: a first read of a long session takes seconds, and the app needs it.
fn read_prompt_days<C: std::ops::Deref<Target = rusqlite::Connection>>(db: impl Fn() -> C, file: &std::path::Path) -> Option<PromptDays> {
    use rusqlite::OptionalExtension;
    use std::io::{Read, Seek, SeekFrom};
    let key = file.to_string_lossy().to_string();
    let len = std::fs::metadata(file).ok()?.len();
    let seen: Option<(i64, String)> = db()
        .query_row("SELECT read_to, days FROM claude_prompt_days WHERE file = ?1", [&key], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
        .ok()?;
    // Transcripts only grow; a shorter file was replaced, so read it again from the start.
    // The same for what an older DevHub kept (a list of days, without the tasks).
    let (from, mut days) = match seen.map(|(to, d)| (to as u64, serde_json::from_str::<PromptDays>(&d))) {
        Some((to, Ok(d))) if to <= len => (to, d),
        _ => (0, PromptDays::new()),
    };
    if from == len {
        return Some(days);
    }
    let mut f = std::fs::File::open(file).ok()?;
    f.seek(SeekFrom::Start(from)).ok()?;
    // Line by line: these files can be hundreds of MB. Only whole lines: one still being written
    // is read next time.
    let mut whole = 0;
    files::each_line(f.take(len - from), |line, bytes| {
        if line.ends_with('\n') {
            whole += bytes;
            files::prompt_days(line, &mut days);
        }
    })
    .ok()?;
    let _ = db().execute(
        "INSERT INTO claude_prompt_days (file, read_to, days) VALUES (?1, ?2, ?3)
         ON CONFLICT(file) DO UPDATE SET read_to = excluded.read_to, days = excluded.days",
        (&key, (from + whole as u64) as i64, serde_json::to_string(&days).unwrap_or_default()),
    );
    Some(days)
}

/// App only: scan commits, task texts and Claude sessions shortly after start and every 5 minutes, then
/// tell the UI to refetch. Pages then answer from what is already in SQLite instead of waiting
/// for git and the transcripts (seconds on a first open).
pub fn start_background(core: &std::sync::Arc<Core>) {
    core.dashboard.background.store(true, std::sync::atomic::Ordering::Relaxed);
    let c = core.clone();
    tokio::spawn(async move {
        // Parse the cached board now, so the first page opened doesn't pay for it.
        let _ = board(&c).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        loop {
            if scan(&c, true).await.is_ok() {
                c.events.emit(json!({ "type": "dashboard.changed" }));
            }
            tokio::time::sleep(SCAN_EVERY).await;
        }
    });
}

/// Settings key: page id → its last edit when its text was read.
const BODY_SEEN_KEY: &str = "dashboard.bodySeen";
/// Tasks changed longer ago than this are not read: the current and the last sprint are enough.
const BODY_DAYS: i64 = 45;
/// Notion takes about 3 requests a second, so one scan reads for this long; the next one goes on.
const BODY_TIME: Duration = Duration::from_secs(8);

/// Days the user (or Claude, through the connected integration) changed the text of one of the
/// user's tasks: test results, a new scope. Notion dates each block, so a change of the status or
/// another property alone is never one of them. The text a task is first made with is no work on it.
async fn scan_bodies(core: &Core, b: &Board) -> R<()> {
    let Some(mine) = my_task_ids(core, b) else {
        return Ok(());
    };
    let since = dates::plus_ms(now_local().timestamp(), -BODY_DAYS * 86_400_000);
    let mut seen: HashMap<String, String> = core
        .db
        .setting(BODY_SEEN_KEY)?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let mut tasks: Vec<&Task> = b
        .tasks
        .iter()
        .filter(|t| mine.contains(&t.id) && dates::parse_instant(&t.last_edited).is_some_and(|at| at >= since))
        .collect();
    seen.retain(|id, _| tasks.iter().any(|t| t.id == *id));
    tasks.retain(|t| seen.get(&t.id) != Some(&t.last_edited));
    tasks.sort_by(|a, b| b.last_edited.cmp(&a.last_edited));
    if tasks.is_empty() {
        return Ok(());
    }
    let mut me = my_notion_ids(core, b);
    me.insert(core.notion.bot_id(core).await?);
    let start = Instant::now();
    let mut failed = 0;
    for t in tasks {
        if start.elapsed() > BODY_TIME {
            break;
        }
        let (made, edits) = match core.notion.body_edits(core, &t.id).await {
            Ok(r) => r,
            // One page that cannot be read does not keep the others from being read.
            Err(_) if failed < 2 => {
                failed += 1;
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let Some(made) = dates::parse_instant(&made) else {
            continue;
        };
        let first = dates::plus_ms(made, 3_600_000);
        let days: HashSet<String> = edits
            .iter()
            .filter(|(by, _)| me.contains(by))
            .filter_map(|(_, at)| dates::parse_instant(at))
            .filter(|at| *at > first)
            .map(dates::day_of)
            .collect();
        // Kept for good: a later edit of the same block hides the earlier day in Notion.
        log_all(&core.db.conn(), "detail", days.iter().map(|d| (d.as_str(), t.id.as_str(), "body")))?;
        seen.insert(t.id.clone(), t.last_edited.clone());
        core.db.put_setting(BODY_SEEN_KEY, &json!(seen))?;
    }
    Ok(())
}

/// Commits on task branches, Claude sessions and changed texts of tasks (cached for 5 minutes).
pub async fn scan(core: &Core, force: bool) -> R<()> {
    let mut last = core.dashboard.last_scan.lock().await;
    if !force && last.is_some_and(|t| t.elapsed() < SCAN_EVERY) {
        return Ok(());
    }
    let res = do_scan(core).await;
    *last = Some(Instant::now());
    res
}

async fn do_scan(core: &Core) -> R<()> {
    let Some(b) = board(core).await? else {
        return Ok(());
    };
    let id_of = page_ids(&b);
    let links: Vec<(String, Option<String>, Option<String>)> = {
        let c = core.db.conn();
        let mut st = c.prepare("SELECT page_id, branch, session_id FROM task_links")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<Result<_, _>>()?;
        rows
    };
    let by_branch: HashMap<&str, &str> = links
        .iter()
        .filter_map(|l| Some((l.1.as_deref()?, l.0.as_str())))
        .collect();
    let branch_task = |branch: Option<&str>| -> Option<String> {
        let branch = branch.filter(|b| !b.is_empty())?;
        if let Some(p) = by_branch.get(branch) {
            return Some(p.to_string());
        }
        first_task(&id_of, &files::task_keys(branch))
    };

    let projects: Vec<Value> = crate::claude::Claude::projects(core)
        .map(|l| l.iter().map(|p| json!({ "id": p.id, "path": p.path })).collect())
        .unwrap_or_default();
    let since = dates::plus_ms(now_local().timestamp(), -120 * 86_400_000);
    let since_iso = since.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    // Only the user's own commits: author name (git user.name) or email (user.email) must match.
    let mut found: HashSet<(String, String, String)> = HashSet::new(); // (date, page id, sha)
    let mut found_docs = HashSet::new(); // the same for commits without code
    for dir in folders(core) {
        let p = std::path::Path::new(&dir);
        if !p.join(".git").exists() {
            continue;
        }
        let res: Result<(), crate::git::exec::GitError> = async {
            let cfg = |k: &'static str| crate::git::exec::run_allow(p, &["config", k], &[1]);
            let names: HashSet<String> = [cfg("user.name").await?.trim().to_lowercase()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            let emails: HashSet<String> = [cfg("user.email").await?.trim().to_lowercase()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect();
            if names.is_empty() && emails.is_empty() {
                return Ok(()); // can't tell whose commits they are
            }
            let heads_out = crate::git::exec::run(
                p,
                &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
            )
            .await?;
            let heads: Vec<&str> = heads_out.lines().filter(|l| !l.is_empty()).collect();
            let base = ["main", "master", "develop"]
                .into_iter()
                .find(|h| heads.contains(h));
            // A branch cut from another task's branch (or from a release branch with finished tasks)
            // holds their commits too, so first collect who has what: commit → day, subject, and
            // the task branches with it as (size, page).
            let mut held: HashMap<String, Held> = HashMap::new();
            for h in &heads {
                let Some(page) = branch_task(Some(h)) else {
                    continue;
                };
                if Some(*h) == base {
                    continue;
                }
                let rf = format!("refs/heads/{h}");
                let since_arg = format!("--since={since_iso}");
                let mut args = vec![
                    "log",
                    rf.as_str(),
                    "--no-merges",
                    since_arg.as_str(),
                    "--format=%H%x09%aI%x09%an%x09%ae%x09%s",
                ];
                let not_ref = base.map(|b| format!("refs/heads/{b}"));
                if let Some(n) = &not_ref {
                    args.extend(["--not", n.as_str()]);
                }
                args.push("--");
                let out = crate::git::exec::run(p, &args).await?;
                let size = out.lines().count();
                for line in out.lines() {
                    let mut f = line.splitn(5, '\t');
                    let (Some(sha), Some(at)) = (f.next(), f.next()) else {
                        continue;
                    };
                    let (name, email) = (f.next().unwrap_or(""), f.next().unwrap_or(""));
                    if sha.is_empty() || at.is_empty() {
                        continue;
                    }
                    let mine = names.contains(&name.trim().to_lowercase())
                        || (!email.is_empty() && emails.contains(&email.trim().to_lowercase()));
                    if !mine {
                        continue;
                    }
                    let Some(t) = dates::parse_instant(at) else {
                        continue;
                    };
                    let subject = f.next().unwrap_or("");
                    let c = held.entry(sha.to_string()).or_insert_with(|| (dates::day_of(t), subject.to_string(), vec![]));
                    c.2.push((size, page.clone()));
                }
            }
            let code = with_code(p, held.keys().map(String::as_str)).await?;
            for (sha, (day, subject, on)) in held {
                if let Some(page) = commit_task(&id_of, &subject, on) {
                    let list = if code.contains(&sha) { &mut found } else { &mut found_docs };
                    list.insert((day, page, sha));
                }
            }
            Ok(())
        }
        .await;
        let _ = res; // a broken repo must not break the dashboard
    }
    // Drop commits logged earlier that are not the user's (older versions logged everyone's).
    let since_day = dates::day_of(since);
    {
        let c = core.db.conn();
        for (kind, found) in [("commit", &found), ("doc", &found_docs)] {
            log_all(&c, kind, found.iter().map(|(d, p, sha)| (d.as_str(), p.as_str(), sha.as_str())))?;
            let old: Vec<(i64, String, String, String)> = c
                .prepare("SELECT id, date, page_id, ref FROM activity WHERE kind = ?1 AND date >= ?2")?
                .query_map([kind, &since_day], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<Result<_, _>>()?;
            for (id, date, page, r) in old {
                if !found.contains(&(date, page, r)) {
                    c.execute("DELETE FROM activity WHERE id = ?1", [id])?;
                }
            }
        }
    }
    // Claude sessions: linked, on a task branch, or tagged with the task id.
    let session_links: HashMap<&str, &str> = links
        .iter()
        .filter_map(|l| Some((l.2.as_deref()?, l.0.as_str())))
        .collect();
    for p in &projects {
        let Some(pid) = p["id"].as_i64() else {
            continue;
        };
        let list = core.claude.sessions(core, pid).await.unwrap_or_default();
        for s in list {
            let sid = s["id"].as_str().unwrap_or("");
            let linked = session_links.get(sid).map(|p| p.to_string());
            let tag = s["tag"].as_str().and_then(|t| id_of.get(&t.to_uppercase()).cloned());
            // When the transcript does not tell the task of a day.
            let page = linked.clone().or_else(|| branch_task(s["gitBranch"].as_str())).or(tag.clone());
            // Days someone typed into the session (from its transcript). Without the file, the
            // first and last activity dates as before.
            let typed = p["path"].as_str().and_then(|path| prompt_days_of(core, path, sid));
            let rows: HashSet<(String, String)> = match typed {
                Some(days) => {
                    let mut rows = HashSet::new();
                    for (day, pages) in session_tasks(&days, &id_of, |b| branch_task(Some(b))) {
                        let pages = match (&linked, pages) {
                            (Some(p), _) => vec![p.clone()],
                            (None, Some(list)) if !list.is_empty() => list,
                            (None, Some(_)) => tag.iter().cloned().collect(),
                            (None, None) => page.iter().cloned().collect(),
                        };
                        rows.extend(pages.into_iter().map(|p| (day.clone(), p)));
                    }
                    // Replace what was logged before (from file dates, or for the wrong task).
                    let c = core.db.conn();
                    let old: Vec<(i64, String, String)> = c
                        .prepare("SELECT id, date, page_id FROM activity WHERE kind = 'session' AND ref = ?1")?
                        .query_map([sid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                        .collect::<Result<_, _>>()?;
                    for (id, date, pg) in old {
                        if !rows.contains(&(date, pg)) {
                            c.execute("DELETE FROM activity WHERE id = ?1", [id])?;
                        }
                    }
                    rows
                }
                None => {
                    let days = [s["lastModified"].as_f64(), s["createdAt"].as_f64()].into_iter().flatten().filter_map(ms_day);
                    days.filter_map(|d| Some((d, page.clone()?))).collect()
                }
            };
            for (d, page) in rows {
                log(core, &d, &page, "session", sid)?;
            }
        }
    }
    if let Err(e) = scan_bodies(core, &b).await {
        eprintln!("[dashboard] task texts: {}", e.1); // offline: the next scan reads them
    }
    Ok(())
}

// --- inputs ------------------------------------------------------------------------------

fn named<'a>(list: &[&'a PropertyMeta], re: &str) -> Option<&'a PropertyMeta> {
    let re = ci(re);
    list.iter().find(|p| re.is_match(&p.name)).copied()
}

fn of_type<'a>(schema: &'a [PropertyMeta], types: &[&str]) -> Vec<&'a PropertyMeta> {
    schema
        .iter()
        .filter(|p| types.contains(&p.kind.as_str()))
        .collect()
}

async fn load_projects(core: &Core, b: &Board) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Some(ds) = &b.mapping.projects else {
        return out;
    };
    let schema = core
        .notion
        .schema(core, ds, false)
        .await
        .unwrap_or_default();
    let code = named(
        &of_type(&schema, &["rich_text", "select", "unique_id", "formula"]),
        "code|รหัส|abbr|key",
    );
    for p in Notion::pages_of(core, Some(ds)).unwrap_or_default() {
        let name = if p.title.is_empty() {
            "—".to_string()
        } else {
            p.title.clone()
        };
        let c = code
            .map(|c| prop_text(p.props.get(&c.id)))
            .unwrap_or_default();
        out.insert(p.id, (name, c));
    }
    out
}

fn task_infos(
    b: &Board,
    projects: &HashMap<String, (String, String)>,
) -> IndexMap<String, TaskInfo> {
    let m = &b.mapping.tasks;
    b.tasks
        .iter()
        .map(|t| {
            let (mut project_name, mut project_code) = ("—".to_string(), "—".to_string());
            match m.project.as_ref().and_then(|p| t.props.get(p)) {
                Some(PropValue::Relation { ids }) if !ids.is_empty() => {
                    if let Some((n, c)) = projects.get(&ids[0]) {
                        project_name = n.clone();
                        if !c.is_empty() {
                            project_code = c.clone();
                        }
                    }
                }
                Some(v) => {
                    let s = prop_text(Some(v));
                    if !s.is_empty() {
                        project_name = s;
                    }
                }
                None => {}
            }
            let id = m
                .task_id
                .as_ref()
                .map(|p| prop_text(t.props.get(p)))
                .unwrap_or_default();
            let task_id = if id.is_empty() {
                t.title.chars().take(40).collect()
            } else {
                id
            };
            (
                t.id.clone(),
                TaskInfo {
                    page_id: t.id.clone(),
                    task_id,
                    title: t.title.clone(),
                    project_name,
                    project_code,
                },
            )
        })
        .collect()
}

#[derive(Default)]
struct NotionDays {
    leave: DayMap<Leave>,
    holiday: DayMap<String>,
    ot: DayMap<Ot>,
    leave_src: Option<String>,
    ot_src: Option<String>,
}

fn expand(v: Option<&PropValue>) -> Vec<String> {
    let Some(PropValue::Date { date: Some(d) }) = v else {
        return vec![];
    };
    let s = d.start.get(..10).unwrap_or(&d.start).to_string();
    let e = d.end.as_deref().unwrap_or(&d.start);
    let e = e.get(..10).unwrap_or(e).to_string();
    if e < s {
        return vec![s];
    }
    each_day(&s, &e).into_iter().take(60).collect()
}

fn join_names(list: &[Option<&PropertyMeta>]) -> String {
    list.iter()
        .flatten()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Leave / holidays / OT from the mapped Notion data sources (properties detected by type/name).
async fn notion_days(core: &Core, b: &Board, who: &Who) -> NotionDays {
    let mut out = NotionDays::default();
    let m = &b.mapping;
    if let Some(ds) = &m.leave {
        let schema = core
            .notion
            .schema(core, ds, false)
            .await
            .unwrap_or_default();
        let dates = of_type(&schema, &["date"]);
        let date = named(&dates, "date|วัน").or(dates.first().copied());
        let type_prop = named(
            &of_type(&schema, &["select", "status", "multi_select"]),
            "type|ประเภท|kind",
        )
        .or(of_type(&schema, &["select", "status"]).first().copied())
        .or(of_type(&schema, &["title"]).first().copied());
        let half_prop = named(
            &of_type(&schema, &["checkbox", "select", "status"]),
            "half|ครึ่ง|period|ช่วง",
        );
        // A team calendar ("Dev Calendar"): only the user's own rows count as leave.
        let peoples = of_type(&schema, &["people"]);
        let people = named(&peoples, "person|people|who|employee|staff|member|ผู้|ชื่อ|คน")
            .or(peoples.first().copied());
        let me = &who.ids;
        out.leave_src = Some(join_names(&[date, type_prop, half_prop, people]));
        let half_re = ci("half|ครึ่ง|morning|afternoon|เช้า|บ่าย");
        let company_re = ci("holiday|วันหยุด|outing|เที่ยว");
        let leave_title = ci("^leave$");
        for p in Notion::pages_of(core, Some(ds)).unwrap_or_default() {
            let mut kind = type_prop
                .map(|t| prop_text(p.props.get(&t.id)))
                .unwrap_or_default();
            if kind.is_empty() {
                kind = if p.title.is_empty() {
                    "Leave".into()
                } else {
                    p.title.clone()
                };
            }
            let hv = half_prop.and_then(|h| p.props.get(&h.id));
            let half = match hv {
                Some(PropValue::Checkbox { checkbox }) => *checkbox,
                v => half_re.is_match(&prop_text(v)),
            };
            let on_row: Vec<&str> = match people.and_then(|x| p.props.get(&x.id)) {
                Some(PropValue::People { people }) => {
                    people.iter().map(|u| u.id.as_str()).collect()
                }
                _ => vec![],
            };
            // Company-wide days (holiday, outing) apply to everyone listed or to nobody in particular.
            let company = company_re.is_match(&kind);
            // Until we know who the user is, keep every row (a personal leave database).
            if !me.is_empty() && !company && !on_row.is_empty() && !on_row.iter().any(|u| me.contains(*u))
            {
                continue;
            }
            // A database without people is the user's own.
            if !company && people.is_none() && !who.own {
                continue;
            }
            if !me.is_empty() && on_row.is_empty() && people.is_some() && !company {
                continue;
            }
            for day in date.map(|d| expand(p.props.get(&d.id))).unwrap_or_default() {
                if company {
                    let label = if !p.title.is_empty() && !leave_title.is_match(&p.title) {
                        p.title.clone()
                    } else {
                        kind.clone()
                    };
                    out.holiday.insert(day, label);
                } else if out.leave.get(&day).is_none_or(|prev| prev.half) {
                    // A full day wins over a half day on the same date.
                    out.leave.insert(
                        day,
                        Leave {
                            kind: kind.clone(),
                            half,
                        },
                    );
                }
            }
        }
    }
    // The user's own list (`DEVHUB_HOLIDAYS`), for days Notion does not have yet.
    let own = core.db.setting(crate::envfile::HOLIDAYS_KEY).ok().flatten();
    for (day, name) in own.as_ref().and_then(Value::as_object).into_iter().flatten() {
        out.holiday.entry(day.clone()).or_insert_with(|| name.as_str().unwrap_or_default().into());
    }
    if let Some(ds) = &m.ot {
        let schema = core
            .notion
            .schema(core, ds, false)
            .await
            .unwrap_or_default();
        let dates = of_type(&schema, &["date"]);
        let date = named(&dates, "date|วัน").or(dates.first().copied());
        let hours = named(
            &of_type(&schema, &["number", "formula"]),
            "hour|ชั่วโมง|ชม|time",
        )
        .or(of_type(&schema, &["number"]).first().copied());
        let rel = of_type(&schema, &["relation"])
            .into_iter()
            .find(|p| p.relation_to.as_deref() == Some(m.tasks.data_source_id.as_str()));
        let peoples = of_type(&schema, &["people"]);
        let people = named(&peoples, "person|people|who|employee|staff|member|ผู้|ชื่อ|คน").or(peoples.first().copied());
        out.ot_src = Some(join_names(&[date, hours, rel]));
        for p in Notion::pages_of(core, Some(ds)).unwrap_or_default() {
            let h: f64 = hours
                .map(|x| prop_text(p.props.get(&x.id)))
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(f64::NAN);
            let page_id = match rel.and_then(|r| p.props.get(&r.id)) {
                Some(PropValue::Relation { ids }) => ids.first().cloned(),
                _ => None,
            };
            let named = match people.and_then(|x| p.props.get(&x.id)) {
                Some(PropValue::People { people }) if !people.is_empty() => Some(people.iter().any(|u| who.ids.contains(&u.id))),
                _ => None,
            };
            // Another person's OT: rows with their name, or on a task of theirs.
            if !who.own {
                let theirs = match named {
                    Some(yes) => yes,
                    None => page_id.as_deref().is_some_and(|id| who.has(id)),
                };
                if !theirs {
                    continue;
                }
            }
            for day in date
                .map(|d| expand(p.props.get(&d.id)))
                .unwrap_or_default()
                .into_iter()
                .take(1)
            {
                if h.is_finite() && h > 0.0 {
                    let o = out.ot.entry(day).or_default();
                    o.hours += h;
                    o.page_id = page_id.clone();
                    if let (Some(id), true) = (&page_id, named != Some(false)) {
                        o.tasks.push((id.clone(), h));
                    }
                }
            }
        }
    }
    out
}

struct CalDays {
    on: bool,
    leave: DayMap<Leave>,
    bd: DayMap<String>,
}

fn stored_map(core: &Core, key: &str) -> serde_json::Map<String, Value> {
    match core.db.setting(key).ok().flatten() {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    }
}

fn to_leave(v: &Value) -> Option<Leave> {
    Some(Leave {
        kind: v["type"].as_str()?.to_string(),
        half: v["half"].as_bool().unwrap_or(false),
    })
}

/// Days read from the calendar: the user's leave and BD meetings. Kept per date in settings,
/// because the calendar cache only covers a sliding window: dates inside it are refreshed,
/// older ones stay.
fn calendar_days(core: &Core, who: &Who) -> R<CalDays> {
    let stored_leave = stored_map(core, CAL_LEAVE_KEY);
    let stored_bd = stored_map(core, CAL_BD_KEY);
    let st = core
        .dashboard
        .test_calendar
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| core.calendar.state(core));
    let read = |l: &serde_json::Map<String, Value>, b: &serde_json::Map<String, Value>| CalDays {
        on: false,
        leave: l
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), to_leave(v)?)))
            .collect(),
        bd: b
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect(),
    };
    if st["connected"] != true {
        let mut c = read(&stored_leave, &stored_bd);
        if !who.own {
            c.leave.clear();
        }
        return Ok(c);
    }
    const DAY_MS: i64 = 86_400_000;
    let now = now_local().timestamp();
    let from = dates::day_of(dates::plus_ms(now, DAY_MS - crate::google::BACK_MS));
    let to = dates::day_of(dates::plus_ms(now, crate::google::AHEAD_MS - DAY_MS));
    let events = st["events"].as_array().cloned().unwrap_or_default();
    let me = leave::Me {
        emails: st["account"]
            .as_str()
            .map(|a| vec![a.to_string()])
            .unwrap_or_default(),
        names: leave_names(core),
        titles_only: false,
    };
    let found_leave: Vec<(String, Value)> = leave::calendar_leave(&events, &me)
        .into_iter()
        .map(|(d, l)| {
            (
                d,
                json!({ "type": l.kind, "half": l.half, "title": l.title }),
            )
        })
        .collect();
    let found_bd: Vec<(String, Value)> = leave::calendar_bd(&events, &bd_keywords(core))
        .into_iter()
        .map(|(d, t)| (d, json!(t)))
        .collect();
    let merge = |key: &str,
                 stored: &serde_json::Map<String, Value>,
                 found: Vec<(String, Value)>|
     -> R<serde_json::Map<String, Value>> {
        let mut next = serde_json::Map::new();
        for (day, v) in stored {
            if *day < from || *day > to {
                next.insert(day.clone(), v.clone());
            }
        }
        next.extend(found);
        if &next != stored {
            core.db.put_setting(key, &Value::Object(next.clone()))?;
        }
        Ok(next)
    };
    let l = merge(CAL_LEAVE_KEY, &stored_leave, found_leave)?;
    let b = merge(CAL_BD_KEY, &stored_bd, found_bd)?;
    let mut out = CalDays { on: true, ..read(&l, &b) };
    if !who.own {
        // Another person's leave: only events with their name in the title.
        let them = leave::Me { emails: vec![], names: who.names(), titles_only: true };
        out.leave = leave::calendar_leave(&events, &them)
            .into_iter()
            .map(|(d, l)| (d, Leave { kind: l.kind, half: l.half }))
            .collect();
    }
    Ok(out)
}

struct Days {
    days: Vec<TsDay>,
    board: std::sync::Arc<Board>,
    who: Who,
    /// The user's work: (date, task page, a commit with code; else the task's text was changed).
    marks: Vec<(String, String, bool)>,
    tasks: IndexMap<String, TaskInfo>,
    notion: NotionDays,
    cal: CalDays,
}

impl Days {
    /// Commits with code per task, from `from` to `to`.
    fn counts(&self, from: &str, to: &str) -> HashMap<&str, usize> {
        let mut out: HashMap<&str, usize> = HashMap::new();
        for (_, page, _) in self.marks.iter().filter(|m| m.2 && m.0.as_str() >= from && m.0.as_str() <= to) {
            *out.entry(page).or_default() += 1;
        }
        out
    }
}

async fn days(core: &Core, from: &str, to: &str, pick: &Pick) -> R<Days> {
    if board(core).await?.is_none() {
        return Err(DashError(404, no_mapping().into()));
    }
    let _ = snapshot(core).await;
    // The app scans in the background; wait only when nothing was ever scanned.
    let never = || {
        core.db
            .conn()
            .query_row("SELECT NOT EXISTS (SELECT 1 FROM activity WHERE kind IN ('commit', 'session'))", [], |r| r.get::<_, bool>(0))
            .unwrap_or(true)
    };
    if !core.dashboard.background.load(std::sync::atomic::Ordering::Relaxed) || never() {
        scan(core, false).await?;
    }
    let b = board(core)
        .await?
        .ok_or_else(|| DashError(404, no_mapping().into()))?;
    let who = Who::new(core, &b, pick);
    let projects = load_projects(core, &b).await;
    let tasks = task_infos(&b, &projects);
    let rows: Vec<(String, String, String)> = {
        let c = core.db.conn();
        let mut st = c.prepare(
            "SELECT date, page_id, kind FROM activity WHERE date >= ?1 AND date <= ?2",
        )?;
        let rows = st
            .query_map([from, to], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        rows
    };
    let mut weights: HashMap<String, HashMap<String, f64>> = HashMap::new();
    let mut marks = Vec::new();
    // Status / in-progress marks count only for that person's own tasks.
    let mine = match &who.tasks {
        Some(t) if who.person.is_some() => Some(t.clone()),
        _ => my_task_ids(core, &b),
    };
    for (date, page, kind) in rows {
        if !tasks.contains_key(&page) {
            continue;
        }
        // The user: code committed that day, or the task's text changed in Notion (docs/POINTS.md,
        // section 5). Another person: what Notion shows of their tasks, because their commits
        // are not known here.
        let marks_of = |k: &str| matches!(k.strip_prefix("their-").unwrap_or(k), "status" | "active");
        let known = if who.own { kind == "commit" || kind == "detail" } else { marks_of(&kind) };
        if !known || (!who.own && mine.as_ref().is_some_and(|m| !m.contains(&page))) {
            continue;
        }
        *weights.entry(date.clone()).or_default().entry(page.clone()).or_default() += 1.0;
        if who.own {
            marks.push((date, page, kind == "commit"));
        }
    }
    let mut notion = notion_days(core, &b, &who).await;
    let cal = calendar_days(core, &who)?;
    if cal.on {
        notion.leave_src = Some(match notion.leave_src.take().filter(|s| !s.is_empty()) {
            Some(s) => format!("{s} + Google Calendar"),
            None => "Google Calendar".into(),
        });
    }
    let overrides: HashMap<String, Vec<TsRecord>> = if !who.own {
        HashMap::new()
    } else {
        let c = core.db.conn();
        let mut st =
            c.prepare("SELECT date, records FROM ts_overrides WHERE date >= ?1 AND date <= ?2")?;
        let rows: Vec<(String, String)> = st
            .query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        rows.into_iter()
            .filter_map(|(d, r)| Some((d, serde_json::from_str(&r).ok()?)))
            .collect()
    };
    let today = crate::local_today();
    let info: HashMap<String, TaskInfo> =
        tasks.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let days = each_day(from, to)
        .into_iter()
        .map(|date| {
            let input = DayInput {
                weights: weights.get(&date).cloned().unwrap_or_default(),
                leave: notion.leave.get(&date).or(cal.leave.get(&date)).cloned(),
                bd: cal.bd.get(&date).cloned(),
                holiday: notion.holiday.get(&date).cloned(),
                ot: notion.ot.get(&date).cloned(),
                override_: overrides.get(&date).cloned(),
            };
            compute_day(&date, &input, &info, &today, DEFAULT_RULES)
        })
        .collect();
    Ok(Days {
        days,
        board: b,
        who,
        marks,
        tasks,
        notion,
        cal,
    })
}

// --- timesheet ---------------------------------------------------------------------------

fn month_range(month: &str) -> R<(String, String)> {
    let ok = month.len() == 7
        && month.as_bytes()[4] == b'-'
        && month[..4].chars().all(|c| c.is_ascii_digit())
        && matches!(month[5..].parse::<u32>(), Ok(1..=12))
        && month[5..].chars().all(|c| c.is_ascii_digit());
    if !ok {
        return Err(DashError::bad(crate::i18n::t("Invalid month", "เดือนไม่ถูกต้อง")));
    }
    let first = parse_day(&format!("{month}-01"))
        .ok_or_else(|| DashError::bad(crate::i18n::t("Invalid month", "เดือนไม่ถูกต้อง")))?;
    Ok((first.to_string(), first.last_of_month().to_string()))
}

struct Timesheet {
    json: Value,
    days: Vec<TsDay>,
    summary: TsSummary,
    extra: Days,
}

/// The month's days. The user's own hours follow their sprint points (docs/POINTS.md, section 8).
async fn timesheet(core: &Core, month: &str, pick: &Pick) -> R<Timesheet> {
    let (from, to) = month_range(month)?;
    let b = board(core).await?.ok_or_else(|| DashError(404, no_mapping().into()))?;
    // Without knowing who the user is, points may hold other people's tasks: activity decides alone.
    let me = if Who::new(core, &b, pick).own { only_me(core).await.ok() } else { None };
    let (d, list) = match me {
        None => {
            let mut d = days(core, &from, &to, pick).await?;
            let list = std::mem::take(&mut d.days);
            (d, list)
        }
        Some(me) => {
            let (cfg, from_notion) = sprint_config(core).await?;
            // Whole sprints, and the four before each: difficulty is estimated over those, as on the points page.
            let first = sprint_of(&from, &cfg);
            let start = add_days(&first.start, -4 * cfg.sprint_days);
            let mut d = days(core, &start, &sprint_of(&to, &cfg).end, &me).await?;
            let mut list = std::mem::take(&mut d.days);
            let mut scored = list.clone();
            first_day_is_break_down(&mut scored, &cfg);
            let mut s = first;
            while s.start <= to {
                let since = add_days(&s.start, -4 * cfg.sprint_days);
                let of_sprint = |x: &&TsDay| x.date >= s.start && x.date <= s.end;
                let sprint_days: Vec<TsDay> = scored.iter().filter(of_sprint).cloned().collect();
                let score = score(&d, &sprint_days, &d.counts(&since, &s.end), &cfg, from_notion);
                for day in follow_points(&d, &sprint_days, &score, &cfg) {
                    if let Some(x) = list.iter_mut().find(|x| x.date == day.date) {
                        *x = day;
                    }
                }
                s = sprint_of(&add_days(&s.end, 1), &cfg);
            }
            list.retain(|x| x.date >= from && x.date <= to);
            d.who = Who::new(core, &d.board, pick);
            (d, list)
        }
    };
    let summary = summarize(&list);
    let json = json!({
        "month": month,
        "days": list,
        "summary": summary,
        "sources": { "leave": d.notion.leave_src, "ot": d.notion.ot_src },
        "leaveNames": leave_names(core),
    });
    Ok(Timesheet {
        json,
        days: list,
        summary,
        extra: d,
    })
}

fn set_override(core: &Core, date: &str, records: Option<Vec<TsRecord>>) -> R<()> {
    let ok = date.len() == 10
        && date.chars().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }
        });
    if !ok {
        return Err(DashError::bad(crate::i18n::t("Invalid date", "วันที่ไม่ถูกต้อง")));
    }
    let c = core.db.conn();
    match records {
        None => {
            c.execute("DELETE FROM ts_overrides WHERE date = ?1", [date])?;
        }
        Some(r) => {
            let text = serde_json::to_string(&r).unwrap_or_else(|_| "[]".into());
            c.execute(
                "INSERT INTO ts_overrides (date, records, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(date) DO UPDATE SET records = excluded.records, updated_at = excluded.updated_at",
                (date, text, crate::now_iso_ms()),
            )?;
        }
    }
    Ok(())
}

fn set_leave_names(core: &Core, names: Vec<String>) -> R<Vec<String>> {
    let mut clean: Vec<String> = Vec::new();
    for n in names {
        let t = n.trim().to_string();
        if !t.is_empty() && !clean.contains(&t) {
            clean.push(t);
        }
    }
    clean.truncate(10);
    core.db.put_setting(LEAVE_NAMES_KEY, &json!(clean))?;
    Ok(clean)
}

async fn export(core: &Core, month: &str, xlsx: bool) -> R<Response> {
    let ts = timesheet(core, month, &Pick::Unset).await?;
    let rows = export_rows(&ts.days);
    let disp = format!(
        "attachment; filename=\"timesheet-{month}.{}\"",
        if xlsx { "xlsx" } else { "csv" }
    );
    if !xlsx {
        return Ok(Response::raw(
            200,
            "text/csv; charset=utf-8",
            Some(disp),
            to_csv(&rows).as_bytes(),
        ));
    }
    use crate::export::{Cell as X, Sheet};
    let cell = |c: &Cell| match c {
        Cell::S(s) => X::Str(s.clone()),
        Cell::N(n) => X::Num(*n),
    };
    let s = &ts.summary;
    let st = |x: &str| X::Str(x.to_string());
    let mut summary: Vec<Vec<X>> = vec![
        vec![st("Month"), st(month)],
        vec![st("Total man-hours"), X::Num(s.total_hours)],
        vec![st("Work days"), X::Num(s.work_days as f64)],
        vec![st("Weekdays"), X::Num(s.weekdays as f64)],
        vec![st("Leave days"), X::Num(s.leave_days)],
    ];
    for (k, v) in &s.leave_by_type {
        summary.push(vec![
            X::Str(format!("  {k}")),
            X::Num(v.as_f64().unwrap_or(0.0)),
        ]);
    }
    summary.push(vec![st("Company holidays"), X::Num(s.holidays as f64)]);
    summary.push(vec![st("OT hours"), X::Num(s.ot_hours)]);
    summary.push(vec![]);
    summary.push(vec![
        st("Project name"),
        st("Project code"),
        st("Man-hours"),
    ]);
    for p in &s.by_project {
        summary.push(vec![
            X::Str(p.name.clone()),
            X::Str(p.code.clone()),
            X::Num(p.hours),
        ]);
    }
    let bytes = crate::export::xlsx(&[
        Sheet {
            name: "Timesheet".into(),
            rows: rows.iter().map(|r| r.iter().map(cell).collect()).collect(),
        },
        Sheet {
            name: "Summary".into(),
            rows: summary,
        },
    ]);
    Ok(Response::raw(
        200,
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some(disp),
        &bytes,
    ))
}

// --- config + points ---------------------------------------------------------------------

/// Sprint numbers and dates from Notion, when the Tasks filter follows a sprint relation and
/// those pages have a date range and a number in their name ("Sprint 103", 7–18 Dec): the latest
/// sprint that has started becomes the anchor, and the gap from the one before (or after) it the
/// length. Without such pages the configured anchor stays.
/// "Sprint 103" → 103.
fn sprint_number(title: &str) -> Option<i64> {
    static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\D*$").unwrap());
    NUM.captures(title)?[1].parse().ok()
}

fn notion_sprints<'a>(related: impl Iterator<Item = &'a Task>, mut cfg: PointsConfig, today: &str) -> PointsConfig {
    let mut list: Vec<(String, i64)> = related
        .filter_map(|t| {
            let start = t.props.values().find_map(|v| match v {
                PropValue::Date { date: Some(d) } => d.start.get(..10).map(str::to_string),
                _ => None,
            })?;
            parse_day(&start)?;
            let n = sprint_number(&t.title)?;
            Some((start, n))
        })
        .collect();
    list.sort();
    list.dedup();
    let Some(i) = list.iter().rposition(|(s, _)| s.as_str() <= today) else {
        return cfg;
    };
    let gap = |a: &str, b: &str| -> Option<i64> { Some(dates::days_since_epoch(parse_day(b)?) - dates::days_since_epoch(parse_day(a)?)) };
    let len = if i > 0 {
        gap(&list[i - 1].0, &list[i].0)
    } else {
        list.get(i + 1).and_then(|n| gap(&list[i].0, &n.0))
    };
    cfg.sprint_anchor = list[i].0.clone();
    cfg.sprint_anchor_number = list[i].1;
    if let Some(len) = len.filter(|l| (1..=60).contains(l)) {
        cfg.sprint_days = len;
    }
    cfg
}

/// Points config with sprints taken from Notion when it has them (then `true`).
async fn sprint_config(core: &Core) -> R<(PointsConfig, bool)> {
    let cfg = config(core);
    Ok(match board(core).await? {
        Some(b) => {
            let n = notion_sprints(b.related.values(), cfg.clone(), &crate::local_today());
            let from_notion = n != cfg;
            (n, from_notion)
        }
        None => (cfg, false),
    })
}

fn config(core: &Core) -> PointsConfig {
    points_config(&core.db)
}

/// The saved point rules, or the defaults.
pub(crate) fn points_config(db: &crate::db::Db) -> PointsConfig {
    db
        .setting(CONFIG_KEY)
        .ok()
        .flatten()
        .and_then(|v| PointsConfig::parse(&v).ok())
        .unwrap_or_default()
}

/// A sprint starts with its Break Down day. The calendar says which day that is; a sprint without
/// one there has it on its first weekday (which stays a holiday or a leave day if it is one).
fn first_day_is_break_down(days: &mut [TsDay], cfg: &PointsConfig) {
    let has_bd: HashSet<i64> = days
        .iter()
        .filter(|d| d.kind == "bd" || d.bd == Some(true))
        .map(|d| sprint_of(&d.date, cfg).number)
        .collect();
    let mut seen = HashSet::new();
    for d in days.iter_mut().filter(|d| (1..=5).contains(&d.dow)) {
        let n = sprint_of(&d.date, cfg).number;
        if seen.insert(n) && !has_bd.contains(&n) && !matches!(d.kind, "leave" | "holiday") {
            d.kind = "bd";
            d.records.clear();
        }
    }
}

/// The user as a person to pick: what the Telegram bot sends is theirs, never anybody else's.
async fn only_me(core: &Core) -> Result<Pick, String> {
    let b = board(core).await.map_err(|e| e.1)?.ok_or_else(|| no_mapping().to_string())?;
    Ok(if b.mapping.tasks.assignee.is_none() {
        Pick::Unset // nobody is assigned to anything: all of it is the user's
    } else {
        let mut me = named_as_me(core, &b);
        if me.is_empty() {
            me = my_notion_ids(core, &b);
        }
        match (me.len(), me.into_iter().next()) {
            (1, Some(id)) => Pick::Person(id),
            _ => {
                return Err(crate::i18n::t(
                    "DevHub does not know which person you are: pick yourself at the top of the Dashboard and press This is me",
                    "DevHub ยังไม่รู้ว่าคุณคือคนไหน: เลือกชื่อตัวเองที่แถบบนของหน้า Dashboard แล้วกด นี่คือฉัน",
                )
                .into())
            }
        }
    })
}

pub(crate) async fn my_points(core: &Core, offset: i64) -> Result<Value, String> {
    let me = only_me(core).await?;
    points(core, offset, &me).await.map_err(|e| e.1)
}

/// Mon-Fri without leave or holidays (Break Down days are work).
fn works(x: &TsDay) -> bool {
    (1..=5).contains(&x.dow) && matches!(x.kind, "work" | "empty" | "future" | "half" | "bd")
}

/// The days the user works.
pub(crate) async fn my_work_days(core: &Core, from: &str, to: &str) -> Result<Vec<String>, String> {
    let me = only_me(core).await?;
    let d = days(core, from, to, &me).await.map_err(|e| e.1)?;
    Ok(d.days.into_iter().filter(works).map(|x| x.date).collect())
}

/// A task the user wrote code for on a day.
pub(crate) struct Worked {
    pub page_id: String,
    pub task_id: String,
    pub title: String,
    pub status: String,
    pub status_changed: bool,
    /// Subject and body of each commit with code in it, oldest first.
    pub commits: Vec<String>,
    /// Code files Claude edited for the user.
    pub files: Vec<String>,
    /// Reported overtime: the day and the hours.
    pub ot: Option<(String, f64)>,
}

/// Overtime that a report already named: (day, task page), and when it was written (Unix seconds).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Told {
    pub at: i64,
    pub ot: Vec<(String, String)>,
}

/// A commit with code in it, or one edit of a code file in a Claude session.
struct Coded {
    at: Timestamp,
    commit: Option<String>,
    file: Option<String>,
}

/// Documents, not code: a day of only these is no coding.
fn is_doc(path: &str) -> bool {
    let path = path.to_lowercase();
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", &path));
    if dirs.split('/').any(|d| matches!(d, "doc" | "docs")) {
        return true;
    }
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    match ext {
        "" => matches!(stem, "readme" | "license" | "changelog" | "notice" | "authors"),
        // Build and package files that happen to be text.
        "txt" => !(stem == "cmakelists" || stem.contains("requirements")),
        _ => matches!(ext, "md" | "mdx" | "markdown" | "rst" | "adoc" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv" | "log"),
    }
}

/// Which of these commits of one repo have code in them.
async fn with_code<'a>(repo: &std::path::Path, shas: impl Iterator<Item = &'a str>) -> Result<HashSet<String>, crate::git::exec::GitError> {
    let list: Vec<&str> = shas.collect();
    let mut out = HashSet::new();
    for some in list.chunks(200) {
        let mut args = vec!["log", "--no-walk", "--name-only", "--format=%x1e%H"];
        args.extend(some);
        args.push("--");
        let text = crate::git::exec::run(repo, &args).await?;
        for c in text.split('\u{1e}') {
            let mut lines = c.lines();
            let Some(sha) = lines.next() else { continue };
            if lines.any(|l| !l.trim().is_empty() && !is_doc(l)) {
                out.insert(sha.trim().to_string());
            }
        }
    }
    Ok(out)
}

/// The coding on `keys` (day, task): commits from git, edits from the session transcripts.
async fn coded(core: &Core, board: &Board, keys: &HashSet<(String, String)>) -> Result<HashMap<(String, String), Vec<Coded>>, String> {
    let from = keys.iter().map(|k| k.0.as_str()).min().unwrap_or("9999").to_string();
    let rows: Vec<(String, String, String, String)> = {
        let c = core.db.conn();
        let read = || -> rusqlite::Result<Vec<_>> {
            c.prepare("SELECT date, page_id, kind, ref FROM activity WHERE date >= ?1 AND kind IN ('commit', 'session')")?
                .query_map([&from], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
        };
        read().map_err(|e| e.to_string())?
    };
    // Every task a session worked on that day, also the ones not asked for.
    let shared: HashSet<(String, String, String)> = rows.iter().map(|r| (r.0.clone(), r.1.clone(), r.3.clone())).collect();
    let rows: Vec<_> = rows.into_iter().filter(|r| keys.contains(&(r.0.clone(), r.1.clone()))).collect();
    let refs = |kind: &str| rows.iter().filter(|r| r.2 == kind).map(|r| r.3.clone()).collect::<HashSet<String>>();
    let commits = code_commits(core, &refs("commit")).await;
    let sids = refs("session");
    let paths: Vec<String> = crate::claude::Claude::projects(core).unwrap_or_default().into_iter().map(|p| p.path).collect();
    let id_of = page_ids(board);
    // Transcripts can be large.
    let edits = tokio::task::spawn_blocking(move || edits_of(&paths, &sids, &id_of)).await.unwrap_or_default();
    let mut out: HashMap<(String, String), Vec<Coded>> = HashMap::new();
    for (date, page, kind, r) in rows {
        let list = out.entry((date.clone(), page.clone())).or_default();
        if kind == "commit" {
            list.extend(commits.get(&r).map(|(at, text)| Coded { at: *at, commit: Some(text.clone()), file: None }));
        } else {
            // With several tasks in one session, an edit belongs to the one named last before it.
            let other = |task: &Option<String>| task.as_ref().is_some_and(|t| *t != page && shared.contains(&(date.clone(), t.clone(), r.clone())));
            let day = edits.get(&r).into_iter().flatten().filter(|e| dates::day_of(e.0) == date && !other(&e.2));
            list.extend(day.map(|(at, f, _)| Coded { at: *at, commit: None, file: Some(f.clone()) }));
        }
    }
    out.values_mut().for_each(|l| l.sort_by_key(|c| c.at));
    Ok(out)
}

/// Author time and message of the commits that change code, from whichever known repos have them.
async fn code_commits(core: &Core, shas: &HashSet<String>) -> HashMap<String, (Timestamp, String)> {
    let mut out = HashMap::new();
    let list: Vec<&str> = shas.iter().map(String::as_str).collect();
    for dir in folders(core) {
        let p = std::path::Path::new(&dir);
        if !p.join(".git").exists() {
            continue;
        }
        for some in list.chunks(200) {
            let mut args = vec!["log", "--no-walk", "--ignore-missing", "--name-only", "--format=%x1e%H%x1f%aI%x1f%s%n%b%x1f"];
            args.extend(some);
            args.push("--");
            let Ok(text) = crate::git::exec::run(p, &args).await else { continue };
            for c in text.split('\u{1e}') {
                let f: Vec<&str> = c.split('\u{1f}').collect();
                let [sha, at, msg, files] = f[..] else { continue };
                let code = files.lines().any(|l| !l.trim().is_empty() && !is_doc(l));
                if let (true, true, Some(t)) = (code, shas.contains(sha), dates::parse_instant(at)) {
                    out.insert(sha.to_string(), (t, crate::api::model::js_take(msg.trim(), 600)));
                }
            }
        }
    }
    out
}

/// When, which file, and the task the user had named last by then (page id).
type Edit = (Timestamp, String, Option<String>);

/// Per session: when Claude edited which code file of the project.
fn edits_of(projects: &[String], sids: &HashSet<String>, id_of: &HashMap<String, String>) -> HashMap<String, Vec<Edit>> {
    let Some(config) = files::config_dir() else { return HashMap::new() };
    let read = |sid: &String| {
        projects.iter().find_map(|p| {
            let mut list = files::session_files(&config, p, sid).into_iter();
            let mut paths = vec![list.next()?];
            // What its subagents did is in files next to it.
            for dir in list {
                let subs = std::fs::read_dir(dir.join("subagents")).into_iter().flatten().flatten().map(|f| f.path());
                paths.extend(subs.filter(|f| f.extension().is_some_and(|x| x == "jsonl")));
            }
            let mut edits = vec![];
            let mut named: Vec<(Timestamp, String)> = vec![];
            for f in paths.iter().filter_map(|f| std::fs::File::open(f).ok()) {
                let _ = files::each_line(f, |line, _| {
                    edits.extend(files::edits(line, p));
                    named.extend(files::named_tasks(line).into_iter().filter_map(|(at, k)| Some((at, first_task(id_of, &k)?))));
                });
            }
            edits.retain(|e| !is_doc(&e.1));
            let task = |at: &Timestamp| named.iter().filter(|n| n.0 <= *at).max_by_key(|n| n.0).map(|n| n.1.clone());
            let edits = edits.into_iter().map(|(at, f)| (at, f, task(&at))).collect();
            Some((sid.clone(), edits))
        })
    };
    sids.iter().filter_map(read).collect()
}

/// What to report for `date`: the user's tasks they wrote code for in the work hours of that day
/// (`hours`, "HH:MM" from and to), and the ones reported as overtime since the working day before.
/// Left out: work in the evening or on a day off that no overtime names, tasks that only got a new
/// status or a document, and tasks in a status only the lead sets. `evening`: the report goes out
/// after work, so overtime of `date` itself is in it too; else it comes with the next one.
/// `told`: the overtime of the last report and when it was written; what was coded on it by then is
/// not reported again on a later day.
pub(crate) async fn my_day(core: &Core, date: &str, hours: (&str, &str), evening: bool, told: &Told) -> Result<Vec<Worked>, String> {
    let me = only_me(core).await?;
    let start = dates::parse_day(date).map(|d| dates::plus_days(d, -21).to_string()).unwrap_or_default();
    let d = days(core, &start, date, &me).await.map_err(|e| e.1)?;
    let work: HashSet<&str> = d.days.iter().filter(|x| works(x)).map(|x| x.date.as_str()).collect();
    let working = work.contains(date);
    let before = work.iter().filter(|x| **x < date).max().copied().unwrap_or(&start);

    // Overtime: rows of the Notion database, and hours typed on a day off.
    let mut ot: std::collections::BTreeMap<(String, String), f64> = Default::default();
    for x in d.days.iter().filter(|x| x.date.as_str() >= before && (x.date != date || evening || !working)) {
        let rows: Vec<(String, f64)> = if x.overridden && x.kind == "ot" {
            x.records.iter().filter_map(|r| Some((r.page_id.clone()?, r.man_hour))).collect()
        } else {
            d.notion.ot.get(&x.date).map(|o| o.tasks.clone()).unwrap_or_default()
        };
        for (page, h) in rows.into_iter().filter(|r| r.1 > 0.0) {
            *ot.entry((x.date.clone(), page)).or_default() += h;
        }
    }

    let locked = crate::notion::lock::names(core);
    let status = |page: &str| {
        let t = d.board.tasks.iter().find(|t| t.id == page)?;
        Some(option_of(t, d.board.mapping.tasks.status.as_ref()).map(|o| o.1).unwrap_or_default())
    };
    let mut keys: HashSet<(String, String)> = ot.keys().cloned().collect();
    if working {
        keys.extend(d.tasks.keys().map(|p| (date.to_string(), p.clone())));
    }
    let coded = coded(core, &d.board, &keys).await?;
    let changed: HashSet<String> = {
        let c = core.db.conn();
        let read = || -> rusqlite::Result<HashSet<String>> {
            c.prepare("SELECT page_id FROM activity WHERE date = ?1 AND kind = 'status'")?.query_map([date], |r| r.get(0))?.collect()
        };
        read().map_err(|e| e.to_string())?
    };
    let worked = |page: &str, list: Vec<&Coded>, ot: Option<(String, f64)>| {
        let info = d.tasks.get(page)?;
        let status = status(page)?;
        if list.is_empty() || crate::notion::lock::is_locked(&locked, &status) {
            return None;
        }
        let mut commits: Vec<String> = list.iter().filter_map(|c| c.commit.clone()).collect();
        commits.drain(..commits.len().saturating_sub(20));
        let files: indexmap::IndexSet<String> = list.iter().filter_map(|c| c.file.clone()).collect();
        Some(Worked {
            page_id: page.into(),
            task_id: info.task_id.clone(),
            title: info.title.clone(),
            status,
            status_changed: ot.is_none() && changed.contains(page),
            commits,
            files: files.into_iter().take(30).collect(),
            ot,
        })
    };
    let in_hours = |c: &&Coded| (hours.0..=hours.1).contains(&dates::hm_of(c.at).as_str());

    let mut out: Vec<(Timestamp, Worked)> = vec![];
    if working {
        for ((_, page), list) in coded.iter().filter(|(k, _)| k.0 == date) {
            let list: Vec<&Coded> = list.iter().filter(in_hours).collect();
            let first = list.first().map(|c| c.at);
            out.extend(first.zip(worked(page, list, None)));
        }
    }
    out.sort_by_key(|x| x.0);
    let mut out: Vec<Worked> = out.into_iter().map(|x| x.1).collect();
    for ((day, page), h) in ot {
        let off = !work.contains(day.as_str());
        let key = (day.clone(), page);
        let known = key.0.as_str() < date && told.ot.contains(&key);
        let new = |c: &&Coded| !known || c.at.as_second() > told.at;
        let list = coded.get(&key).into_iter().flatten().filter(|c| (off || !in_hours(c)) && new(c)).collect();
        out.extend(worked(&key.1, list, Some((day, h))));
    }
    Ok(out)
}

/// Folders DevHub knows: Claude projects + Git viewer repos.
pub(crate) fn folders(core: &Core) -> Vec<String> {
    let mut out: IndexMap<String, ()> = IndexMap::new();
    for p in crate::claude::Claude::projects(core).unwrap_or_default() {
        out.insert(p.path, ());
    }
    for r in crate::git::Registry::list(&core.db).unwrap_or_default() {
        out.insert(r.path, ());
    }
    out.into_keys().collect()
}

/// Plain text to pass on to the user's lead, e.g. "Sprint 101 (total 18 points)" + one line per task.
fn points_summary(sprint: i64, who: Option<&str>, total: f64, tasks: &[Value], breakdown: &[Value]) -> String {
    let jn = crate::export::js_num;
    let id = |t: &Value| {
        let s = |k: &str| t[k].as_str().unwrap_or("").to_string();
        Some(s("taskId")).filter(|x| !x.is_empty()).unwrap_or_else(|| s("title"))
    };
    let who = who.map(|n| format!(" · {n}")).unwrap_or_default();
    let mut out = vec![
        crate::tr!("Sprint {sprint}{who} (total {} points)", "Sprint {sprint}{who} (รวม {} point)", jn(total)),
        String::new(),
    ];
    for t in tasks {
        out.push(format!("{}  {}  {}", id(t), jn(t["points"].as_f64().unwrap_or(0.0)), crate::i18n::t("points", "point")));
    }
    // Break Down days earn no points; say what was done on them anyway.
    if !breakdown.is_empty() {
        out.push(String::new());
        out.push(crate::i18n::t("Break Down days (no points):", "วัน Break Down (ไม่นับ point):").into());
    }
    for d in breakdown {
        let day = d["date"].as_str().and_then(parse_day).map(|x| x.strftime("%d/%m").to_string()).unwrap_or_default();
        let done: Vec<String> = d["tasks"].as_array().into_iter().flatten().map(id).collect();
        let done = if done.is_empty() { crate::i18n::t("no tasks", "ไม่มี task").to_string() } else { done.join(", ") };
        out.push(format!("{day}: {done}"));
    }
    out.join("\n")
}

/// A task's points in a sprint. `hours`: activity hours of the days it shares, only to split them.
#[derive(Default)]
struct Acc {
    hours: f64,
    points: f64,
    why: Vec<String>,
}
#[derive(Default)]
struct Cap {
    normal: f64,
    ot: f64,
    /// Points of the days up to today: what the sprint is worth so far.
    so_far: f64,
    days_so_far: usize,
    half_so_far: usize,
    /// Points of days so far with no counted task.
    unassigned: f64,
    full: usize,
    half: usize,
    leave: usize,
    holiday: usize,
    bd: usize,
}

/// What the days of some sprints are worth, and how that is split between the tasks.
struct Score<'a> {
    acc: HashMap<(i64, &'a str), Acc>,
    caps: HashMap<i64, Cap>,
    diffs: HashMap<&'a str, Difficulty>,
    /// The points of each day so far, per task.
    by_day: HashMap<String, Vec<(&'a str, f64)>>,
}

fn difficulty_meta(b: &Board) -> Option<&PropertyMeta> {
    let id = b.mapping.tasks.difficulty.as_ref()?;
    b.schema.iter().find(|p| &p.id == id)
}

/// The points of docs/POINTS.md, sections 2 to 4. `list`: the days of whole sprints, with their Break
/// Down days; `marks`: what the difficulty is estimated from (`Days::counts`).
fn score<'a>(d: &'a Days, list: &[TsDay], marks: &HashMap<&str, usize>, cfg: &PointsConfig, from_notion: bool) -> Score<'a> {
    let today = crate::local_today();
    let current = sprint_of(&today, cfg).number;
    let m = &d.board.mapping;
    let diff_meta = difficulty_meta(&d.board);
    let difficulty = |t: &Task| -> Difficulty {
        if let Some(meta) = diff_meta {
            let v = t.props.get(&meta.id);
            let n = match v {
                Some(PropValue::Number { number }) => number.map(js_round),
                _ => difficulty_from_text(&prop_text(v)),
            };
            if let Some(n) = n {
                return Difficulty {
                    value: n.clamp(1, 5),
                    source: "notion",
                    why: format!("{} = {}", meta.name, prop_text(v)),
                };
            }
        }
        estimate_difficulty(marks.get(t.id.as_str()).copied().unwrap_or(0), cfg)
    };
    let by_id: HashMap<&'a str, &'a Task> = d.board.tasks.iter().map(|t| (t.id.as_str(), t)).collect();

    // Which tasks count: the ones Notion puts in that sprint (its Sprint relation, when the Tasks
    // filter follows one), and in the current sprint only those in the configured statuses
    // (`pointStatuses`, e.g. In progress / In review). Past sprints keep their tasks whatever their status is now.
    let sprint_prop = d.board.filter.iter().flat_map(|f| f.conds.iter()).find_map(|c| match c {
        FilterCond::Related { prop_id, .. } => Some(prop_id.as_str()),
        _ => None,
    });
    let sprint_no: HashMap<&str, i64> = d
        .board
        .related
        .values()
        .filter_map(|t| Some((t.id.as_str(), sprint_number(&t.title)?)))
        .collect();
    let in_sprint = |t: &Task, n: i64| -> bool {
        // Sprint numbers only line up when the dates came from Notion too.
        let Some(prop) = sprint_prop.filter(|_| from_notion) else {
            return true;
        };
        match t.props.get(prop) {
            Some(PropValue::Relation { ids }) => ids.iter().any(|id| sprint_no.get(id.as_str()) == Some(&n)),
            _ => false,
        }
    };
    let status_prop = m.tasks.status.as_ref();
    let wanted: Vec<String> = cfg.point_statuses.iter().map(|s| s.trim().to_lowercase()).collect();
    let status_known = d
        .board
        .tasks
        .iter()
        .any(|t| option_of(t, status_prop).is_some_and(|(_, n)| wanted.contains(&n.to_lowercase())));
    let status_ok = |t: &Task| -> bool {
        !status_known || option_of(t, status_prop).is_some_and(|(_, n)| wanted.contains(&n.to_lowercase()))
    };
    // With a person picked, only their tasks.
    let counts = |t: &Task, n: i64| d.who.has(&t.id) && in_sprint(t, n) && (n != current || status_ok(t));
    let mut diffs: HashMap<&'a str, Difficulty> = HashMap::new();

    // Each day is worth its timesheet hours at `dayPoints` per 8 h (full day 2, half day 1, OT
    // on top), capped at what the day can hold. Hours × difficulty only decide how that is
    // split between the day's tasks, so one day never goes over without reported OT.
    let mut acc: HashMap<(i64, &'a str), Acc> = HashMap::new();
    let mut caps: HashMap<i64, Cap> = HashMap::new();
    let mut by_day: HashMap<String, Vec<(&'a str, f64)>> = HashMap::new();
    // The counted tasks with hours, per day.
    let worked: Vec<IndexMap<&'a str, f64>> = list
        .iter()
        .map(|day| {
            let sprint = sprint_of(&day.date, cfg).number;
            let mut hours: IndexMap<&'a str, f64> = IndexMap::new();
            for r in day.records.iter().filter(|r| r.man_hour > 0.0 && day.date <= today) {
                if let Some((&p, t)) = r.page_id.as_deref().and_then(|p| by_id.get_key_value(p)) {
                    if counts(t, sprint) {
                        *hours.entry(p).or_default() += r.man_hour;
                    }
                }
            }
            hours
        })
        .collect();
    // Of the user's days, only the tasks worked on that day, or typed by hand: a task with
    // just reported overtime has its overtime, not the rest of the day.
    let marked: HashSet<(&str, &str)> = d.marks.iter().map(|m| (m.0.as_str(), m.1.as_str())).collect();
    let coded: Vec<IndexMap<&'a str, f64>> = list
        .iter()
        .zip(&worked)
        .map(|(day, hours)| {
            let keep = |p: &str| !d.who.own || day.overridden || marked.contains(&(day.date.as_str(), p));
            hours.iter().filter(|x| keep(x.0)).map(|(p, h)| (*p, *h)).collect()
        })
        .collect();
    // A working day of the user without any led to the next work of the sprint: it goes to those
    // tasks, else to the ones of the last day with work.
    let nearest = |i: usize| -> Option<usize> {
        let n = sprint_of(&list[i].date, cfg).number;
        let ok = |j: &usize| !coded[*j].is_empty() && sprint_of(&list[*j].date, cfg).number == n;
        (i + 1..list.len()).find(ok).or_else(|| (0..i).rev().find(ok))
    };
    for (i, day) in list.iter().enumerate() {
        let sprint = sprint_of(&day.date, cfg).number;
        let (normal, ot) = day_capacity(day, cfg);
        let c = caps.entry(sprint).or_default();
        c.normal += normal;
        c.ot += ot;
        if (1..=5).contains(&day.dow) {
            match day.kind {
                "work" | "empty" | "future" => c.full += 1,
                "half" => c.half += 1,
                "leave" => c.leave += 1,
                "holiday" => c.holiday += 1,
                "bd" => c.bd += 1,
                _ => {}
            }
        }
        // Points are for days that have been worked: a day still ahead only adds to the capacity.
        if day.date > today {
            continue;
        }
        c.so_far += normal + ot;
        if normal > 0.0 {
            if day.kind == "half" { c.half_so_far += 1 } else { c.days_so_far += 1 }
        }
        // The day is worth what it can hold (2, half day 1, + OT); its counted tasks share it. For
        // someone else, a day without any goes to the sprint's pool (below).
        let mut budget = normal + ot;
        let mut hours = worked[i].clone();
        let mut near = None;
        if d.who.own && budget > 0.0 && coded[i].is_empty() && (normal > 0.0 || hours.is_empty()) {
            near = nearest(i);
            match near {
                Some(j) => {
                    for (p, h) in &coded[j] {
                        *hours.entry(p).or_default() += h;
                    }
                }
                None => {
                    c.unassigned += normal;
                    budget = ot;
                }
            }
        }
        if hours.is_empty() || budget == 0.0 {
            c.unassigned += budget;
            continue;
        }
        let mut weights = Vec::with_capacity(hours.len());
        for (p, h) in &hours {
            let diff = diffs.entry(p).or_insert_with(|| difficulty(by_id[p]));
            weights.push(h * diff.value as f64);
        }
        let parts = split_points(budget, &weights);
        let jn = crate::export::js_num;
        let date = parse_day(&day.date).map(|t| t.strftime("%d/%m").to_string()).unwrap_or_default();
        by_day.insert(day.date.clone(), hours.keys().copied().zip(parts.iter().copied()).filter(|x| x.1 > 0.0).collect());
        let near = near.and_then(|j| Some((j, parse_day(&list[j].date)?.strftime("%d/%m").to_string())));
        for (((p, h), w), pts) in hours.iter().zip(&weights).zip(&parts) {
            let a = acc.entry((sprint, p)).or_default();
            a.hours += h;
            a.points += pts;
            a.why.push(if let Some((_, near)) = near.as_ref().filter(|n| coded[n.0].contains_key(p)) {
                crate::tr!(
                    "{date}: no work of a task that day, so it goes with the work of {near} → {} of the day's {} points",
                    "{date}: ไม่มีงานของ task ในวันนั้น จึงนับไปกับงานของวันที่ {near} → {} จาก {} point ของวัน",
                    jn(*pts),
                    jn(budget)
                )
            } else if hours.len() == 1 {
                crate::tr!("{date}: the only task with work that day ({} h) → {} points", "{date}: งานเดียวที่มีงานในวันนั้น ({} ชม.) → {} point", jn(*h), jn(*pts))
            } else {
                crate::tr!(
                    "{date}: activity {} h × difficulty {} = {} of {} → {} of the day's {} points",
                    "{date}: กิจกรรม {} ชม. × ความยาก {} = {} จาก {} → {} จาก {} point ของวัน",
                    jn(*h),
                    diffs[p].value,
                    jn(*w),
                    jn(weights.iter().sum::<f64>()),
                    jn(*pts),
                    jn(budget)
                )
            });
        }
    }
    // Someone else's work is known from Notion only. Their pool (days so far without a sign of a
    // counted task) goes to the sprint's counted tasks by hours × difficulty over the whole sprint,
    // so the sprint adds up to its days so far. Counted tasks: Notion's sprint members (status
    // filter for the current one), else the ones with hours in it.
    let jn = crate::export::js_num;
    let numbers: Vec<i64> = caps.keys().copied().collect();
    for n in numbers {
        let pool = caps[&n].unassigned;
        if pool <= 0.0 || d.who.own {
            continue;
        }
        let mut members: Vec<&'a str> = if from_notion && sprint_prop.is_some() {
            d.board.tasks.iter().filter(|t| counts(t, n)).map(|t| t.id.as_str()).collect()
        } else {
            acc.keys().filter(|(s, _)| *s == n).map(|(_, p)| *p).collect()
        };
        members.sort();
        if members.is_empty() {
            continue;
        }
        let weights: Vec<f64> = members
            .iter()
            .map(|p| {
                let h = acc.get(&(n, *p)).map(|a| a.hours).unwrap_or(0.0).max(1.0);
                let diff = diffs.entry(p).or_insert_with(|| difficulty(by_id[p]));
                h * diff.value as f64
            })
            .collect();
        let parts = split_points(pool, &weights);
        for ((p, w), pts) in members.iter().zip(&weights).zip(&parts) {
            if *pts == 0.0 {
                continue;
            }
            let a = acc.entry((n, p)).or_default();
            a.points += pts;
            a.why.push(crate::tr!(
                "Sprint days without hours on a task ({} points), shared by hours × difficulty over the whole sprint: {} of {} → {} points",
                "วันที่ไม่มีชั่วโมงของ task ใน sprint ({} point) แบ่งตามชั่วโมง × ความยากทั้ง sprint: {} จาก {} → {} point",
                jn(pool),
                jn(*w),
                jn(weights.iter().sum::<f64>()),
                jn(*pts)
            ));
        }
        caps.get_mut(&n).unwrap().unassigned = 0.0;
    }
    Score { acc, caps, diffs, by_day }
}

/// The days of one sprint with the hours their points stand for: 2 points = 8 h (docs/POINTS.md,
/// section 8). Returns only the days that change: hours typed by hand, days off, Break Down days,
/// days ahead and days without points stay as they are.
fn follow_points(d: &Days, list: &[TsDay], score: &Score, cfg: &PointsConfig) -> Vec<TsDay> {
    list.iter()
        .filter(|x| !x.overridden)
        .filter_map(|day| {
            let normal = match day.kind {
                "work" | "empty" => DEFAULT_RULES.day_hours,
                "half" => DEFAULT_RULES.half_day_hours,
                "ot" => 0.0,
                _ => return None,
            };
            let mut parts: Vec<(String, f64)> =
                score.by_day.get(&day.date)?.iter().map(|(p, pts)| (p.to_string(), pts * DAY_HOURS / cfg.day_points)).collect();
            // Overtime reported on a task stays on that task.
            let named = d.notion.ot.get(&day.date).and_then(|o| o.page_id.clone()).filter(|_| day.ot_hours > 0.0);
            for x in parts.iter_mut().filter(|x| Some(&x.0) == named.as_ref()) {
                x.1 = (x.1 - day.ot_hours).max(0.0);
            }
            // Half-hour steps that add up to the day.
            let mut parts = split_hours(&parts, normal + if named.is_none() { day.ot_hours } else { 0.0 });
            parts.extend(named.map(|p| (p, day.ot_hours)));
            let info = parts.iter().filter_map(|x| Some((x.0.clone(), d.tasks.get(&x.0)?.clone()))).collect();
            Some(with_hours(day, &parts, &info))
        })
        .collect()
}

async fn points(core: &Core, offset: i64, pick: &Pick) -> R<Value> {
    let (cfg, from_notion) = sprint_config(core).await?;
    let today = crate::local_today();
    let cur = sprint_of(&today, &cfg);
    let target = sprint_of(&add_days(&cur.start, offset * cfg.sprint_days), &cfg);
    let first = sprint_of(&add_days(&target.start, -4 * cfg.sprint_days), &cfg);
    let mut d = days(core, &first.start, &target.end, pick).await?;
    first_day_is_break_down(&mut d.days, &cfg);
    let marks = d.counts(&first.start, &target.end);
    let score = score(&d, &d.days, &marks, &cfg, from_notion);
    // The hours each task has on the timesheet: they follow from the points.
    let in_target = |x: &&TsDay| x.date >= target.start && x.date <= target.end;
    let mut sheet: Vec<TsDay> = d.days.iter().filter(in_target).cloned().collect();
    for day in follow_points(&d, &sheet, &score, &cfg) {
        if let Some(x) = sheet.iter_mut().find(|x| x.date == day.date) {
            *x = day;
        }
    }
    let mut on_sheet: HashMap<&str, (f64, usize)> = HashMap::new();
    for r in sheet.iter().filter(|x| x.date <= today).flat_map(|x| &x.records).filter(|r| r.man_hour > 0.0) {
        if let Some(p) = r.page_id.as_deref() {
            let e = on_sheet.entry(p).or_default();
            e.0 += r.man_hour;
            e.1 += 1;
        }
    }
    let Score { acc, caps, diffs, .. } = score;
    let by_id: HashMap<&str, &Task> = d.board.tasks.iter().map(|t| (t.id.as_str(), t)).collect();
    let diff_meta = difficulty_meta(&d.board);
    let cap_json = |n: i64| {
        let c = caps.get(&n);
        let f = |g: fn(&Cap) -> f64| num(c.map(g).unwrap_or(0.0));
        let u = |g: fn(&Cap) -> usize| c.map(g).unwrap_or(0);
        json!({
            "points": f(|c| c.normal + c.ot), "normal": f(|c| c.normal), "ot": f(|c| c.ot),
            "unassigned": f(|c| c.unassigned),
            "soFar": f(|c| c.so_far), "daysSoFar": u(|c| c.days_so_far), "halfDaysSoFar": u(|c| c.half_so_far),
            "fullDays": u(|c| c.full), "halfDays": u(|c| c.half), "leaveDays": u(|c| c.leave),
            "holidays": u(|c| c.holiday), "bdDays": u(|c| c.bd),
        })
    };
    let total_of = |n: i64| -> f64 {
        acc.iter()
            .filter(|((s, _), _)| *s == n)
            .map(|(_, a)| a.points)
            .sum()
    };
    let history: Vec<Value> = (0..5)
        .map(|i| {
            let s = sprint_of(&add_days(&first.start, i * cfg.sprint_days), &cfg);
            json!({ "number": s.number, "start": s.start, "end": s.end,
                    "points": num(total_of(s.number)), "capacity": cap_json(s.number)["points"] })
        })
        .collect();
    let mut rows: Vec<(&str, &Acc)> = acc
        .iter()
        .filter(|((s, _), _)| *s == target.number)
        .map(|((_, p), a)| (*p, a))
        .collect();
    rows.sort_by(|a, b| {
        b.1.points
            .partial_cmp(&a.1.points)
            .unwrap()
            .then(b.1.hours.partial_cmp(&a.1.hours).unwrap())
            .then(a.0.cmp(b.0))
    });
    let tasks: Vec<Value> = rows
        .iter()
        .map(|(p, a)| {
            let t = by_id[p];
            json!({
                "pageId": t.id,
                "taskId": d.tasks.get(&t.id).map(|i| i.task_id.clone()).unwrap_or_default(),
                "title": t.title,
                "sprint": target.number,
                "hours": num(on_sheet.get(p).map_or(0.0, |x| x.0)),
                "days": on_sheet.get(p).map_or(0, |x| x.1),
                "difficulty": diffs[p],
                "points": num(a.points),
                "why": a.why,
            })
        })
        .collect();
    // Break Down days earn nothing ("free" work), but show what was done on them: tasks with a
    // commit or a changed text that day (for someone else: a status change).
    let mut breakdown: Vec<Value> = Vec::new();
    for day in d.days.iter().filter(|x| {
        (x.kind == "bd" || x.bd == Some(true)) && x.date >= target.start && x.date <= target.end
    }) {
        let ids: Vec<String> = {
            let c = core.db.conn();
            let mut st = c.prepare(
                "SELECT DISTINCT page_id FROM activity WHERE date = ?1 AND ((?2 AND kind IN ('commit', 'doc', 'detail')) OR (NOT ?2 AND kind IN ('status', 'their-status'))) ORDER BY page_id",
            )?;
            let rows = st.query_map((&day.date, d.who.own), |r| r.get::<_, String>(0))?;
            rows.collect::<Result<_, _>>()?
        };
        let worked: Vec<Value> = ids
            .iter()
            .filter(|id| d.who.has(id))
            .filter_map(|id| {
                let i = d.tasks.get(id)?;
                Some(json!({ "pageId": id, "taskId": i.task_id, "title": i.title }))
            })
            .collect();
        // A BD that fell on a leave day is listed only if something was done anyway.
        if day.kind != "bd" && worked.is_empty() {
            continue;
        }
        let label = day.records.first().map_or("Break Down".into(), |r| r.title.clone());
        breakdown.push(json!({ "date": day.date, "label": label, "tasks": worked }));
    }
    // The last day of the sprint this person works (Mon-Fri, no leave, no holiday).
    let last_work_day = d
        .days
        .iter()
        .rev()
        .filter(|x| x.date >= target.start && x.date <= target.end && (1..=5).contains(&x.dow))
        .find(|x| matches!(x.kind, "work" | "empty" | "future" | "half"))
        .map(|x| x.date.clone());
    // Someone else's points say whose they are.
    let who = d.who.person.as_ref().filter(|p| !d.who.own && !p.name.is_empty()).map(|p| p.name.as_str());
    let summary = points_summary(target.number, who, total_of(target.number), &tasks, &breakdown);
    Ok(json!({
        "sprint": target,
        "isCurrent": target.number == cur.number,
        "lastWorkDay": last_work_day,
        "summary": summary,
        "tasks": tasks,
        "breakdown": breakdown,
        "total": num(total_of(target.number)),
        "capacity": cap_json(target.number),
        "totalTasks": d.who.tasks.as_ref().map_or(d.board.tasks.len(), HashSet::len),
        "person": d.who.person,
        "own": d.who.own,
        "wholeTeam": d.who.tasks.is_none(),
        "history": history,
        "config": cfg,
        "difficultyProperty": diff_meta.map(|m| m.name.clone()),
    }))
}

// --- overview ----------------------------------------------------------------------------

/// What the Dashboard's overview tab shows: sprint, due tasks, month, leave, upcoming days.
async fn overview(core: &Core, pick: &Pick) -> R<Value> {
    let today = crate::local_today();
    let (cfg, _) = sprint_config(core).await?;
    let cur = sprint_of(&today, &cfg);
    let month = &today[..7];
    let ts = timesheet(core, month, pick).await?;
    let (b, who) = (&ts.extra.board, &ts.extra.who);
    let m = &b.mapping;

    // Sprint tasks: the Tasks view filter without its status condition (so Done shows too);
    // without a filter, the user's own tasks that are not done.
    let status_meta = m
        .tasks
        .status
        .as_ref()
        .and_then(|id| b.schema.iter().find(|p| &p.id == id));
    let (re_progress, re_done) = (ci("progress"), ci("complete|done"));
    let group_of = |opt: Option<&str>| -> &'static str {
        let g = status_meta
            .and_then(|meta| meta.groups.as_ref())
            .and_then(|gs| {
                gs.iter()
                    .find(|g| opt.is_some_and(|o| g.option_ids.iter().any(|x| x == o)))
            })
            .map(|g| g.name.as_str())
            .unwrap_or("");
        if re_progress.is_match(g) {
            "doing"
        } else if re_done.is_match(g) {
            "done"
        } else {
            "todo"
        }
    };
    let picked = who.everyone || who.person.is_some();
    let sprint = sprint_filter(b, picked);
    let mine = if picked { None } else { my_task_ids(core, b) };
    let mut rows: Vec<(Value, &'static str, Option<String>)> = Vec::new();
    for t in &b.tasks {
        let opt = option_of(t, m.tasks.status.as_ref());
        let group = group_of(opt.as_ref().map(|o| o.0.as_str()));
        let in_sprint = match &sprint {
            Some(f) => passes_filter(t, Some(f), &b.related),
            None => mine.as_ref().is_none_or(|x| x.contains(&t.id)) && group != "done",
        };
        if !in_sprint || !who.has(&t.id) {
            continue;
        }
        let due = match m.tasks.due.as_ref().and_then(|p| t.props.get(p)) {
            Some(PropValue::Date { date: Some(d) }) => {
                Some(d.start.get(..10).unwrap_or(&d.start).to_string())
            }
            _ => None,
        };
        rows.push((
            json!({
                "pageId": t.id, "url": t.url,
                "taskId": ts.extra.tasks.get(&t.id).map(|i| i.task_id.clone()).unwrap_or_default(),
                "title": t.title, "status": opt.map(|o| o.1).unwrap_or_default(), "group": group, "due": due,
            }),
            group,
            due,
        ));
    }
    let order = |g: &str| match g {
        "doing" => 0,
        "todo" => 1,
        _ => 2,
    };
    rows.sort_by(|a, c| {
        order(a.1).cmp(&order(c.1)).then_with(|| {
            a.2.as_deref()
                .unwrap_or("9")
                .cmp(c.2.as_deref().unwrap_or("9"))
        })
    });
    let soon = add_days(&today, 3);
    let mut due: Vec<(Value, String)> = rows
        .iter()
        .filter(|r| r.1 != "done" && r.2.as_ref().is_some_and(|d| *d <= soon))
        .map(|r| {
            let d = r.2.clone().unwrap();
            let mut j = r.0.clone();
            j["overdue"] = json!(d < today);
            (j, d)
        })
        .collect();
    due.sort_by(|a, c| a.1.cmp(&c.1));
    let days_left = each_day(&today, &cur.end)
        .iter()
        .filter(|d| is_weekday(d))
        .count();

    // This month so far.
    let past: Vec<&TsDay> = ts.days.iter().filter(|d| d.date <= today).collect();
    let target: f64 = past
        .iter()
        .map(|d| match d.kind {
            "work" | "empty" | "bd" => 8.0,
            "half" => 4.0,
            _ => 0.0,
        })
        .sum();

    // Leave this year + upcoming days, straight from the sources (future days included).
    let (notion, cal) = (&ts.extra.notion, &ts.extra.cal);
    let leave_on = |d: &str| notion.leave.get(d).or(cal.leave.get(d));
    let year = &today[..4];
    let mut by_type: IndexMap<String, (f64, f64)> = IndexMap::new();
    for d in each_day(&format!("{year}-01-01"), &format!("{year}-12-31")) {
        let Some(l) = leave_on(&d) else { continue };
        if !is_weekday(&d) || notion.holiday.contains_key(&d) {
            continue;
        }
        let e = by_type.entry(l.kind.clone()).or_default();
        let n = if l.half { 0.5 } else { 1.0 };
        if d <= today {
            e.0 += n;
        } else {
            e.1 += n;
        }
    }
    let mut leave_year: Vec<(String, (f64, f64))> = by_type.into_iter().collect();
    leave_year.sort_by(|a, c| (c.1 .0 + c.1 .1).partial_cmp(&(a.1 .0 + a.1 .1)).unwrap());
    let mut upcoming = Vec::new();
    for d in each_day(&today, &add_days(&today, 30)) {
        if !is_weekday(&d) {
            continue;
        }
        if let Some(h) = notion.holiday.get(&d) {
            upcoming.push(json!({ "date": d, "kind": "holiday", "label": h }));
        } else if let Some(l) = leave_on(&d) {
            upcoming.push(json!({ "date": d, "kind": if l.half { "half" } else { "leave" }, "label": l.kind }));
        } else if cal.bd.contains_key(&d) {
            upcoming.push(json!({ "date": d, "kind": "bd", "label": "Break Down" }));
        }
    }

    // Commits per day, last 14 days.
    let from = add_days(&today, -13);
    let per_day: HashMap<String, usize> = if !who.own {
        HashMap::new() // only the user's commits are known
    } else {
        let c = core.db.conn();
        let mut st = c.prepare(
            "SELECT date, COUNT(DISTINCT ref) FROM activity WHERE kind IN ('commit', 'doc') AND date >= ?1 AND date <= ?2 GROUP BY date",
        )?;
        let rows = st
            .query_map([&from, &today], |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? as usize))
            })?
            .collect::<Result<_, _>>()?;
        rows
    };
    let commits: Vec<Value> = each_day(&from, &today)
        .into_iter()
        .map(|d| json!({ "date": d.clone(), "count": per_day.get(&d).copied().unwrap_or(0) }))
        .collect();

    Ok(json!({
        "today": today,
        "person": who.person,
        "own": who.own,
        "sprint": { "number": cur.number, "start": cur.start, "end": cur.end, "daysLeft": days_left,
            "tasks": rows.into_iter().map(|r| r.0).collect::<Vec<_>>() },
        "due": due.into_iter().map(|d| d.0).collect::<Vec<_>>(),
        "month": {
            "month": month,
            "hours": num(past.iter().map(|d| d.total).sum()),
            "target": num(target),
            "emptyDays": past.iter().filter(|d| d.kind == "empty").map(|d| d.date.clone()).collect::<Vec<_>>(),
            "bdDays": ts.summary.bd_days,
            "leaveDays": num(ts.summary.leave_days),
        },
        "leaveYear": leave_year.into_iter().map(|(t, (a, p))| json!({ "type": t, "taken": num(a), "planned": num(p) })).collect::<Vec<_>>(),
        "upcoming": upcoming,
        "commits": commits,
    }))
}

// --- routes ------------------------------------------------------------------------------

#[derive(Deserialize)]
struct OverrideBody {
    records: Vec<TsRecord>,
}

#[derive(Deserialize)]
struct NamesBody {
    names: Vec<String>,
}

fn json_body(body: &Body) -> Value {
    match body {
        Body::Json(v) => v.clone(),
        _ => Value::Null,
    }
}

fn parse_override(body: &Body) -> R<Vec<TsRecord>> {
    let b: OverrideBody = serde_json::from_value(json_body(body))
        .map_err(|e| DashError::bad(e.to_string().chars().take(160).collect::<String>()))?;
    if b.records.len() > 20 {
        return Err(DashError::bad("records: at most 20"));
    }
    if b.records
        .iter()
        .any(|r| !(0.0..=24.0).contains(&r.man_hour) || (r.man_hour * 2.0).fract() != 0.0)
    {
        return Err(DashError::bad("manHour: 0–24 in 0.5 h steps"));
    }
    Ok(b.records)
}

/// `/dashboard/…` routes.
pub async fn route(
    core: &Core,
    method: &str,
    path: &str,
    q: &str,
    body: &Body,
) -> Option<Response> {
    let rest = path.strip_prefix("/dashboard/")?;
    let query = crate::route::query(q);
    let res: R<Response> = async {
        let ok = || Response::json(200, json!({ "ok": true }));
        let pick = || Pick::parse(query.get("person"));
        match (method, rest) {
            ("GET", "overview") => Ok(Response::json(200, overview(core, &pick()?).await?)),
            ("GET", "people") => Ok(Response::json(200, people(core).await?)),
            ("GET", "timesheet") => {
                let month = query.get("month").map(String::as_str).unwrap_or("");
                Ok(Response::json(200, timesheet(core, month, &Pick::Unset).await?.json))
            }
            // Every task, for the picker of a manual edit: loaded only when someone edits a day.
            ("GET", "timesheet/tasks") => {
                let b = board(core).await?.ok_or_else(|| DashError(404, no_mapping().into()))?;
                let projects = load_projects(core, &b).await;
                let tasks: Vec<TaskInfo> = task_infos(&b, &projects).into_values().collect();
                let text = serde_json::value::to_raw_value(&tasks).map_err(|_| DashError(500, "internal".into()))?;
                Ok(Response::text(200, text))
            }
            ("PUT", "timesheet/leave-names") => {
                let b: NamesBody = serde_json::from_value(json_body(body))
                    .map_err(|_| DashError::bad("names: list of text"))?;
                if b.names.len() > 10 || b.names.iter().any(|n| n.encode_utf16().count() > 40) {
                    return Err(DashError::bad("names: at most 10, 40 characters each"));
                }
                Ok(Response::json(
                    200,
                    json!({ "names": set_leave_names(core, b.names)? }),
                ))
            }
            ("GET", "timesheet/export") => {
                let month = query.get("month").map(String::as_str).unwrap_or("");
                export(
                    core,
                    month,
                    query.get("format").map(String::as_str) == Some("xlsx"),
                )
                .await
            }
            ("POST", "rescan") => {
                scan(core, true).await?;
                Ok(ok())
            }
            ("GET", "points") => {
                let n = query.get("sprint").map(|s| s.trim()).unwrap_or("0");
                let n = if n.is_empty() {
                    0
                } else {
                    n.parse::<i64>().ok().filter(|n| n.abs() <= 52).unwrap_or(0)
                };
                Ok(Response::json(200, points(core, n, &pick()?).await?))
            }
            ("GET", "config") => Ok(Response::json(
                200,
                serde_json::to_value(config(core)).unwrap_or_default(),
            )),
            ("PUT", "config") => {
                let c = PointsConfig::parse(&json_body(body)).map_err(DashError::bad)?;
                core.db
                    .put_setting(CONFIG_KEY, &serde_json::to_value(&c).unwrap_or_default())?;
                Ok(Response::json(
                    200,
                    serde_json::to_value(c).unwrap_or_default(),
                ))
            }
            _ => match rest.strip_prefix("timesheet/overrides/") {
                Some(date) if method == "PUT" && !date.contains('/') => {
                    let records = parse_override(body)?;
                    set_override(core, date, Some(records))?;
                    Ok(ok())
                }
                Some(date) if method == "DELETE" && !date.contains('/') => {
                    set_override(core, date, None)?;
                    Ok(ok())
                }
                _ => Ok(Response::error(404, "not_found")),
            },
        }
    }
    .await;
    Some(res.unwrap_or_else(|e| {
        let code = match e.0 {
            400 => "bad_request",
            404 => "not_found",
            409 => "conflict",
            _ => "internal",
        };
        Response::json(e.0, json!({ "error": code, "message": e.1 }))
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn documents_are_no_code() {
        for p in ["README.md", "docs/demo.html", "a/Docs/x.ts", "notes.txt", "LICENSE", "plan.PDF"] {
            assert!(super::is_doc(p), "{p}");
        }
        for p in ["src/main.rs", "app.ts", "package.json", "Makefile", "requirements.txt", "CMakeLists.txt", "assets/logo.png", "docsite/a.ts"] {
            assert!(!super::is_doc(p), "{p}");
        }
    }
    #[test]
    fn transcripts_are_read_only_from_where_the_last_scan_stopped() {
        use std::io::Write;
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(include_str!("../../migrations/0009_board_gen.sql").split("-- Claude").nth(1).map(|s| format!("-- Claude{s}")).unwrap().as_str()).unwrap();
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("s.jsonl");
        let line = |day: &str, text: &str| {
            format!("{}\n", serde_json::json!({ "type": "user", "timestamp": format!("{day}T05:00:00Z"), "message": { "content": text } }))
        };
        std::fs::write(&file, line("2026-12-14", "fix it")).unwrap();
        let days = |v: PromptDays| v.into_iter().filter(|d| d.1.typed).map(|d| d.0).collect::<Vec<String>>();
        assert_eq!(days(read_prompt_days(|| &db, &file).unwrap()), ["2026-12-14"]);
        let read_to = || db.query_row("SELECT read_to FROM claude_prompt_days", [], |r| r.get::<_, i64>(0)).unwrap();
        let first = read_to();
        // Appended lines are read; a half-written last line waits for the next scan.
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        f.write_all(line("2026-12-16", "next").as_bytes()).unwrap();
        f.write_all(br#"{"type":"user","timestamp":"2026-12-17T05:00"#).unwrap();
        assert_eq!(days(read_prompt_days(|| &db, &file).unwrap()), ["2026-12-14", "2026-12-16"]);
        assert!(read_to() > first && (read_to() as u64) < std::fs::metadata(&file).unwrap().len());
        f.write_all(b"\"}\n").unwrap(); // not a person's prompt: no new day, but now fully read
        read_prompt_days(|| &db, &file).unwrap();
        assert_eq!(read_to() as u64, std::fs::metadata(&file).unwrap().len());
        // A file that got shorter was replaced: read again from the start.
        std::fs::write(&file, line("2026-12-01", "new")).unwrap();
        assert_eq!(days(read_prompt_days(|| &db, &file).unwrap()), ["2026-12-01"]);
    }

    use super::*;

    fn ids() -> HashMap<String, String> {
        [("DEV-1", "a"), ("DEV-2", "b"), ("DEV-3", "c")].map(|(k, v)| (k.to_string(), v.to_string())).into()
    }

    #[test]
    fn a_commit_belongs_to_one_task() {
        let on = |l: &[(usize, &str)]| l.iter().map(|x| (x.0, x.1.to_string())).collect::<Vec<_>>();
        let task = |subject: &str, l: &[(usize, &str)]| commit_task(&ids(), subject, on(l));
        // The task it names, whichever branch is the smaller one; the first when it names two.
        assert_eq!(task("task DEV-1 - x", &[(9, "a"), (3, "b")]).as_deref(), Some("a"));
        assert_eq!(task("dev-2: x, as in DEV-1", &[(3, "a"), (9, "b")]).as_deref(), Some("b"));
        // Names nothing, an unknown task, or one whose branch does not hold it: the smallest branch.
        for s in ["fix", "", "DEV-99 UTF-8", "DEV-3 x"] {
            assert_eq!(task(s, &[(9, "a"), (3, "b")]).as_deref(), Some("b"), "{s}");
        }
        assert_eq!(task("fix", &[]), None);
    }

    #[test]
    fn a_session_counts_for_the_tasks_of_each_day() {
        let work = |typed: bool, named: &[(&[&str], u32)], branches: &[&str]| files::PromptDay {
            typed,
            named: named.iter().map(|(k, n)| (k.iter().map(|x| x.to_string()).collect(), *n)).collect(),
            branches: branches.iter().map(|b| b.to_string()).collect(),
        };
        let day = |typed: bool, named: &[&[&str]], branches: &[&str]| work(typed, &named.iter().map(|k| (*k, 0)).collect::<Vec<_>>(), branches);
        let run = |list: Vec<files::PromptDay>| -> Vec<(String, Option<Vec<String>>)> {
            let days: PromptDays = list.into_iter().enumerate().map(|(i, d)| (format!("2026-12-0{}", i + 1), d)).collect();
            session_tasks(&days, &ids(), |b| first_task(&ids(), &files::task_keys(b)))
        };
        let got = |v: Vec<(String, Option<Vec<String>>)>| v.into_iter().map(|x| x.1.map(|p| p.join(","))).collect::<Vec<_>>();
        let some = |s: &str| Some(s.to_string());
        // Two tasks in a day, "go on" the next day, then another one; the branch is a stale one.
        let v = run(vec![
            day(true, &[&["DEV-1"], &["UTF-8", "DEV-2", "DEV-1"]], &["feature/DEV-3-x"]),
            day(true, &[], &["feature/DEV-3-x"]),
            day(true, &[&["DEV-1"]], &[]),
        ]);
        assert_eq!(got(v), [some("a,b"), some("b"), some("a")]);
        // A status changed on the side is no work on that task; a code that is no task changes nothing.
        let v = run(vec![work(true, &[(&["DEV-1"], 30), (&["UTF-8"], 30), (&["DEV-2"], 5), (&["DEV-3"], 6)], &[])]);
        assert_eq!(got(v), [some("a,c")]);
        // "Go on" with work belongs to the task before, "go on" without any does not.
        let v = run(vec![day(true, &[&["DEV-1"]], &[]), work(true, &[(&[], 40), (&["DEV-2"], 9)], &[]), work(true, &[(&["DEV-3"], 9)], &[])]);
        assert_eq!(got(v), [some("a"), some("a,b"), some("c")]);
        let v = run(vec![day(true, &[&["DEV-1"]], &[]), day(true, &[&["DEV-2"], &["DEV-1"]], &[]), work(true, &[(&[], 3)], &["DEV-3"])]);
        assert_eq!(got(v), [some("a"), some("a,b"), some("a")]);
        // Nothing named: the branches of that day. A branch without a task: no task.
        assert_eq!(got(run(vec![day(true, &[&["UTF-8"]], &["DEV-3", "main"]), day(true, &[], &["main"])])), [some("c"), some("")]);
        // Nobody typed: no work, but no branch at all is "unknown", not "none".
        let v = run(vec![day(false, &[], &["DEV-1"]), day(true, &[], &[])]);
        assert_eq!(v, [("2026-12-02".to_string(), None)]);
    }

    /// What an older DevHub kept has no tasks in it: read again from the start.
    #[test]
    fn old_prompt_days_are_read_again() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE claude_prompt_days (file TEXT PRIMARY KEY, read_to INTEGER, days TEXT)").unwrap();
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("s.jsonl");
        std::fs::write(&file, "{\"type\":\"user\",\"timestamp\":\"2026-12-14T05:00:00Z\",\"message\":{\"content\":\"do DEV-1\"}}\n").unwrap();
        let len = std::fs::metadata(&file).unwrap().len() as i64;
        db.execute("INSERT INTO claude_prompt_days VALUES (?1, ?2, '[\"2026-12-14\"]')", (file.to_string_lossy(), len)).unwrap();
        for _ in 0..2 {
            assert_eq!(read_prompt_days(|| &db, &file).unwrap()["2026-12-14"].named, [(vec!["DEV-1".to_string()], 0)]);
        }
    }

    /// Logging known rows again must not touch the disk (it did, once per commit per scan).
    #[test]
    fn logging_known_activity_writes_nothing() {
        let file = std::env::temp_dir().join(format!("devhub-activity-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let db = crate::db::Db::open(&file).unwrap();
        let shas: Vec<String> = (0..500).map(|i| format!("{i:040}")).collect();
        let rows = || shas.iter().map(|s| ("2026-12-23", "page-1", s.as_str()));
        let c = db.conn();
        log_all(&c, "commit", rows()).unwrap();
        let wal = file.with_extension("db-wal");
        let state = || (std::fs::metadata(&wal).unwrap().len(), std::fs::metadata(&wal).unwrap().modified().unwrap());
        let before = state();
        log_all(&c, "commit", rows()).unwrap();
        assert_eq!(state(), before);
        let n: i64 = c.query_row("SELECT count(*) FROM activity", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 500);
        drop(c);
        drop(db);
        for ext in ["db", "db-wal", "db-shm"] {
            let _ = std::fs::remove_file(file.with_extension(ext));
        }
    }

    #[test]
    fn sprints_from_notion() {
        let sp = |title: &str, start: &str| Task {
            id: title.into(),
            url: String::new(),
            title: title.into(),
            last_edited: String::new(),
            props: [(
                "dates".to_string(),
                PropValue::Date {
                    date: Some(crate::notion::types::DateRange { start: start.into(), end: None }),
                },
            )]
            .into_iter()
            .collect(),
        };
        let list = [sp("Sprint 102", "2026-11-23"), sp("Sprint 103", "2026-12-07"), sp("Sprint 104", "2026-12-21"), sp("103", "x")];
        let cfg = notion_sprints(list.iter(), PointsConfig::default(), "2026-12-18");
        assert_eq!((cfg.sprint_anchor.as_str(), cfg.sprint_anchor_number, cfg.sprint_days), ("2026-12-07", 103, 14));
        let s = sprint_of("2026-12-18", &cfg);
        assert_eq!((s.number, s.start.as_str()), (103, "2026-12-07"));
        assert_eq!(sprint_of("2026-12-05", &cfg).number, 102);
        // Only one sprint known: its gap to the next one.
        let cfg = notion_sprints(list[1..3].iter(), PointsConfig::default(), "2026-12-10");
        assert_eq!((cfg.sprint_anchor_number, cfg.sprint_days), (103, 14));
        // No dated sprint pages: the configured anchor stays.
        let cfg = notion_sprints([].iter(), PointsConfig::default(), "2026-12-10");
        assert_eq!(cfg, PointsConfig::default());
    }

    #[test]
    fn summary_for_the_lead() {
        let tasks = [json!({ "taskId": "DEV-1", "title": "A", "points": 1.5 }), json!({ "taskId": "", "title": "B", "points": 2 })];
        let bd = [
            json!({ "date": "2026-12-08", "tasks": [{ "taskId": "DEV-1", "title": "A" }] }),
            json!({ "date": "2026-12-15", "tasks": [] }),
        ];
        assert_eq!(
            points_summary(103, None, 3.5, &tasks, &bd),
            "Sprint 103 (total 3.5 points)\n\nDEV-1  1.5  points\nB  2  points\n\nBreak Down days (no points):\n08/12: DEV-1\n15/12: no tasks"
        );
        // Someone else's says whose it is; no Break Down day, no such part.
        assert_eq!(points_summary(103, Some("Sam"), 0.0, &[], &[]), "Sprint 103 · Sam (total 0 points)\n");
    }

    #[test]
    fn months() {
        assert_eq!(
            month_range("2026-02").unwrap(),
            ("2026-02-01".into(), "2026-02-28".into())
        );
        assert_eq!(month_range("2026-12").unwrap().1, "2026-12-31");
        for bad in ["2026-13", "2026-00", "26-12", "2026-1", "2026/12", ""] {
            assert!(month_range(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn override_validation() {
        let rec = json!({ "date": "2026-12-01", "pageId": null, "taskId": "M", "projectName": "P", "projectCode": "C", "manHour": 8 });
        assert!(parse_override(&Body::Json(json!({ "records": [rec] }))).is_ok());
        let mut bad = rec.clone();
        bad["manHour"] = json!(3.3);
        assert!(parse_override(&Body::Json(json!({ "records": [bad] }))).is_err());
        bad["manHour"] = json!(25);
        assert!(parse_override(&Body::Json(json!({ "records": [bad] }))).is_err());
        assert!(parse_override(&Body::Json(json!({ "records": vec![rec; 21] }))).is_err());
        assert!(parse_override(&Body::None).is_err());
    }
}
