//! Claude Code's own session files (`~/.claude/projects/<folder>/<session>.jsonl`), for
//! "delete session": moved to the Trash, never removed outright.

use std::path::{Path, PathBuf};

/// `CLAUDE_CONFIG_DIR`, else `~/.claude` (as Claude Code does).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".claude"))
}

/// Claude Code's folder name for a project path: every non-alphanumeric character → `-`
/// (long names get a hash suffix, so only the first 200 characters are compared then).
pub fn project_folder(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The transcript and its subagent folder for one session of one project folder. Sessions run
/// in a Claude Code worktree of the project (`<project>/.claude/worktrees/<name>`) live in that
/// worktree's folder (`<project>--claude-worktrees-<name>`), so those are searched too.
pub fn session_files(config: &Path, project_path: &str, sid: &str) -> Vec<PathBuf> {
    let want = project_folder(project_path);
    let worktrees = format!("{want}--claude-worktrees-");
    let Ok(dirs) = std::fs::read_dir(config.join("projects")) else { return vec![] };
    for d in dirs.flatten() {
        let name = d.file_name().to_string_lossy().to_string();
        let same = name == want
            || (want.len() > 200 && name.starts_with(&want[..200]))
            || name.starts_with(&worktrees);
        let file = d.path().join(format!("{sid}.jsonl"));
        if same && file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            let sub = d.path().join(sid);
            let mut out = vec![file];
            if sub.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                out.push(sub);
            }
            return out;
        }
    }
    vec![]
}

/// Each line with its number of bytes, one in memory at a time. A line still being written has no
/// `\n` at its end.
pub fn each_line(file: impl std::io::Read, mut each: impl FnMut(&str, usize)) -> std::io::Result<()> {
    use std::io::BufRead;
    let mut file = std::io::BufReader::with_capacity(1 << 20, file);
    let mut line = vec![];
    while file.read_until(b'\n', &mut line)? > 0 {
        each(&String::from_utf8_lossy(&line), line.len());
        line.clear();
    }
    Ok(())
}

/// What one local day of a transcript says about the work in it.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PromptDay {
    /// A person typed something.
    pub typed: bool,
    /// The task ids a prompt names (`UTF-8` looks like one too) and how many tools Claude used from
    /// there to the next such prompt, in order. What comes before the first one names nothing.
    pub named: Vec<(Vec<String>, u32)>,
    /// Git branches the session was on.
    pub branches: std::collections::BTreeSet<String>,
}
pub type PromptDays = std::collections::BTreeMap<String, PromptDay>;

static TASK_KEY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[A-Z][A-Z0-9]*-\d+").unwrap());

/// Things in `text` that look like a task id ("DEV-142"), upper case; not pieces of a longer code
/// such as a file's UUID.
pub fn task_keys(text: &str) -> Vec<String> {
    let up = text.to_uppercase();
    let edge = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
    let whole = |m: &regex::Match| edge(up[..m.start()].chars().next_back()) && edge(up[m.end()..].chars().next());
    TASK_KEY.find_iter(&up).filter(whole).map(|m| m.as_str().to_string()).collect()
}

/// What a person typed in this entry. Tool results, meta entries, sidechains, slash-command echoes,
/// task notifications and the summary of a compacted chat are None: nobody typed those, and some
/// arrive long after the work (e.g. "background command stopped").
fn typed_text(e: &serde_json::Value) -> Option<String> {
    let typed = |t: &str| {
        let t = t.trim_start();
        !t.is_empty() && !t.starts_with('<')
    };
    if e["type"] != "user" || e["isMeta"] == true || e["isSidechain"] == true || e["isCompactSummary"] == true {
        return None;
    }
    match &e["message"]["content"] {
        serde_json::Value::String(t) => typed(t).then(|| t.clone()),
        serde_json::Value::Array(parts) => {
            let texts: Vec<&str> = parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).filter(|t| typed(t)).collect();
            let file = parts.iter().any(|p| p["type"] == "image" || p["type"] == "document");
            (file || !texts.is_empty()).then(|| texts.join("\n"))
        }
        _ => None,
    }
}

/// When a prompt was typed and the task ids it names (prompts that name none are left out).
pub fn named_tasks(transcript: &str) -> Vec<(jiff::Timestamp, Vec<String>)> {
    let entry = |line: &str| {
        let e: serde_json::Value = serde_json::from_str(line).ok()?;
        let keys = task_keys(&typed_text(&e)?);
        Some((crate::dates::parse_instant(e["timestamp"].as_str()?)?, keys)).filter(|x| !x.1.is_empty())
    };
    transcript.lines().filter(|l| l.contains("\"user\"")).filter_map(entry).collect()
}

