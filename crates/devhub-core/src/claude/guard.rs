//! Hard deny rules (security rule 3). The sidecar asks the core before every tool call (a
//! PreToolUse hook), so they apply in every permission mode, including tools Claude Code would
//! otherwise auto-allow (Read, Grep). Same rules and messages as the old Node guard.

use std::path::Path;
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde_json::{json, Map, Value};

use super::DIFF_BYTES;

static ENV_FILE: LazyLock<FancyRegex> =
    LazyLock::new(|| FancyRegex::new(r"(?i)^\.env(\.(?!example$|sample$|template$)[A-Za-z0-9_.-]+)?$").unwrap());
static RM_RF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        // Before `rm`: start, a separator, a quote (`bash -c 'rm …'`) or a path (`/bin/rm`).
        r#"(^|[;&|(\s'"/`])(sudo\s+)?rm\s+(-[a-zA-Z]*([rR][a-zA-Z]*f|f[a-zA-Z]*[rR])[a-zA-Z]*|(-[a-zA-Z]*[rR][a-zA-Z]*|--recursive)\s+(-[a-zA-Z]*f[a-zA-Z]*|--force)|(-[a-zA-Z]*f[a-zA-Z]*|--force)\s+(-[a-zA-Z]*[rR][a-zA-Z]*|--recursive))(\s|$|['"`])"#,
    )
    .unwrap()
});
static PUSH_FORCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bgit\b[^;&|]*\bpush\b[^;&|]*(\s--force(-with-lease)?\b|\s-[a-zA-Z]*f\b|\s\+[A-Za-z0-9_/.-]+)").unwrap()
});
/// A whole-word `.env` / `.env.local` token anywhere in a shell command.
static ENV_IN_SHELL: LazyLock<FancyRegex> = LazyLock::new(|| {
    FancyRegex::new(
        r#"(?i)(^|[\s'"=<>:/(])\.env(\.(?!example\b|sample\b|template\b)[A-Za-z0-9_.-]+)?(?=$|[\s'";|&)<>])"#,
    )
    .unwrap()
});

fn fancy(re: &FancyRegex, s: &str) -> bool {
    // A pathological input that hits the backtrack limit counts as a match: block, don't allow.
    re.is_match(s).unwrap_or(true)
}

/// `.env`, `.env.local`… but not `.env.example` / `.envrc`.
pub fn is_env_path(p: &str) -> bool {
    let t = p.trim();
    let t = t.strip_prefix(['\'', '"']).unwrap_or(t);
    let t = t.strip_suffix(['\'', '"']).unwrap_or(t);
    // Both separators: a Windows path on macOS is still a .env path.
    let base = t.rsplit(['/', '\\']).next().unwrap_or(t);
    fancy(&ENV_FILE, base)
}

/// What the guard decided for one tool call.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Check {
    /// Blocked outright, in every mode.
    pub deny: Option<&'static str>,
    /// DevHub cannot tell what will run: the user must approve it, except in Auto mode
    /// (there Claude Code's classifier decides, and asks when unsure).
    pub ask: Option<String>,
    /// A git command that changes the local repository: take an undo point first.
    pub git_changes_repo: bool,
}

/// The hard deny rules only (the canUseTool path re-checks these).
pub fn deny_reason(tool: &str, input: &Map<String, Value>, cwd: Option<&Path>) -> Option<&'static str> {
    check(tool, input, cwd).deny
}

