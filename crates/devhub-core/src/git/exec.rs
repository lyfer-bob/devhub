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
    // A repo's own `.git/config` can name programs for git to run. A clone does not bring that file,
    // but a zip or a shared folder does, and looking at a repo must not run anything from it.
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.alternateRefsCommand=",
    // For the fetch a partial clone does by itself (see `command`).
    "-c",
    "gc.auto=0",
    "-c",
    "maintenance.auto=false",
    "-c",
    "http.saveCookies=false",
    "-c",
    "credential.helper=",
];

/// The sign-in programs of the user's own git settings, put back after the reset above. Read once.
fn own_settings() -> &'static (Vec<String>, String) {
    static OWN: std::sync::OnceLock<(Vec<String>, String)> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        let args = ["config", "--global", "--includes", "-z", "--get-regexp", r"^(credential(\..*)?\.helper|core\.sshcommand)$"];
        let out = bare(&std::env::temp_dir(), &args).into_std().output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let (mut helpers, mut ssh) = (vec![], "ssh -oBatchMode=yes".to_string());
        for (key, value) in text.split('\0').filter_map(|e| e.split_once('\n')) {
            if key == "core.sshcommand" {
                ssh = value.to_string();
            } else if !key.contains('=') {
                helpers.extend(["-c".to_string(), format!("{key}={value}")]);
            }
        }
        (helpers, ssh)
    })
}

const KEEP_ENV: &[&str] = &[
    "PATH", "HOME", "USERPROFILE", "SYSTEMROOT", "TMPDIR", "TEMP", "TMP", "APPDATA", "LOCALAPPDATA",
];

pub fn command(cwd: &Path, args: &[&str]) -> Command {
    let (helpers, ssh) = own_settings();
    let all: Vec<&str> = BASE_ARGS.iter().copied().chain(helpers.iter().map(String::as_str)).chain(args.iter().copied()).collect();
    let mut c = bare(cwd, &all);
    // A partial clone fetches missing objects by itself: only from a real server (a local path or
    // `ext::` would start a program the repo names), signing in the way the user's own git does.
    c.env("GIT_ALLOW_PROTOCOL", "https:http:ssh").env("GIT_SSH_COMMAND", ssh).env("GIT_ASKPASS", "");
    c
}

/// `git clone` into the empty folder `dest`. No repo is involved yet, so all of the user's own git
/// settings apply (sign-in helpers, proxy); the GitHub CLI login is tried after them.
pub fn clone_command(cwd: &Path, url: &str, dest: &Path) -> Command {
    let mut c = bare(cwd, &[
        "-c", "credential.https://github.com.helper=!gh auth git-credential",
        // A dead line ends the clone after a minute.
        "-c", "http.lowSpeedLimit=100", "-c", "http.lowSpeedTime=60",
        "clone", "--progress", "--no-recurse-submodules", "--", url,
    ]);
    c.arg(dest).env_remove("GIT_CONFIG_NOSYSTEM");
    for k in ["SSH_AUTH_SOCK", "HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy"] {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    // `http` only reaches this computer (`clone::parse`); a redirect may not leave https.
    let protocols = if url.starts_with("http://") { "http" } else { "https:ssh" };
    c.env("GIT_ALLOW_PROTOCOL", protocols).env("GIT_SSH_COMMAND", &own_settings().1).env("GIT_ASKPASS", "");
    c
}

fn bare(cwd: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(crate::paths::program("git"));
    c.args(args).current_dir(cwd).env_clear();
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
            err.truncate((0..=2000.min(err.len())).rev().find(|i| err.is_char_boundary(*i)).unwrap_or(0));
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
