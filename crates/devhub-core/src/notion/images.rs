//! Images in a Notion page body, shown in the task drawer.
//!
//! Notion's markdown points images at signed S3 links that expire after an hour, and the app's
//! CSP allows no outside images. So the core fetches them itself and hands the bytes to the UI
//! over IPC (shown from a `blob:` URL):
//!
//! - The UI never sees or sends an image URL. `content()` rewrites each Notion-hosted image to
//!   `![alt](notion-image:<block id>)` and remembers the real link; the UI asks for
//!   `/tasks/pages/:id/images/:block`. So this cannot be used to make the core fetch other sites.
//! - Only `https://prod-files-secure.s3.<region>.amazonaws.com` and `https://file.notion.so`,
//!   no redirects, no Notion token sent, ≤ 10 MB, and the bytes must be PNG, JPEG, GIF or WebP
//!   (no SVG: it can carry script).
//! - Memory only, never on disk: an LRU of at most 64 MB, entries kept 50 minutes (the links
//!   live 60). Gone when the app quits.
//! - Images from other sites stay links the user can open in the browser.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;

/// Largest image fetched.
pub const MAX_IMAGE: usize = 10 * 1024 * 1024;
/// Memory kept for images across pages.
pub const CACHE_BYTES: usize = 64 * 1024 * 1024;
/// How long a fetched image is reused (Notion's signed links last an hour).
pub const CACHE_TTL: Duration = Duration::from_secs(50 * 60);
/// Downloads at once.
const PARALLEL: usize = 3;

static IMAGE_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[([^\]\n]*)\]\((\S+?)\)").unwrap());
static BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#notion_record=block\.([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})").unwrap());
static S3_HOST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^prod-files-secure\.s3(\.[a-z0-9-]+)?\.amazonaws\.com$").unwrap());

