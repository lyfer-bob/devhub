//! Variables, auth inheritance and turning an ApiRequest into bytes to send.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use base64::Engine;
use rand::Rng;
use regex::Regex;
use url::Url;

use super::model::{ApiRequest, Auth, Body, EnvVar, FieldType, FolderSettings, KeyIn, Kv, MASK};

/// Variables visible to one request, plus every value that must never leave the core.
#[derive(Default, Clone)]
pub struct Scope {
    pub values: HashMap<String, String>,
    /// Secret values (from the keychain) and resolved auth credentials, for masking.
    pub sensitive: HashSet<String>,
}

pub enum Vars<'a> {
    Plain(&'a [Kv]),
    Env(&'a [EnvVar], Option<&'a HashMap<String, String>>),
}

/// Precedence (lowest first), as in Postman: globals < collection < folders < environment.
pub fn build_scope(layers: &[Vars]) -> Scope {
    let mut s = Scope::default();
    for layer in layers {
        match layer {
            Vars::Plain(vars) => {
                for v in vars.iter().filter(|v| v.enabled && !v.key.is_empty()) {
                    s.values.insert(v.key.clone(), v.value.clone());
                }
            }
            Vars::Env(vars, secrets) => {
                for v in vars.iter().filter(|v| v.enabled && !v.key.is_empty()) {
                    if v.secret {
                        let Some(val) = secrets.and_then(|m| m.get(&v.key)) else { continue };
                        s.values.insert(v.key.clone(), val.clone());
                        if super::model::js_len(val) >= 4 {
                            s.sensitive.insert(val.clone());
                        }
                    } else {
                        s.values.insert(v.key.clone(), v.value.clone());
                    }
                }
            }
        }
    }
    s
}

pub fn iso_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn dynamic(name: &str) -> Option<String> {
    Some(match name {
        "$guid" | "$randomUUID" => uuid::Uuid::new_v4().to_string(),
        "$timestamp" => chrono::Utc::now().timestamp().to_string(),
        "$isoTimestamp" => iso_now(),
        "$randomInt" => rand::thread_rng().gen_range(0..=1000).to_string(),
        _ => return None,
    })
}

static VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{\s*([^{}\s]+)\s*\}\}").unwrap());

/// Replace `{{name}}` (nested up to 5 levels). Unknown names are left as they are.
pub fn interpolate(s: &str, scope: &Scope) -> String {
    interpolate_at(s, scope, 0)
}

fn interpolate_at(s: &str, scope: &Scope, depth: u32) -> String {
    if depth > 5 || !s.contains("{{") {
        return s.to_string();
    }
    let mut changed = false;
    let out = VAR.replace_all(s, |c: &regex::Captures| {
        let name = &c[1];
        match scope.values.get(name).cloned().or_else(|| dynamic(name)) {
            Some(v) => {
                changed = true;
                v
            }
            None => c[0].to_string(),
        }
    });
    if changed {
        interpolate_at(&out, scope, depth + 1)
    } else {
        out.into_owned()
    }
}

/// Nearest explicit auth: the request's own, else the closest folder's, else none.
pub fn effective_auth(req: &ApiRequest, chain: &[FolderSettings]) -> Auth {
    if req.auth != Auth::Inherit {
        return req.auth.clone();
    }
    chain.iter().rev().find(|f| f.auth != Auth::Inherit).map(|f| f.auth.clone()).unwrap_or(Auth::None)
}

pub struct Prepared {
    pub method: String,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Values that must not follow a redirect to another site.
    pub secrets: std::collections::HashSet<String>,
}

#[derive(Debug)]
pub struct PrepareError(pub String);

fn has(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name))
}

/// `decodeURIComponent`, or the input when it is not valid percent-encoded UTF-8.
pub fn decode_component(s: &str) -> String {
    let b = s.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c == b'%' && !(i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit()) {
            return s.to_string();
        }
    }
    percent_encoding::percent_decode_str(s).decode_utf8().map(|c| c.into_owned()).unwrap_or_else(|_| s.to_string())
}

