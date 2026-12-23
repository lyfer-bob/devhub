//! Keeps the machine's Claude Code up to date: `claude update` in the background, a little after
//! DevHub starts and once a day while it stays open. Never while a Claude turn is running, never
//! in the way of the start, and off when the user turns the switch off (`claudeUpdate`).

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use super::cli;
use crate::{i18n, Core};

/// Lets the app paint and the login shell's PATH arrive first.
const AFTER_START: Duration = Duration::from_secs(15);
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// After one that failed (often just no network yet).
const RETRY: Duration = Duration::from_secs(3600);
/// Longest a new turn waits for a running update; most take a few seconds.
const TURN_WAIT: Duration = Duration::from_secs(20);
/// How often a due update looks whether Claude is done.
const IDLE_CHECK: Duration = Duration::from_secs(30);
/// A new version is a download of about 300 MB.
const LIMIT: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    /// Not looked yet.
    #[default]
    Idle,
    Running,
    /// Already the newest.
    Current,
    /// Installed a newer one; holds the version before.
    Updated(String),
    /// Holds what `claude update` said last.
    Failed(String),
}

#[derive(Default)]
pub struct Updater {
    /// The last result and when it came.
    last: Mutex<(State, Option<String>)>,
}

impl Updater {
    pub fn state(&self) -> State {
        self.last.lock().unwrap().0.clone()
    }

    /// False when one is running already.
    fn begin(&self) -> bool {
        let mut g = self.last.lock().unwrap();
        if g.0 == State::Running {
            return false;
        }
        g.0 = State::Running;
        true
    }

    /// A new turn waits for a running update, so the program is never replaced under it.
    pub async fn wait(&self) -> super::R<()> {
        self.wait_up_to(TURN_WAIT).await
    }