#[derive(Debug, PartialEq)]
pub struct ImageError(pub u16, pub &'static str);

struct Entry {
    key: String,
    mime: &'static str,
    bytes: Vec<u8>,
    at: Instant,
    used: u64,
}

#[derive(Default)]
struct Cache {
    /// page id → block id → signed link (from the latest markdown).
    links: HashMap<String, HashMap<String, String>>,
    /// (page, block) → bytes. The key includes the file path, so a replaced image is refetched.
    entries: HashMap<(String, String), Entry>,
    bytes: usize,
    tick: u64,
}

pub struct Images {
    http: reqwest::Client,
    /// Tests only: the fake services' origin also counts as a Notion file host. Never set in
    /// the app, which always talks to api.notion.com.
    fake_origin: Option<String>,
    cache: Mutex<Cache>,
    gate: tokio::sync::Semaphore,
}

/// `https://…/path` without the query and fragment: identifies the stored file.
fn file_key(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or(url).to_string()
}

impl Images {
    pub fn new(notion_base: &str) -> Self {
        let fake_origin = url::Url::parse(notion_base)
            .ok()
            .filter(|u| u.host_str() != Some("api.notion.com"))
            .map(|u| u.origin().ascii_serialization());
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("http client"),
            fake_origin,
            cache: Mutex::default(),
            gate: tokio::sync::Semaphore::new(PARALLEL),
        }
    }

    /// Is this a file Notion itself stores (and so may be fetched)?
    pub fn allowed(&self, link: &str) -> bool {
        let Ok(u) = url::Url::parse(link) else { return false };
        if let Some(o) = &self.fake_origin {
            if &u.origin().ascii_serialization() == o && u.path().starts_with("/files/") {
                return true;
            }
        }
        if u.scheme() != "https" || u.port().is_some() || !u.username().is_empty() {
            return false;
        }
        match u.host_str() {
            Some(h) => h == "file.notion.so" || S3_HOST.is_match(h),
            None => false,
        }
    }

    /// Rewrites the page's markdown for the UI and remembers the real links.
    /// Notion images → `![alt](notion-image:<block>)`; any other image → a plain link.
    pub fn rewrite(&self, page_id: &str, md: &str) -> String {
        let mut links = HashMap::new();
        let out = IMAGE_LINE
            .replace_all(md, |c: &regex::Captures| {
                let alt = c[1].trim();
                let link = &c[2];
                let block = BLOCK.captures(link).map(|b| b[1].to_ascii_lowercase());
                match block {
                    Some(b) if self.allowed(link) => {
                        links.insert(b.clone(), link.to_string());
                        format!("![{alt}](notion-image:{b})")
                    }
                    _ => {
                        let label = if alt.is_empty() { crate::i18n::t("Image", "รูปภาพ") } else { alt };
                        format!("[🖼 {label}]({link})")
                    }
                }
            })
            .into_owned();
        let mut c = self.cache.lock().unwrap();
        // Drop cached images that are no longer on the page.
        let gone: Vec<(String, String)> = c
            .entries
            .iter()
            .filter(|((p, b), e)| p == page_id && links.get(b).map(|l| file_key(l)) != Some(e.key.clone()))
            .map(|(k, _)| k.clone())
            .collect();
        for k in gone {
            if let Some(e) = c.entries.remove(&k) {
                c.bytes -= e.bytes.len();
            }
        }
        c.links.insert(page_id.to_string(), links);
        out
    }

    fn link(&self, page_id: &str, block: &str) -> Option<String> {
        self.cache.lock().unwrap().links.get(page_id).and_then(|m| m.get(block)).cloned()
    }

    fn cached(&self, page_id: &str, block: &str) -> Option<(&'static str, Vec<u8>)> {
        let mut c = self.cache.lock().unwrap();
        let link = c.links.get(page_id).and_then(|m| m.get(block)).cloned()?;
        c.tick += 1;
        let tick = c.tick;
        let k = (page_id.to_string(), block.to_string());
        let fresh = c.entries.get(&k).is_some_and(|e| e.key == file_key(&link) && e.at.elapsed() < CACHE_TTL);
        if !fresh {
            if let Some(e) = c.entries.remove(&k) {
                c.bytes -= e.bytes.len();
            }
            return None;
        }
        let e = c.entries.get_mut(&k)?;
        e.used = tick;
        Some((e.mime, e.bytes.clone()))
    }

    fn store(&self, page_id: &str, block: &str, link: &str, mime: &'static str, bytes: &[u8]) {
        let mut c = self.cache.lock().unwrap();
        c.tick += 1;
        let tick = c.tick;
        let k = (page_id.to_string(), block.to_string());
        if let Some(old) = c.entries.remove(&k) {
            c.bytes -= old.bytes.len();
        }
        c.bytes += bytes.len();
        c.entries.insert(k, Entry { key: file_key(link), mime, bytes: bytes.to_vec(), at: Instant::now(), used: tick });
        // Least recently shown first.
        while c.bytes > CACHE_BYTES {
            let Some(oldest) = c.entries.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) else { break };
            if let Some(e) = c.entries.remove(&oldest) {
                c.bytes -= e.bytes.len();
            }
        }
    }

    /// Bytes held now (tests).
    pub fn cached_bytes(&self) -> usize {
        self.cache.lock().unwrap().bytes
    }

    /// Forget everything (sign-out).
    pub fn clear(&self) {
        *self.cache.lock().unwrap() = Cache::default();
    }

    /// The image for a block, from memory or Notion's file host. `Ok(None)`: the page has no
    /// such image (the caller refreshes the markdown and tries once more).
    pub async fn get(&self, page_id: &str, block: &str) -> Result<Option<(&'static str, Vec<u8>)>, ImageError> {
        if let Some(hit) = self.cached(page_id, block) {
            return Ok(Some(hit));
        }
        let Some(link) = self.link(page_id, block) else { return Ok(None) };
        if !self.allowed(&link) {
            return Err(ImageError(403, "image_host"));
        }
        let _permit = self.gate.acquire().await.map_err(|_| ImageError(503, "busy"))?;
        let mut res = self.http.get(&link).send().await.map_err(|_| ImageError(502, "image_fetch"))?;
        if res.status() == reqwest::StatusCode::FORBIDDEN {
            // The signed link expired: the caller refreshes the markdown.
            return Ok(None);
        }
        if !res.status().is_success() {
            return Err(ImageError(502, "image_fetch"));
        }
        if res.content_length().is_some_and(|n| n as usize > MAX_IMAGE) {
            return Err(ImageError(413, "image_too_large"));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| ImageError(502, "image_fetch"))? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_IMAGE {
                return Err(ImageError(413, "image_too_large"));
            }
        }
        let mime = sniff(&bytes).ok_or(ImageError(415, "not_an_image"))?;
        self.store(page_id, block, &link, mime, &bytes);
        Ok(Some((mime, bytes)))
    }
}

