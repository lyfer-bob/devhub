//! Pure text helpers for the bot: command parsing, secret redaction (security rule 6), message
//! splitting at Telegram's limit, masked ids. Same behaviour as packages/shared/src/telegram.ts.

use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::i18n::t;

/// Telegram's limit for one text message (UTF-16 units, like JS `length`).
pub const TG_MAX_TEXT: usize = 4096;

/// The bot's commands: (command, arguments, description), in the current language.
pub fn commands() -> [(&'static str, &'static str, &'static str); 12] {
    [
        ("/today", "", t("today's meetings + tasks in progress", "ประชุมวันนี้ + task ที่กำลังทำ")),
        ("/tasks", "", t("tasks in progress", "task ที่กำลังทำ")),
        ("/task", t("<ID> <status>", "<ID> <สถานะ>"), t("change a task's status in Notion", "เปลี่ยนสถานะ task ใน Notion")),
        ("/hours", "", t("this month's man-hours + sprint points", "man-hour เดือนนี้ + point ของ sprint")),
        ("/git", "", t("current branch, latest commit, ahead/behind", "branch ปัจจุบัน, commit ล่าสุด, ahead/behind")),
        ("/sessions", "", t("choose the Claude session to talk to", "เลือก Claude session ที่จะคุย")),
        ("/new", "", t("start a new Claude session", "เริ่ม Claude session ใหม่")),
        ("/leave", "", t("leave the chosen session", "ออกจาก session ที่เลือกไว้")),
        (
            "/claude",
            t("<project> <prompt>", "<project> <คำสั่ง>"),
            t("new session and first message in one line", "เริ่ม session ใหม่พร้อมคำสั่งในบรรทัดเดียว"),
        ),
        ("/mode", "", t("how freely Claude works from the phone (auto at first)", "ให้ Claude ทำงานเองแค่ไหนเมื่อสั่งจากมือถือ (เริ่มต้น auto)")),
        ("/stop", "", t("stop Claude", "หยุด Claude")),
        ("/help", "", t("all commands", "คำสั่งทั้งหมด")),
    ]
}

/// The commands that need nothing typed after them, Claude's first: one tap in the chat's menu.
pub fn menu() -> Vec<(&'static str, &'static str)> {
    let mut all: Vec<_> = commands().into_iter().filter(|(_, args, _)| args.is_empty()).map(|(c, _, d)| (c, d)).collect();
    all.sort_by_key(|(c, _)| !matches!(*c, "/sessions" | "/new" | "/leave" | "/mode" | "/stop"));
    all
}

#[derive(Debug, PartialEq)]
pub struct Command {
    pub cmd: String,
    pub args: Vec<String>,
    /// Everything after the command, as typed (trimmed).
    pub rest: String,
}

static COMMAND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)^\s*(/[a-z_]+)(?:@[A-Za-z0-9_]+)?(?:\s+(.*))?$").unwrap());

/// "/claude@my_bot api-server add tests" → `/claude`, args, rest.
pub fn parse_command(text: &str) -> Option<Command> {
    let m = COMMAND.captures(text)?;
    let rest = m.get(2).map(|r| r.as_str().trim().to_string()).unwrap_or_default();
    let args = if rest.is_empty() { vec![] } else { rest.split_whitespace().map(str::to_string).collect() };
    let cmd = m[1].to_lowercase();
    let cmd = ALIASES.iter().find(|(a, _)| *a == cmd).map_or(cmd, |(_, c)| c.to_string());
    Some(Command { cmd, args, rest })
}

/// What people type for a command.
const ALIASES: [(&str, &str); 14] = [
    ("/session", "/sessions"),
    ("/project", "/sessions"),
    ("/projects", "/sessions"),
    ("/cancel", "/leave"),
    ("/exit", "/leave"),
    ("/quit", "/leave"),
    ("/repo", "/git"),
    ("/repos", "/git"),
    ("/hour", "/hours"),
    ("/timesheet", "/hours"),
    ("/modes", "/mode"),
    ("/menu", "/help"),
    ("/commands", "/help"),
    ("/start", "/help"),
];

/// The command a mistyped one was meant to be: one letter off, two in a longer one.
pub fn closest(cmd: &str) -> Option<&'static str> {
    let far = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, y) in b.iter().enumerate() {
                let cost = diagonal + usize::from(x != *y);
                diagonal = row[j + 1];
                row[j + 1] = cost.min(diagonal + 1).min(row[j] + 1);
            }
        }
        row[b.len()]
    };
    // A very long word is no typing mistake.
    let near = commands().into_iter().map(|(c, _, _)| (far(&cmd.chars().take(20).collect::<String>(), c), c)).min_by_key(|(n, _)| *n)?;
    (near.0 <= if cmd.len() > 5 { 2 } else { 1 }).then_some(near.1)
}

