//! git and the other tools must start through `posix_spawn`, never `fork` + `exec`: on macOS a forked child of a
//! multi-threaded process can die before it becomes the tool. Its own test binary, because the
//! counter sees every fork in the process.
#![cfg(target_os = "macos")]

use std::sync::atomic::{AtomicUsize, Ordering};

use devhub_core::{git::exec, paths};

static FORKS: AtomicUsize = AtomicUsize::new(0);

extern "C" fn on_fork() {
    FORKS.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" {
    fn pthread_atfork(
        prepare: Option<extern "C" fn()>,
        parent: Option<extern "C" fn()>,
        child: Option<extern "C" fn()>,
    ) -> i32;
}

#[tokio::test]
async fn tools_start_without_fork() {
    // SAFETY: the handler only touches an atomic, which is allowed around a fork.
    assert_eq!(unsafe { pthread_atfork(Some(on_fork), None, None) }, 0);

    // The counter works: a bare name with a changed PATH makes std fork.
    let path = std::env::var_os("PATH").unwrap();
    assert!(std::process::Command::new("true").env("PATH", path).status().unwrap().success());
    assert_eq!(FORKS.swap(0, Ordering::SeqCst), 1);

    let dir = tempfile::tempdir().unwrap();
    let out = exec::run(dir.path(), &["--version"]).await.unwrap();
    assert!(out.starts_with("git version"), "{out}");
    assert_eq!(FORKS.load(Ordering::SeqCst), 0);

    // Same for a tool started the way gh, claude and node are.
    let mut c = std::process::Command::new(paths::program("true"));
    assert!(c.env("PATH", paths::search_path()).status().unwrap().success());
    assert_eq!(FORKS.load(Ordering::SeqCst), 0);
    assert_eq!(paths::program("no-such-tool"), std::path::Path::new("no-such-tool"));
}
