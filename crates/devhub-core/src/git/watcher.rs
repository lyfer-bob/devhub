//! Watches a repo's .git (and the common dir for worktrees). Only HEAD, refs and packed-refs
//! move the graph; index/object/lock churn is ignored. Debounced 250 ms.

use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::{RecursiveMode, Watcher};

use super::exec;

pub fn is_ref_change(rel: &str) -> bool {
    let f = rel.replace('\\', "/");
    // An undo point (refs/devhub) is not in the graph.
    if f.ends_with(".lock") || f.starts_with("refs/devhub") {
        return false;
    }
    f == "HEAD" || f == "packed-refs" || f.starts_with("refs/") || f == "refs"
}

async fn git_dirs(repo: &Path) -> Vec<PathBuf> {
    let Ok(out) = exec::run(repo, &["rev-parse", "--git-dir", "--git-common-dir"]).await else {
        return vec![];
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    for d in out.lines().filter(|l| !l.is_empty()) {
        let p = Path::new(d);
        let full = if p.is_absolute() { p.to_path_buf() } else { repo.join(p) };
        let full = full.canonicalize().unwrap_or(full);
        if !dirs.contains(&full) {
            dirs.push(full);
        }
    }
    dirs
}

/// Keeps the watchers alive while held; dropping it stops watching.
pub struct RepoWatch {
    _watchers: Vec<notify::RecommendedWatcher>,
    _task: tokio::task::JoinHandle<()>,
}

pub async fn watch(repo: &Path, on_change: impl Fn() + Send + 'static) -> RepoWatch {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let mut watchers = Vec::new();
    for dir in git_dirs(repo).await {
        let base = dir.clone();
        let tx = tx.clone();
        let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else { return };
            // Linux also reports reads. Our own `git` calls read the refs, so counting those
            // would refresh the page for ever.
            if ev.kind.is_access() {
                return;
            }
            let hit = ev.paths.is_empty()
                || ev.paths.iter().any(|p| {
                    p.strip_prefix(&base)
                        .map(|r| is_ref_change(&r.to_string_lossy()))
                        .unwrap_or(false)
                });
            if hit {
                let _ = tx.send(());
            }
        });
        if let Ok(mut w) = w {
            if w.watch(&dir, RecursiveMode::Recursive).is_ok() {
                watchers.push(w);
            }
        }
    }
    let task = tokio::spawn(async move {
        while rx.recv().await.is_some() {
            // Debounce: wait for a quiet 250 ms.
            loop {
                match tokio::time::timeout(Duration::from_millis(250), rx.recv()).await {
                    Ok(Some(())) => continue,
                    Ok(None) => return,
                    Err(_) => break,
                }
            }
            on_change();
        }
    });
    RepoWatch { _watchers: watchers, _task: task }
}

impl Drop for RepoWatch {
    fn drop(&mut self) {
        self._task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_changes() {
        for yes in ["HEAD", "packed-refs", "refs/heads/main", "refs\\heads\\x", "refs"] {
            assert!(is_ref_change(yes), "{yes}");
        }
        for no in ["index", "objects/ab/cd", "refs/heads/main.lock", "HEAD.lock", "logs/HEAD"] {
            assert!(!is_ref_change(no), "{no}");
        }
    }

    #[tokio::test]
    async fn reading_a_repo_is_not_a_change() {
        let tmp = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(tmp.path())
                .output()
                .unwrap();
            assert!(ok.status.success(), "{args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        // macOS still delivers events from just before the watch started.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let _w = watch(tmp.path(), move || {
            let _ = tx.send(());
        })
        .await;
        tokio::time::sleep(Duration::from_millis(800)).await;
        while rx.try_recv().is_ok() {}

        git(&["for-each-ref"]);
        git(&["log", "--all", "--oneline"]);
        let quiet = tokio::time::timeout(Duration::from_millis(1200), rx.recv()).await;
        assert!(quiet.is_err(), "reading refs counted as a change");

        git(&["branch", "two"]);
        let seen = tokio::time::timeout(Duration::from_secs(8), rx.recv()).await;
        assert!(seen.is_ok(), "a new branch was not noticed");
    }
}