/// WHATWG `URLSearchParams` mutation: re-serialise the whole query as form-urlencoded.
fn set_query(url: &mut Url, pairs: &[(String, String)]) {
    if pairs.is_empty() {
        url.set_query(Some(""));
        return;
    }
    let q = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish();
    url.set_query(Some(&q));
}

fn query_pairs(url: &Url) -> Vec<(String, String)> {
    url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()
}

static UNSET_VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{\s*[^{}\s]+\s*\}\}").unwrap());
static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*://").unwrap());

pub fn prepare(req: &ApiRequest, chain: &[FolderSettings], scope: &mut Scope) -> Result<Prepared, PrepareError> {
    let sc = scope.clone();
    let i = |s: &str| interpolate(s, &sc);
    let mut raw = i(&req.url).trim().to_string();
    if raw.is_empty() {
        return Err(PrepareError(crate::i18n::t("Enter a URL first", "ใส่ URL ก่อน").into()));
    }
    // A variable left in the address (e.g. {{baseUrl}} with no environment picked) would
    // otherwise be sent as a host name and fail with a confusing ENOTFOUND.
    let origin = SCHEME.replace(&raw, "");
    let origin = origin.split(['/', '?', '#']).next().unwrap_or("");
    if let Some(m) = UNSET_VAR.find(origin) {
        return Err(PrepareError(crate::tr!(
            "Variable {} has no value — no environment is selected, or the selected environment does not define it (pick one in the Environment box at the top right)",
            "ตัวแปร {} ไม่มีค่า — ยังไม่ได้เลือก environment หรือ environment ที่เลือกไม่มีตัวแปรนี้ (เลือกที่ช่อง Environment มุมขวาบน)",
            m.as_str()
        )));
    }
    if !SCHEME.is_match(&raw) {
        raw = format!("http://{raw}");
    }
    let mut url = Url::parse(&raw).map_err(|_| PrepareError(crate::tr!("Invalid URL: {raw}", "URL ไม่ถูกต้อง: {raw}")))?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(PrepareError(crate::i18n::t("Only http and https are supported", "รองรับแค่ http และ https").into()));
    }
    // The editor keeps params as typed; decode %xx first so they are not encoded twice.
    let add: Vec<(String, String)> = req
        .params
        .iter()
        .filter(|p| p.enabled && !p.key.is_empty())
        .map(|p| (decode_component(&i(&p.key)), decode_component(&i(&p.value))))
        .collect();
    if !add.is_empty() {
        let mut pairs = query_pairs(&url);
        pairs.extend(add);
        set_query(&mut url, &pairs);
    }

    let mut headers: Vec<(String, String)> =
        req.headers.iter().filter(|h| h.enabled && !h.key.is_empty()).map(|h| (i(&h.key), i(&h.value))).collect();

    let mut secret = |v: &str| {
        let r = i(v);
        if super::model::js_len(&r) >= 4 {
            scope.sensitive.insert(r.clone());
        }
        r
    };
    let mut extra_sensitive = Vec::new();
    match effective_auth(req, chain) {
        Auth::Bearer { token } if !has(&headers, "authorization") => {
            let t = secret(&token);
            headers.push(("Authorization".into(), format!("Bearer {t}")));
        }
        Auth::Basic { username, password } if !has(&headers, "authorization") => {
            let p = secret(&password);
            let b64 = base64::engine::general_purpose::STANDARD.encode(format!("{}:{p}", i(&username)));
            extra_sensitive.push(b64.clone());
            headers.push(("Authorization".into(), format!("Basic {b64}")));
        }
        Auth::Apikey { key, value, r#in } if !key.is_empty() => {
            let k = i(&key);
            if r#in == KeyIn::Query {
                let v = secret(&value);
                let mut pairs = query_pairs(&url);
                match pairs.iter().position(|(n, _)| *n == k) {
                    Some(at) => {
                        pairs[at].1 = v;
                        let mut seen = false;
                        pairs.retain(|(n, _)| {
                            if *n != k {
                                return true;
                            }
                            let keep = !seen;
                            seen = true;
                            keep
                        });
                    }
                    None => pairs.push((k, v)),
                }
                set_query(&mut url, &pairs);
            } else if !has(&headers, &k) {
                let v = secret(&value);
                headers.push((k, v));
            }
        }
        _ => {}
    }
    scope.sensitive.extend(extra_sensitive);

    let set_type = |headers: &mut Vec<(String, String)>, t: &str| {
        if !has(headers, "content-type") {
            headers.push(("Content-Type".into(), t.into()));
        }
    };
    let body = match &req.body {
        Body::None => None,
        Body::Json { text } => {
            set_type(&mut headers, "application/json");
            Some(i(text).into_bytes())
        }
        Body::Raw { text, content_type } => {
            set_type(&mut headers, content_type.as_deref().filter(|c| !c.is_empty()).unwrap_or("text/plain"));
            Some(i(text).into_bytes())
        }
        Body::Form { fields } => {
            let pairs: Vec<(String, String)> =
                fields.iter().filter(|f| f.enabled && !f.key.is_empty()).map(|f| (i(&f.key), i(&f.value))).collect();
            set_type(&mut headers, "application/x-www-form-urlencoded");
            Some(url::form_urlencoded::Serializer::new(String::new()).extend_pairs(&pairs).finish().into_bytes())
        }
        Body::Multipart { fields } => {
            let boundary = format!("----formdata-devhub-{:016x}", rand::thread_rng().gen::<u64>());
            let esc = |s: &str| s.replace('\n', "%0A").replace('\r', "%0D").replace('"', "%22");
            let mut out: Vec<u8> = Vec::new();
            for f in fields.iter().filter(|f| f.enabled && !f.key.is_empty()) {
                out.extend(format!("--{boundary}\r\n").as_bytes());
                let name = esc(&i(&f.key));
                if f.kind == FieldType::File {
                    let Some(src) = f.src.as_deref().filter(|s| !s.is_empty()) else {
                        out.truncate(out.len() - boundary.len() - 4);
                        continue;
                    };
                    let bytes = upload_file(src)?;
                    let file = src.rsplit(['/', '\\']).next().unwrap_or(src);
                    out.extend(
                        format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n", esc(file))
                            .as_bytes(),
                    );
                    out.extend(bytes);
                } else {
                    let v = i(&f.value).replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
                    out.extend(format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{v}").as_bytes());
                }
                out.extend(b"\r\n");
            }
            out.extend(format!("--{boundary}--\r\n").as_bytes());
            // The boundary must match, so this one always wins over a user-set content-type.
            headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
            headers.push(("Content-Type".into(), format!("multipart/form-data; boundary={boundary}")));
            Some(out)
        }
    };
    if !has(&headers, "user-agent") {
        headers.push(("User-Agent".into(), concat!("DevHub/", env!("CARGO_PKG_VERSION")).into()));
    }
    if !has(&headers, "accept") {
        headers.push(("Accept".into(), "*/*".into()));
    }
    if !has(&headers, "accept-encoding") {
        headers.push(("Accept-Encoding".into(), "gzip, deflate, br".into()));
    }
    Ok(Prepared { method: req.method.clone(), url, headers, body, secrets: scope.sensitive.clone() })
}

