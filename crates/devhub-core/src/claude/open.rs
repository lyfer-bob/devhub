//! Opening a file Claude mentions. The path comes from a model's answer, so it is not trusted:
//! text inside the project (or an attached file) is shown in DevHub, known document types open in
//! their own app, and everything else (programs, scripts, folders, text elsewhere on the disk) is
//! only shown in Finder / Explorer. `.env` files and network paths are refused.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use super::{guard, ClaudeError, R};
use crate::i18n;

const TEXT_BYTES: u64 = 1_000_000;
/// Nothing here can run by being opened.
const DOCUMENTS: [&str; 23] = [
    "pdf", "png", "jpg", "jpeg", "gif", "webp", "heic", "tiff", "bmp", "mp4", "mov", "webm", "mp3", "wav", "html", "htm", "docx", "xlsx",
    "pptx", "csv", "txt", "md", "log",
];
/// Inside the project these still open in their own app: their text is not what one wants to see.
const RENDERED: [&str; 2] = ["html", "htm"];

/// `src/a.ts:12`, `src/a.ts:12:5`, `src/a.ts#L12` (and `#L12-L20`).
static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)(?::(\d{1,7})(?:[:-]\d+)?|#L(\d{1,7})(?:-L?\d+)?)$").unwrap());

#[derive(Debug, PartialEq)]
pub enum Action {
    View { path: PathBuf, text: String },
    Open(PathBuf),
    Reveal(PathBuf),
}

fn resolve(cwd: &Path, raw: &str) -> R<(PathBuf, Option<u32>)> {
    let missing = || ClaudeError::not_found(crate::tr!("File not found: {raw}", "ไม่พบไฟล์: {raw}"));
    let network = |p: &str| p.starts_with("\\\\") || p.starts_with("//");
    let raw = raw.trim();
    let bare = raw.strip_prefix("file://").unwrap_or(raw);
    if bare.is_empty() || bare.contains('\0') || network(bare) {
        return Err(missing());
    }
    let find = |p: &str| -> Option<PathBuf> {
        // `file:///C:/x` on Windows.
        let p = if cfg!(windows) && p.starts_with('/') && p.as_bytes().get(2) == Some(&b':') { &p[1..] } else { p };
        if network(p) {
            return None;
        }
        let path = match p.strip_prefix("~/") {
            Some(rest) => PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?).join(rest),
            None => cwd.join(p),
        };
        dunce::canonicalize(path).ok()
    };
    let decoded = percent_encoding::percent_decode_str(bare).decode_utf8().map(|s| s.into_owned()).unwrap_or_else(|_| bare.to_string());
    for p in [bare, decoded.as_str()] {
        if let Some(f) = find(p) {
            return Ok((f, None));
        }
        if let Some(c) = LINE.captures(p) {
            if let Some(f) = find(&c[1]) {
                return Ok((f, c.get(2).or(c.get(3)).and_then(|n| n.as_str().parse().ok())));
            }
        }
    }
    Err(missing())
}

/// What a click on `raw` does. `roots`: folders whose text files may be shown in DevHub.
pub fn decide(cwd: &Path, roots: &[PathBuf], raw: &str, reveal: bool) -> R<(Action, Option<u32>)> {
    let (path, line) = resolve(cwd, raw)?;
    // After symlinks are resolved, and the name as written too.
    if guard::is_env_path(&path.to_string_lossy()) || guard::is_env_path(raw) {
        return Err(ClaudeError(403, i18n::t("DevHub blocked access to .env files", "DevHub บล็อกการเข้าถึงไฟล์ .env").into()));
    }
    if reveal || !path.is_file() {
        return Ok((Action::Reveal(path), line));
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let inside = roots.iter().filter_map(|r| dunce::canonicalize(r).ok()).any(|r| path.starts_with(r));
    if inside && !RENDERED.contains(&ext.as_str()) && path.metadata().is_ok_and(|m| m.len() <= TEXT_BYTES) {
        let bytes = std::fs::read(&path).map_err(|_| ClaudeError::not_found(crate::tr!("File not found: {raw}", "ไม่พบไฟล์: {raw}")))?;
        if !bytes.contains(&0) {
            if let Ok(text) = String::from_utf8(bytes) {
                return Ok((Action::View { path, text }, line));
            }
        }
    }
    if DOCUMENTS.contains(&ext.as_str()) {
        return Ok((Action::Open(path), line));
    }
    Ok((Action::Reveal(path), line))
}

/// Does it. `dry` (tests): nothing is started.
pub async fn run(action: Action, line: Option<u32>, dry: bool) -> R<Value> {
    let (path, reveal) = match action {
        Action::View { path, text } => return Ok(json!({ "action": "view", "path": path.to_string_lossy(), "line": line, "text": text })),
        Action::Open(p) => (p, false),
        Action::Reveal(p) => (p, true),
    };
    if !dry {
        let mut c = command(&path, reveal);
        let failed = || ClaudeError(500, i18n::t("Could not open the file", "เปิดไฟล์ไม่ได้").into());
        let status = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().await.map_err(|_| failed())?;
        // Explorer answers 1 even when it worked.
        if !status.success() && !cfg!(windows) {
            return Err(failed());
        }
    }
    Ok(json!({ "action": if reveal { "reveal" } else { "open" }, "path": path.to_string_lossy() }))
}

#[cfg(target_os = "macos")]
fn command(path: &Path, reveal: bool) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("/usr/bin/open");
    if reveal {
        c.arg("-R");
    }
    c.arg(path);
    c
}

