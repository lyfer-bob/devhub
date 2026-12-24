//! Optional `.env` in the app data folder: plain, non-secret settings only (Notion/Google ids,
//! point rules, leave names, …). Secrets never come from here: they stay in the OS keychain
//! (security rule 1). A key or value that looks like a secret is refused and reported, never
//! used, never logged and never echoed back to the UI.
//!
//! Format: `KEY=value` lines, `#` comments, optional `export ` and quotes. No `${VAR}`
//! expansion, no command substitution, no multi-line values. Values from the file are applied
//! every time the app starts (they win over what was set in the app).

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{json, Map};

use crate::db::Db;

/// Larger than any honest config file; anything bigger is refused unread.
const MAX_BYTES: u64 = 64 * 1024;
const MAX_LINES: usize = 500;
const MAX_VALUE: usize = 1000;
/// {"YYYY-MM-DD": name} from `DEVHUB_HOLIDAYS`.
pub const HOLIDAYS_KEY: &str = "timesheet.holidays";
/// Status names from `DEVHUB_LOCKED_STATUSES`.
pub const LOCKED_KEY: &str = "tasks.lockedStatuses";

/// Every key DevHub reads, with what it is for (English, Thai). Anything else is reported as unknown.
pub const KEYS: &[(&str, &str, &str)] = &[
    (
        "DEVHUB_GOOGLE_CLIENT_ID",
        "Google OAuth client ID (…apps.googleusercontent.com)",
        "Google OAuth client ID (…apps.googleusercontent.com)",
    ),
    ("DEVHUB_DAY_POINTS", "Points per full working day (default 2)", "point ต่อวันทำงานเต็มวัน (ค่าเริ่มต้น 2)"),
    (
        "DEVHUB_POINT_STATUSES",
        "Statuses that count points in the current sprint, comma-separated",
        "status ที่นับ point ใน sprint ปัจจุบัน คั่นด้วย ,",
    ),
    ("DEVHUB_DEFAULT_DIFFICULTY", "Default difficulty 1–5", "ความยากเริ่มต้น 1–5"),
    ("DEVHUB_SPRINT_DAYS", "Days per sprint", "จำนวนวันต่อ sprint"),
    ("DEVHUB_SPRINT_ANCHOR", "First day of any one sprint, YYYY-MM-DD", "วันแรกของ sprint ใด sprint หนึ่ง YYYY-MM-DD"),
    ("DEVHUB_SPRINT_ANCHOR_NUMBER", "That sprint's number", "เลข sprint ของวันนั้น"),
    ("DEVHUB_LEAVE_NAMES", "Names in Calendar leave event titles, comma-separated", "ชื่อในหัวข้อนัดลาใน Calendar คั่นด้วย ,"),
    (
        "DEVHUB_BD_KEYWORDS",
        "Words that must appear with BD in a Break Down day's event title, comma-separated",
        "คำที่ต้องมีคู่กับ BD ในหัวข้อนัดวัน Break Down คั่นด้วย ,",
    ),
    (
        "DEVHUB_HOLIDAYS",
        "Company holidays Notion does not have yet: YYYY-MM-DD and a name, comma-separated",
        "วันหยุดบริษัทที่ยังไม่มีใน Notion: YYYY-MM-DD ตามด้วยชื่อ คั่นด้วย ,",
    ),
    (
        "DEVHUB_LOCKED_STATUSES",
        "Statuses only the lead may set or change, comma-separated: DevHub and Claude leave those tasks alone",
        "สถานะที่หัวหน้าปรับได้คนเดียว คั่นด้วย , (DevHub และ Claude จะไม่แตะ task เหล่านั้น)",
    ),
];

/// What the last load did. Holds key names only, never values.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub path: String,
    pub found: bool,
    pub applied: Vec<String>,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Problem {
    /// The key, or `line N` when the line has no usable key.
    pub key: String,
    pub reason: String,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(".env")
}

