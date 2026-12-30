//! Read-only git queries through the `git` CLI.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{json, Value};

use super::exec::{self, GitError, Opts};
use super::parse::{self, LOG_FORMAT};
use super::Error;

pub const PAGE_SIZE: usize = 1000;
pub const MAX_FILES_PER_COMMIT: usize = 3000;
pub const MAX_BLOB_BYTES: usize = 1_500_000;
pub const MAX_SEARCH_RESULTS: usize = 500;
pub const MAX_COMPARE_COMMITS: usize = 2000;
pub const MAX_FILE_HISTORY: usize = 1000;
pub const MAX_TREE_PATHS: usize = 50_000;

const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

pub async fn resolve_commit(cwd: &Path, rev: &str) -> Result<String, Error> {
    let spec = format!("{rev}^{{commit}}");
    let out = exec::run_allow(cwd, &["rev-parse", "--verify", "--quiet", "--end-of-options", &spec], &[1]).await?;
    let sha = out.trim();
    if sha.is_empty() {
        return Err(Error::BadRequest(format!("unknown revision {rev}")));
    }
    Ok(sha.to_string())
}

pub async fn refs(cwd: &Path) -> Result<Value, Error> {
    let fmt = [
        "%(refname)", "%(objectname)", "%(*objectname)", "%(upstream:short)",
        "%(upstream:track,nobracket)", "%(committerdate:unix)", "%(*committerdate:unix)",
        "%(HEAD)", "%(symref)",
    ]
    .join("%1f");
    let fmt_arg = format!("--format={fmt}");
    let (out, head, head_branch, origin_head) = tokio::try_join!(
        exec::run(cwd, &["for-each-ref", &fmt_arg, "refs/heads", "refs/remotes", "refs/tags"]),
        exec::run_allow(cwd, &["rev-parse", "--verify", "--quiet", "HEAD"], &[1, 128]),
        exec::run_allow(cwd, &["symbolic-ref", "--quiet", "--short", "HEAD"], &[1, 128]),
        exec::run_allow(cwd, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"], &[1, 128]),
    )?;
    let mut refs: Vec<Value> = Vec::new();
    for line in out.split('\n') {
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\x1f').collect();
        let g = |i: usize| f.get(i).copied().unwrap_or("");
        let (refname, obj, peeled, upstream, track, date, peeled_date, headmark, symref) =
            (g(0), g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8));
        if refname.is_empty() || obj.is_empty() || !symref.is_empty() {
            continue;
        }
        let kind = if refname.starts_with("refs/heads/") {
            "head"
        } else if refname.starts_with("refs/tags/") {
            "tag"
        } else {
            "remote"
        };
        let name = ["refs/heads/", "refs/tags/", "refs/remotes/"]
            .iter()
            .find_map(|p| refname.strip_prefix(p))
            .unwrap_or(refname);
        let t = if kind == "head" && !upstream.is_empty() {
            parse::parse_track(track)
        } else {
            parse::Track { ahead: None, behind: None, gone: false }
        };
        let d = if peeled_date.is_empty() { date } else { peeled_date };
        refs.push(json!({
            "name": name,
            "kind": kind,
            "sha": if peeled.is_empty() { obj } else { peeled },
            "current": headmark == "*",
            "upstream": if upstream.is_empty() { Value::Null } else { json!(upstream) },
            "ahead": t.ahead,
            "behind": t.behind,
            "upstreamGone": t.gone,
            "merged": false,
            "date": d.trim().parse::<i64>().unwrap_or(0),
        }));
    }
    let local: HashSet<String> = refs
        .iter()
        .filter(|r| r["kind"] == "head")
        .map(|r| r["name"].as_str().unwrap_or("").to_string())
        .collect();
    let from_origin = origin_head.trim().trim_start_matches("origin/").to_string();
    let default_branch = if !from_origin.is_empty() && local.contains(&from_origin) {
        Some(from_origin)
    } else {
        ["main", "master", "develop"].iter().find(|n| local.contains(**n)).map(|s| s.to_string())
    };
    if let Some(db) = &default_branch {
        let merged_arg = format!("--merged=refs/heads/{db}");
        let merged = exec::run(cwd, &["for-each-ref", "--format=%(refname:short)", &merged_arg, "refs/heads"]).await?;
        let set: HashSet<&str> = merged.split('\n').filter(|s| !s.is_empty()).collect();
        for r in refs.iter_mut() {
            if r["kind"] == "head" && r["name"] != json!(db) {
                let n = r["name"].as_str().unwrap_or("").to_string();
                r["merged"] = json!(set.contains(n.as_str()));
            }
        }
    }
    let opt = |s: &str| if s.trim().is_empty() { Value::Null } else { json!(s.trim()) };
    Ok(json!({
        "refs": refs,
        "head": opt(&head),
        "headBranch": opt(&head_branch),
        "defaultBranch": default_branch,
    }))
}

