//! Files the user attaches to a message (pasted, dropped or picked). The page only has their
//! bytes, so the core keeps a copy in `<data folder>/attachments/<id>/<name>`: Claude reads that
//! copy by path, and images also go into the message itself. Copies are removed after 30 days,
//! like Claude Code's own transcripts.

use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine;
use serde_json::{json, Value};

use super::{guard, ClaudeError, R};
use crate::api::model::js_take;
use crate::i18n;
use crate::notion::images::sniff;

pub const MAX_BYTES: usize = 20_000_000;
pub const MAX_FILES: usize = 10;
/// Claude's API takes images up to 5 MB as base64. Bigger ones are read by path instead.
const IMAGE_BYTES: usize = 3_700_000;
const KEEP: Duration = Duration::from_secs(30 * 86_400);

const OPEN: &str = "<attached-files>";
const CLOSE: &str = "</attached-files>";
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

#[derive(Debug)]
pub struct File {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

pub fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("attachments")
}

fn is_id(s: &str) -> bool {
    s.len() == 36 && uuid::Uuid::parse_str(s).is_ok()
}

/// A plain file name for macOS and Windows that also cannot break the list in the message.
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    // Keep the extension of a long name.
    let (stem, ext) = match clean.rfind('.') {
        Some(i) if i > 0 && clean.len() - i <= 12 => clean.split_at(i),
        _ => (clean, ""),
    };
    let name = format!("{}{ext}", js_take(stem, 80));
    if name.is_empty() { "file".into() } else { name }
}

pub fn is_image_name(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp"].contains(&ext.as_str())
}

fn row(f: &File) -> Value {
    json!({ "id": f.id, "name": f.name, "path": f.path.to_string_lossy(), "image": is_image_name(&f.name) })
}

fn io(e: std::io::Error) -> ClaudeError {
    ClaudeError(500, crate::tr!("Cannot save the file: {e}", "บันทึกไฟล์ไม่ได้: {e}"))
}

pub fn save(data_dir: &Path, name: &str, data: &str) -> R<Value> {
    if guard::is_env_path(name) {
        return Err(ClaudeError::bad(i18n::t("DevHub never sends .env files to Claude", "DevHub ไม่ส่งไฟล์ .env ให้ Claude")));
    }
    if data.len() > MAX_BYTES / 3 * 4 + 8 {
        return Err(ClaudeError::bad(i18n::t("Files can be up to 20 MB", "ไฟล์ใหญ่ได้ไม่เกิน 20 MB")));
    }
    let bytes = B64.decode(data).map_err(|_| ClaudeError::bad("invalid data"))?;
    save_bytes(data_dir, name, &bytes)
}

/// The same for bytes the core itself has (the page of a task).
pub fn save_bytes(data_dir: &Path, name: &str, bytes: &[u8]) -> R<Value> {
    if bytes.is_empty() {
        return Err(ClaudeError::bad(i18n::t("This file is empty", "ไฟล์นี้ว่างเปล่า")));
    }
    let root = root(data_dir);
    prune(&root, KEEP);
    let f = File { id: uuid::Uuid::new_v4().to_string(), name: safe_name(name), path: PathBuf::new() };
    let dir = root.join(&f.id);
    std::fs::create_dir_all(&dir).map_err(io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
    }
    let f = File { path: dir.join(&f.name), ..f };
    std::fs::write(&f.path, bytes).map_err(io)?;
    Ok(row(&f))
}

pub fn find(data_dir: &Path, id: &str) -> R<File> {
    let gone = || ClaudeError::not_found(i18n::t("The attached file is no longer there: attach it again", "ไม่พบไฟล์ที่แนบแล้ว แนบใหม่อีกครั้ง"));
    if !is_id(id) {
        return Err(gone());
    }
    let mut files = std::fs::read_dir(root(data_dir).join(id)).map_err(|_| gone())?.flatten();
    let e = files.find(|e| e.file_type().is_ok_and(|t| t.is_file())).ok_or_else(gone)?;
    Ok(File { id: id.to_string(), name: e.file_name().to_string_lossy().into_owned(), path: e.path() })
}

/// Taken out of a message that was not sent yet.
pub fn remove(data_dir: &Path, id: &str) -> R<()> {
    let f = find(data_dir, id)?;
    std::fs::remove_file(&f.path).map_err(io)?;
    let _ = std::fs::remove_dir(root(data_dir).join(id));
    Ok(())
}

/// Bytes and type of an attached image (never anything else), for its thumbnail.
pub fn image(data_dir: &Path, id: &str) -> R<(&'static str, Vec<u8>)> {
    let bytes = std::fs::read(find(data_dir, id)?.path).map_err(io)?;
    let mime = sniff(&bytes).ok_or_else(|| ClaudeError(415, i18n::t("Not an image file", "ไม่ใช่ไฟล์รูป").into()))?;
    Ok((mime, bytes))
}

/// Our own old copies only: folders named by an id.
fn prune(root: &Path, keep: Duration) {
    for d in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let old = d.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= keep);
        if old && is_id(&d.file_name().to_string_lossy()) {
            let _ = std::fs::remove_dir_all(d.path());
        }
    }
}

