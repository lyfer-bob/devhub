//! The machine's Claude Code binary: the Agent SDK drives it, and an older one fails at start
//! with an English protocol error (e.g. it cannot honour `onFailure: "block"` on our deny-rule
//! hook). Checked before a run starts, so the user gets a clear message and nothing else
//! (like a task's Notion status) changes first.

use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The Claude Code release the bundled Agent SDK is built against (`claudeCodeVersion`).
pub const MIN_VERSION: (u32, u32, u32) = (2, 1, 335);

/// `"2.1.348 (Claude Code)"` → (2, 1, 348).
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let v = s.split_whitespace().next()?;
    let mut it = v.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

pub fn too_old_message(found: (u32, u32, u32)) -> String {
    let (a, b, c) = found;
    let (x, y, z) = MIN_VERSION;
    crate::tr!(
        "Claude Code on this machine is version {a}.{b}.{c}, too old (needs {x}.{y}.{z} or later) — open Terminal, run `claude update`, then try again",
        "Claude Code บนเครื่องเป็นเวอร์ชัน {a}.{b}.{c} เก่าเกินไป (ต้องการ {x}.{y}.{z} ขึ้นไป) — เปิด Terminal แล้วรัน `claude update` แล้วลองใหม่"
    )
}

/// Runs this `claude` (a full path) without a window, input or colours. The search PATH is for
/// npm installs, which are a Node script.
pub(crate) fn command(exe: &Path) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(exe);
    c.env("PATH", crate::paths::search_path())
        .env("NO_COLOR", "1")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        c.creation_flags(0x0800_0000);
    }
    c
}

/// One `claude --version` per binary change (path + modified time).
type Version = (u32, u32, u32);
/// (binary path, its modified time, its version).
type Seen = (String, Option<SystemTime>, Option<Version>);
static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

pub(crate) async fn version_of(exe: &Path) -> Option<(u32, u32, u32)> {
    let key = exe.to_string_lossy().to_string();
    let mtime = std::fs::metadata(exe).and_then(|m| m.modified()).ok();
    if let Some((k, t, v)) = SEEN.lock().unwrap().as_ref() {
        if *k == key && *t == mtime {
            return *v;
        }
    }
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        command(exe).arg("--version").output(),
    )
    .await
    .ok()?
    .ok()?;
    let v = parse_version(&String::from_utf8_lossy(&out.stdout));
    *SEEN.lock().unwrap() = Some((key, mtime, v));
    v
}

/// `Some(message)` when the installed Claude Code is known to be too old.
pub async fn problem(exe: &Path) -> Option<String> {
    let v = version_of(exe).await?;
    (v < MIN_VERSION).then(|| too_old_message(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("2.1.348 (Claude Code)\n"), Some((2, 1, 348)));
        assert_eq!(parse_version("2.1.223"), Some((2, 1, 223)));
        assert_eq!(parse_version("claude"), None);
        assert!((2, 1, 223) < MIN_VERSION && (2, 1, 348) > MIN_VERSION && (3, 0, 0) > MIN_VERSION);
        assert!(too_old_message((2, 1, 223)).contains("claude update"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn checks_the_binary() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("claude");
        std::fs::write(&exe, "#!/bin/sh\necho '2.1.223 (Claude Code)'\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(problem(&exe).await.unwrap().contains("2.1.223"));
        let new = d.path().join("claude2");
        std::fs::write(&new, "#!/bin/sh\necho '2.1.348 (Claude Code)'\n").unwrap();
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(problem(&new).await, None);
    }
}