    async fn wait_up_to(&self, limit: Duration) -> super::R<()> {
        let start = std::time::Instant::now();
        while self.state() == State::Running {
            if start.elapsed() >= limit {
                return Err(super::ClaudeError::conflict(i18n::t(
                    "Claude Code is being updated · try again in a moment",
                    "กำลังอัปเดต Claude Code อยู่ · ลองใหม่อีกครั้งในอีกสักครู่",
                )));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }

    fn end(&self, s: State) {
        *self.last.lock().unwrap() = (s, Some(crate::now_iso()));
    }
}

/// `GET /claude/update`. The version is read from the binary, so it is right after an update
/// made outside DevHub too.
pub async fn report(core: &Arc<Core>) -> Value {
    let (state, at) = core.claude.updater.last.lock().unwrap().clone();
    let version = if core.claude.fake_local() {
        Some("2.1.400".to_string())
    } else {
        match crate::paths::claude_exe() {
            Some(exe) => cli::version_of(&exe).await.map(text),
            None => None,
        }
    };
    let (name, from, message) = match state {
        State::Idle => ("idle", None, None),
        State::Running => ("running", None, None),
        State::Current => ("current", None, None),
        State::Updated(from) => ("updated", Some(from), None),
        State::Failed(m) => ("failed", None, Some(m)),
    };
    json!({ "state": name, "version": version, "from": from, "message": message, "at": at })
}

fn text((a, b, c): (u32, u32, u32)) -> String {
    format!("{a}.{b}.{c}")
}

/// Runs one update now (in this task) and tells the UI when it starts and ends.
pub async fn run(core: &Arc<Core>) {
    if !core.claude.updater.begin() {
        return;
    }
    let changed = || core.events.emit(json!({ "type": "connections.changed" }));
    changed();
    let result = if core.claude.fake_local() {
        State::Current // tests and E2E never touch the real Claude Code
    } else {
        match crate::paths::claude_exe() {
            Some(exe) => update(&exe, LIMIT).await,
            None => State::Failed(i18n::t("Claude Code was not found on this machine", "ไม่พบ Claude Code ในเครื่องนี้").into()),
        }
    };
    core.claude.updater.end(result);
    changed();
}

/// `claude update` with this binary. The versions before and after say what happened, not the
/// words it prints.
async fn update(exe: &Path, limit: Duration) -> State {
    let before = cli::version_of(exe).await;
    let out = match tokio::time::timeout(limit, cli::command(exe).arg("update").output()).await {
        Err(_) => return State::Failed(i18n::t("it took too long", "ใช้เวลานานเกินไป").into()),
        Ok(Err(e)) => return State::Failed(e.to_string()),
        Ok(Ok(o)) => o,
    };
    if !out.status.success() {
        return State::Failed(last_line(&out.stderr).or_else(|| last_line(&out.stdout)).unwrap_or_else(|| out.status.to_string()));
    }
    match (before, cli::version_of(exe).await) {
        (Some(a), Some(b)) if a != b => State::Updated(text(a)),
        _ => State::Current,
    }
}

fn last_line(b: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(b);
    let l = s.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    Some(l.chars().filter(|c| !c.is_control()).take(200).collect())
}

pub fn start_background(core: &Arc<Core>) {
    if core.claude.fake_local() {
        return;
    }
    // Weak: the loop must not keep a closed core alive.
    let weak = Arc::downgrade(core);
    tokio::spawn(async move {
        tokio::time::sleep(AFTER_START).await;
        loop {
            while weak.upgrade().is_some_and(|c| c.claude.busy()) {
                tokio::time::sleep(IDLE_CHECK).await;
            }
            let Some(c) = weak.upgrade() else { return };
            // Not installed is not a failure to show: the card says so already.
            if crate::settings::claude_update(&c.db) && crate::paths::claude_exe().is_some() {
                run(&c).await;
            }
            let next = if matches!(c.claude.updater.state(), State::Failed(_)) { RETRY } else { EVERY };
            drop(c);
            tokio::time::sleep(next).await;
        }
    });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A `claude` whose version is the text in `version`; `update` runs `script`.
    fn fake(script: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("claude");
        let v = d.path().join("version");
        std::fs::write(&v, "2.1.348").unwrap();
        let v = v.display();
        // The binary's own time changes on a real update; `touch` stands in for that.
        let body = format!("#!/bin/sh\nV='{v}'\nif [ \"$1\" = update ]; then\n{script}\nexit\nfi\necho \"$(cat \"$V\") (Claude Code)\"\n");
        std::fs::write(&exe, body).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        (d, exe)
    }

    #[tokio::test]
    async fn says_what_the_update_did() {
        let long = Duration::from_secs(20);
        let (_d, exe) = fake("echo 'Claude Code is up to date'");
        assert_eq!(update(&exe, long).await, State::Current);

        let (_d, exe) = fake("echo 2.1.357 > \"$V\"; touch -t 203001010000 \"$0\"");
        assert_eq!(update(&exe, long).await, State::Updated("2.1.348".into()));

        let (_d, exe) = fake("echo 'Checking'; echo 'No network' >&2; exit 1");
        assert_eq!(update(&exe, long).await, State::Failed("No network".into()));

        let (_d, exe) = fake("exec sleep 30");
        assert!(matches!(update(&exe, Duration::from_millis(300)).await, State::Failed(_)));
    }

    #[tokio::test]
    async fn a_turn_waits_for_the_update() {
        let u = Arc::new(Updater::default());
        assert!(u.wait().await.is_ok());
        assert!(u.begin());
        assert_eq!(u.wait_up_to(Duration::from_millis(50)).await.unwrap_err().0, 409);
        let v = u.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            v.end(State::Current);
        });
        assert!(u.wait().await.is_ok());
    }

    #[test]
    fn one_at_a_time() {
        let u = Updater::default();
        assert!(u.begin());
        assert!(!u.begin());
        u.end(State::Current);
        assert!(u.begin());
    }
}