/// Add what this piece of a transcript says to `days` (key: local day, YYYY-MM-DD).
pub fn prompt_days(transcript: &str, days: &mut PromptDays) {
    use serde_json::Value;
    for line in transcript.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let Some(t) = e["timestamp"].as_str().and_then(crate::dates::parse_instant) else { continue };
        let text = typed_text(&e);
        let branch = e["gitBranch"].as_str().filter(|b| !b.is_empty());
        let own = e["type"] == "assistant" && e["isSidechain"] != true;
        let parts = e["message"]["content"].as_array().filter(|_| own).into_iter().flatten();
        let tools = parts.filter(|p| p["type"] == "tool_use").count() as u32;
        if text.is_none() && branch.is_none() && tools == 0 {
            continue;
        }
        let day = days.entry(crate::dates::day_of(t)).or_default();
        if let Some(b) = branch.filter(|b| !day.branches.contains(*b)) {
            day.branches.insert(b.to_string());
        }
        if let Some(text) = text {
            day.typed = true;
            let keys = task_keys(&text);
            if !keys.is_empty() && day.named.last().is_none_or(|l| l.0 != keys) {
                day.named.push((keys, 0));
            }
        }
        if tools > 0 {
            if day.named.is_empty() {
                day.named.push((vec![], 0));
            }
            day.named.last_mut().unwrap().1 += tools;
        }
    }
}