async fn diff_files(cwd: &Path, from: &str, to: &str) -> Result<(Vec<Value>, bool), Error> {
    let common = ["-r", "-M", "-z", "--no-commit-id", "--end-of-options", from, to];
    let mut a = vec!["diff-tree", "--name-status"];
    a.extend_from_slice(&common);
    let mut b = vec!["diff-tree", "--numstat"];
    b.extend_from_slice(&common);
    let (ns, nm) = tokio::try_join!(exec::run(cwd, &a), exec::run(cwd, &b))?;
    let mut files = parse::parse_file_changes(&ns, &nm);
    let truncated = files.len() > MAX_FILES_PER_COMMIT;
    files.truncate(MAX_FILES_PER_COMMIT);
    Ok((files, truncated))
}

pub async fn commit(cwd: &Path, rev: &str) -> Result<Value, Error> {
    let sha = resolve_commit(cwd, rev).await?;
    let out = exec::run(
        cwd,
        &["show", "-s", "--format=%H%x1f%P%x1f%an%x1f%ae%x1f%at%x1f%cn%x1f%ct%x1f%B", "--end-of-options", &sha],
    )
    .await?;
    let f: Vec<&str> = out.split('\x1f').collect();
    let g = |i: usize| f.get(i).copied().unwrap_or("");
    let parents: Vec<&str> = g(1).split(' ').filter(|s| !s.is_empty()).collect();
    let base = parents.first().map(|s| s.to_string());
    let body = if f.len() > 7 { f[7..].join("\x1f") } else { String::new() };
    let (files, truncated) = diff_files(cwd, base.as_deref().unwrap_or(EMPTY_TREE), &sha).await?;
    Ok(json!({
        "sha": if g(0).is_empty() { sha.as_str() } else { g(0) },
        "parents": parents,
        "author": g(2),
        "authorEmail": g(3),
        "authorTime": parse::num(g(4)),
        "committer": g(5),
        "committerTime": parse::num(g(6)),
        "message": body.trim_end_matches('\n'),
        "base": base,
        "files": files,
        "filesTruncated": truncated,
    }))
}

async fn read_blob(cwd: &Path, rev: Option<&str>, path: Option<&str>) -> Result<Value, Error> {
    let none = json!({ "text": null, "binary": false, "tooLarge": false, "size": 0 });
    let (Some(rev), Some(path)) = (rev, path) else { return Ok(none) };
    let spec = format!("{rev}:{path}");
    let size_out = exec::run_allow(cwd, &["cat-file", "-s", &spec], &[128]).await?;
    let Ok(size) = size_out.trim().parse::<usize>() else { return Ok(none) };
    if size > MAX_BLOB_BYTES {
        return Ok(json!({ "text": null, "binary": false, "tooLarge": true, "size": size }));
    }
    let buf = exec::run_bytes(
        cwd,
        &["cat-file", "blob", &spec],
        Opts { max_bytes: MAX_BLOB_BYTES + 1024, ..Default::default() },
    )
    .await?;
    let binary = buf[..buf.len().min(8000)].contains(&0);
    let text = if binary { Value::Null } else { json!(String::from_utf8_lossy(&buf)) };
    Ok(json!({ "text": text, "binary": binary, "tooLarge": false, "size": size }))
}

pub async fn file_pair(
    cwd: &Path,
    from: Option<&str>,
    to: &str,
    path: &str,
    old_path: Option<&str>,
) -> Result<Value, Error> {
    let from_sha = match from {
        Some(f) => Some(resolve_commit(cwd, f).await?),
        None => None,
    };
    let to_sha = resolve_commit(cwd, to).await?;
    let (o, n) = tokio::try_join!(
        read_blob(cwd, from_sha.as_deref(), Some(old_path.unwrap_or(path))),
        read_blob(cwd, Some(&to_sha), Some(path)),
    )?;
    Ok(json!({ "old": o, "new": n }))
}

pub async fn compare(cwd: &Path, base: &str, head: &str) -> Result<Value, Error> {
    let (b, h) = tokio::try_join!(resolve_commit(cwd, base), resolve_commit(cwd, head))?;
    let mb = exec::run_allow(cwd, &["merge-base", "--end-of-options", &b, &h], &[1]).await?;
    let mb = mb.trim().to_string();
    let n = format!("-n{}", MAX_COMPARE_COMMITS + 1);
    let range = format!("{b}..{h}");
    let behind_range = format!("{h}..{b}");
    let (log_out, behind_out) = tokio::try_join!(
        exec::run(cwd, &["log", "--topo-order", &n, LOG_FORMAT, "--end-of-options", &range]),
        exec::run(cwd, &["rev-list", "--count", "--end-of-options", &behind_range]),
    )?;
    let mut all = parse::parse_log(&log_out);
    let (files, truncated) = diff_files(cwd, if mb.is_empty() { EMPTY_TREE } else { &mb }, &h).await?;
    let more = all.len() > MAX_COMPARE_COMMITS;
    all.truncate(MAX_COMPARE_COMMITS);
    Ok(json!({
        "base": b,
        "head": h,
        "mergeBase": if mb.is_empty() { Value::Null } else { json!(mb) },
        "commits": all,
        "behind": behind_out.trim().parse::<i64>().unwrap_or(0),
        "files": files,
        "truncated": truncated || more,
    }))
}