/// Reads `<data_dir>/.env` (if any) and applies it to the settings in `db`.
pub fn load(db: &Db, data_dir: &Path) -> Report {
    // Set only here, so a line taken out of the file is a holiday no more.
    let _ = db.put_setting(HOLIDAYS_KEY, &json!({}));
    let p = path(data_dir);
    let mut r = Report { path: p.display().to_string(), ..Default::default() };
    let Ok(meta) = std::fs::symlink_metadata(&p) else { return r };
    r.found = true;
    if !meta.file_type().is_file() {
        r.problems.push(problem(crate::i18n::t("file", "ไฟล์"), crate::i18n::t("Must be a regular file (not a link or folder)", "ต้องเป็นไฟล์ธรรมดา (ไม่ใช่ link หรือโฟลเดอร์)")));
        return r;
    }
    if meta.len() > MAX_BYTES {
        r.problems.push(problem(crate::i18n::t("file", "ไฟล์"), crate::i18n::t("Larger than 64 KB", "ใหญ่เกิน 64 KB")));
        return r;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Anyone else able to write it could change what the app does.
        if meta.permissions().mode() & 0o022 != 0 {
            r.problems.push(problem(crate::i18n::t("file", "ไฟล์"), crate::i18n::t("Other users can write to this file; run chmod 600 first", "คนอื่นแก้ไฟล์นี้ได้ ใช้ chmod 600 ก่อน")));
            return r;
        }
    }
    match std::fs::read_to_string(&p) {
        Ok(text) => {
            apply(db, &text, &mut r);
            // Only a file that was read can take the lock off: one that cannot be read keeps it.
            if !r.applied.iter().chain(r.problems.iter().map(|p| &p.key)).any(|k| k == "DEVHUB_LOCKED_STATUSES") {
                let _ = db.put_setting(LOCKED_KEY, &json!([]));
            }
        }
        Err(_) => r.problems.push(problem(crate::i18n::t("file", "ไฟล์"), crate::i18n::t("Cannot be read (must be UTF-8)", "อ่านไม่ได้ (ต้องเป็น UTF-8)"))),
    }
    r
}

fn problem(key: &str, reason: &str) -> Problem {
    Problem { key: key.into(), reason: reason.into() }
}

/// Parses `.env` text into (line number, key, value). Bad lines become problems.
pub fn parse(text: &str, problems: &mut Vec<Problem>) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate().take(MAX_LINES) {
        let n = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
        let Some((k, v)) = line.split_once('=') else {
            problems.push(problem(&format!("line {n}"), crate::i18n::t("Must be KEY=value", "ต้องเป็น KEY=value")));
            continue;
        };
        let k = k.trim();
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
            problems.push(problem(&format!("line {n}"), crate::i18n::t("Key names may only use A-Z 0-9 _", "ชื่อ key ใช้ได้แค่ A-Z 0-9 _")));
            continue;
        }
        out.push((n, k.to_string(), unquote(v.trim())));
    }
    if text.lines().nth(MAX_LINES).is_some() {
        problems.push(problem(crate::i18n::t("file", "ไฟล์"), crate::i18n::t("More than 500 lines; only the first 500 were read", "เกิน 500 บรรทัด อ่านแค่ 500 บรรทัดแรก")));
    }
    out
}

fn unquote(v: &str) -> String {
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            return v[1..v.len() - 1].to_string();
        }
    }
    // Unquoted: a ` #` starts a comment.
    v.split(" #").next().unwrap_or("").trim().to_string()
}

/// True for a key name that says it holds a secret.
pub fn secret_key(k: &str) -> bool {
    const WORDS: &[&str] =
        &["TOKEN", "SECRET", "PASSWORD", "PASSWD", "PASS", "API_KEY", "APIKEY", "PRIVATE", "CREDENTIAL", "AUTH", "COOKIE", "SESSION", "JWT", "PAT"];
    k.split('_').any(|part| WORDS.contains(&part)) || ["API_KEY", "APIKEY", "PRIVATE_KEY"].iter().any(|w| k.contains(w))
}

/// True for a value shaped like a known token (Notion, Claude, GitHub, Telegram, Google, JWT, PEM).
pub fn secret_value(v: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"ntn_[A-Za-z0-9]{20,}|secret_[A-Za-z0-9]{20,}|sk-ant-[A-Za-z0-9_-]{8,}|",
            r"gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|",
            r"\b[0-9]{6,12}:AA[A-Za-z0-9_-]{20,}|GOCSPX-[A-Za-z0-9_-]{8,}|ya29\.[A-Za-z0-9_-]{10,}|",
            r"\b1//[A-Za-z0-9_-]{20,}|eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}|-----BEGIN [A-Z ]*PRIVATE KEY",
        ))
        .unwrap()
    });
    RE.is_match(v)
}

