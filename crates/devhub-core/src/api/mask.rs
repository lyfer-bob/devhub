//! What history stores: the request as the user wrote it ({{vars}} unresolved), with every
//! credential masked. A `{{var}}` reference is kept as is: it names the secret, not its value.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::curl::js_pretty;
use super::model::{ApiRequest, Auth, Body, Kv, Scripts, MASK, SENSITIVE_HEADERS};
use super::resolve::{decode_component, mask_sensitive};

static SENSITIVE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)pass(word)?|secret|token|api[-_]?key|auth|credential|session|cookie|signature").unwrap());
static VAR_REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\{\{[^{}]+\}\}\s*$").unwrap());

pub fn sensitive_key(k: &str) -> bool {
    SENSITIVE_KEY.is_match(k)
}

fn m(v: &str) -> String {
    if v.is_empty() || VAR_REF.is_match(v) {
        v.to_string()
    } else {
        MASK.to_string()
    }
}

fn mask_kv(list: &[Kv], sensitive: &HashSet<String>, key_test: impl Fn(&str) -> bool) -> Vec<Kv> {
    list.iter()
        .map(|x| Kv { value: if key_test(&x.key) { m(&x.value) } else { mask_sensitive(&x.value, sensitive) }, ..x.clone() })
        .collect()
}

fn mask_auth(a: &Auth) -> Auth {
    match a {
        Auth::Bearer { token } => Auth::Bearer { token: m(token) },
        Auth::Basic { username, password } => Auth::Basic { username: username.clone(), password: m(password) },
        Auth::Apikey { key, value, r#in } => Auth::Apikey { key: key.clone(), value: m(value), r#in: *r#in },
        other => other.clone(),
    }
}

static JSON_PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"("([^"]*)"\s*:\s*)"([^"]*)""#).unwrap());

/// Mask values of sensitive-looking keys anywhere in a JSON document.
pub fn mask_json_text(text: &str, sensitive: &HashSet<String>) -> String {
    fn walk(v: &Value, sensitive: &HashSet<String>) -> Value {
        match v {
            Value::Array(a) => Value::Array(a.iter().map(|x| walk(x, sensitive)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| {
                        let nv = match x {
                            Value::String(s) if sensitive_key(k) => Value::String(m(s)),
                            _ => walk(x, sensitive),
                        };
                        (k.clone(), nv)
                    })
                    .collect(),
            ),
            Value::String(s) => Value::String(mask_sensitive(s, sensitive)),
            other => other.clone(),
        }
    }
    match serde_json::from_str::<Value>(text) {
        Ok(v) => js_pretty(&walk(&v, sensitive)),
        // Not plain JSON (e.g. contains {{vars}} outside strings): mask `"key": "value"` pairs textually.
        Err(_) => {
            let t = JSON_PAIR.replace_all(text, |c: &regex::Captures| {
                if sensitive_key(&c[2]) {
                    format!("{}\"{}\"", &c[1], m(&c[3]))
                } else {
                    c[0].to_string()
                }
            });
            mask_sensitive(&t, sensitive)
        }
    }
}

static QUERY_PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([?&])([^=&#]+)=([^&#]*)").unwrap());

pub fn mask_url(url: &str, sensitive: &HashSet<String>) -> String {
    let masked = QUERY_PAIR.replace_all(url, |c: &regex::Captures| {
        if sensitive_key(&decode_component(&c[2])) {
            format!("{}{}={}", &c[1], &c[2], m(&c[3]))
        } else {
            c[0].to_string()
        }
    });
    mask_sensitive(&masked, sensitive)
}

pub fn mask_request(req: &ApiRequest, sensitive: &HashSet<String>) -> ApiRequest {
    let header_test = |k: &str| SENSITIVE_HEADERS.contains(&k.to_lowercase().as_str()) || sensitive_key(k);
    let body = match &req.body {
        Body::Json { text } => Body::Json { text: mask_json_text(text, sensitive) },
        Body::Raw { text, content_type } => Body::Raw { text: mask_sensitive(text, sensitive), content_type: content_type.clone() },
        Body::Form { fields } => Body::Form { fields: mask_kv(fields, sensitive, sensitive_key) },
        Body::Multipart { fields } => Body::Multipart {
            fields: fields
                .iter()
                .map(|f| {
                    let mut f = f.clone();
                    f.value = if sensitive_key(&f.key) { m(&f.value) } else { mask_sensitive(&f.value, sensitive) };
                    f
                })
                .collect(),
        },
        Body::None => Body::None,
    };
    ApiRequest {
        url: mask_url(&req.url, sensitive),
        params: mask_kv(&req.params, sensitive, sensitive_key),
        headers: mask_kv(&req.headers, sensitive, header_test),
        auth: mask_auth(&req.auth),
        body,
        scripts: Scripts::default(),
        ..req.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::model::{MultipartField, FieldType};

    #[test]
    fn masks_literal_credentials_in_history() {
        let mut r = ApiRequest::blank("r");
        r.url = "https://x.test/a?api_key=abc123&page=2".into();
        r.headers = vec![Kv::new("Authorization", "Bearer literal-token"), Kv::new("Cookie", "sid=1"), Kv::new("X-Trace", "ok")];
        r.auth = Auth::Basic { username: "u".into(), password: "hunter22".into() };
        r.body = Body::Form { fields: vec![Kv::new("client_secret", "zzz")] };
        r.scripts.test = Some("pm.test()".into());
        let s = serde_json::to_string(&mask_request(&r, &HashSet::new())).unwrap();
        for secret in ["abc123", "literal-token", "sid=1", "hunter22", "zzz", "pm.test"] {
            assert!(!s.contains(secret), "{secret} in {s}");
        }
        assert!(s.contains("page=2"));
        assert!(s.contains(r#""key":"X-Trace","value":"ok""#));
        let mp = Body::Multipart { fields: vec![MultipartField { key: "token".into(), value: "{{t}}".into(), enabled: true, description: None, kind: FieldType::Text, src: None }] };
        r.body = mp.clone();
        assert_eq!(mask_request(&r, &HashSet::new()).body, mp);
    }

    #[test]
    fn masks_json_bodies() {
        let set = HashSet::from(["pw-SECRET".to_string()]);
        assert_eq!(mask_json_text(r#"{"user":"me","password":"x","n":{"t":"pw-SECRET"}}"#, &set), "{\n  \"user\": \"me\",\n  \"password\": \"••••••\",\n  \"n\": {\n    \"t\": \"••••••\"\n  }\n}");
        assert_eq!(mask_json_text(r#"{"token": "abc", "n": {{num}}}"#, &set), r#"{"token": "••••••", "n": {{num}}}"#);
        assert_eq!(mask_json_text(r#"{"password":"{{password}}"}"#, &set), "{\n  \"password\": \"{{password}}\"\n}");
    }
}
