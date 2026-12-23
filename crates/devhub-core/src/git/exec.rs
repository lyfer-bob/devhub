//! Git is always run without a shell, with an explicit argv and an environment that blocks
//! prompts, pagers and optional lock files (a read-only viewer must never fight Claude Code or
//! the user's own git for `index.lock`).

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

#[derive(Debug, thiserror::Error)]
#[error("git {cmd} failed")]
pub struct GitError {
    pub cmd: String,
    pub stderr: String,
    pub code: Option<i32>,
}

const BASE_ARGS: &[&str] = &[
    "-c",
    "core.quotepath=off",
    "-c",
    "color.ui=false",
    "-c",
    "log.showSignature=false",
];

const KEEP_ENV: &[&str] = &[
    "PATH", "HOME", "USERPROFILE", "SYSTEMROOT", "TMPDIR", "TEMP", "TMP", "APPDATA", "LOCALAPPDATA",
];

pub fn command(cwd: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(crate::paths::program("git"));
    c.args(BASE_ARGS).args(args).current_dir(cwd).env_clear();
    for k in KEEP_ENV {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    c.env("PATH", crate::paths::search_path());
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: no console flashing on Windows.
        c.creation_flags(0x0800_0000);
    }
    c
}

pub struct Opts<'a> {
    pub allow_codes: &'a [i32],
    pub max_bytes: usize,
    pub timeout: Duration,
}

impl Default for Opts<'_> {
    fn default() -> Self {
        Self { allow_codes: &[], max_bytes: 64 * 1024 * 1024, timeout: Duration::from_secs(30) }
    }
}

/// Raw stdout bytes. Arguments are copied up front, so the future borrows nothing.
pub fn run_bytes(
    cwd: &Path,
    args: &[&str],
    opts: Opts<'_>,
) -> impl std::future::Future<Output = Result<Vec<u8>, GitError>> + Send + 'static {
    let cwd = cwd.to_path_buf();
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let allow: Vec<i32> = opts.allow_codes.to_vec();
    let (max_bytes, timeout) = (opts.max_bytes, opts.timeout);
    async move {
        let cmd_name = args.first().cloned().unwrap_or_default();
        let fail = |stderr: String, code| GitError { cmd: cmd_name.clone(), stderr, code };
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut c = command(&cwd, &argv);
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let out = match tokio::time::timeout(timeout, c.output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => return Err(fail(e.to_string(), None)),
            Err(_) => return Err(fail("timed out".into(), None)),
        };
        if out.stdout.len() > max_bytes {
            return Err(fail("output too large".into(), None));
        }
        let code = out.status.code();
        if !out.status.success() && !code.is_some_and(|c| allow.contains(&c)) {
            let mut err = String::from_utf8_lossy(&out.stderr).into_owned();
            err.truncate(2000);
            if err.trim().is_empty() && code.is_none() {
                // Killed by a signal: git said nothing, so say how it ended.
                err = out.status.to_string();
            }
            return Err(fail(err, code));
        }
        Ok(out.stdout)
    }
}

pub fn run(
    cwd: &Path,
    args: &[&str],
) -> impl std::future::Future<Output = Result<String, GitError>> + Send + 'static {
    run_opts(cwd, args, Opts::default())
}

pub fn run_opts(
    cwd: &Path,
    args: &[&str],
    opts: Opts<'_>,
) -> impl std::future::Future<Output = Result<String, GitError>> + Send + 'static {
    let f = run_bytes(cwd, args, opts);
    async move { Ok(String::from_utf8_lossy(&f.await?).into_owned()) }
}

pub fn run_allow(
    cwd: &Path,
    args: &[&str],
    codes: &[i32],
) -> impl std::future::Future<Output = Result<String, GitError>> + Send + 'static {
    run_opts(cwd, args, Opts { allow_codes: codes, ..Default::default() })
}
