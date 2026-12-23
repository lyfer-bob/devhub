//! The search PATH for tools the core runs (git, gh). An app started from Finder gets a
//! minimal PATH (/usr/bin:/bin:/usr/sbin:/sbin), so Homebrew, ~/.local/bin… are added, and the
//! desktop app asks the login shell for the user's real PATH in the background. The process
//! environment itself is never modified (no `set_var` while threads run).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{LazyLock, RwLock};

pub(crate) fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)
}

fn common() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin"].iter().map(PathBuf::from).collect();
    if let Some(h) = home() {
        for p in [".local/bin", ".claude/local", "bin"] {
            v.push(h.join(p));
        }
    }
    v
}

pub fn merge(current: &OsString, extra: impl IntoIterator<Item = PathBuf>) -> OsString {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<PathBuf> = Vec::new();
    for p in std::env::split_paths(current).chain(extra) {
        if !p.as_os_str().is_empty() && seen.insert(p.clone()) {
            out.push(p);
        }
    }
    std::env::join_paths(out).unwrap_or_else(|_| current.clone())
}

static PATH: LazyLock<RwLock<OsString>> = LazyLock::new(|| {
    let cur = std::env::var_os("PATH").unwrap_or_default();
    let extra: Vec<PathBuf> = if cfg!(windows) { vec![] } else { common().into_iter().filter(|d| d.is_dir()).collect() };
    RwLock::new(merge(&cur, extra))
});

/// PATH to give child processes (and to find programs with).
pub fn search_path() -> OsString {
    PATH.read().unwrap().clone()
}

/// Desktop app (macOS): add the login shell's PATH, in the background.
pub fn fix_desktop_path() {
    if cfg!(windows) {
        return;
    }
    LazyLock::force(&PATH);
    std::thread::spawn(|| {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| s.starts_with('/') && s.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c)))
            .unwrap_or_else(|| "/bin/zsh".into());
        let mut cmd = std::process::Command::new(shell);
        cmd.args(["-ilc", "printf \"__DEVHUB_PATH__%s__END__\" \"$PATH\""])
            .env_clear()
            .env("TERM", "dumb")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if let Some(h) = home() {
            cmd.env("HOME", h);
        }
        let Ok(mut child) = cmd.stdout(std::process::Stdio::piped()).spawn() else { return };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(25)),
                _ => {
                    let _ = child.kill();
                    return;
                }
            }
        }
        let mut out = String::new();
        if let Some(mut s) = child.stdout.take() {
            use std::io::Read;
            let _ = s.read_to_string(&mut out);
        }
        if let Some(p) = out.split("__DEVHUB_PATH__").nth(1).and_then(|r| r.split("__END__").next()) {
            let mut g = PATH.write().unwrap();
            let merged = merge(&g, std::env::split_paths(&OsString::from(p)).collect::<Vec<_>>());
            *g = merged;
        }
    });
}

/// True when an executable named `name` is on the search PATH (no shell).
pub fn on_path(name: &str) -> bool {
    let names: Vec<String> = if cfg!(windows) {
        vec![format!("{name}.exe"), format!("{name}.cmd"), format!("{name}.bat")]
    } else {
        vec![name.to_string()]
    };
    std::env::split_paths(&search_path()).any(|d| names.iter().any(|n| is_executable(&d.join(n))))
}

/// Full path of a native executable on the search PATH (`.exe` on Windows; no scripts).
pub fn which(name: &str) -> Option<PathBuf> {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    std::env::split_paths(&search_path()).map(|d| d.join(&file)).find(|p| is_executable(p))
}

/// What to give `Command::new` for a tool on the search PATH: always use this with
/// `.env("PATH", search_path())`. On macOS and Linux it is the full path. With a bare name and a
/// changed `PATH`, std has to `fork` before `exec`; on macOS the forked child can die (SIGKILL,
/// no output) when another thread is inside a system library's one-time setup at that moment. A
/// full path lets std use `posix_spawn`, which has no such step. Not found: the bare name, so
/// starting it fails with the usual error.
pub fn program(name: &str) -> PathBuf {
    if cfg!(windows) {
        return format!("{name}.exe").into();
    }
    which(name).filter(|p| p.is_absolute()).unwrap_or_else(|| name.into())
}

fn is_executable(p: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// The Claude Code program. An npm install on Windows puts only a `claude.cmd` on PATH; the program
/// it starts sits in the package next to it.
pub fn claude_exe() -> Option<PathBuf> {
    which("claude").or_else(|| {
        if !cfg!(windows) {
            return None;
        }
        std::env::split_paths(&search_path()).find_map(|d| npm_claude(&d))
    })
}

fn npm_claude(dir: &std::path::Path) -> Option<PathBuf> {
    let exe = dir.join("node_modules/@anthropic-ai/claude-code/bin/claude.exe");
    (dir.join("claude.cmd").is_file() && exe.is_file()).then_some(exe)
}

/// Claude Code is installed: the CLI is on PATH and `~/.claude` exists (same cheap check as before).
pub fn claude_installed() -> bool {
    claude_exe().is_some() && home().is_some_and(|h| h.join(".claude").is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_an_npm_claude() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(npm_claude(d.path()), None);
        std::fs::write(d.path().join("claude.cmd"), "").unwrap();
        assert_eq!(npm_claude(d.path()), None);
        let bin = d.path().join("node_modules/@anthropic-ai/claude-code/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("claude.exe"), "").unwrap();
        assert!(npm_claude(d.path()).is_some_and(|p| p.is_file()));
    }

    #[test]
    fn merges_once_keeping_order() {
        let m = merge(&OsString::from("/usr/bin:/bin"), vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/bin")]);
        #[cfg(unix)]
        assert_eq!(m, OsString::from("/usr/bin:/bin:/opt/homebrew/bin"));
        let _ = m;
        assert!(on_path(if cfg!(windows) { "cmd" } else { "sh" }));
        assert!(!on_path("definitely-not-a-tool-xyz"));
    }
}

