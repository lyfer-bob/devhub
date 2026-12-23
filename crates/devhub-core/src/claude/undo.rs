//! Undo points: before Claude runs a git command that changes the repository (reset, rebase,
//! checkout, clean…), DevHub records the repository's state so the user can put it back.
//!
//! A point is one commit object kept under `refs/devhub/undo/`, made without touching the work
//! tree or the real index: its tree is the work tree (tracked + untracked, `.gitignore` honoured),
//! its parent is HEAD, and its message holds HEAD, the branch, every branch/tag and the staged
//! tree as JSON. Only the newest points are kept.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

const REF_DIR: &str = "refs/devhub/undo/";
const KEEP: usize = 30;
const HEADER: &str = "devhub undo point";

fn git(cwd: &Path, args: &[&str], index: Option<&Path>) -> Result<String, String> {
    let mut c = Command::new("git");
    c.current_dir(cwd)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .env("GIT_AUTHOR_NAME", "DevHub")
        .env("GIT_AUTHOR_EMAIL", "devhub@localhost")
        .env("GIT_COMMITTER_NAME", "DevHub")
        .env("GIT_COMMITTER_EMAIL", "devhub@localhost");
    if let Some(i) = index {
        c.env("GIT_INDEX_FILE", i);
    }
    let out = c.output().map_err(|e| crate::tr!("Cannot run git: {e}", "เรียก git ไม่ได้: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(crate::tr!("git {} failed: {}", "git {} ไม่สำเร็จ: {}", args.first().unwrap_or(&""), err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}

fn git_path(top: &Path, name: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(git(top, &["rev-parse", "--git-path", name], None)?);
    Ok(if p.is_absolute() { p } else { top.join(p) })
}

pub fn is_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Record the repository at `cwd`. Returns the point's id (a commit hash).
pub fn snapshot(cwd: &Path) -> Result<String, String> {
    let top = PathBuf::from(git(cwd, &["rev-parse", "--show-toplevel"], None)?);
    let head = git(&top, &["rev-parse", "-q", "--verify", "HEAD^{commit}"], None).map_err(|_| crate::i18n::t("The repo has no commits yet", "repo ยังไม่มี commit").to_string())?;
    let branch = git(&top, &["symbolic-ref", "-q", "HEAD"], None).ok().filter(|s| !s.is_empty());
    let refs: Vec<Value> = git(&top, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/heads", "refs/tags"], None)?
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(o, n)| json!([o, n])))
        .collect();
    // Staged state (fails while a merge has conflicts: then staged changes are not kept).
    let staged = git(&top, &["write-tree"], None).ok();

    // The work tree, through a copy of the index so the real one is untouched and unchanged
    // files need no re-hashing.
    let index = git_path(&top, "index")?;
    let tmp = git_path(&top, &format!("devhub-undo-index-{}", uuid::Uuid::new_v4().simple()))?;
    let result = (|| {
        if index.exists() {
            std::fs::copy(&index, &tmp).map_err(|e| crate::tr!("Cannot copy the index: {e}", "คัดลอก index ไม่ได้: {e}"))?;
            // Keep the index's mtime: git compares it with each entry's mtime to spot files
            // changed in the same second ("racily clean"). A fresh mtime would hide them, and a
            // file edited right after a commit would be missing from the point. macOS's copy keeps
            // the mtime already; Linux and Windows do not.
            let mtime = std::fs::metadata(&index).and_then(|m| m.modified());
            let kept = mtime.and_then(|t| std::fs::File::options().write(true).open(&tmp)?.set_modified(t));
            kept.map_err(|e| crate::tr!("Cannot copy the index: {e}", "คัดลอก index ไม่ได้: {e}"))?;
        } else {
            git(&top, &["read-tree", "HEAD"], Some(&tmp))?;
        }
        git(&top, &["add", "-A", "--", "."], Some(&tmp))?;
        git(&top, &["write-tree"], Some(&tmp))
    })();
    let _ = std::fs::remove_file(&tmp);
    let tree = result?;

    let meta = json!({ "v": 1, "head": head, "branch": branch, "staged": staged, "refs": refs });
    let msg = format!("{HEADER}\n\n{meta}");
    let id = git(&top, &["commit-tree", &tree, "-p", &head, "-m", &msg], None)?;
    git(&top, &["update-ref", &format!("{REF_DIR}{id}"), &id], None)?;
    prune(&top);
    Ok(id)
}

/// Keep the newest `KEEP` points.
fn prune(top: &Path) {
    let Ok(list) = git(top, &["for-each-ref", "--sort=-committerdate", "--format=%(refname)", REF_DIR], None) else { return };
    for r in list.lines().skip(KEEP) {
        let _ = git(top, &["update-ref", "-d", r], None);
    }
}

/// Put the repository back to point `id`: branches, tags, HEAD, the staged state and the work
/// tree. Files created after the point and never tracked are left alone. A new point is taken
/// first, so the undo can itself be undone; its id is returned.
pub fn restore(cwd: &Path, id: &str) -> Result<Option<String>, String> {
    if !is_id(id) {
        return Err(crate::i18n::t("Invalid undo id", "undo id ไม่ถูกต้อง").into());
    }
    let top = PathBuf::from(git(cwd, &["rev-parse", "--show-toplevel"], None)?);
    git(&top, &["rev-parse", "-q", "--verify", &format!("{REF_DIR}{id}")], None).map_err(|_| crate::i18n::t("Undo point not found (it may have been removed)", "ไม่พบจุด undo นี้ (อาจถูกลบไปแล้ว)").to_string())?;
    let body = git(&top, &["cat-file", "commit", id], None)?;
    let meta: Value = body
        .split_once(&format!("{HEADER}\n\n"))
        .and_then(|(_, j)| serde_json::from_str(j.trim()).ok())
        .ok_or(crate::i18n::t("Cannot read this undo point", "จุด undo นี้อ่านไม่ได้"))?;
    let head = meta["head"].as_str().filter(|h| is_id(h)).ok_or(crate::i18n::t("Cannot read this undo point", "จุด undo นี้อ่านไม่ได้"))?;

    let redo = snapshot(&top).ok();

    // Leave any half-done rebase / merge / cherry-pick first.
    for (state, cmd) in [("rebase-merge", "rebase"), ("rebase-apply", "rebase"), ("MERGE_HEAD", "merge"), ("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert")] {
        if git_path(&top, state).is_ok_and(|p| p.exists()) {
            let _ = git(&top, &[cmd, "--abort"], None);
        }
    }
    for r in meta["refs"].as_array().into_iter().flatten() {
        if let (Some(oid), Some(name)) = (r[0].as_str(), r[1].as_str()) {
            if is_id(oid) && (name.starts_with("refs/heads/") || name.starts_with("refs/tags/")) {
                git(&top, &["update-ref", name, oid], None)?;
            }
        }
    }
    match meta["branch"].as_str().filter(|b| b.starts_with("refs/heads/")) {
        Some(b) => git(&top, &["symbolic-ref", "HEAD", b], None)?,
        None => git(&top, &["update-ref", "--no-deref", "HEAD", head], None)?,
    };
    // Work tree = the point's tree; then the index = what was staged.
    git(&top, &["read-tree", "--reset", "-u", &format!("{id}^{{tree}}")], None)?;
    match meta["staged"].as_str().filter(|t| is_id(t)) {
        Some(t) => git(&top, &["read-tree", t], None)?,
        None => git(&top, &["read-tree", "HEAD"], None)?,
    };
    Ok(redo)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, args: &[&str]) -> String {
        git(dir, args, None).unwrap()
    }

    #[test]
    fn snapshot_and_restore_a_repo() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        sh(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join(".gitignore"), "ignored.txt\n").unwrap();
        std::fs::write(p.join("a.txt"), "one\n").unwrap();
        sh(p, &["add", "."]);
        sh(p, &["commit", "-q", "-m", "first"]);
        std::fs::write(p.join("a.txt"), "two\n").unwrap();
        sh(p, &["commit", "-q", "-am", "second"]);
        let second = sh(p, &["rev-parse", "HEAD"]);
        // Uncommitted work: a staged change, an unstaged change, an untracked and an ignored file.
        std::fs::write(p.join("staged.txt"), "s\n").unwrap();
        sh(p, &["add", "staged.txt"]);
        std::fs::write(p.join("a.txt"), "two + wip\n").unwrap();
        std::fs::write(p.join("new.txt"), "untracked\n").unwrap();
        std::fs::write(p.join("ignored.txt"), "keep me\n").unwrap();
        let before = sh(p, &["status", "--porcelain"]);

        let id = snapshot(p).unwrap();
        assert!(is_id(&id));
        assert_eq!(before, sh(p, &["status", "--porcelain"]), "taking a point changes nothing");

        // What an agent might do.
        sh(p, &["reset", "-q", "--hard", "HEAD~1"]);
        sh(p, &["clean", "-qfd"]);
        sh(p, &["checkout", "-q", "-b", "other"]);
        sh(p, &["branch", "-q", "-D", "main"]);
        assert!(!p.join("new.txt").exists());

        let redo = restore(p, &id).unwrap();
        assert!(redo.is_some());
        assert_eq!(sh(p, &["rev-parse", "HEAD"]), second);
        assert_eq!(sh(p, &["symbolic-ref", "HEAD"]), "refs/heads/main");
        assert_eq!(std::fs::read_to_string(p.join("a.txt")).unwrap(), "two + wip\n");
        assert_eq!(std::fs::read_to_string(p.join("new.txt")).unwrap(), "untracked\n");
        assert_eq!(std::fs::read_to_string(p.join("ignored.txt")).unwrap(), "keep me\n");
        assert_eq!(sh(p, &["status", "--porcelain"]), before, "staged / unstaged / untracked as they were");

        // The undo itself can be undone.
        restore(p, &redo.unwrap()).unwrap();
        assert_eq!(sh(p, &["rev-parse", "--abbrev-ref", "HEAD"]), "other");
    }

    #[test]
    fn refuses_bad_ids_and_non_repos() {
        let d = tempfile::tempdir().unwrap();
        assert!(snapshot(d.path()).is_err());
        assert!(restore(d.path(), "../../etc").is_err());
        assert!(restore(d.path(), &"a".repeat(40)).is_err());
        sh(d.path(), &["init", "-q"]);
        assert!(snapshot(d.path()).is_err(), "no commit yet");
    }

    #[test]
    fn keeps_only_the_newest() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        sh(p, &["init", "-q"]);
        std::fs::write(p.join("a"), "1").unwrap();
        sh(p, &["add", "."]);
        sh(p, &["commit", "-q", "-m", "x"]);
        for i in 0..KEEP + 3 {
            std::fs::write(p.join("a"), i.to_string()).unwrap();
            snapshot(p).unwrap();
        }
        assert_eq!(sh(p, &["for-each-ref", REF_DIR]).lines().count(), KEEP);
    }

    #[test]
    fn a_file_changed_in_the_same_second_as_the_index_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path();
        sh(p, &["init", "-q", "-b", "main"]);
        std::fs::write(p.join("a.txt"), "limit = 6\n").unwrap();
        sh(p, &["add", "."]);
        sh(p, &["commit", "-q", "-m", "one"]);
        // Linux builds of git compare ctime only to the second; ignore it so every OS takes the
        // same path.
        sh(p, &["config", "core.trustctime", "false"]);
        // Same size, same mtime as the index entry, and an index written at that moment: only
        // git's racy-clean check can see the change.
        let file = std::fs::File::options().write(true).open(p.join("a.txt")).unwrap();
        let t = file.metadata().unwrap().modified().unwrap();
        std::fs::write(p.join("a.txt"), "limit = 7\n").unwrap();
        file.set_modified(t).unwrap();
        std::fs::File::options().write(true).open(p.join(".git/index")).unwrap().set_modified(t).unwrap();
        let id = snapshot(p).unwrap();
        assert_eq!(sh(p, &["show", &format!("{id}:a.txt")]), "limit = 7");
    }
}