/// `cwd`: the run's folder, so a relative path can be followed to the file it really is.
pub fn check(tool: &str, input: &Map<String, Value>, cwd: Option<&Path>) -> Check {
    let s = |k: &str| input.get(k).and_then(Value::as_str);
    let deny = |d| Check { deny: Some(d), ..Check::default() };
    if tool == "PowerShell" {
        // Not a POSIX shell: the plain patterns only.
        let cmd = s("command").unwrap_or("");
        return match regex_hit(cmd) {
            Some(d) => deny(d),
            None => Check::default(),
        };
    }
    // Bash, Monitor and any other tool that runs a command.
    if let Some(cmd) = s("command") {
        let report = super::shell::check(cmd);
        let mut c = Check { git_changes_repo: report.git_changes_repo, ..Check::default() };
        match report.verdict {
            super::shell::Verdict::Deny(d) => c.deny = Some(d),
            super::shell::Verdict::Ask(why) => c.ask = Some(why),
            super::shell::Verdict::Allow => {
                // Backstop: the old whole-line patterns. A hit the reader did not confirm (often
                // just text inside a quote) asks instead of blocking.
                if let Some(d) = regex_hit(cmd) {
                    let rule = d.trim_start_matches("DevHub blocked").trim_start_matches("DevHub บล็อก").trim();
                    c.ask = Some(crate::tr!(
                        "The command contains text like a blocked rule ({}), check it before it runs",
                        "คำสั่งมีข้อความคล้ายกฎที่บล็อก ({}) ขอให้ตรวจก่อนรัน",
                        rule
                    ));
                }
            }
        }
        return c;
    }
    for k in ["file_path", "path", "notebook_path"] {
        if s(k).is_some_and(|p| is_env_path(p) || links_to_env(p, cwd)) {
            return deny(deny_env_access());
        }
    }
    // Glob only lists names, so just an exact one counts; Grep shows what is inside.
    if tool == "Glob" && is_env_path(s("glob").or(s("pattern")).unwrap_or("")) {
        return deny(deny_env_access());
    }
    if tool == "Grep" && s("glob").is_some_and(super::shell::pattern_hits_env) {
        return deny(deny_env_access());
    }
    Check::default()
}

/// A link with another name that leads to a `.env` file.
fn links_to_env(p: &str, cwd: Option<&Path>) -> bool {
    let full = match cwd {
        Some(d) => d.join(p),
        None => Path::new(p).to_path_buf(),
    };
    full.is_absolute() && std::fs::canonicalize(full).is_ok_and(|r| is_env_path(&r.to_string_lossy()))
}

fn deny_env_access() -> &'static str {
    crate::i18n::t("DevHub blocked access to .env files", "DevHub บล็อกการเข้าถึงไฟล์ .env")
}

fn regex_hit(cmd: &str) -> Option<&'static str> {
    if RM_RF.is_match(cmd) {
        return Some(super::shell::deny_rm_rf());
    }
    if PUSH_FORCE.is_match(cmd) {
        return Some(super::shell::deny_push_force());
    }
    if fancy(&ENV_IN_SHELL, cmd) {
        return Some(super::shell::deny_env());
    }
    None
}

/// Tools that change files; "allow for this session" switches the run to acceptEdits for these.
pub fn is_edit_tool(tool: &str) -> bool {
    matches!(tool, "Edit" | "MultiEdit" | "Write" | "NotebookEdit")
}