static PRIVATE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----").unwrap());
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(sk-ant-[A-Za-z0-9_-]{8,}|sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}",
        r"|xox[abprs]-[A-Za-z0-9-]{10,}|secret_[A-Za-z0-9]{20,}|ntn_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}",
        r"|AIza[0-9A-Za-z_-]{30,}|ya29\.[0-9A-Za-z_-]{20,}|\d{6,12}:AA[A-Za-z0-9_-]{30,}",
        r"|eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,})"
    ))
    .unwrap()
});
static AUTH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{12,}").unwrap());
static ASSIGN: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(
        r#"(?i)\b([A-Z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD|API_?KEY|PRIVATE_?KEY|ACCESS_?KEY|CLIENT_?SECRET)[A-Z0-9_]*)(["'`*\\]{0,4}\s*[=:]\s*["'`*\\]{0,4}\s*)[^\s"'`]{4,}"#,
    )
    .unwrap()
});

/// Secrets never leave the machine through the chat: known token shapes, `KEY=value` for
/// secret-looking keys and private key blocks are masked.
pub fn redact_secrets(text: &str) -> String {
    let hidden = t("[hidden]", "[ซ่อน]");
    let s = PRIVATE_KEY.replace_all(text, t("[private key hidden]", "[private key ถูกซ่อน]"));
    let s = TOKENS.replace_all(&s, hidden);
    let s = AUTH.replace_all(&s, format!("$1 {hidden}"));
    // On a regex error (backtrack limit) mask the whole text rather than leak it.
    match ASSIGN.try_replacen(&s, 0, format!("$1$2{hidden}")) {
        Ok(s) => s.into_owned(),
        Err(_) => t("[message hidden]", "[ข้อความถูกซ่อน]").into(),
    }
}

/// Splits text into Telegram-sized parts (UTF-16 lengths), preferring line breaks, never
/// splitting a surrogate pair.
pub fn split_message(text: &str, max: usize) -> Vec<String> {
    let mut rest: Vec<u16> = text.encode_utf16().collect();
    if rest.len() <= max {
        return vec![text.to_string()];
    }
    let last_index = |v: &[u16], ch: u16, from: usize| -> i64 {
        let end = from.min(v.len().saturating_sub(1));
        (0..=end).rev().find(|&i| v[i] == ch).map(|i| i as i64).unwrap_or(-1)
    };
    let half = max as f64 * 0.5;
    let mut parts = vec![];
    while rest.len() > max {
        let mut cut = last_index(&rest, b'\n' as u16, max);
        if (cut as f64) < half {
            cut = last_index(&rest, b' ' as u16, max);
        }
        if (cut as f64) < half {
            cut = max as i64;
        }
        let mut cut = cut as usize;
        if (0xd800..=0xdbff).contains(&rest[cut - 1]) {
            cut -= 1;
        }
        parts.push(String::from_utf16_lossy(&rest[..cut]));
        rest.drain(..cut);
        if rest.first() == Some(&(b'\n' as u16)) {
            rest.remove(0);
        }
    }
    if !rest.is_empty() {
        parts.push(String::from_utf16_lossy(&rest));
    }
    parts
}

/// "••••4821"
pub fn mask_id(id: &str) -> String {
    let tail: String = id.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("••••{tail}")
}

