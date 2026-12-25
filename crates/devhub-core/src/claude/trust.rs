//! "Do you trust this folder?" (security rule 3). A project folder can carry its own Claude Code
//! settings: hooks, MCP servers, a key helper, allowed commands. Claude Code runs those programs as
//! soon as it starts there, before any message. In the terminal it asks first; through the Agent
//! SDK it does not, so DevHub asks. Nothing starts Claude Code in such a folder before the answer.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{files, Claude, ClaudeError, R};
use crate::{i18n, Core};

const KEY: &str = "claudeTrusted";

/// What makes Claude Code run or allow something by itself, relative to a folder.
const CARRIERS: &[&str] = &[
    ".mcp.json",
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".claude/agents",
    ".claude/commands",
    ".claude/skills",
    ".claude/plugins",
];

fn list(core: &Core) -> Option<Vec<PathBuf>> {
    let v = core.db.setting(KEY).ok().flatten()?;
    Some(v.as_array()?.iter().filter_map(Value::as_str).map(PathBuf::from).collect())
}

/// Folders used before DevHub asked stay trusted. Called at every start, does it once.
pub fn init(core: &Core) {
    if matches!(core.db.setting(KEY), Ok(None)) {
        if let Ok(p) = Claude::projects(core) {
            let _ = core.db.put_setting(KEY, &json!(p.iter().map(|p| &p.path).collect::<Vec<_>>()));
        }
    }
}

/// The folder and the ones above it, up to (not including) the home folder: what is in `~/.claude`
/// is the user's own.
fn upwards<'a>(dir: &'a Path, home: Option<&'a Path>) -> impl Iterator<Item = &'a Path> {
    let home = home.map(Path::to_path_buf);
    dir.ancestors().take_while(move |d| home.as_deref() != Some(*d))
}

fn found(dir: &Path, home: Option<&Path>) -> Vec<String> {
    let mut out: Vec<String> = upwards(dir, home).flat_map(|d| CARRIERS.iter().filter(|c| d.join(c).symlink_metadata().is_ok())).map(|c| c.to_string()).collect();
    out.sort();
    out.dedup();
    out
}

/// Programs the repo's own git settings name for things Claude Code does right away (`git status`,
/// `git diff`), and its hooks. A clone brings neither; a zip or a shared folder does.
fn git_programs(dir: &Path, home: Option<&Path>) -> Vec<String> {
    if !upwards(dir, home).any(|d| d.join(".git").symlink_metadata().is_ok()) {
        return vec![];
    }
    // Without the user's own git settings: only what the repo brings.
    let git = |args: &[&str]| {
        // Of another user's folder too, which git else refuses to read as if nothing were in it.
        let args: Vec<&str> = ["-c", "safe.directory=*"].iter().chain(args).copied().collect();
        let mut c = crate::git::exec::command(dir, &args).into_std();
        c.env("GIT_CONFIG_GLOBAL", "/dev/null").output()
    };
    let keys = r"^(core\.(fsmonitor|sshcommand)|diff\.external|diff\..*\.(textconv|command)|filter\..*\.(clean|smudge|process))$";
    let config = match git(&["config", "-z", "--get-regexp", keys]) {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).split('\0').any(|e| {
            let v = e.split_once('\n').map_or("", |(_, v)| v);
            !matches!(v.to_ascii_lowercase().as_str(), "" | "true" | "false" | "yes" | "no" | "on" | "off" | "1" | "0")
        }),
        // 1: nothing found. Anything else: git could not read the settings, so ask.
        Ok(o) => o.status.code() != Some(1),
        Err(_) => true,
    };
    let hooks = git(&["rev-parse", "--git-path", "hooks"]).ok().filter(|o| o.status.success()).is_some_and(|o| {
        let path = dir.join(String::from_utf8_lossy(&o.stdout).trim_end());
        std::fs::read_dir(path).into_iter().flatten().flatten().any(|f| {
            f.path().is_file() && !f.file_name().to_string_lossy().ends_with(".sample")
        })
    });
    [(config, ".git/config"), (hooks, ".git/hooks")].into_iter().filter(|(on, _)| *on).map(|(_, n)| n.to_string()).collect()
}