/// Largest file a multipart field may send.
pub const MAX_UPLOAD: u64 = 50 * 1024 * 1024;

/// Reads a multipart file field. The path comes from the request file, which may be an
/// imported (untrusted) collection, so a hostile `src` such as `~/.ssh/id_rsa` must not be
/// sent just because the user pressed Send: absolute paths only, symlinks resolved first,
/// regular files only, and nothing hidden (dot files or folders: `.ssh`, `.env`, `.aws`, `.git`)
/// or inside system and app-data folders (keychains, browser profiles, DevHub's own data).
pub fn upload_file(src: &str) -> Result<Vec<u8>, PrepareError> {
    let refuse = |why: &str| Err(PrepareError(crate::tr!("Cannot send this file ({why}): {src}", "ส่งไฟล์นี้ไม่ได้ ({why}): {src}")));
    let p = std::path::Path::new(src);
    if !p.is_absolute() {
        return refuse(crate::i18n::t("must be a full path", "ต้องเป็น path เต็ม"));
    }
    let Ok(real) = std::fs::canonicalize(p) else {
        return Err(PrepareError(crate::tr!("Cannot open the file: {src}", "เปิดไฟล์ไม่ได้: {src}")));
    };
    if let Some(why) = upload_refusal(&real) {
        return refuse(why);
    }
    let meta = std::fs::metadata(&real).map_err(|_| PrepareError(crate::tr!("Cannot open the file: {src}", "เปิดไฟล์ไม่ได้: {src}")))?;
    if !meta.is_file() {
        return refuse(crate::i18n::t("not a file", "ไม่ใช่ไฟล์"));
    }
    if meta.len() > MAX_UPLOAD {
        return refuse(crate::i18n::t("larger than 50 MB", "ใหญ่เกิน 50 MB"));
    }
    std::fs::read(&real).map_err(|_| PrepareError(crate::tr!("Cannot open the file: {src}", "เปิดไฟล์ไม่ได้: {src}")))
}

