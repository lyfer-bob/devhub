//! cURL import (paste a command from browser devtools / docs) and "Generate cURL".

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::model::{ApiRequest, Auth, Body, FieldType, Kv, MultipartField, HTTP_METHODS};
use super::resolve::{decode_component, encode_component};

#[derive(Debug)]
pub struct CurlError(pub String);

fn bad<T>(m: &str) -> Result<T, CurlError> {
    Err(CurlError(m.into()))
}

static CONT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\\r?\n|\^\r?\n").unwrap());

/// POSIX-shell-like word splitting: '…', "…", $'…', backslash escapes and line continuations.
pub fn shell_words(input: &str) -> Result<Vec<String>, CurlError> {
    let s: Vec<char> = CONT.replace_all(input, " ").chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_whitespace() {
            if in_word {
                out.push(std::mem::take(&mut cur));
            }
            in_word = false;
            i += 1;
            continue;
        }
        in_word = true;
        if c == '\'' {
            let Some(end) = s[i + 1..].iter().position(|&x| x == '\'') else { return bad(crate::i18n::t("Unclosed quote", "quote ไม่ครบ")) };
            cur.extend(&s[i + 1..i + 1 + end]);
            i += end + 1;
        } else if c == '$' && s.get(i + 1) == Some(&'\'') {
            let mut j = i + 2;
            while j < s.len() && s[j] != '\'' {
                if s[j] == '\\' && j + 1 < s.len() {
                    j += 1;
                    match s[j] {
                        'n' => cur.push('\n'),
                        't' => cur.push('\t'),
                        'r' => cur.push('\r'),
                        '\'' => cur.push('\''),
                        '\\' => cur.push('\\'),
                        '"' => cur.push('"'),
                        n => {
                            cur.push('\\');
                            cur.push(n);
                        }
                    }
                } else {
                    cur.push(s[j]);
                }
                j += 1;
            }
            i = j;
        } else if c == '"' {
            let mut j = i + 1;
            while j < s.len() && s[j] != '"' {
                if s[j] == '\\' && s.get(j + 1).is_some_and(|n| "\"\\$`".contains(*n)) {
                    j += 1;
                }
                cur.push(s[j]);
                j += 1;
            }
            if j >= s.len() {
                return bad(crate::i18n::t("Unclosed quote", "quote ไม่ครบ"));
            }
            i = j;
        } else if c == '\\' && i + 1 < s.len() {
            i += 1;
            cur.push(s[i]);
        } else {
            cur.push(c);
        }
        i += 1;
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

fn split_header(h: &str) -> Kv {
    match h.find(':') {
        Some(i) => Kv::new(h[..i].trim(), h[i + 1..].trim()),
        None => Kv::new(h.trim(), ""),
    }
}

fn split_eq(v: &str) -> (&str, Option<&str>) {
    match v.find('=') {
        Some(i) => (&v[..i], Some(&v[i + 1..])),
        None => (v, None),
    }
}

fn form_dec(x: &str) -> String {
    decode_component(&x.replace('+', " "))
}

fn form_pairs(qs: &str, skip_empty: bool) -> Vec<Kv> {
    qs.split('&')
        .filter(|p| !(skip_empty && p.is_empty()))
        .map(|p| {
            let (k, v) = split_eq(p);
            Kv::new(form_dec(k), form_dec(v.unwrap_or("")))
        })
        .collect()
}

/// Like `JSON.stringify(v, null, 2)`.
pub fn js_pretty(v: &Value) -> String {
    fn walk(v: &Value, ind: &str, out: &mut String) {
        let inner = format!("{ind}  ");
        match v {
            Value::Number(n) => out.push_str(&n.as_f64().map(crate::export::js_num).unwrap_or_else(|| n.to_string())),
            Value::Array(a) if !a.is_empty() => {
                out.push_str("[\n");
                for (i, x) in a.iter().enumerate() {
                    out.push_str(&inner);
                    walk(x, &inner, out);
                    out.push_str(if i + 1 < a.len() { ",\n" } else { "\n" });
                }
                out.push_str(ind);
                out.push(']');
            }
            Value::Object(m) if !m.is_empty() => {
                out.push_str("{\n");
                for (i, (k, x)) in m.iter().enumerate() {
                    out.push_str(&inner);
                    out.push_str(&serde_json::to_string(k).unwrap());
                    out.push_str(": ");
                    walk(x, &inner, out);
                    out.push_str(if i + 1 < m.len() { ",\n" } else { "\n" });
                }
                out.push_str(ind);
                out.push('}');
            }
            other => out.push_str(&serde_json::to_string(other).unwrap()),
        }
    }
    let mut out = String::new();
    walk(v, "", &mut out);
    out
}

pub fn pretty_json(s: &str) -> String {
    serde_json::from_str::<Value>(s).map(|v| js_pretty(&v)).unwrap_or_else(|_| s.to_string())
}

static LOOKS_JSON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*[\[{]").unwrap());
static HAS_SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[a-z]+://").unwrap());

const TAKES_VALUE: [&str; 17] = [
    "-o", "--output", "--connect-timeout", "-m", "--max-time", "--retry", "-w", "--write-out", "--proxy", "-x",
    "--cacert", "--cert", "--key", "-E", "--resolve", "-T", "--upload-file",
];

pub fn parse_curl(cmd: &str) -> Result<ApiRequest, CurlError> {
    let words = shell_words(cmd.trim())?;
    if words.first().map(String::as_str) != Some("curl") {
        return bad(crate::i18n::t("The command must start with curl", "คำสั่งต้องขึ้นต้นด้วย curl"));
    }
    let mut method: Option<String> = None;
    let mut url = String::new();
    let mut headers: Vec<Kv> = vec![];
    let mut data: Vec<String> = vec![];
    let mut form: Vec<MultipartField> = vec![];
    let mut get = false;
    let mut user: Option<String> = None;
    let has_h = |h: &[Kv], n: &str| h.iter().any(|x| x.key.eq_ignore_ascii_case(n));

    let mut i = 1;
    while i < words.len() {
        let mut w = words[i].as_str();
        let mut val: Option<String> = None;
        if w.starts_with("--") && w.contains('=') {
            let at = w.find('=').unwrap();
            val = Some(w[at + 1..].to_string());
            w = &words[i][..at];
        }
        let mut next = || -> String {
            if let Some(v) = val.take() {
                return v;
            }
            i += 1;
            words.get(i).cloned().unwrap_or_default()
        };
        match w {
            "-X" | "--request" => method = Some(next().to_uppercase()),
            "-H" | "--header" => headers.push(split_header(&next())),
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-ascii" => data.push(next()),
            "--data-urlencode" => {
                let v = next();
                data.push(match split_eq(&v) {
                    (k, Some(x)) => format!("{k}={}", encode_component(x)),
                    (k, None) => encode_component(k),
                });
            }
            "--json" => {
                data.push(next());
                if !has_h(&headers, "content-type") {
                    headers.push(Kv::new("Content-Type", "application/json"));
                }
                if !has_h(&headers, "accept") {
                    headers.push(Kv::new("Accept", "application/json"));
                }
            }
            "-F" | "--form" | "--form-string" => {
                let v = next();
                let (key, value) = split_eq(&v);
                let value = value.unwrap_or("");
                let field = |kind, value: &str, src| MultipartField {
                    key: key.into(),
                    value: value.into(),
                    enabled: true,
                    description: None,
                    kind,
                    src,
                };
                if w != "--form-string" && value.starts_with('@') {
                    form.push(field(FieldType::File, "", Some(value[1..].split(';').next().unwrap_or("").to_string())));
                } else {
                    form.push(field(FieldType::Text, value, None));
                }
            }
            "-u" | "--user" => user = Some(next()),
            "-A" | "--user-agent" => headers.push(Kv::new("User-Agent", next())),
            "-e" | "--referer" => headers.push(Kv::new("Referer", next())),
            "-b" | "--cookie" => headers.push(Kv::new("Cookie", next())),
            "-G" | "--get" => get = true,
            "--url" => url = next(),
            "-I" | "--head" => method = Some("HEAD".into()),
            _ => {
                if TAKES_VALUE.contains(&w) {
                    next();
                } else if !w.starts_with('-') && url.is_empty() {
                    url = w.to_string();
                }
                // Other flags (-L, -k, -s, --compressed, -v …) change nothing in the request itself.
            }
        }
        i += 1;
    }
    if url.is_empty() {
        return bad(crate::i18n::t("No URL found in the curl command", "ไม่พบ URL ในคำสั่ง curl"));
    }

    let (base, query) = match url.find('?') {
        Some(q) => (url[..q].to_string(), Some(url[q + 1..].to_string())),
        None => (url.clone(), None),
    };
    let mut params: Vec<Kv> = query.map(|q| form_pairs(&q, true)).unwrap_or_default();

    let mut body = Body::None;
    if get && !data.is_empty() {
        params.extend(form_pairs(&data.join("&"), true));
    } else if !form.is_empty() {
        body = Body::Multipart { fields: form.clone() };
    } else if !data.is_empty() {
        let text = data.join("&");
        let ct = headers.iter().find(|h| h.key.eq_ignore_ascii_case("content-type")).map(|h| h.value.to_lowercase()).unwrap_or_default();
        if ct.contains("json") || (ct.is_empty() && LOOKS_JSON.is_match(&text)) {
            body = Body::Json { text: pretty_json(&text) };
        } else if ct.contains("x-www-form-urlencoded") || ct.is_empty() {
            body = Body::Form { fields: form_pairs(&text, false) };
        } else {
            body = Body::Raw { text, content_type: Some(ct) };
        }
    }
    let m = method.unwrap_or_else(|| if (!data.is_empty() && !get) || !form.is_empty() { "POST".into() } else { "GET".into() });
    let m = if HTTP_METHODS.contains(&m.as_str()) { m } else { "GET".into() };
    let final_headers = match body {
        Body::Form { .. } | Body::Multipart { .. } => headers.into_iter().filter(|h| !h.key.eq_ignore_ascii_case("content-type")).collect(),
        _ => headers,
    };
    let auth = match user {
        Some(u) => match u.find(':') {
            Some(c) => Auth::Basic { username: u[..c].into(), password: u[c + 1..].into() },
            None => Auth::Basic { username: u, password: String::new() },
        },
        None => Auth::Inherit,
    };
    let with_scheme = if HAS_SCHEME.is_match(&base) { base.clone() } else { format!("http://{base}") };
    let name = url::Url::parse(&with_scheme).map(|u| u.path().to_string()).ok().filter(|p| !p.is_empty()).unwrap_or_else(|| base.clone());
    Ok(ApiRequest {
        name: super::model::js_take(&format!("{m} {name}"), 200),
        method: m,
        url: base,
        params,
        headers: final_headers,
        body,
        auth,
        scripts: Default::default(),
        docs: None,
    })
}

fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Generate a cURL command. `url`, `headers` and text `body` are already resolved except secrets,
/// which stay as `{{name}}` so the command can be shared safely.
pub fn to_curl(method: &str, url: &str, headers: &[(String, String)], body: &Body, text: impl Fn(&str) -> String) -> String {
    let mut parts: Vec<String> = vec!["curl".into()];
    if method != "GET" || *body != Body::None {
        parts.push("-X".into());
        parts.push(method.into());
    }
    parts.push(q(url));
    let multipart = matches!(body, Body::Multipart { .. });
    for (k, v) in headers {
        let l = k.to_lowercase();
        if ["user-agent", "accept-encoding", "content-length"].contains(&l.as_str())
            || (multipart && l == "content-type")
            || (l == "accept" && v == "*/*")
        {
            continue;
        }
        parts.push("-H".into());
        parts.push(q(&format!("{k}: {v}")));
    }
    match body {
        Body::Json { text: t } | Body::Raw { text: t, .. } => {
            parts.push("--data-raw".into());
            parts.push(q(&text(t)));
        }
        Body::Form { fields } => {
            for f in fields.iter().filter(|f| f.enabled && !f.key.is_empty()) {
                parts.push("--data-urlencode".into());
                parts.push(q(&format!("{}={}", text(&f.key), text(&f.value))));
            }
        }
        Body::Multipart { fields } => {
            for f in fields.iter().filter(|f| f.enabled && !f.key.is_empty()) {
                parts.push("-F".into());
                parts.push(q(&if f.kind == FieldType::File {
                    format!("{}=@{}", text(&f.key), f.src.as_deref().unwrap_or(""))
                } else {
                    format!("{}={}", text(&f.key), text(&f.value))
                }));
            }
        }
        Body::None => {}
    }
    let mut out = String::new();
    for (i, w) in parts.iter().enumerate() {
        if i == 0 {
            out.push_str(w);
        } else if w.starts_with('-') {
            out.push_str(" \\\n  ");
            out.push_str(w);
        } else {
            out.push(' ');
            out.push_str(w);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn splits_shell_words_like_a_shell() {
        assert_eq!(
            shell_words("curl 'a b' \"c \\\"d\\\"\" $'e\\nf' g\\ h \\\n  -X").unwrap(),
            ["curl", "a b", "c \"d\"", "e\nf", "g h", "-X"]
        );
        assert!(shell_words("curl 'x").is_err());
    }

    #[test]
    fn parses_copy_as_curl() {
        let r = parse_curl(
            "curl 'https://api.example.com/v1/orders?status=paid&q=a%20b' \\\n  -H 'accept: application/json' \\\n  -H 'authorization: Bearer abc' \\\n  -H 'content-type: application/json' \\\n  --data-raw '{\"id\":42}' \\\n  --compressed",
        )
        .unwrap();
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://api.example.com/v1/orders");
        assert_eq!(r.name, "POST /v1/orders");
        assert_eq!(r.params, vec![Kv::new("status", "paid"), Kv::new("q", "a b")]);
        assert_eq!(r.body, Body::Json { text: "{\n  \"id\": 42\n}".into() });
        assert_eq!(r.headers.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), ["accept", "authorization", "content-type"]);
    }

    #[test]
    fn handles_form_multipart_get_user_and_method() {
        let r = parse_curl("curl -d a=1 -d b=2 example.com").unwrap();
        assert_eq!((r.method.as_str(), r.body), ("POST", Body::Form { fields: vec![Kv::new("a", "1"), Kv::new("b", "2")] }));
        let r = parse_curl("curl -F note=hi -F file=@/tmp/x.png https://x.test").unwrap();
        assert_eq!(
            serde_json::to_value(&r.body).unwrap(),
            json!({ "mode": "multipart", "fields": [
                { "key": "note", "value": "hi", "enabled": true, "type": "text" },
                { "key": "file", "value": "", "enabled": true, "type": "file", "src": "/tmp/x.png" }] })
        );
        let r = parse_curl("curl -G -d q=x https://x.test/s").unwrap();
        assert_eq!((r.method.as_str(), r.params, r.body), ("GET", vec![Kv::new("q", "x")], Body::None));
        let r = parse_curl("curl -u me:pw -X DELETE https://x.test/1").unwrap();
        assert_eq!((r.method.as_str(), r.auth), ("DELETE", Auth::Basic { username: "me".into(), password: "pw".into() }));
        assert!(parse_curl("wget x").is_err());
        assert!(parse_curl("curl -s").is_err());
    }

    #[test]
    fn generates_and_round_trips() {
        let c = to_curl(
            "POST",
            "https://x.test/a",
            &[("Authorization".into(), "Bearer {{t}}".into()), ("Accept".into(), "*/*".into())],
            &Body::Json { text: "{\"p\":\"it's\"}".into() },
            |s| s.to_string(),
        );
        assert_eq!(c, "curl \\\n  -X POST 'https://x.test/a' \\\n  -H 'Authorization: Bearer {{t}}' \\\n  --data-raw '{\"p\":\"it'\\''s\"}'");
        let r = parse_curl(&c).unwrap();
        assert_eq!(r.url, "https://x.test/a");
        assert_eq!(r.method, "POST");
    }
}