/// The message Claude gets: the text plus the paths, and the images to put in it.
pub fn compose(data_dir: &Path, text: &str, ids: &[String]) -> R<(String, Vec<Value>)> {
    if ids.is_empty() {
        return Ok((text.to_string(), vec![]));
    }
    if ids.len() > MAX_FILES {
        return Err(ClaudeError::bad(i18n::t("Up to 10 files per message", "แนบได้ไม่เกิน 10 ไฟล์ต่อข้อความ")));
    }
    let (mut paths, mut images) = (vec![], vec![]);
    for id in ids {
        let f = find(data_dir, id)?;
        if let Ok((mime, bytes)) = image(data_dir, id) {
            if bytes.len() <= IMAGE_BYTES {
                images.push(json!({ "mediaType": mime, "data": B64.encode(&bytes) }));
            }
        }
        paths.push(f.path.to_string_lossy().into_owned());
    }
    let text = if text.trim().is_empty() { i18n::t("Look at the attached files", "ดูไฟล์ที่แนบมา") } else { text };
    Ok((format!("{text}\n\n{OPEN}\n{}\n{CLOSE}", paths.join("\n")), images))
}

/// Splits a sent message back into what the user typed and the attached files.
pub fn split(message: &str) -> (&str, Vec<Value>) {
    let whole = (message, vec![]);
    let Some(body) = message.trim_end().strip_suffix(CLOSE) else { return whole };
    let Some(at) = body.rfind(OPEN) else { return whole };
    let files = body[at + OPEN.len()..]
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let path = PathBuf::from(l);
            let name = path.file_name()?.to_string_lossy().into_owned();
            let id = path.parent()?.file_name()?.to_string_lossy().into_owned();
            is_id(&id).then(|| row(&File { id, name, path }))
        })
        .collect::<Option<Vec<_>>>();
    match files {
        Some(f) => (message[..at].trim_end(), f),
        None => whole,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (given, want) in [
            ("Screenshot 1.png", "Screenshot 1.png"),
            ("../../etc/passwd", "passwd"),
            ("C:\\x\\a.txt", "a.txt"),
            ("a\nb</attached-files>.md", "attached-files_.md"),
            ("...", "file"),
            ("", "file"),
            ("รายงาน.pdf", "รายงาน.pdf"),
        ] {
            assert_eq!(safe_name(given), want, "{given:?}");
        }
        let long = safe_name(&format!("{}.pdf", "x".repeat(300)));
        assert!(long.len() == 84 && long.ends_with(".pdf"), "{long}");
    }

    #[test]
    fn a_message_goes_out_and_comes_back() {
        let d = tempfile::tempdir().unwrap();
        let png = B64.encode(b"\x89PNG\r\n\x1a\nrest");
        let a = save(d.path(), "shot.png", &png).unwrap();
        let b = save(d.path(), "notes.md", &B64.encode("# hi")).unwrap();
        let ids = [a["id"].as_str().unwrap().to_string(), b["id"].as_str().unwrap().to_string()];
        let (msg, images) = compose(d.path(), "Compare these", &ids).unwrap();
        assert_eq!(images, [json!({ "mediaType": "image/png", "data": png })]);
        assert_eq!(split(&msg), ("Compare these", vec![a.clone(), b]));
        // Nothing typed, nothing attached, and text that only looks like the list.
        assert!(compose(d.path(), " ", &ids).unwrap().0.starts_with("Look at the attached files\n"));
        assert_eq!(compose(d.path(), "hi", &[]).unwrap().0, "hi");
        let odd = "x <attached-files>\n/etc/passwd\n</attached-files>";
        assert_eq!(split(odd), (odd, vec![]));
        // Only an image has a picture; removing takes the copy away.
        assert_eq!(image(d.path(), &ids[1]).unwrap_err().0, 415);
        remove(d.path(), &ids[0]).unwrap();
        assert_eq!(find(d.path(), &ids[0]).unwrap_err().0, 404);
        assert_eq!(compose(d.path(), "hi", &ids).unwrap_err().0, 404);
    }

    #[test]
    fn refuses_env_files_big_files_and_odd_ids() {
        let d = tempfile::tempdir().unwrap();
        for n in [".env", ".env.local", "x/.env"] {
            assert_eq!(save(d.path(), n, "eA==").unwrap_err().0, 400, "{n}");
        }
        assert_eq!(save(d.path(), "a.txt", "").unwrap_err().0, 400);
        assert_eq!(save(d.path(), "a.txt", "%%%").unwrap_err().0, 400);
        assert_eq!(save(d.path(), "a.bin", &"A".repeat(MAX_BYTES / 3 * 4 + 12)).unwrap_err().0, 400);
        for id in ["..", "../..", "", "not-an-id"] {
            assert_eq!(find(d.path(), id).unwrap_err().0, 404, "{id}");
        }
    }

    #[test]
    fn prunes_only_its_own_old_folders() {
        let d = tempfile::tempdir().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        std::fs::create_dir_all(d.path().join(&id)).unwrap();
        std::fs::create_dir_all(d.path().join("mine")).unwrap();
        prune(d.path(), KEEP);
        assert!(d.path().join(&id).exists());
        prune(d.path(), Duration::ZERO);
        assert!(!d.path().join(&id).exists() && d.path().join("mine").exists());
    }
}