pub async fn file_history(cwd: &Path, rev: &str, path: &str) -> Result<Value, Error> {
    let sha = resolve_commit(cwd, rev).await?;
    let n = format!("-n{MAX_FILE_HISTORY}");
    let out = exec::run(
        cwd,
        &["log", "--follow", &n, "--name-only", "--format=%x1d%H%x1f%P%x1f%an%x1f%at%x1f%s%x1e", "--end-of-options", &sha, "--", path],
    )
    .await?;
    let mut res = Vec::new();
    for rec in out.split('\x1d') {
        if rec.trim().is_empty() {
            continue;
        }
        let (head, rest) = rec.split_once('\x1e').unwrap_or((rec, ""));
        let f: Vec<&str> = head.split('\x1f').collect();
        let g = |i: usize| f.get(i).copied().unwrap_or("");
        if g(0).is_empty() {
            continue;
        }
        let parents: Vec<&str> = if g(1).is_empty() { vec![] } else { g(1).split(' ').collect() };
        let file = rest.split('\n').find(|l| !l.trim().is_empty()).unwrap_or(path);
        res.push(json!({
            "commit": [g(0), parents, g(2), parse::num(g(3)), g(4)],
            "path": file.trim(),
        }));
    }
    Ok(Value::Array(res))
}

pub async fn blame(cwd: &Path, rev: &str, path: &str) -> Result<Value, Error> {
    let sha = resolve_commit(cwd, rev).await?;
    let spec = format!("{sha}:{path}");
    let size = exec::run_allow(cwd, &["cat-file", "-s", &spec], &[128]).await?;
    let Ok(size) = size.trim().parse::<usize>() else {
        return Err(Error::BadRequest("file not found at this commit".into()));
    };
    if size > MAX_BLOB_BYTES {
        return Ok(json!({ "commits": {}, "lines": [], "tooLarge": true }));
    }
    let out = exec::run(cwd, &["blame", "--no-textconv", "--porcelain", &sha, "--", path]).await?;
    let (commits, lines) = parse::parse_blame_porcelain(&out);
    Ok(json!({ "commits": commits, "lines": lines, "tooLarge": false }))
}

pub async fn tree(cwd: &Path, rev: &str) -> Result<Value, Error> {
    let sha = resolve_commit(cwd, rev).await?;
    let out = exec::run(cwd, &["ls-tree", "-r", "-z", "--name-only", "--end-of-options", &sha]).await?;
    let mut paths: Vec<&str> = out.split('\0').filter(|s| !s.is_empty()).collect();
    let truncated = paths.len() > MAX_TREE_PATHS;
    paths.truncate(MAX_TREE_PATHS);
    Ok(json!({ "paths": paths, "truncated": truncated }))
}

/// Undo points (`claude/undo.rs`) are commits too, but not the user's: kept out of `--all`.
pub const NO_UNDO: &str = "--exclude=refs/devhub/*";

/// Search all branches. Text is matched literally (-F), never as a regex.
pub async fn search(cwd: &Path, field: &str, q: &str) -> Result<Value, Error> {
    let n = format!("-n{}", MAX_SEARCH_RESULTS + 1);
    let empty = json!({ "commits": [], "truncated": false });
    let args: Vec<String> = match field {
        "message" => vec!["log".into(), NO_UNDO.into(), "--all".into(), n, "-i".into(), "-F".into(), format!("--grep={q}"), LOG_FORMAT.into()],
        "author" => vec!["log".into(), NO_UNDO.into(), "--all".into(), n, "-i".into(), "-F".into(), format!("--author={q}"), LOG_FORMAT.into()],
        "path" => {
            let clean: String = q.chars().filter(|c| !"*?[]\\".contains(*c)).collect();
            vec!["log".into(), NO_UNDO.into(), "--all".into(), n, LOG_FORMAT.into(), "--".into(), format!(":(icase,glob)**/*{clean}*")]
        }
        "sha" => {
            if !(4..=64).contains(&q.len()) || !q.chars().all(|c| c.is_ascii_hexdigit()) {
                return Ok(empty);
            }
            match resolve_commit(cwd, &q.to_ascii_lowercase()).await {
                Ok(sha) => vec!["log".into(), "-n1".into(), LOG_FORMAT.into(), "--end-of-options".into(), sha],
                Err(Error::BadRequest(_)) | Err(Error::Git(_)) => return Ok(empty),
                Err(e) => return Err(e),
            }
        }
        _ => return Err(Error::BadRequest("invalid search".into())),
    };
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut all = parse::parse_log(&exec::run(cwd, &argv).await?);
    let truncated = all.len() > MAX_SEARCH_RESULTS;
    all.truncate(MAX_SEARCH_RESULTS);
    Ok(json!({ "commits": all, "truncated": truncated }))
}

impl From<GitError> for Error {
    fn from(e: GitError) -> Self {
        Error::Git(e)
    }
}
