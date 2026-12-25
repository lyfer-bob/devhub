//! "Clone from URL": `git clone` into a new folder, with the user's own git and GitHub CLI sign-in.
//! DevHub never sees or stores a password; an address with one in it is refused, because git would
//! keep it in the new repo's `.git/config`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::AsyncReadExt;
use tokio::sync::Notify;

use super::{exec, Error};
use crate::i18n::t;

/// A clone of a very large repo on a slow line; git itself gives up on a dead one (see `args`).
const LIMIT: Duration = Duration::from_secs(2 * 3600);

/// The clone that is running now (one at a time).
#[derive(Clone)]
pub struct Job {
    name: String,
    progress: Arc<Mutex<(Option<u32>, String)>>,
    stop: Arc<Notify>,
}

impl Job {
    pub fn json(&self) -> Value {
        let (percent, step) = self.progress.lock().unwrap().clone();
        json!({ "name": self.name, "percent": percent, "step": step })
    }
    pub fn cancel(&self) {
        self.stop.notify_one();
    }
}

#[derive(Debug, PartialEq)]
pub struct Source {
    pub url: String,
    pub name: String,
}

fn bad(m: impl Into<String>) -> Error {
    Error::BadRequest(m.into())
}

/// What the user pasted → an address git may use and the folder name. Accepts `https://…`,
/// `ssh://…`, `git@host:owner/repo`, the same after `git clone`, and a page of a GitHub repo.
pub fn parse(input: &str) -> Result<Source, Error> {
    let not_url = || bad(t("Enter the repo's URL, e.g. https://github.com/owner/repo", "ใส่ URL ของ repo เช่น https://github.com/owner/repo"));
    let s = input.trim();
    let s = s.strip_prefix("git clone ").unwrap_or(s).trim();
    if s.is_empty() || s.len() > 2000 || s.starts_with('-') || s.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(not_url());
    }
    let (scheme, rest) = match s.split_once("://") {
        Some((k, r)) => (k.to_ascii_lowercase(), r.to_string()),
        // `git@host:owner/repo`; without a user, `host/owner/repo` is a web address.
        None => match s.split_once(':') {
            Some((h, p)) if h.contains('@') && !h.contains('/') => ("scp".into(), format!("{h}/{p}")),
            None if s.split('/').count() >= 3 && s.split('/').next().is_some_and(|h| h.contains('.')) => ("https".into(), s.to_string()),
            _ => return Err(not_url()),
        },
    };
    let (authority, path) = rest.split_once('/').ok_or_else(not_url)?;
    let (user, host) = authority.rsplit_once('@').map_or((None, authority), |(u, h)| (Some(u), h));
    let word = |s: &str| !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
    let (name_only, port) = host.split_once(':').map_or((host, None), |(h, p)| (h, Some(p)));
    if !word(name_only) || port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return Err(not_url());
    }
    let local = matches!(name_only, "localhost" | "127.0.0.1");
    match scheme.as_str() {
        "https" => {}
        "http" if local => {}
        "ssh" | "scp" if user.is_none_or(word) => {}
        "http" => return Err(bad(t("http:// is not encrypted: use https:// or SSH", "http:// ไม่มีการเข้ารหัส ให้ใช้ https:// หรือ SSH"))),
        _ => return Err(not_url()),
    }
    let web = matches!(scheme.as_str(), "https" | "http");
    if web && user.is_some() {
        return Err(bad(t(
            "Leave the username and token out of the URL: git would save them in the project. Sign in with `gh auth login` instead",
            "อย่าใส่ชื่อผู้ใช้หรือ token ใน URL เพราะ git จะบันทึกไว้ในโปรเจกต์ ให้ login ด้วย `gh auth login` แทน",
        )));
    }
    let mut path = path.trim_end_matches('/').to_string();
    if web {
        path = path.split(['?', '#']).next().unwrap_or("").trim_end_matches('/').to_string();
        if name_only.eq_ignore_ascii_case("github.com") {
            // A page inside the repo (`/owner/repo/tree/main`).
            path = path.split('/').take(2).collect::<Vec<_>>().join("/");
            if !path.contains('/') {
                return Err(not_url());
            }
        }
    }
    let name = path.rsplit('/').next().unwrap_or("");
    let name = name.strip_suffix(".git").unwrap_or(name);
    let ok = !name.is_empty()
        && name.len() <= 100
        && !name.starts_with(['.', '-'])
        && !name.ends_with('.')
        && !name.contains(['<', '>', ':', '"', '|', '?', '*', '%'])
        && !reserved(name);
    if !ok {
        return Err(not_url());
    }
    let url = match scheme.as_str() {
        "scp" => format!("{authority}:{path}"),
        k => format!("{k}://{authority}/{path}"),
    };
    Ok(Source { url, name: name.to_string() })
}