/// Why a (canonical) path may not be uploaded, if it may not.
pub fn upload_refusal(real: &std::path::Path) -> Option<&'static str> {
    use std::path::Component;
    let names: Vec<String> = real
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();
    if names.iter().any(|n| n.starts_with('.')) {
        return Some(crate::i18n::t("hidden file or folder", "ไฟล์หรือโฟลเดอร์ซ่อน"));
    }
    let lower: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    let first = lower.first().map(String::as_str).unwrap_or("");
    // macOS / Linux system folders (canonical paths: /etc is /private/etc on macOS).
    let tmp = (first == "tmp") || (first == "private" && lower.get(1).map(String::as_str) == Some("tmp"));
    if !tmp && ["etc", "private", "system", "var", "proc", "sys", "dev", "root"].contains(&first) {
        return Some(crate::i18n::t("system folder", "โฟลเดอร์ระบบ"));
    }
    // Windows: C:\Windows, C:\ProgramData (the drive prefix is not a Normal component).
    if ["windows", "programdata"].contains(&first) {
        return Some(crate::i18n::t("system folder", "โฟลเดอร์ระบบ"));
    }
    // Per-user app data: ~/Library (macOS) and AppData (Windows) hold keychains, browser
    // profiles and DevHub's own database.
    if lower.iter().any(|n| n == "library" || n == "appdata") && lower.len() >= 3 {
        let at = lower.iter().position(|n| n == "library" || n == "appdata").unwrap_or(0);
        if at >= 2 || first == "library" {
            return Some(crate::i18n::t("app data folder", "โฟลเดอร์ข้อมูลแอป"));
        }
    }
    None
}

/// `encodeURIComponent`.
pub fn encode_component(s: &str) -> String {
    const SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')');
    percent_encoding::utf8_percent_encode(s, SET).to_string()
}