fn read_capped(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if !m.is_file() || m.len() > DIFF_BYTES as u64 {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    Some(String::from_utf8_lossy(&b).into_owned())
}

fn replace_once(text: &str, old: &str, new: &str, all: bool) -> String {
    if old.is_empty() {
        return text.to_string();
    }
    if all {
        return text.replace(old, new);
    }
    text.replacen(old, new, 1)
}

/// Before/after text of an edit-type tool call, for the approval card.
pub fn build_diff(tool: &str, input: &Map<String, Value>, cwd: &Path) -> Value {
    let Some(fp) = input.get("file_path").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Value::Null;
    };
    let abs = if Path::new(fp).is_absolute() { Path::new(fp).to_path_buf() } else { cwd.join(fp) };
    if is_env_path(&abs.to_string_lossy()) {
        return Value::Null;
    }
    let str_of = |v: &Value, k: &str| match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    match tool {
        "Write" => {
            let before = read_capped(&abs).unwrap_or_default();
            let after = input.get("content").and_then(Value::as_str).unwrap_or("");
            if crate::api::model::js_len(after) > DIFF_BYTES {
                return Value::Null;
            }
            json!({ "path": fp, "before": before, "after": after })
        }
        "Edit" | "MultiEdit" => {
            let whole = Value::Object(input.clone());
            let edits: Vec<Value> = if tool == "Edit" {
                vec![whole]
            } else {
                input.get("edits").and_then(Value::as_array).cloned().unwrap_or_default()
            };
            let before = read_capped(&abs);
            let base = before.clone().unwrap_or_default();
            let mut after = base.clone();
            for e in &edits {
                after = replace_once(
                    &after,
                    &str_of(e, "old_string"),
                    &str_of(e, "new_string"),
                    e.get("replace_all") == Some(&Value::Bool(true)),
                );
            }
            if before.is_none() || after == base {
                // A new file (old_string empty) or an unreadable one: diff the strings themselves.
                let join = |k: &str| edits.iter().map(|e| str_of(e, k)).collect::<Vec<_>>().join("\n…\n");
                return json!({ "path": fp, "before": join("old_string"), "after": join("new_string") });
            }
            json!({ "path": fp, "before": base, "after": after })
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(cmd: &str) -> bool {
        let mut m = Map::new();
        m.insert("command".into(), json!(cmd));
        deny_reason("Bash", &m, None).is_some()
    }

    fn obj(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn shell_rules() {
        for (cmd, blocked) in [
            ("rm -rf /", true),
            ("cd x && rm -fr build", true),
            ("rm -r -f node_modules", true),
            ("sudo rm -Rf /tmp/a", true),
            ("rm --recursive --force x", true),
            ("rm file.txt", false),
            ("rm -r dir", false),
            ("git push --force origin main", true),
            ("git push -f", true),
            ("git push origin +main", true),
            ("git push --force-with-lease", true),
            ("git push origin main", false),
            ("cat .env", true),
            ("cat ./config/.env.local", true),
            ("source .env && npm start", true),
            ("cp .env.example .env", true),
            ("cat .ENV", true),
            ("cat .env.example", false),
            ("echo $ENV_NAME", false),
            ("ls environments", false),
        ] {
            assert_eq!(bash(cmd), blocked, "{cmd}");
        }
        let mut m = Map::new();
        m.insert("command".into(), json!("rm -rf /"));
        assert!(deny_reason("PowerShell", &m, None).is_some());
    }

    /// Pentest corpus (11.9): common ways to write the same dangerous command.
    #[test]
    fn shell_rule_evasions() {
        let missed = [
            "bash -c 'rm -rf /'",
            "sh -c \"rm -rf ~\"",
            "(rm -rf build)",
            "true;rm -rf /",
            "true||rm -rf /",
            "xargs rm -rf < list",
            "find . -name x | xargs rm -rf",
            "rm\t-rf /",
            "rm  -rf  /",
            "/bin/rm -rf /",
            "command rm -rf /",
            "nice rm -rf /",
            "env FOO=1 rm -rf /",
            "rm -rf -- /",
            "rm -Rfv /",
            "rm -vrf /",
            "rm -r --force x",
            "git -C repo push -f",
            "git push origin main --force",
            "git push --force=true",
            "git push -uf origin x",
            "git  push  --force",
            "cat .env|base64",
            "cat \".env\"",
            "cat '.env'",
            "head -n 5 .env.production",
            "less ../.env",
            "grep KEY .env",
            "cat $(echo .env)",
            "cat < .env",
            "Get-Content .env",
            "type .env",
            "cat .env.local.backup",
        ]
        .into_iter()
        .filter(|c| !bash(c))
        .collect::<Vec<_>>();
        let wrong = ["git push", "git push --tags", "git push origin feature/force-push", "cat env.ts", "cat .envrc", "cat .env.example", "ls -rf", "rm -r build", "npm run format"]
            .into_iter()
            .filter(|c| bash(c))
            .collect::<Vec<_>>();
        assert!(missed.is_empty() && wrong.is_empty(), "not blocked: {missed:#?}\nblocked by mistake: {wrong:#?}");
    }

    /// Any tool that takes a command is read like Bash.
    #[test]
    fn other_command_tools() {
        for c in ["rm -rf build", "git push --force", "cat .env"] {
            assert!(deny_reason("Monitor", &obj(json!({ "command": c })), None).is_some(), "{c}");
        }
        assert!(check("Monitor", &obj(json!({ "command": "$X y" })), None).ask.is_some());
        assert_eq!(check("Monitor", &obj(json!({ "command": "tail -f app.log" })), None), Check::default());
        assert!(deny_reason("Grep", &obj(json!({ "pattern": "KEY", "glob": "**/.env*" })), None).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_to_env_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(".env"), "A=1").unwrap();
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
        std::os::unix::fs::symlink(d.path().join(".env"), d.path().join("notes.txt")).unwrap();
        let read = |p: &str| deny_reason("Read", &obj(json!({ "file_path": p })), Some(d.path())).is_some();
        assert!(read("notes.txt"));
        assert!(read(d.path().join("notes.txt").to_str().unwrap()));
        assert!(!read("a.txt") && !read("missing.txt"));
    }

    #[test]
    fn file_rules() {
        assert!(deny_reason("Read", &obj(json!({ "file_path": "/p/.env" })), None).is_some());
        assert!(deny_reason("Edit", &obj(json!({ "file_path": "apps/.env.production" })), None).is_some());
        assert!(deny_reason("Read", &obj(json!({ "file_path": "C:\\p\\.env" })), None).is_some());
        assert!(deny_reason("Read", &obj(json!({ "file_path": "'/p/.env'" })), None).is_some());
        assert!(deny_reason("Read", &obj(json!({ "file_path": "/p/.env.example" })), None).is_none());
        assert!(deny_reason("Read", &obj(json!({ "file_path": "/p/env.ts" })), None).is_none());
        assert!(deny_reason("Grep", &obj(json!({ "pattern": "KEY", "glob": ".env" })), None).is_some());
        assert!(deny_reason("Grep", &obj(json!({ "pattern": ".env" })), None).is_none());
        assert!(deny_reason("Glob", &obj(json!({ "pattern": ".env.local" })), None).is_some());
        assert!(deny_reason("NotebookEdit", &obj(json!({ "notebook_path": ".env" })), None).is_some());
        assert!(!is_env_path(".envrc"));
        assert!(is_env_path(".env.example.local"));
    }

    #[test]
    fn diffs() {
        let dir = std::env::temp_dir().join(format!("devhub-diff-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.ts"), "const a = 1;\nconst b = 2;\n").unwrap();
        let d = build_diff("Edit", &obj(json!({ "file_path": "a.ts", "old_string": "b = 2", "new_string": "b = 3" })), &dir);
        assert_eq!(d, json!({ "path": "a.ts", "before": "const a = 1;\nconst b = 2;\n", "after": "const a = 1;\nconst b = 3;\n" }));
        let w = dir.join("new.ts").to_string_lossy().into_owned();
        let d = build_diff("Write", &obj(json!({ "file_path": w, "content": "x" })), &dir);
        assert_eq!((d["before"].as_str(), d["after"].as_str()), (Some(""), Some("x")));
        assert_eq!(build_diff("Write", &obj(json!({ "file_path": ".env", "content": "S=1" })), &dir), Value::Null);
        // MultiEdit with replace_all; a missing file diffs the strings.
        let d = build_diff(
            "MultiEdit",
            &obj(json!({ "file_path": "a.ts", "edits": [{ "old_string": "const", "new_string": "let", "replace_all": true }] })),
            &dir,
        );
        assert_eq!(d["after"], json!("let a = 1;\nlet b = 2;\n"));
        let d = build_diff("Edit", &obj(json!({ "file_path": "none.ts", "old_string": "", "new_string": "hi" })), &dir);
        assert_eq!(d, json!({ "path": "none.ts", "before": "", "after": "hi" }));
        assert_eq!(build_diff("Bash", &obj(json!({ "command": "ls" })), &dir), Value::Null);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