#[cfg(windows)]
fn command(path: &Path, reveal: bool) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("explorer.exe");
    // A Windows path cannot hold a quote, so quoting it is enough.
    c.raw_arg(format!("{}\"{}\"", if reveal { "/select," } else { "" }, path.display()));
    c
}

#[cfg(not(any(target_os = "macos", windows)))]
fn command(path: &Path, reveal: bool) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("xdg-open");
    c.arg(if reveal { path.parent().unwrap_or(path) } else { path });
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_click_does() {
        let d = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(d.path()).unwrap();
        let (proj, out) = (root.join("proj"), root.join("out"));
        std::fs::create_dir_all(proj.join("src/(auth)")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for (f, body) in [
            ("proj/src/a.ts", "one\ntwo"),
            ("proj/src/(auth)/my page.tsx", "x"),
            ("proj/report.html", "<p>"),
            ("proj/build.command", "echo"),
            ("proj/.env", "S=1"),
            ("out/notes.txt", "x"),
            ("out/evil.command", "x"),
            ("out/a.pdf", "%PDF"),
        ] {
            std::fs::write(root.join(f), body).unwrap();
        }
        std::fs::write(proj.join("app.bin"), [0u8, 1]).unwrap();
        let go = |raw: &str| decide(&proj, std::slice::from_ref(&proj), raw, false);
        let view = |raw: &str| match go(raw) {
            Ok((Action::View { path, text }, line)) => (path.file_name().unwrap().to_string_lossy().into_owned(), text, line),
            other => panic!("{raw}: {other:?}"),
        };
        for (raw, line) in [("src/a.ts", None), ("src/a.ts:2", Some(2)), ("./src/a.ts:2:7", Some(2)), ("src/a.ts#L2-L9", Some(2))] {
            assert_eq!(view(raw), ("a.ts".into(), "one\ntwo".into(), line), "{raw}");
        }
        assert_eq!(view("src/(auth)/my%20page.tsx:3").2, Some(3));
        let abs = proj.join("src/a.ts").to_string_lossy().replace('\\', "/");
        assert_eq!(view(&format!("file://{}{abs}", if cfg!(windows) { "/" } else { "" })).0, "a.ts");
        // A script in the project is only ever read, never run.
        assert_eq!(view("build.command").1, "echo");

        assert_eq!(go("report.html").unwrap().0, Action::Open(proj.join("report.html")));
        assert_eq!(go("../out/a.pdf").unwrap().0, Action::Open(out.join("a.pdf")));
        assert_eq!(go("../out/notes.txt").unwrap().0, Action::Open(out.join("notes.txt")));
        for (raw, p) in [("../out/evil.command", out.join("evil.command")), ("app.bin", proj.join("app.bin")), ("src", proj.join("src"))] {
            assert_eq!(go(raw).unwrap().0, Action::Reveal(p), "{raw}");
        }
        assert_eq!(decide(&proj, std::slice::from_ref(&proj), "src/a.ts", true).unwrap().0, Action::Reveal(proj.join("src/a.ts")));

        assert_eq!(go(".env").unwrap_err().0, 403);
        for raw in ["", "nope.ts", "//server/share/a.txt", "\\\\server\\share\\a.txt", "file:////server/a", "a\0b"] {
            assert_eq!(go(raw).unwrap_err().0, 404, "{raw}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(proj.join(".env"), proj.join("innocent.txt")).unwrap();
            assert_eq!(go("innocent.txt").unwrap_err().0, 403, "a link to .env");
            std::os::unix::fs::symlink(out.join("evil.command"), proj.join("linked.ts")).unwrap();
            assert_eq!(go("linked.ts").unwrap().0, Action::Reveal(out.join("evil.command")), "a link out of the project");
        }
    }
}