fn list(v: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    out
}

fn apply(db: &Db, text: &str, r: &mut Report) {
    let entries = parse(text, &mut r.problems);
    let mut points = Map::new();
    let mut points_keys = Vec::new();
    for (_, k, v) in entries {
        if secret_key(&k) || secret_value(&v) {
            r.problems.push(Problem {
                key: k,
                reason: crate::i18n::t(
                    "is a secret: not used from .env. Enter it on the Connections page (kept in the keychain), then delete this line",
                    "เป็น secret: ไม่ใช้จาก .env ใส่ในหน้า Connections (เก็บใน keychain) แล้วลบบรรทัดนี้ออก",
                )
                .into(),
            });
            continue;
        }
        if !KEYS.iter().any(|(name, _, _)| *name == k) {
            r.problems.push(Problem { key: k, reason: crate::i18n::t("Unknown key", "ไม่รู้จัก key นี้").into() });
            continue;
        }
        if v.chars().count() > MAX_VALUE {
            r.problems.push(Problem { key: k, reason: crate::i18n::t("Value is longer than 1000 characters", "ค่ายาวเกิน 1000 ตัวอักษร").into() });
            continue;
        }
        if v.is_empty() {
            continue;
        }
        let num = |v: &str| v.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| json!(n));
        let int = |v: &str| v.parse::<i64>().ok().map(|n| json!(n));
        let bad = |r: &mut Report, k: String, why: &str| r.problems.push(Problem { key: k, reason: why.into() });
        match k.as_str() {
            "DEVHUB_GOOGLE_CLIENT_ID" => {
                let ok = v
                    .strip_suffix(".apps.googleusercontent.com")
                    .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)));
                if ok && db.put_setting("google.clientId", &json!(v)).is_ok() {
                    r.applied.push(k);
                } else {
                    bad(r, k, crate::i18n::t("Must end with .apps.googleusercontent.com", "ต้องลงท้ายด้วย .apps.googleusercontent.com"));
                }
            }
            "DEVHUB_LEAVE_NAMES" | "DEVHUB_BD_KEYWORDS" => {
                let mut l = list(&v);
                l.truncate(10);
                let key = if k == "DEVHUB_LEAVE_NAMES" { "timesheet.leaveNames" } else { "timesheet.bdKeywords" };
                if db.put_setting(key, &json!(l)).is_ok() {
                    r.applied.push(k);
                }
            }
            "DEVHUB_LOCKED_STATUSES" => {
                if db.put_setting(LOCKED_KEY, &json!(list(&v))).is_ok() {
                    r.applied.push(k);
                }
            }
            "DEVHUB_HOLIDAYS" => {
                let days: Option<Map<_, _>> = list(&v)
                    .iter()
                    .map(|s| {
                        let (day, name) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
                        let day = crate::dates::parse_day(day)?.to_string();
                        let name = if name.trim().is_empty() { "Holiday" } else { name.trim() };
                        Some((day, json!(name)))
                    })
                    .collect();
                match days {
                    Some(d) if db.put_setting(HOLIDAYS_KEY, &json!(d)).is_ok() => r.applied.push(k),
                    _ => bad(r, k, crate::i18n::t("Each day must be YYYY-MM-DD and a name", "แต่ละวันต้องเป็น YYYY-MM-DD ตามด้วยชื่อ")),
                }
            }
            _ => {
                let (field, value) = match k.as_str() {
                    "DEVHUB_DAY_POINTS" => ("dayPoints", num(&v)),
                    "DEVHUB_POINT_STATUSES" => ("pointStatuses", Some(json!(list(&v)))),
                    "DEVHUB_DEFAULT_DIFFICULTY" => ("defaultDifficulty", int(&v)),
                    "DEVHUB_SPRINT_DAYS" => ("sprintDays", int(&v)),
                    "DEVHUB_SPRINT_ANCHOR" => ("sprintAnchor", Some(json!(v))),
                    "DEVHUB_SPRINT_ANCHOR_NUMBER" => ("sprintAnchorNumber", int(&v)),
                    _ => unreachable!("every KEYS entry is handled"),
                };
                let Some(value) = value else {
                    bad(r, k, crate::i18n::t("Wrong value type", "ชนิดค่าไม่ถูกต้อง"));
                    continue;
                };
                // Each value is checked on its own, so one bad line can't block the others.
                let mut probe = serde_json::to_value(crate::dashboard::points_config(db)).unwrap_or_default();
                probe[field] = value.clone();
                if crate::dashboard::rules::PointsConfig::parse(&probe).is_ok() {
                    points.insert(field.into(), value);
                    points_keys.push(k);
                } else {
                    bad(r, k, crate::i18n::t("Value is outside what the app accepts", "ค่าไม่ผ่านเงื่อนไขของแอป"));
                }
            }
        }
    }
    if !points.is_empty() {
        let mut v = serde_json::to_value(crate::dashboard::points_config(db)).unwrap_or_default();
        for (f, x) in points {
            v[f] = x;
        }
        match crate::dashboard::rules::PointsConfig::parse(&v) {
            Ok(c) if db.put_setting("dashboard.config", &serde_json::to_value(&c).unwrap_or_default()).is_ok() => {
                r.applied.extend(points_keys)
            }
            _ => r.problems.extend(points_keys.into_iter().map(|k| Problem { key: k, reason: crate::i18n::t("Value is outside what the app accepts", "ค่าไม่ผ่านเงื่อนไขของแอป").into() })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str) -> (Db, Report) {
        let db = Db::memory().unwrap();
        let mut r = Report::default();
        apply(&db, text, &mut r);
        (db, r)
    }

    #[test]
    fn plain_settings_are_applied_through_the_apps_own_checks() {
        let (db, r) = run(concat!(
            "# my config\n",
            "export DEVHUB_DAY_POINTS=2\n",
            "DEVHUB_POINT_STATUSES=\"In progress, In review\"\n",
            "DEVHUB_SPRINT_DAYS=10 # comment\n",
            "DEVHUB_LEAVE_NAMES=Alex,Alex ,Sam\n",
            "DEVHUB_BD_KEYWORDS='northwind'\n",
            "DEVHUB_GOOGLE_CLIENT_ID=123-abc.apps.googleusercontent.com\n",
        ));
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        assert_eq!(r.applied.len(), 6);
        let p = crate::dashboard::points_config(&db);
        assert_eq!(p.day_points, 2.0);
        assert_eq!(p.point_statuses, vec!["In progress", "In review"]);
        assert_eq!(p.sprint_days, 10);
        assert_eq!(db.setting("timesheet.leaveNames").unwrap(), Some(json!(["Alex", "Sam"])));
        assert_eq!(db.setting("timesheet.bdKeywords").unwrap(), Some(json!(["northwind"])));
        assert_eq!(db.setting_str("google.clientId").as_deref(), Some("123-abc.apps.googleusercontent.com"));
    }

    #[test]
    fn secrets_are_refused_and_never_stored_or_reported() {
        let tokens = [
            "NOTION_TOKEN=ntn_abcdefghijklmnopqrstuvwxyz0123",
            "ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnop",
            "DEVHUB_CLAUDE_TOKEN=whatever",
            "GITHUB_PAT=ghp_0123456789abcdefghijABCDEFGHIJ",
            "TELEGRAM_BOT_TOKEN=123456789:AAFakeTokenForDevHubTestsOnly0000000",
            "GOOGLE_CLIENT_SECRET=GOCSPX-abcdefghijk",
            "DB_PASSWORD=hunter2",
            "DEVHUB_LEAVE_NAMES=ntn_abcdefghijklmnopqrstuvwxyz0123",
            "DEVHUB_SPRINT_ANCHOR=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0In0.sig",
        ];
        let (db, r) = run(&tokens.join("\n"));
        assert!(r.applied.is_empty());
        assert_eq!(r.problems.len(), tokens.len());
        assert!(r.problems.iter().all(|p| p.reason.starts_with("is a secret")));
        let shown = serde_json::to_string(&r).unwrap();
        for t in tokens {
            let value = t.split_once('=').unwrap().1;
            assert!(!shown.contains(value), "value leaked into the report: {value}");
        }
        assert_eq!(db.setting("timesheet.leaveNames").unwrap(), None);
    }

    #[test]
    fn bad_lines_and_values_are_reported_without_blocking_the_rest() {
        let (db, r) = run(concat!(
            "garbage line\n",
            "lower=1\n",
            "DEVHUB_NOPE=1\n",
            "DEVHUB_DAY_POINTS=abc\n",
            "DEVHUB_DEFAULT_DIFFICULTY=9\n",
            "DEVHUB_SPRINT_ANCHOR=yesterday\n",
            "DEVHUB_SPRINT_DAYS=10\n",
            "DEVHUB_LEAVE_NAMES=$(rm -rf ~)\n",
        ));
        let keys: Vec<&str> = r.problems.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(
            keys,
            ["line 1", "line 2", "DEVHUB_NOPE", "DEVHUB_DAY_POINTS", "DEVHUB_DEFAULT_DIFFICULTY", "DEVHUB_SPRINT_ANCHOR"]
        );
        assert_eq!(r.applied, ["DEVHUB_LEAVE_NAMES", "DEVHUB_SPRINT_DAYS"]);
        // Taken literally: nothing is expanded or run.
        assert_eq!(db.setting("timesheet.leaveNames").unwrap(), Some(json!(["$(rm -rf ~)"])));
        assert_eq!(crate::dashboard::points_config(&db).day_points, 2.0);
    }

    #[test]
    fn holidays_are_dates_with_names() {
        let (db, r) = run("DEVHUB_HOLIDAYS=2027-01-01 New Year, 2027-04-13 วันสงกรานต์,2027-12-31\n");
        assert_eq!(r.applied, ["DEVHUB_HOLIDAYS"]);
        let want = json!({ "2027-01-01": "New Year", "2027-04-13": "วันสงกรานต์", "2027-12-31": "Holiday" });
        assert_eq!(db.setting(HOLIDAYS_KEY).unwrap(), Some(want));
        // One wrong day refuses the line: a holiday must not go missing quietly.
        for bad in ["1 Jan 2027", "2027-02-30 No such day", "2027-01-01 A, soon"] {
            let (db, r) = run(&format!("DEVHUB_HOLIDAYS={bad}\n"));
            assert_eq!((r.problems.len(), db.setting(HOLIDAYS_KEY).unwrap()), (1, None), "{bad}");
        }
        // Taken out of the file: gone.
        let dir = std::env::temp_dir().join(format!("devhub-env-{}", uuid::Uuid::new_v4()));
        assert!(!load(&db, &dir).found);
        assert_eq!(db.setting(HOLIDAYS_KEY).unwrap(), Some(json!({})));
    }

    #[test]
    fn file_checks() {
        let dir = std::env::temp_dir().join(format!("devhub-env-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::memory().unwrap();
        assert!(!load(&db, &dir).found);
        std::fs::write(path(&dir), "DEVHUB_DAY_POINTS=3\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path(&dir), std::fs::Permissions::from_mode(0o666)).unwrap();
            let r = load(&db, &dir);
            assert!(r.applied.is_empty() && r.problems[0].reason.contains("chmod 600"));
            std::fs::set_permissions(path(&dir), std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(load(&db, &dir).applied, ["DEVHUB_DAY_POINTS"]);
        std::fs::write(path(&dir), "#".repeat(70 * 1024)).unwrap();
        assert!(load(&db, &dir).problems[0].reason.contains("64 KB"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn locked_statuses_stay_until_a_readable_file_drops_them() {
        let db = Db::memory().unwrap();
        let dir = std::env::temp_dir().join(format!("devhub-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let locked = || db.setting(LOCKED_KEY).unwrap().unwrap_or_default();
        std::fs::write(path(&dir), "DEVHUB_LOCKED_STATUSES=Ready to Deploy, Released\n").unwrap();
        load(&db, &dir);
        assert_eq!(locked(), json!(["Ready to Deploy", "Released"]));
        std::fs::write(path(&dir), "#".repeat(70 * 1024)).unwrap();
        load(&db, &dir);
        assert_eq!(locked(), json!(["Ready to Deploy", "Released"]));
        std::fs::write(path(&dir), "DEVHUB_DAY_POINTS=2\n").unwrap();
        load(&db, &dir);
        assert_eq!(locked(), json!([]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_documented_key_is_in_the_example_file() {
        let example = include_str!("../../../.env.example");
        for (k, _, _) in KEYS {
            assert!(example.contains(&format!("{k}=")), "{k} missing from .env.example");
        }
        let mut p = Vec::new();
        for (_, k, v) in parse(example, &mut p) {
            assert!(!secret_key(&k) && !secret_value(&v), "{k} in .env.example looks like a secret");
        }
        assert!(p.is_empty());
    }
}
