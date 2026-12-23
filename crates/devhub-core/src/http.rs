//! Request/response shapes shared by every transport (Tauri IPC, the test server).

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::Value;

pub(crate) const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Body {
    #[default]
    None,
    Json(Value),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub method: String,
    /// Path under `/api`, with the query string, e.g. `/repos/1/log?skip=0`.
    pub path: String,
    #[serde(default)]
    pub body: Body,
}

/// Non-JSON response (exports, images): bytes as base64.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Raw {
    pub content_type: String,
    pub disposition: Option<String>,
    pub data: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Response {
    pub status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json: Option<Value>,
    /// Large JSON that is already text (sent as `json` too): no tree is built for it.
    #[serde(rename = "json", skip_serializing_if = "Option::is_none")]
    pub text: Option<Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<Raw>,
}

impl Response {
    pub fn json(status: u16, v: Value) -> Self {
        Self { status, json: Some(v), text: None, raw: None }
    }
    pub fn text(status: u16, v: Box<RawValue>) -> Self {
        Self { status, json: None, text: Some(v), raw: None }
    }
    /// The JSON body, whichever way it is held.
    pub fn into_value(self) -> Value {
        match (self.json, self.text) {
            (Some(v), _) => v,
            (None, Some(t)) => serde_json::from_str(t.get()).unwrap_or(Value::Null),
            _ => Value::Null,
        }
    }
    pub fn error(status: u16, code: &str) -> Self {
        Self::json(status, serde_json::json!({ "error": code }))
    }
    pub fn raw(status: u16, content_type: &str, disposition: Option<String>, bytes: &[u8]) -> Self {
        Self {
            status,
            json: None,
            text: None,
            raw: Some(Raw {
                content_type: content_type.to_string(),
                disposition,
                data: B64.encode(bytes),
            }),
        }
    }
}

/// `/a/b?x=1` → (`/a/b`, `x=1`).
pub fn split_path(p: &str) -> (&str, &str) {
    match p.split_once('?') {
        Some((a, b)) => (a, b),
        None => (p, ""),
    }
}

/// A request path must be a plain absolute path under the API (no scheme, host, `..` or `\`).
pub fn path_ok(p: &str) -> bool {
    let (path, _) = split_path(p);
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && !path.split('/').any(|seg| seg == ".." || seg == ".")
        && !path.chars().any(|c| c.is_control())
        && p.len() <= 4096
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_query() {
        assert_eq!(split_path("/a?x=1"), ("/a", "x=1"));
        assert_eq!(split_path("/a"), ("/a", ""));
    }

    #[test]
    fn rejects_odd_paths() {
        assert!(path_ok("/repos/1/log?skip=0"));
        for bad in ["repos", "//evil.com/x", "/a/../b", "/a\\b", "/a/./b", "/a\nb", "http://x/y"] {
            assert!(!path_ok(bad), "{bad}");
        }
    }

    #[test]
    fn body_round_trips() {
        let r: Request = serde_json::from_str(
            r#"{"method":"PUT","path":"/x","body":{"kind":"json","value":{"a":1}}}"#,
        )
        .unwrap();
        assert!(matches!(r.body, Body::Json(_)));
        let r: Request = serde_json::from_str(r#"{"method":"GET","path":"/x"}"#).unwrap();
        assert!(matches!(r.body, Body::None));
    }
}