/// Folders the user already trusted in Claude Code itself.
fn trusted_in_claude_code() -> Vec<PathBuf> {
    let own = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).is_some();
    let file = files::config_dir().and_then(|d| if own { Some(d.join(".claude.json")) } else { Some(d.parent()?.join(".claude.json")) });
    let Some(v) = file.and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return vec![] };
    let projects = v["projects"].as_object().into_iter().flatten();
    projects.filter(|(_, p)| p["hasTrustDialogAccepted"] == true).map(|(k, _)| PathBuf::from(k)).collect()
}

/// What the user has to agree to before Claude Code may start in `path`; empty: nothing.
pub fn pending(core: &Core, path: &str) -> Vec<String> {
    let home = crate::paths::home().map(|h| dunce::canonicalize(&h).unwrap_or(h));
    let home = home.as_deref();
    let dir = Path::new(path);
    // Trust in a folder covers the ones inside it (a worktree), never a whole disk.
    let covers = |yes: Vec<PathBuf>| upwards(dir, home).any(|d| d.parent().is_some() && yes.iter().any(|y| y == d));
    if covers(list(core).unwrap_or_default()) {
        return vec![];
    }
    let mut found = found(dir, home);
    found.extend(git_programs(dir, home));
    if found.is_empty() || covers(trusted_in_claude_code()) {
        return vec![];
    }
    found
}

/// Refuses to go on in a folder that still needs the answer.
pub fn check(core: &Core, path: &str) -> R<()> {
    let files = pending(core, path);
    if files.is_empty() {
        return Ok(());
    }
    let files = files.join(", ");
    Err(ClaudeError::conflict(crate::tr!(
        "This folder has its own Claude Code settings ({files}) that can run programs on this computer. Open it on the Claude page in DevHub and confirm that you trust it first",
        "โฟลเดอร์นี้มีการตั้งค่า Claude Code ของตัวเอง ({files}) ซึ่งสั่งรันโปรแกรมในเครื่องได้ เปิดในหน้า Claude ของ DevHub แล้วยืนยันว่าเชื่อถือโฟลเดอร์นี้ก่อน"
    )))
}

pub fn allow(core: &Core, path: &str) -> R<()> {
    let mut all = list(core).unwrap_or_default();
    let p = PathBuf::from(path);
    if !all.contains(&p) {
        all.push(p);
    }
    core.db
        .put_setting(KEY, &json!(all.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>()))
        .map_err(|_| ClaudeError(500, i18n::t("Could not save", "บันทึกไม่ได้").into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repo_that_names_programs_needs_an_answer() {
        let t = tempfile::tempdir().unwrap();
        let dir = dunce::canonicalize(t.path()).unwrap();
        let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&dir).status().unwrap().success());
        assert!(git_programs(&dir, None).is_empty(), "no repo");
        git(&["init", "-q"]);
        git(&["config", "core.fsmonitor", "true"]);
        assert!(git_programs(&dir, None).is_empty(), "a new repo with its sample hooks");
        std::fs::write(dir.join(".git/hooks/pre-commit"), "#!/bin/sh\n").unwrap();
        assert_eq!(git_programs(&dir, None), [".git/hooks"]);
        std::fs::write(dir.join("more"), "[core]\n\tfsmonitor = ./run.sh\n").unwrap();
        git(&["config", "include.path", "../more"]);
        assert_eq!(git_programs(&dir, None), [".git/config", ".git/hooks"], "also through an include");
        std::fs::write(dir.join(".git/config"), "[broken").unwrap();
        assert!(git_programs(&dir, None).contains(&".git/config".to_string()), "unreadable: ask");
    }

    #[test]
    fn looks_at_the_folder_and_above_but_not_at_home() {
        let t = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(t.path()).unwrap();
        let sub = home.join("work/repo/packages/web");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::create_dir_all(home.join(".claude/skills")).unwrap();
        std::fs::write(home.join(".claude/settings.json"), "{}").unwrap();
        assert!(found(&sub, Some(&home)).is_empty(), "the user's own settings");
        std::fs::write(home.join("work/repo/.mcp.json"), "{}").unwrap();
        std::fs::create_dir_all(home.join("work/repo/.claude/worktrees")).unwrap();
        assert_eq!(found(&sub, Some(&home)), [".mcp.json"]);
        std::fs::write(home.join("work/repo/.claude/settings.json"), "{}").unwrap();
        assert_eq!(found(&sub, Some(&home)), [".claude/settings.json", ".mcp.json"]);
        assert!(found(&home, Some(&home)).is_empty());
    }
}