/// Replace every sensitive value in a string (longest first, raw and URI-encoded).
pub fn mask_sensitive(s: &str, sensitive: &HashSet<String>) -> String {
    let mut list: Vec<&String> = sensitive.iter().collect();
    list.sort_by(|a, b| super::model::js_len(b).cmp(&super::model::js_len(a)).then_with(|| a.cmp(b)));
    let mut out = s.to_string();
    for v in list {
        if v.is_empty() {
            continue;
        }
        if out.contains(v.as_str()) {
            out = out.replace(v.as_str(), MASK);
        }
        let enc = encode_component(v);
        if enc != *v && out.contains(&enc) {
            out = out.replace(&enc, MASK);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(pairs: &[(&str, &str)]) -> Scope {
        let kv: Vec<Kv> = pairs.iter().map(|(k, v)| Kv::new(*k, *v)).collect();
        build_scope(&[Vars::Plain(&kv)])
    }

    #[test]
    fn interpolates_nested_and_dynamic() {
        let s = scope(&[("a", "{{b}}/x"), ("b", "B")]);
        assert_eq!(interpolate("{{a}} {{ b }} {{nope}}", &s), "B/x B {{nope}}");
        assert_eq!(interpolate("{{$guid}}", &s).len(), 36);
        let loop_ = scope(&[("x", "{{x}}")]);
        assert_eq!(interpolate("{{x}}", &loop_), "{{x}}");
    }

    #[test]
    fn secrets_are_only_used_when_loaded() {
        let env = vec![EnvVar { key: "t".into(), value: String::new(), enabled: true, secret: true, is_set: None }];
        assert!(build_scope(&[Vars::Env(&env, None)]).values.is_empty());
        let m = HashMap::from([("t".to_string(), "tok-1234".to_string())]);
        let s = build_scope(&[Vars::Env(&env, Some(&m))]);
        assert!(s.sensitive.contains("tok-1234"));
    }

    #[test]
    fn upload_files_are_limited_to_plain_user_files() {
        use std::path::Path;
        for bad in [
            "/Users/me/.ssh/id_rsa",
            "/Users/me/project/.env",
            "/Users/me/.aws/credentials",
            "/Users/me/repo/.git/config",
            "/private/etc/passwd",
            "/etc/shadow",
            "/Users/me/Library/Keychains/login.keychain-db",
            "/Users/me/Library/Application Support/tech.devhub.app/devhub.db",
            "/Library/Keychains/System.keychain",
            "/System/Library/x",
        ] {
            assert!(upload_refusal(Path::new(bad)).is_some(), "{bad}");
        }
        for ok in ["/Users/me/Desktop/photo.png", "/Users/me/work/api/fixtures/upload.pdf", "/tmp/x.png", "/private/tmp/x.png", "/Volumes/USB/a.csv"] {
            assert_eq!(upload_refusal(Path::new(ok)), None, "{ok}");
        }
        assert!(upload_file("relative/file.txt").is_err());
        // A symlink to a hidden file is judged by where it points.
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let hidden = root.join(".secret");
        std::fs::create_dir(&hidden).unwrap();
        std::fs::write(hidden.join("key"), "k").unwrap();
        std::fs::write(root.join("plain.txt"), "hello").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(hidden.join("key"), root.join("innocent.png")).unwrap();
            let e = upload_file(root.join("innocent.png").to_str().unwrap()).unwrap_err();
            assert!(e.0.contains("hidden"), "{}", e.0);
        }
        assert!(upload_file(root.to_str().unwrap()).is_err(), "a folder is not a file");
        // tempdir lives under /var/folders on macOS, a system folder; on Linux /tmp is fine.
        if upload_refusal(&root).is_none() {
            assert_eq!(upload_file(root.join("plain.txt").to_str().unwrap()).unwrap(), b"hello");
        }
    }

    #[test]
    fn prepares_query_auth_and_defaults() {
        let mut s = scope(&[("tok", "abcd1234")]);
        let mut r = ApiRequest::blank("r");
        r.url = "example.com/a?x=1%202".into();
        r.params = vec![Kv::new("q", "a%20b"), Kv::new("z", "c d")];
        r.auth = Auth::Apikey { key: "key".into(), value: "{{tok}}".into(), r#in: KeyIn::Query };
        let p = prepare(&r, &[], &mut s).unwrap();
        assert_eq!(p.url.as_str(), "http://example.com/a?x=1+2&q=a+b&z=c+d&key=abcd1234");
        assert!(s.sensitive.contains("abcd1234"));
        assert_eq!(p.headers.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["User-Agent", "Accept", "Accept-Encoding"]);
        r.url = "ftp://x".into();
        assert!(prepare(&r, &[], &mut s).is_err());
        assert_eq!(mask_sensitive("k=abcd1234 a%2Fb", &HashSet::from(["abcd1234".into(), "a/b".into()])), "k=•••••• ••••••");
    }

    #[test]
    fn an_unset_variable_in_the_address_says_so() {
        let mut s = scope(&[("id", "7")]);
        let mut r = ApiRequest::blank("r");
        r.url = "{{baseUrl}}/find/{{id}}".into();
        let e = prepare(&r, &[], &mut s).err().unwrap().0;
        assert!(e.contains("{{baseUrl}}") && e.contains("environment"), "{e}");
        r.url = "https://{{host}}:8080/x".into();
        assert!(prepare(&r, &[], &mut s).err().unwrap().0.contains("{{host}}"));
        // A variable left in the path or query is sent as typed, as before.
        r.url = "https://example.com/{{nope}}?q={{nope}}".into();
        assert!(prepare(&r, &[], &mut s).is_ok());
    }
}
