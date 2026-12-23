//! Pure helpers for the desktop shell: the URL and file-name rules. Kept free of Tauri types so
//! `cargo test` covers them quickly.

use std::path::{Path, PathBuf};

use url::Url;

/// Only real Google Meet links are opened from the tray.
pub fn is_meet_url(u: &str) -> bool {
    match Url::parse(u) {
        Ok(url) => {
            url.scheme() == "https"
                && url.host_str() == Some("meet.google.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none()
        }
        Err(_) => false,
    }
}

/// The bundled app: tauri://localhost (macOS) / http://tauri.localhost (Windows).
fn is_app(url: &Url) -> bool {
    match url.scheme() {
        "tauri" => url.host_str() == Some("localhost") && url.port().is_none(),
        "http" => url.host_str() == Some("tauri.localhost") && url.port().is_none(),
        _ => false,
    }
}

/// Only the bundled app (and its own blob: downloads) may load in the window. Everything else
/// goes to the system browser.
pub fn allowed_in_window(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "http" => is_app(url),
        "about" => url.as_str() == "about:blank",
        "blob" => Url::parse(url.path()).map(|inner| is_app(&inner)).unwrap_or(false),
        _ => false,
    }
}

/// Links that leave the app go to the system browser, and only over https (or plain http to
/// this machine: Claude often answers with a dev server's address).
pub fn external_ok(url: &Url) -> bool {
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    (url.scheme() == "https" || (url.scheme() == "http" && local))
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

/// A file name that is safe on macOS and Windows: no folders, no reserved characters.
pub fn safe_download_name(suggested: &str) -> String {
    let base = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(150)
        .collect();
    let cleaned = cleaned
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    if cleaned.is_empty() {
        "download".into()
    } else {
        cleaned
    }
}

/// `dir/name`, or `dir/name (1).ext`, `(2)`… so an export never overwrites a file.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..1000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Short text for a menu item or the menu bar, cut on characters (Thai-safe).
pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The menu bar shows the meeting only when it is today (label starts with a time) or now
/// ("In a meeting", or "กำลังประชุม" in Thai).
pub fn show_in_bar(label: &str) -> bool {
    label.starts_with(|c: char| c.is_ascii_digit())
        || label.starts_with("In a meeting")
        || label.starts_with("กำลังประชุม")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meet_links_only() {
        assert!(is_meet_url("https://meet.google.com/abc-defg-hij"));
        assert!(!is_meet_url("http://meet.google.com/abc"));
        assert!(!is_meet_url("https://meet.google.com.evil.io/abc"));
        assert!(!is_meet_url("https://user@meet.google.com/abc"));
        assert!(!is_meet_url("javascript:alert(1)"));
    }

    #[test]
    fn window_navigation_rules() {
        let ok = |s: &str| allowed_in_window(&Url::parse(s).unwrap());
        assert!(ok("tauri://localhost/index.html"));
        assert!(ok("tauri://localhost/dashboard"));
        assert!(ok("http://tauri.localhost/index.html"));
        assert!(ok("blob:tauri://localhost/7d1c"));
        assert!(ok("blob:http://tauri.localhost/7d1c"));
        assert!(ok("about:blank"));
        // No local server is ever loaded in the window now.
        assert!(!ok("http://127.0.0.1:51234/#token=x"));
        assert!(!ok("blob:http://127.0.0.1:51234/7d1c"));
        assert!(!ok("http://tauri.localhost:8080/"));
        assert!(!ok("tauri://evil/index.html"));
        assert!(!ok("http://localhost:51234/"));
        assert!(!ok("https://example.com/"));
        assert!(!ok("blob:https://example.com/7d1c"));
        assert!(!ok("file:///etc/passwd"));
        assert!(!ok("data:text/html,hi"));

        let ext = |s: &str| external_ok(&Url::parse(s).unwrap());
        assert!(ext("https://accounts.google.com/o/oauth2/v2/auth?x=1"));
        assert!(ext("http://localhost:5173/a") && ext("http://127.0.0.1:3000/") && ext("http://[::1]:80/"));
        assert!(!ext("http://example.com/"));
        assert!(!ext("http://localhost.evil.io/") && !ext("ftp://localhost/"));
        assert!(!ext("file:///tmp/x"));
        assert!(!ext("https://a:b@example.com/"));
    }

    #[test]
    fn download_names() {
        assert_eq!(
            safe_download_name("timesheet-2026-12.xlsx"),
            "timesheet-2026-12.xlsx"
        );
        assert_eq!(safe_download_name("/Users/me/Downloads/a.csv"), "a.csv");
        assert_eq!(safe_download_name("..\\..\\evil.exe"), "evil.exe");
        assert_eq!(safe_download_name("a:b?.txt"), "a_b_.txt");
        assert_eq!(safe_download_name("..."), "download");
        assert_eq!(safe_download_name(""), "download");

        let dir = std::env::temp_dir().join(format!("devhub-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "a.csv"), dir.join("a.csv"));
        std::fs::write(dir.join("a.csv"), "x").unwrap();
        assert_eq!(unique_path(&dir, "a.csv"), dir.join("a (1).csv"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn text_helpers() {
        assert_eq!(clip("ประชุมทีม", 20), "ประชุมทีม");
        assert_eq!(clip("abcdefghij", 5), "abcd…");
        assert!(show_in_bar("10:00 Standup"));
        assert!(show_in_bar("In a meeting · Standup"));
        assert!(show_in_bar("กำลังประชุม · Standup"));
        assert!(!show_in_bar("Tomorrow 10:00 Standup"));
        assert!(!show_in_bar("พรุ่งนี้ 10:00 Standup"));
    }
}
