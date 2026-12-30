//! Streams `git log --all --topo-order` once and keeps the parsed rows in memory. Pages are served
//! as soon as enough rows have arrived (the first page never waits for the whole history).
//! A new stream (new `gen`) replaces it when the .git watcher sees refs move.

use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::sync::Notify;

use super::exec;
use super::parse::{parse_log_record, LOG_FORMAT};

static GEN: AtomicU64 = AtomicU64::new(0);

/// Repos at least this big get a commit-graph if they have none (see `ensure_commit_graph`).
const GRAPH_MIN_COMMITS: usize = 1000;

/// Without a commit-graph, `git log --topo-order` walks the whole history before it prints the
/// first commit (50k commits: ~200 ms on a fast Mac, over a second on a slow PC). With one, the
/// first rows come ~3x sooner. Git writes it itself during `git gc` / `git maintenance`, but many
/// clones never get one, so DevHub writes it once, after the log is read. It is a cache file under
/// `.git/objects/info/` (no commits, refs or index change), and `core.commitGraph=false` is honoured.
pub async fn ensure_commit_graph(cwd: &Path) {
    let off = exec::run_allow(cwd, &["config", "--type=bool", "--get", "core.commitGraph"], &[1]).await;
    if off.is_ok_and(|v| v.trim() == "false") {
        return;
    }
    for name in ["objects/info/commit-graph", "objects/info/commit-graphs/commit-graph-chain"] {
        let Ok(p) = exec::run(cwd, &["rev-parse", "--git-path", name]).await else { return };
        let p = Path::new(p.trim());
        if (if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) }).exists() {
            return;
        }
    }
    let opts = exec::Opts { timeout: std::time::Duration::from_secs(120), ..Default::default() };
    let _ = exec::run_opts(cwd, &["commit-graph", "write", "--reachable"], opts).await;
}

#[derive(Default)]
struct State {
    commits: Vec<Value>,
    done: bool,
    error: Option<String>,
}

pub struct LogStream {
    pub gen: u64,
    state: Mutex<State>,
    notify: Notify,
    cancel: tokio_util::sync::CancellationToken,
}

impl LogStream {
    pub fn start(cwd: &Path) -> Arc<Self> {
        let me = Arc::new(Self {
            gen: GEN.fetch_add(1, Ordering::SeqCst) + 1,
            state: Mutex::new(State::default()),
            notify: Notify::new(),
            cancel: tokio_util::sync::CancellationToken::new(),
        });
        let mut cmd = exec::command(cwd, &["log", super::service::NO_UNDO, "--all", "--topo-order", LOG_FORMAT]);
        let cwd = cwd.to_path_buf();
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let s = me.clone();
        tokio::spawn(async move {
            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    s.finish(Some(e.to_string()));
                    return;
                }
            };
            let mut out = child.stdout.take().unwrap();
            let mut err = child.stderr.take().unwrap();
            let err_task = tokio::spawn(async move {
                let mut b = Vec::new();
                let _ = err.read_to_end(&mut b).await;
                String::from_utf8_lossy(&b).into_owned()
            });
            let mut buf: Vec<u8> = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let n = tokio::select! {
                    _ = s.cancel.cancelled() => { let _ = child.kill().await; return; }
                    r = out.read(&mut chunk) => r.unwrap_or(0),
                };
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                let mut rows = Vec::new();
                while let Some(i) = buf.iter().position(|b| *b == 0x1e) {
                    let rec: Vec<u8> = buf.drain(..=i).collect();
                    if let Some(c) = parse_log_record(&String::from_utf8_lossy(&rec[..rec.len() - 1])) {
                        rows.push(c);
                    }
                }
                if !rows.is_empty() {
                    s.state.lock().unwrap().commits.extend(rows);
                    s.notify.notify_waiters();
                }
            }
            if let Some(c) = parse_log_record(&String::from_utf8_lossy(&buf)) {
                s.state.lock().unwrap().commits.push(c);
            }
            let status = child.wait().await.ok();
            let stderr = err_task.await.unwrap_or_default();
            let failed = status.is_some_and(|st| !st.success())
                && !stderr.contains("does not have any commits")
                && !stderr.contains("bad default revision");
            let count = s.state.lock().unwrap().commits.len();
            s.finish(failed.then(|| format!("git log failed: {}", stderr.chars().take(300).collect::<String>())));
            if !failed && count >= GRAPH_MIN_COMMITS {
                ensure_commit_graph(&cwd).await;
            }
        });
        me
    }

    fn finish(&self, error: Option<String>) {
        let mut st = self.state.lock().unwrap();
        st.done = true;
        st.error = error;
        drop(st);
        self.notify.notify_waiters();
    }

    /// `(commits, done)` for one page; waits until enough rows arrived or the log ended.
    pub async fn page(&self, skip: usize, limit: usize) -> Result<(Vec<Value>, bool), String> {
        loop {
            let notified = self.notify.notified();
            {
                let st = self.state.lock().unwrap();
                if st.done || st.commits.len() >= skip + limit {
                    if let Some(e) = &st.error {
                        return Err(e.clone());
                    }
                    let end = (skip + limit).min(st.commits.len());
                    let rows = st.commits.get(skip.min(end)..end).unwrap_or(&[]).to_vec();
                    let done = st.done && skip + limit >= st.commits.len();
                    return Ok((rows, done));
                }
            }
            notified.await;
        }
    }

    pub fn dispose(&self) {
        self.cancel.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        for i in 0..3 {
            git(d.path(), &["commit", "-q", "--allow-empty", "-m", &format!("c{i}")]);
        }
        d
    }

    #[tokio::test]
    async fn writes_a_commit_graph_once_and_honours_the_setting() {
        let graph = |d: &Path| d.join(".git/objects/info/commit-graph");
        let d = repo();
        assert!(!graph(d.path()).exists());
        ensure_commit_graph(d.path()).await;
        assert!(graph(d.path()).exists(), "written");
        let before = std::fs::metadata(graph(d.path())).unwrap().modified().unwrap();
        ensure_commit_graph(d.path()).await;
        assert_eq!(std::fs::metadata(graph(d.path())).unwrap().modified().unwrap(), before, "not rewritten");

        let off = repo();
        git(off.path(), &["config", "core.commitGraph", "false"]);
        ensure_commit_graph(off.path()).await;
        assert!(!graph(off.path()).exists(), "core.commitGraph=false is honoured");
    }
}
