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

/// Local days (YYYY-MM-DD) on which a person typed into this transcript. Tool results, meta
/// entries, sidechains, slash-command echoes and task notifications don't count: those can
/// arrive by themselves long after the work (e.g. "background command stopped").
pub fn prompt_days(transcript: &str) -> std::collections::BTreeSet<String> {
    use serde_json::Value;
    let typed = |t: &str| {
        let t = t.trim_start();
        !t.is_empty() && !t.starts_with('<')
    };
    let mut days = std::collections::BTreeSet::new();
    for line in transcript.lines() {
        let Ok(e) = serde_json::from_str::<Value>(line) else { continue };
        if e["type"] != "user" || e["isMeta"] == true || e["isSidechain"] == true {
            continue;
        }
        let by_person = match &e["message"]["content"] {
            Value::String(t) => typed(t),
            Value::Array(parts) => parts.iter().any(|p| match p["type"].as_str() {
                Some("text") => p["text"].as_str().is_some_and(typed),
                Some("image") | Some("document") => true,
                _ => false,
            }),
            _ => false,
        };
        if !by_person {
            continue;
        }
        if let Some(t) = e["timestamp"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) {
            days.insert(t.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string());
        }
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_with_a_typed_prompt_only() {
        // Local noon each day, so the time zone of the machine running the test doesn't matter.
        let at = |d: &str| {
            use chrono::TimeZone;
            let n = chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap().and_hms_opt(12, 0, 0).unwrap();
            chrono::Local.from_local_datetime(&n).unwrap().to_rfc3339()
        };
        let line = |d: &str, v: serde_json::Value| {
            let mut v = v;
            v["timestamp"] = at(d).into();
            v.to_string()
        };
        let t = [
            line("2026-12-14", serde_json::json!({ "type": "user", "message": { "content": "fix the QC queue" } })),
            line("2026-12-14", serde_json::json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "ok" }] } })),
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
        let days: Vec<String> = prompt_days(&t).into_iter().collect();
        assert_eq!(days, ["2026-12-14", "2026-12-16"]);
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