/// When which file below `root` was edited in this transcript (paths relative to the project, also
/// for one of its worktrees).
pub fn edits(transcript: &str, root: &str) -> Vec<(jiff::Timestamp, String)> {
    use serde_json::Value;
    let root = root.replace('\\', "/");
    let mut out = vec![];
    for line in transcript.lines().filter(|l| l.contains("\"tool_use\"")) {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        let Some(at) = e["timestamp"].as_str().and_then(crate::dates::parse_instant).filter(|_| e["type"] == "assistant") else { continue };
        for p in e["message"]["content"].as_array().into_iter().flatten() {
            if p["type"] != "tool_use" || !matches!(p["name"].as_str(), Some("Edit" | "MultiEdit" | "Write" | "NotebookEdit")) {
                continue;
            }
            let path = p["input"]["file_path"].as_str().or(p["input"]["notebook_path"].as_str()).unwrap_or("").replace('\\', "/");
            let Some(rel) = path.strip_prefix(root.trim_end_matches('/')).and_then(|r| r.strip_prefix('/')) else { continue };
            let rel = rel.strip_prefix(".claude/worktrees/").and_then(|r| r.split_once('/')).map_or(rel, |r| r.1);
            out.push((at, rel.to_string()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_of_files_in_the_project() {
        let line = |tool: &str, path: &str| {
            serde_json::json!({ "type": "assistant", "timestamp": "2026-12-04T03:00:00.000Z",
                "message": { "content": [{ "type": "tool_use", "name": tool, "input": { "file_path": path } }] } })
            .to_string()
        };
        let t = [line("Edit", "/p/app/src/a.ts"), line("Write", "/p/app/.claude/worktrees/x/src/b.ts"), line("Read", "/p/app/c.ts"),
            line("Write", "/tmp/script.py"), line("Edit", "/p/app2/d.ts")].join("\n");
        let got: Vec<String> = edits(&t, "/p/app").into_iter().map(|e| e.1).collect();
        assert_eq!(got, ["src/a.ts", "src/b.ts"]);
    }

    #[test]
    fn days_with_a_typed_prompt_only() {
        // Local noon each day, so the time zone of the machine running the test doesn't matter.
        let at = |d: &str| {
            let noon = crate::dates::parse_day(d).unwrap().at(12, 0, 0, 0);
            noon.to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string()
        };
        let line = |d: &str, v: serde_json::Value| {
            let mut v = v;
            v["timestamp"] = at(d).into();
            v.to_string()
        };
        let tools = |n: usize, sub: bool| line("2026-12-14", serde_json::json!({ "type": "assistant", "isSidechain": sub, "message": { "content": vec![serde_json::json!({ "type": "tool_use" }); n] } }));
        let t = [
            line("2026-12-14", serde_json::json!({ "type": "user", "message": { "content": "fix the QC queue" } })),
            line("2026-12-14", serde_json::json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "ok" }] } })),
            tools(1, false),
            line("2026-12-14", serde_json::json!({ "type": "user", "gitBranch": "main", "message": { "content": "do dev-141, files are UTF-8" } })),
            tools(2, false),
            tools(5, true),
            line("2026-12-14", serde_json::json!({ "type": "user", "message": { "content": "now DEV-142 like DEV-141" } })),
            line("2026-12-15", serde_json::json!({ "type": "user", "isCompactSummary": true, "message": { "content": "This session is being continued… DEV-199" } })),
            // Tool results and an automatic notification on another day: not work.
            line("2026-12-15", serde_json::json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "content": "done" }] } })),
            line("2026-12-15", serde_json::json!({ "type": "user", "message": { "content": "<task-notification>\n<status>stopped</status>" } })),
            line("2026-12-15", serde_json::json!({ "type": "user", "isMeta": true, "message": { "content": "Caveat" } })),
            line("2026-12-15", serde_json::json!({ "type": "user", "message": { "content": "<command-name>/model</command-name>" } })),
            line("2026-12-15", serde_json::json!({ "type": "user", "isSidechain": true, "message": { "content": "subagent prompt" } })),
            // Text blocks typed by a person (with an image) count.
            line("2026-12-16", serde_json::json!({ "type": "user", "message": { "content": [{ "type": "text", "text": "ดูภาพนี้" }, { "type": "image" }] } })),
            "not json".to_string(),
        ]
        .join("\n");
        let mut all = PromptDays::new();
        prompt_days(&t, &mut all);
        let days: Vec<&String> = all.iter().filter(|d| d.1.typed).map(|d| d.0).collect();
        assert_eq!(days, ["2026-12-14", "2026-12-16"]);
        let keys = |l: &[&str]| l.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        assert_eq!(all["2026-12-14"].named, [(vec![], 1), (keys(&["DEV-141", "UTF-8"]), 2), (keys(&["DEV-142", "DEV-141"]), 0)]);
        assert_eq!(all["2026-12-14"].branches.iter().collect::<Vec<_>>(), ["main"]);
        assert_eq!(named_tasks(&t).len(), 2);
    }

    #[test]
    fn task_keys_in_text() {
        let keys = |t: &str| task_keys(t).join(" ");
        assert_eq!(keys("ทำ DEV-141ต่อ แล้ว dev-142, (AB2-7)"), "DEV-141 DEV-142 AB2-7");
        assert_eq!(keys("feature/DEV-141-fix DEV-1 DEV-2 x_DEV-3_y"), "DEV-141 DEV-1 DEV-2 DEV-3");
        // Pieces of a UUID or a longer code are not ids.
        assert_eq!(keys("f33084ec-ada5-4fcc-9c2b-008d3465d242 DEV-12a DEV- -12"), "");
    }

    #[test]
    fn finds_only_this_projects_session() {
        let d = tempfile::tempdir().unwrap();
        let sid = "11111111-2222-4333-8444-555555555555";
        let mine = d.path().join("projects").join(project_folder("/Users/me/work/app_be"));
        let other = d.path().join("projects").join(project_folder("/Users/me/work/other"));
        std::fs::create_dir_all(mine.join(sid)).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(mine.join(format!("{sid}.jsonl")), "{}").unwrap();
        std::fs::write(other.join("aaaaaaaa-2222-4333-8444-555555555555.jsonl"), "{}").unwrap();
        assert_eq!(project_folder("/Users/me/work/app_be"), "-Users-me-work-app-be");
        let f = session_files(d.path(), "/Users/me/work/app_be", sid);
        assert_eq!(f, vec![mine.join(format!("{sid}.jsonl")), mine.join(sid)]);
        assert!(session_files(d.path(), "/Users/me/work/other", sid).is_empty());
        assert!(session_files(d.path(), "/Users/me/work/app_be", "aaaaaaaa-2222-4333-8444-555555555555").is_empty());

        // A session run in a Claude Code worktree of the project is in the worktree's folder.
        let wt_sid = "bbbbbbbb-2222-4333-8444-555555555555";
        let wt = d.path().join("projects").join(project_folder("/Users/me/work/app_be/.claude/worktrees/quirky-a1"));
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(format!("{wt_sid}.jsonl")), "{}").unwrap();
        assert_eq!(session_files(d.path(), "/Users/me/work/app_be", wt_sid), vec![wt.join(format!("{wt_sid}.jsonl"))]);
        // …but not one of another project whose name merely starts the same.
        let other_wt = d.path().join("projects").join(project_folder("/Users/me/work/app_be2/.claude/worktrees/x"));
        std::fs::create_dir_all(&other_wt).unwrap();
        std::fs::write(other_wt.join("cccccccc-2222-4333-8444-555555555555.jsonl"), "{}").unwrap();
        assert!(session_files(d.path(), "/Users/me/work/app_be", "cccccccc-2222-4333-8444-555555555555").is_empty());
    }
}
