//! Wire and file shapes of the API Collection (same JSON/YAML as packages/shared/src/http.ts).
//! Field order matches the zod schemas, so files written here read the same as before.

use serde::{Deserialize, Serialize};

pub const HTTP_METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
pub const MASK: &str = "••••••";
pub const SENSITIVE_HEADERS: [&str; 6] = ["authorization", "proxy-authorization", "cookie", "set-cookie", "x-api-key", "api-key"];

pub const MAX_RESPONSE_BYTES: usize = 20 * 1024 * 1024;
pub const TIMEOUT_MS: u64 = 60_000;
pub const MAX_REDIRECTS: usize = 10;
pub const HISTORY_KEEP: i64 = 1000;

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kv {
    pub key: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl Kv {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self { key: key.into(), value: value.into(), enabled: true, description: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    #[default]
    Text,
    File,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MultipartField {
    pub key: String,
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: FieldType,
    /// For type=file: absolute path of the file on this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "lowercase")]
pub enum Body {
    #[default]
    None,
    Json {
        text: String,
    },
    Raw {
        text: String,
        #[serde(default, rename = "contentType", skip_serializing_if = "Option::is_none")]
        content_type: Option<String>,
    },
    Form {
        fields: Vec<Kv>,
    },
    Multipart {
        fields: Vec<MultipartField>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum KeyIn {
    #[default]
    Header,
    Query,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Auth {
    Inherit,
    None,
    Bearer {
        token: String,
    },
    Basic {
        username: String,
        password: String,
    },
    Apikey {
        key: String,
        value: String,
        #[serde(default, rename = "in")]
        r#in: KeyIn,
    },
}

#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scripts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_request: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
}

impl Scripts {
    pub fn is_empty(&self) -> bool {
        self.pre_request.is_none() && self.test.is_none()
    }
}

fn inherit() -> Auth {
    Auth::Inherit
}
fn none() -> Auth {
    Auth::None
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiRequest {
    pub name: String,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub params: Vec<Kv>,
    #[serde(default)]
    pub headers: Vec<Kv>,
    #[serde(default)]
    pub body: Body,
    #[serde(default = "inherit")]
    pub auth: Auth,
    #[serde(default)]
    pub scripts: Scripts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
}

/// Length like JS `string.length` (UTF-16 code units), which is what zod counts.
pub fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

impl ApiRequest {
    pub fn blank(name: &str) -> Self {
        Self {
            name: name.into(),
            method: "GET".into(),
            url: String::new(),
            params: vec![],
            headers: vec![],
            body: Body::None,
            auth: Auth::Inherit,
            scripts: Scripts::default(),
            docs: None,
        }
    }

    /// Same checks as the zod schema.
    pub fn check(&self) -> Result<(), String> {
        if self.name.is_empty() || js_len(&self.name) > 200 {
            return Err("name: 1–200 characters".into());
        }
        if !HTTP_METHODS.contains(&self.method.as_str()) {
            return Err(format!("method: {} is not supported", self.method));
        }
        if js_len(&self.url) > 20_000 {
            return Err("url: too long".into());
        }
        Ok(())
    }

    pub fn parse(v: serde_json::Value) -> Result<Self, String> {
        let r: Self = serde_json::from_value(v).map_err(short)?;
        r.check()?;
        Ok(r)
    }
}

/// Like JS `s.slice(0, n)` (UTF-16 units; a split surrogate pair is dropped).
pub fn js_take(s: &str, n: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        used += c.len_utf16();
        if used > n {
            break;
        }
        out.push(c);
    }
    out
}

pub fn short(e: impl std::fmt::Display) -> String {
    e.to_string().chars().take(200).collect()
}

/// Folder or collection settings (collection.yaml / folder.yaml).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FolderSettings {
    pub name: String,
    #[serde(default = "none")]
    pub auth: Auth,
    #[serde(default)]
    pub variables: Vec<Kv>,
    #[serde(default)]
    pub scripts: Scripts,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs: Option<String>,
}

impl FolderSettings {
    pub fn named(name: &str) -> Self {
        Self { name: name.into(), auth: Auth::None, variables: vec![], scripts: Scripts::default(), docs: None }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.name.is_empty() || js_len(&self.name) > 200 {
            return Err("name: 1–200 characters".into());
        }
        Ok(())
    }
}

/// An environment variable. A secret's value lives in the keychain and is never sent to the UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EnvVar {
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub secret: bool,
    /// Output only: whether a secret has a value in the keychain.
    #[serde(default, rename = "isSet", skip_serializing_if = "Option::is_none")]
    pub is_set: Option<bool>,
}

impl EnvVar {
    pub fn check(&self) -> Result<(), String> {
        if self.key.is_empty() || js_len(&self.key) > 200 {
            return Err("key: 1–200 characters".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Environment {
    pub name: String,
    #[serde(default)]
    pub variables: Vec<EnvVar>,
}

impl Environment {
    pub fn check(&self) -> Result<(), String> {
        if self.name.is_empty() || js_len(&self.name) > 100 {
            return Err("name: 1–100 characters".into());
        }
        self.variables.iter().try_for_each(EnvVar::check)
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TreeNode {
    Folder { id: String, name: String, children: Vec<TreeNode> },
    /// `url` as written (e.g. `{{baseUrl}}/find/case`), for searching the tree.
    Request { id: String, name: String, method: String, url: String },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendBody {
    #[serde(default)]
    pub collection_id: Option<i64>,
    /// The saved request this draft belongs to, for auth/variable inheritance.
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub environment: Option<String>,
    pub request: ApiRequest,
}

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq)]
pub struct Timing {
    pub dns: f64,
    pub connect: f64,
    pub tls: f64,
    pub ttfb: f64,
    pub download: f64,
    pub total: f64,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    pub http_only: bool,
    pub secure: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_order_match_zod() {
        let r = ApiRequest::parse(json!({ "name": "r", "method": "GET", "url": "x", "extra": 1 })).unwrap();
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"name":"r","method":"GET","url":"x","params":[],"headers":[],"body":{"mode":"none"},"auth":{"type":"inherit"},"scripts":{}}"#
        );
        let k: Kv = serde_json::from_value(json!({ "key": "a", "value": "b" })).unwrap();
        assert!(k.enabled);
        let b: Body = serde_json::from_value(json!({ "mode": "raw", "text": "x", "contentType": "text/xml" })).unwrap();
        assert_eq!(serde_json::to_value(&b).unwrap(), json!({ "mode": "raw", "text": "x", "contentType": "text/xml" }));
        let a: Auth = serde_json::from_value(json!({ "type": "apikey", "key": "k", "value": "v" })).unwrap();
        assert_eq!(serde_json::to_value(&a).unwrap(), json!({ "type": "apikey", "key": "k", "value": "v", "in": "header" }));
        assert!(ApiRequest::parse(json!({ "name": "", "method": "GET", "url": "" })).is_err());
        assert!(ApiRequest::parse(json!({ "name": "x", "method": "TRACE", "url": "" })).is_err());
        let f: FolderSettings = serde_json::from_value(json!({ "name": "F" })).unwrap();
        assert_eq!(f.auth, Auth::None);
    }
}