/// Device names Windows does not allow as a folder, with or without an extension.
fn reserved(name: &str) -> bool {
    let n = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(n.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (n.len() == 4 && (n.starts_with("COM") || n.starts_with("LPT")) && n.ends_with(|c: char| c.is_ascii_digit()))
}

/// `Receiving objects:  45% (…)` → (45, "Receiving objects").
fn progress(line: &str) -> Option<(u32, String)> {
    let line = line.trim().trim_start_matches("remote: ");
    let (step, rest) = line.split_once(':')?;
    let percent = rest.trim_start().split_once('%')?.0.parse().ok().filter(|p| *p <= 100)?;
    let known = ["Counting objects", "Compressing objects", "Receiving objects", "Resolving deltas", "Updating files"];
    known.contains(&step).then(|| (percent, step.to_string()))
}

/// git's last words → what the user can do about it.
fn explain(err: &str, host_url: &str) -> String {
    let has = |s: &str| err.contains(s);
    if has("could not read Username") || has("Authentication failed") || has("Repository not found") || has("HTTP Basic: Access denied") {
        return t(
            "The repo does not exist, or this computer is not signed in to it. Check the URL, and for a private GitHub repo run `gh auth login` in a terminal",
            "ไม่มี repo นี้ หรือเครื่องนี้ยังไม่ได้ login ตรวจ URL อีกครั้ง ถ้าเป็น repo ส่วนตัวบน GitHub ให้รัน `gh auth login` ใน terminal",
        )
        .into();
    }
    if has("Permission denied (publickey") {
        return t("The server did not accept this computer's SSH key. Add the key there, or use the https:// URL", "เซิร์ฟเวอร์ไม่รับ SSH key ของเครื่องนี้ ให้เพิ่ม key ที่นั่น หรือใช้ URL แบบ https://").into();
    }
    if has("Host key verification failed") {
        return t("This computer has not connected to that server over SSH before. Connect once in a terminal and check its key, or use the https:// URL", "เครื่องนี้ยังไม่เคยต่อเซิร์ฟเวอร์นี้ผ่าน SSH ให้ต่อครั้งแรกใน terminal และตรวจ key หรือใช้ URL แบบ https://").into();
    }
    if has("Could not resolve host") || has("Could not connect") || has("Failed to connect") {
        return crate::tr!("Cannot reach {host_url}. Check the URL and your network", "ต่อ {host_url} ไม่ได้ ตรวจ URL และเครือข่าย");
    }
    let last = err.lines().rev().map(str::trim).find(|l| l.starts_with("fatal:") || l.starts_with("error:"));
    let last: String = last.unwrap_or("git clone failed").chars().filter(|c| !c.is_control()).take(300).collect();
    crate::tr!("Could not clone: {last}", "clone ไม่ได้: {last}")
}

/// The new folder, removed again unless the clone finished.
struct NewFolder(Option<PathBuf>);
impl Drop for NewFolder {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

/// Frees the slot when the clone ends, however it ends.
struct Slot<'a>(&'a Mutex<Option<Job>>);
impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

/// Clones into a new folder inside `parent` and returns its path.
pub async fn run(slot: &Mutex<Option<Job>>, url: &str, parent: &str) -> Result<PathBuf, Error> {
    let src = parse(url)?;
    let parent = Path::new(parent.trim());
    if !parent.is_absolute() {
        return Err(bad(t("Choose the folder to put it in", "เลือกโฟลเดอร์ที่จะเก็บ")));
    }
    let parent = dunce::canonicalize(parent).ok().filter(|p| p.is_dir()).ok_or_else(|| bad(t("Folder not found", "ไม่พบโฟลเดอร์นี้")))?;
    let dest = parent.join(&src.name);
    let job = Job { name: src.name.clone(), progress: Default::default(), stop: Default::default() };
    {
        let mut s = slot.lock().unwrap();
        if s.is_some() {
            return Err(bad(t("Another repo is being cloned. Wait for it to finish", "กำลัง clone repo อื่นอยู่ รอให้เสร็จก่อน")));
        }
        *s = Some(job.clone());
    }
    let _slot = Slot(slot);
    // Made here, not by git: this fails when it is there already, so only our own folder is ever removed.
    std::fs::create_dir(&dest).map_err(|e| {
        let (name, dir) = (&src.name, parent.display());
        bad(match e.kind() {
            std::io::ErrorKind::AlreadyExists => crate::tr!("There is already a \"{name}\" in {dir}", "มี \"{name}\" อยู่แล้วใน {dir}"),
            _ => crate::tr!("Cannot create a folder in {dir}", "สร้างโฟลเดอร์ใน {dir} ไม่ได้"),
        })
    })?;
    let mut folder = NewFolder(Some(dest.clone()));

    let mut child = exec::clone_command(&parent, &src.url, &dest)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Git(exec::GitError { cmd: "clone".into(), stderr: e.to_string(), code: None }))?;
    let mut pipe = child.stderr.take().expect("piped");
    let read = async {
        // Progress lines end with \r. Only the end of the other output is kept.
        let (mut buf, mut line, mut said) = ([0u8; 4096], Vec::new(), String::new());
        while let Ok(n @ 1..) = pipe.read(&mut buf).await {
            for b in &buf[..n] {
                if !matches!(b, b'\r' | b'\n') {
                    if line.len() < 4096 {
                        line.push(*b);
                    }
                    continue;
                }
                let l = String::from_utf8_lossy(&line).into_owned();
                line.clear();
                match progress(&l) {
                    Some((p, step)) => *job.progress.lock().unwrap() = (Some(p), step),
                    None => {
                        said = said + &l + "\n";
                        if said.len() > 16 * 1024 {
                            let from = (said.len() - 8 * 1024..).find(|i| said.is_char_boundary(*i)).unwrap_or(0);
                            said.drain(..from);
                        }
                    }
                }
            }
        }
        said + &String::from_utf8_lossy(&line)
    };
    let said = tokio::select! {
        s = read => Some(s),
        _ = job.stop.notified() => None,
        _ = tokio::time::sleep(LIMIT) => None,
    };
    let Some(said) = said else {
        let _ = child.kill().await;
        return Err(bad(t("Clone stopped", "หยุด clone แล้ว")));
    };
    let ok = child.wait().await.is_ok_and(|s| s.success());
    if !ok {
        return Err(bad(explain(&said, &src.url)));
    }
    folder.0 = None;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_addresses_people_paste() {
        for (input, url, name) in [
            ("https://github.com/acme/portal", "https://github.com/acme/portal", "portal"),
            (" git clone https://github.com/acme/portal.git ", "https://github.com/acme/portal.git", "portal"),
            ("https://github.com/acme/portal/tree/main/src?x=1#L2", "https://github.com/acme/portal", "portal"),
            ("github.com/acme/portal/", "https://github.com/acme/portal", "portal"),
            ("https://git.example.com:8443/team/sub/portal.git", "https://git.example.com:8443/team/sub/portal.git", "portal"),
            ("git@github.com:acme/portal.git", "git@github.com:acme/portal.git", "portal"),
            ("ssh://git@git.example.com:2222/acme/portal.git", "ssh://git@git.example.com:2222/acme/portal.git", "portal"),
        ] {
            assert_eq!(parse(input).unwrap(), Source { url: url.into(), name: name.into() }, "{input}");
        }
    }

    #[test]
    fn refuses_what_could_run_or_read_something_else() {
        for input in [
            "", "portal", "/etc", "file:///etc", "ext::sh -c id", "ext::id", "git://example.com/a/b", "http://example.com/a/b",
            "--upload-pack=id", "-u:x/y", "ssh://-oProxyCommand=id/x", "-oProxyCommand=id@host:x", "git@-oProxyCommand=id:x/y",
            "ssh://git@host:22x/a", "https://host/a/..", "https://host/a/.git", "https://host/a/.ssh", "https://host/a/-x", "https://host/",
            "https://github.com/acme", "https://host/a/b\nc", "https://host/a\\b", "https://host/a/CON", "https://host/a/nul.git",
            "https://user:pass@host/a/b", "https://token@github.com/a/b", "C:\\x\\y", "https://ho$t/a/b",
        ] {
            assert!(parse(input).is_err(), "{input:?} → {:?}", parse(input));
        }
    }

    #[test]
    fn reads_the_progress() {
        assert_eq!(progress("Receiving objects:  45% (9/20), 1.2 MiB | 3 MiB/s"), Some((45, "Receiving objects".into())));
        assert_eq!(progress("remote: Counting objects: 100% (20/20), done."), Some((100, "Counting objects".into())));
        assert_eq!(progress("remote: Visit us: 50% off"), None);
        assert_eq!(progress("fatal: repository not found"), None);
    }
}