/// Like the UI's `relativeTime`: "just now", "5 min", "3 h", "yesterday", "4 days", else a
/// short date ("15 Dec 26"; in Thai "15 ธ.ค. 69", Buddhist year).
pub fn relative_time(unix_seconds: i64, now_seconds: i64) -> String {
    let diff = (now_seconds - unix_seconds).max(0);
    if diff < 60 {
        return t("just now", "เมื่อสักครู่").into();
    }
    if diff < 3600 {
        return crate::tr!("{} min", "{} นาที", diff / 60);
    }
    if diff < 86_400 {
        return crate::tr!("{} h", "{} ชม.", diff / 3600);
    }
    let days = diff / 86_400;
    if days == 1 {
        return t("yesterday", "เมื่อวาน").into();
    }
    if days < 30 {
        return crate::tr!("{days} days", "{days} วัน");
    }
    const MONTHS_TH: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];
    const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match jiff::Timestamp::from_second(unix_seconds).ok().map(crate::dates::to_local) {
        Some(d) if crate::i18n::is_th() => {
            format!("{} {} {:02}", d.day(), MONTHS_TH[d.month() as usize - 1], (d.year() + 543) % 100)
        }
        Some(d) => format!("{} {} {:02}", d.day(), MONTHS_EN[d.month() as usize - 1], d.year() % 100),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slip_of_the_finger_gets_a_hint() {
        assert_eq!(closest("/sesions"), Some("/sessions"));
        assert_eq!(closest("/taks"), Some("/tasks"));
        assert_eq!(closest("/todat"), Some("/today"));
        assert_eq!(closest("/nope"), None);
        assert_eq!(closest(&format!("/{}", "x".repeat(4000))), None);
        assert_eq!(parse_command("/Session").unwrap().cmd, "/sessions");
        for (_, to) in ALIASES {
            assert!(commands().iter().any(|(c, _, _)| *c == to), "{to}");
        }
    }

    #[test]
    fn parses_commands() {
        assert_eq!(
            parse_command("/claude@my_devhub_bot api-server เพิ่ม test ให้ login"),
            Some(Command {
                cmd: "/claude".into(),
                args: ["api-server", "เพิ่ม", "test", "ให้", "login"].map(String::from).to_vec(),
                rest: "api-server เพิ่ม test ให้ login".into(),
            })
        );
        assert_eq!(parse_command("/TODAY"), Some(Command { cmd: "/today".into(), args: vec![], rest: String::new() }));
        assert_eq!(parse_command("/claude acme แก้เทสต์\nให้ผ่าน").unwrap().rest, "acme แก้เทสต์\nให้ผ่าน");
        assert_eq!(parse_command("hello"), None);
        assert_eq!(parse_command("482917"), None);
    }

    #[test]
    fn redacts_secrets() {
        let text = [
            "ANTHROPIC_API_KEY=sk-ant-api03-abcdefghijklmnop",
            "export GITHUB_TOKEN=\"ghp_0123456789abcdefghijABCDEFGHIJ\"",
            "bot 123456789:AAFakeTokenForDevHubTestsOnly0000000",
            "Authorization: Bearer abcdefghijklmnopqrstuvwxyz",
            "password: hunter2hunter2",
            "**DB_PASSWORD:** hunter2hunter2",
            "password=hun*hunter2hunter2",
            "password: hunter2*hunter2",
            "`DB_PASSWORD`: `hunter2hunter2`",
            r#"{"password":"hunter2hunter2","x":"{\"api_key\":\"hunter2hunter2\"}"}"#,
            "-----BEGIN RSA PRIVATE KEY-----\nMIIabc\n-----END RSA PRIVATE KEY-----",
            "notion secret_abcdefghijklmnopqrstuvwxyz0123",
        ]
        .join("\n");
        let out = redact_secrets(&text);
        for s in ["sk-ant-api03", "ghp_0123", "AAFakeToken", "abcdefghijklmnopqrstuvwxyz", "hunter2", "MIIabc", "secret_abc"] {
            assert!(!out.contains(s), "{s} in {out}");
        }
        assert!(out.contains("ANTHROPIC_API_KEY=[hidden]"));
        assert!(out.contains("[private key hidden]"));
        assert!(out.contains("Bearer [hidden]"));
        let plain = "ทำ test ให้ login แล้ว 12 ไฟล์ · token count 1200";
        assert_eq!(redact_secrets(plain), plain);
    }

    #[test]
    fn splits_messages() {
        let line = "x".repeat(100);
        let text = vec![line.as_str(); 100].join("\n");
        let parts = split_message(&text, TG_MAX_TEXT);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.encode_utf16().count() <= 4096));
        assert_eq!(parts.join("\n"), text);
        assert_eq!(split_message("short", TG_MAX_TEXT), vec!["short"]);
        let lens: Vec<usize> = split_message(&"ก".repeat(9000), TG_MAX_TEXT).iter().map(|p| p.chars().count()).collect();
        assert_eq!(lens, [4096, 4096, 808]);
        // An emoji on the boundary is never cut in half.
        let e = format!("{}😀{}", "a".repeat(4095), "b".repeat(10));
        let p = split_message(&e, TG_MAX_TEXT);
        assert_eq!(p[0].encode_utf16().count(), 4095);
        assert!(p[1].starts_with('😀'));
    }

    #[test]
    fn masks_and_relative_times() {
        assert_eq!(mask_id("123454821"), "••••4821");
        let now = 1_800_000_000;
        assert_eq!(relative_time(now - 5, now), "just now");
        assert_eq!(relative_time(now - 600, now), "10 min");
        assert_eq!(relative_time(now - 7200, now), "2 h");
        assert_eq!(relative_time(now - 86_400 - 5, now), "yesterday");
        assert_eq!(relative_time(now - 5 * 86_400, now), "5 days");
        assert_eq!(relative_time(now - 90 * 86_400, now).split(' ').count(), 3);
    }
}