/// The image type from the first bytes. Only formats a webview draws without running code.
pub fn sniff(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B1: &str = "43894d61-b58b-815c-8dfe-d77ec40919e8";

    fn s3(name: &str, block: &str) -> String {
        format!("https://prod-files-secure.s3.us-west-2.amazonaws.com/ws/{name}?X-Amz-Expires=3600&X-Amz-Signature=abc#notion_record=block.{block}.ws")
    }

    #[test]
    fn only_notion_file_hosts() {
        let i = Images::new("https://api.notion.com");
        assert!(i.allowed(&s3("a.png", B1)));
        assert!(i.allowed("https://prod-files-secure.s3.amazonaws.com/x.png"));
        assert!(i.allowed("https://file.notion.so/f/x.png"));
        for bad in [
            "http://prod-files-secure.s3.us-west-2.amazonaws.com/x.png",
            "https://evil-bucket.s3.us-west-2.amazonaws.com/x.png",
            "https://prod-files-secure.s3.us-west-2.amazonaws.com.evil.com/x.png",
            "https://prod-files-secure.s3.us-west-2.amazonaws.com:8443/x.png",
            "https://user@file.notion.so/x.png",
            "https://notion.so.evil.com/x.png",
            "https://127.0.0.1/files/x.png",
            "file:///etc/passwd",
            "notion-image:abc",
        ] {
            assert!(!i.allowed(bad), "{bad}");
        }
        // The fake origin counts only in tests, and only under /files/.
        let f = Images::new("http://127.0.0.1:4000/notion");
        assert!(f.allowed("http://127.0.0.1:4000/files/ev.png"));
        assert!(!f.allowed("http://127.0.0.1:4000/notion/v1/users/me"));
        assert!(!f.allowed("http://127.0.0.1:4001/files/ev.png"));
    }

    #[test]
    fn rewrites_notion_images_and_keeps_others_as_links() {
        let i = Images::new("https://api.notion.com");
        let md = format!(
            "intro\n![ก่อนแก้ TC-03]({})\n![]({})\n![tracker](https://evil.example/p.png)\n![no block](https://file.notion.so/x.png)\ntext ![x](y) end",
            s3("a.png", B1),
            "https://evil.example/q.png#notion_record=block.11111111-1111-4111-8111-111111111111.x"
        );
        let out = i.rewrite("p1", &md);
        assert_eq!(
            out,
            format!(
                "intro\n![ก่อนแก้ TC-03](notion-image:{B1})\n[🖼 Image](https://evil.example/q.png#notion_record=block.11111111-1111-4111-8111-111111111111.x)\n[🖼 tracker](https://evil.example/p.png)\n[🖼 no block](https://file.notion.so/x.png)\ntext [🖼 x](y) end"
            )
        );
        assert!(!out.contains("X-Amz"), "the signed link never reaches the UI");
        assert_eq!(i.link("p1", B1).as_deref(), Some(s3("a.png", B1).as_str()));
    }

    #[test]
    fn sniffs_only_raster_images() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff(b"GIF89a.."), Some("image/gif"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        for bad in [&b"<svg onload=alert(1)>"[..], b"<html>", b"%PDF-1.7", b"", b"\x89PN"] {
            assert_eq!(sniff(bad), None);
        }
    }

    #[test]
    fn cache_is_bounded_expires_and_follows_the_page() {
        let i = Images::new("https://api.notion.com");
        let big = vec![0u8; 20 * 1024 * 1024];
        let blocks: Vec<String> = (0..4).map(|n| format!("43894d61-b58b-815c-8dfe-d77ec40919e{n}")).collect();
        let md: String = blocks.iter().enumerate().map(|(n, b)| format!("![{n}]({})\n", s3(&format!("{n}.png"), b))).collect();
        i.rewrite("p", &md);
        for (n, b) in blocks.iter().enumerate() {
            i.store("p", b, &s3(&format!("{n}.png"), b), "image/png", &big);
            assert!(i.cached_bytes() <= CACHE_BYTES);
        }
        // 4 × 20 MB > 64 MB: the least recently used one went first.
        assert!(i.cached("p", &blocks[0]).is_none());
        assert!(i.cached("p", &blocks[3]).is_some());
        // Image replaced in Notion (same block, new file) or removed from the page: dropped.
        let md2 = format!("![3]({})\n", s3("new.png", &blocks[3]));
        i.rewrite("p", &md2);
        assert!(i.cached("p", &blocks[3]).is_none());
        assert_eq!(i.cached_bytes(), 0);
        // Expired entries are not reused.
        i.store("p", &blocks[3], &s3("new.png", &blocks[3]), "image/png", b"x");
        i.cache.lock().unwrap().entries.values_mut().for_each(|e| e.at -= CACHE_TTL);
        assert!(i.cached("p", &blocks[3]).is_none());
        i.clear();
        assert_eq!(i.cached_bytes(), 0);
    }
}
