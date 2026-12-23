//! Postman Collection v2.0/v2.1 and environments <-> DevHub model. Pure functions (no disk).

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use super::curl::js_pretty;
use super::model::{js_take, ApiRequest, Auth, Body, EnvVar, Environment, FieldType, FolderSettings, KeyIn, Kv, MultipartField, Scripts, HTTP_METHODS};

pub enum Node {
    Folder { settings: FolderSettings, children: Vec<Node> },
    Request { request: ApiRequest },
}

pub struct ImportResult {
    pub settings: FolderSettings,
    pub children: Vec<Node>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct ImportError(pub String);

const SCHEMA_V21: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";
pub fn scripts_warning() -> &'static str {
    crate::i18n::t(
        "Has pre-request/test scripts: they run in a sandbox when you press Send (part of pm.*)",
        "มี pre-request/test script: รันใน sandbox ตอนกด Send (pm.* บางส่วน)",
    )
}

/// JS `String`-ish: undefined/null → '', string as is, anything else as JSON.
fn s(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(x)) => x.clone(),
        Some(other) => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn desc(d: Option<&Value>) -> Option<String> {
    let t = match d {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Object(o)) if o.contains_key("content") => s(o.get("content")),
        _ => String::new(),
    };
    (!t.is_empty()).then_some(t)
}

fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(x)) => !x.is_empty(),
        _ => true,
    }
}

fn kv(list: Option<&Value>) -> Vec<Kv> {
    arr(list)
        .iter()
        .filter_map(|x| {
            let key = x.get("key")?.as_str()?;
            Some(Kv { key: key.into(), value: s(x.get("value")), enabled: !truthy(x.get("disabled")), description: desc(x.get("description")) })
        })
        .collect()
}

fn auth_from(a: Option<&Value>, warnings: &mut Vec<String>, at: &str, missing: Auth) -> Auth {
    let Some(a) = a.filter(|a| a.is_object()) else { return missing };
    let Some(t) = a.get("type").and_then(Value::as_str).filter(|t| !t.is_empty()) else { return missing };
    let get = |k: &str| match a.get(t) {
        Some(Value::Array(list)) => s(list.iter().find(|x| x.get("key").and_then(Value::as_str) == Some(k)).and_then(|x| x.get("value"))),
        Some(Value::Object(o)) => s(o.get(k)),
        _ => String::new(),
    };
    match t {
        "noauth" => Auth::None,
        "inherit" => Auth::Inherit,
        "bearer" => Auth::Bearer { token: get("token") },
        "basic" => Auth::Basic { username: get("username"), password: get("password") },
        "apikey" => Auth::Apikey { key: get("key"), value: get("value"), r#in: if get("in") == "query" { KeyIn::Query } else { KeyIn::Header } },
        other => {
            warnings.push(crate::tr!("{at}: auth type {other} is not supported yet (set to none)", "{at}: auth แบบ {other} ยังไม่รองรับ (ตั้งเป็น none)"));
            Auth::None
        }
    }
}

fn scripts_from(events: Option<&Value>) -> Scripts {
    let get = |listen: &str| {
        let e = arr(events).iter().find(|x| x.get("listen").and_then(Value::as_str) == Some(listen))?;
        let exec = e.get("script")?.get("exec")?;
        let text = match exec {
            Value::Array(lines) => lines.iter().map(|l| l.as_str().map(str::to_string).unwrap_or_else(|| s(Some(l)))).collect::<Vec<_>>().join("\n"),
            Value::String(x) => x.clone(),
            _ => String::new(),
        };
        (!text.trim().is_empty()).then_some(text)
    };
    Scripts { pre_request: get("prerequest"), test: get("test") }
}

fn url_from(u: Option<&Value>) -> (String, Vec<Kv>) {
    let raw = match u {
        Some(Value::String(x)) => x.clone(),
        Some(o) => o.get("raw").and_then(Value::as_str).unwrap_or("").to_string(),
        None => String::new(),
    };
    let base = raw.split_once('?').map(|(b, _)| b.to_string()).unwrap_or_else(|| raw.clone());
    if let Some(q) = u.and_then(|o| o.get("query")).filter(|q| q.is_array()) {
        return (base, kv(Some(q)));
    }
    let params = raw
        .split_once('?')
        .map(|(_, q)| {
            q.split('&')
                .filter(|p| !p.is_empty())
                .map(|p| match p.split_once('=') {
                    Some((k, v)) => Kv::new(k, v),
                    None => Kv::new(p, ""),
                })
                .collect()
        })
        .unwrap_or_default();
    (base, params)
}

fn body_from(b: Option<&Value>, headers: &[Kv], warnings: &mut Vec<String>, at: &str) -> Body {
    let Some(b) = b.filter(|b| b.is_object()) else { return Body::None };
    let Some(mode) = b.get("mode").and_then(Value::as_str).filter(|m| !m.is_empty()) else { return Body::None };
    match mode {
        "raw" => {
            let text = b.get("raw").and_then(Value::as_str).unwrap_or("").to_string();
            let lang = b.pointer("/options/raw/language").and_then(Value::as_str);
            let ct = headers.iter().find(|h| h.key.eq_ignore_ascii_case("content-type")).map(|h| h.value.as_str()).unwrap_or("");
            if lang == Some("json") || ct.contains("json") {
                return Body::Json { text };
            }
            let content_type = match lang {
                Some("xml") => Some("application/xml"),
                Some("html") => Some("text/html"),
                Some("javascript") => Some("application/javascript"),
                Some("text") => Some("text/plain"),
                _ => None,
            };
            Body::Raw { text, content_type: content_type.map(str::to_string) }
        }
        "urlencoded" => Body::Form { fields: kv(b.get("urlencoded")) },
        "formdata" => Body::Multipart {
            fields: arr(b.get("formdata"))
                .iter()
                .filter_map(|x| {
                    let key = x.get("key")?.as_str()?;
                    let file = x.get("type").and_then(Value::as_str) == Some("file");
                    Some(MultipartField {
                        key: key.into(),
                        value: if file { String::new() } else { s(x.get("value")) },
                        enabled: !truthy(x.get("disabled")),
                        description: None,
                        kind: if file { FieldType::File } else { FieldType::Text },
                        src: if file { x.get("src").and_then(Value::as_str).map(str::to_string) } else { None },
                    })
                })
                .collect(),
        },
        "graphql" => {
            // Sent as a JSON body, which is what Postman does on the wire.
            let g = b.get("graphql");
            let vars = g
                .and_then(|g| g.get("variables"))
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .and_then(|v| serde_json::from_str::<Value>(v).ok())
                .unwrap_or_else(|| json!({}));
            let query = g.and_then(|g| g.get("query")).and_then(Value::as_str).unwrap_or("");
            Body::Json { text: js_pretty(&json!({ "query": query, "variables": vars })) }
        }
        other => {
            warnings.push(crate::tr!("{at}: body type {other} is not supported yet", "{at}: body แบบ {other} ยังไม่รองรับ"));
            Body::None
        }
    }
}

fn name_of(v: Option<&Value>, fallback: &str) -> String {
    let n = js_take(v.and_then(Value::as_str).unwrap_or(""), 200);
    if n.is_empty() {
        fallback.into()
    } else {
        n
    }
}

fn request_from(item: &Value, warnings: &mut Vec<String>, path: &str) -> ApiRequest {
    let r = match item.get("request") {
        Some(Value::String(u)) => json!({ "url": u, "method": "GET" }),
        Some(o @ Value::Object(_)) => o.clone(),
        _ => json!({}),
    };
    let method = r.get("method").and_then(Value::as_str).unwrap_or("GET").to_uppercase();
    let known = HTTP_METHODS.contains(&method.as_str());
    if !known {
        warnings.push(crate::tr!("{path}: method {method} is not supported yet (using GET)", "{path}: method {method} ยังไม่รองรับ (ใช้ GET)"));
    }
    let headers = if r.get("header").is_some_and(Value::is_array) { kv(r.get("header")) } else { vec![] };
    let (url, params) = url_from(r.get("url"));
    let body = body_from(r.get("body"), &headers, warnings, path);
    let docs = match r.get("description") {
        Some(Value::Null) | None => desc(item.get("description")),
        d => desc(d),
    };
    ApiRequest {
        name: name_of(item.get("name"), "Request"),
        method: if known { method } else { "GET".into() },
        url,
        params,
        headers,
        body,
        auth: auth_from(r.get("auth"), warnings, path, Auth::Inherit),
        scripts: scripts_from(item.get("event")),
        docs,
    }
}

fn items_from(items: Option<&Value>, warnings: &mut Vec<String>, path: &str) -> Vec<Node> {
    arr(items)
        .iter()
        .map(|it| {
            let is_folder = it.get("item").is_some_and(Value::is_array);
            let fallback = if it.get("item").is_some_and(|x| !x.is_null()) { "Folder" } else { "Request" };
            let name = name_of(it.get("name"), fallback);
            let p = format!("{path}/{name}");
            if is_folder {
                if !arr(it.get("variable")).is_empty() {
                    warnings.push(crate::tr!("{p}: folder-level variables were moved into this folder", "{p}: ตัวแปรระดับ folder ถูกย้ายไปไว้ใน folder นี้"));
                }
                let settings = FolderSettings {
                    name,
                    auth: auth_from(it.get("auth"), warnings, &p, Auth::Inherit),
                    variables: kv(it.get("variable")),
                    scripts: scripts_from(it.get("event")),
                    docs: desc(it.get("description")),
                };
                Node::Folder { settings, children: items_from(it.get("item"), warnings, &p) }
            } else {
                Node::Request { request: request_from(it, warnings, &p) }
            }
        })
        .collect()
}

fn has_scripts(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Folder { settings, children } => !settings.scripts.is_empty() || has_scripts(children),
        Node::Request { request } => !request.scripts.is_empty(),
    })
}

pub fn import_collection(c: &Value) -> Result<ImportResult, ImportError> {
    let info = c.get("info").filter(|i| i.is_object());
    if !c.is_object() || info.is_none() || !c.get("item").is_some_and(Value::is_array) {
        return Err(ImportError(crate::i18n::t("Not a Postman Collection (no info/item)", "ไม่ใช่ Postman Collection (ไม่มี info/item)").into()));
    }
    let info = info.unwrap();
    if let Some(schema) = info.get("schema").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        if !schema.contains("v2.1") && !schema.contains("v2.0") {
            return Err(ImportError(crate::i18n::t("Only Postman Collection v2.0/v2.1 is supported", "รองรับแค่ Postman Collection v2.0/v2.1").into()));
        }
    }
    let mut warnings = vec![];
    let name = name_of(info.get("name"), "Imported");
    let scripts = scripts_from(c.get("event"));
    let children = items_from(c.get("item"), &mut warnings, &name);
    if !scripts.is_empty() || has_scripts(&children) {
        warnings.push(scripts_warning().into());
    }
    let settings = FolderSettings {
        auth: auth_from(c.get("auth"), &mut warnings, &name, Auth::None),
        variables: kv(c.get("variable")),
        scripts,
        docs: desc(info.get("description")),
        name,
    };
    Ok(ImportResult { settings, children, warnings })
}

/// Postman environment export → DevHub environment. Secret-typed values are returned for the keychain.
pub fn import_environment(e: &Value) -> Result<(Environment, HashMap<String, String>), ImportError> {
    let Some(values) = e.get("values").and_then(Value::as_array) else {
        return Err(ImportError(crate::i18n::t("Not a Postman environment (no values)", "ไม่ใช่ Postman environment (ไม่มี values)").into()));
    };
    let mut secrets = HashMap::new();
    let variables = values
        .iter()
        .filter_map(|v| {
            let key = v.get("key")?.as_str().filter(|k| !k.is_empty())?;
            let secret = v.get("type").and_then(Value::as_str) == Some("secret");
            if secret {
                secrets.insert(key.to_string(), s(v.get("value")));
            }
            Some(EnvVar {
                key: key.into(),
                value: if secret { String::new() } else { s(v.get("value")) },
                enabled: v.get("enabled") != Some(&Value::Bool(false)),
                secret,
                is_set: None,
            })
        })
        .collect();
    let name = js_take(e.get("name").and_then(Value::as_str).unwrap_or(""), 100);
    Ok((Environment { name: if name.is_empty() { "Imported".into() } else { name }, variables }, secrets))
}

// --- export ------------------------------------------------------------------------------

fn pm_kv(list: &[Kv]) -> Value {
    Value::Array(
        list.iter()
            .map(|x| {
                let mut o = Map::new();
                o.insert("key".into(), json!(x.key));
                o.insert("value".into(), json!(x.value));
                if !x.enabled {
                    o.insert("disabled".into(), json!(true));
                }
                if let Some(d) = x.description.as_ref().filter(|d| !d.is_empty()) {
                    o.insert("description".into(), json!(d));
                }
                Value::Object(o)
            })
            .collect(),
    )
}

fn pm_auth(a: &Auth) -> Option<Value> {
    let kvs = |pairs: &[(&str, &str)]| -> Value { pairs.iter().map(|(k, v)| json!({ "key": k, "value": v, "type": "string" })).collect() };
    Some(match a {
        Auth::Inherit => return None,
        Auth::None => json!({ "type": "noauth" }),
        Auth::Bearer { token } => json!({ "type": "bearer", "bearer": kvs(&[("token", token)]) }),
        Auth::Basic { username, password } => json!({ "type": "basic", "basic": kvs(&[("username", username), ("password", password)]) }),
        Auth::Apikey { key, value, r#in } => json!({ "type": "apikey", "apikey": kvs(&[("key", key), ("value", value), ("in", if *r#in == KeyIn::Query { "query" } else { "header" })]) }),
    })
}

fn pm_events(s: &Scripts) -> Option<Value> {
    let mut out = vec![];
    fn lines(t: &str) -> Vec<&str> {
        t.split('\n').collect()
    }
    if let Some(p) = s.pre_request.as_deref().filter(|p| !p.is_empty()) {
        out.push(json!({ "listen": "prerequest", "script": { "type": "text/javascript", "exec": lines(p) } }));
    }
    if let Some(t) = s.test.as_deref().filter(|t| !t.is_empty()) {
        out.push(json!({ "listen": "test", "script": { "type": "text/javascript", "exec": lines(t) } }));
    }
    (!out.is_empty()).then_some(Value::Array(out))
}

fn pm_body(b: &Body) -> Option<Value> {
    Some(match b {
        Body::None => return None,
        Body::Json { text } => json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": "json" } } }),
        Body::Raw { text, content_type } => {
            let ct = content_type.as_deref().unwrap_or("");
            let lang = if ct.contains("xml") {
                "xml"
            } else if ct.contains("html") {
                "html"
            } else if ct.contains("javascript") {
                "javascript"
            } else {
                "text"
            };
            json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": lang } } })
        }
        Body::Form { fields } => json!({ "mode": "urlencoded", "urlencoded": pm_kv(fields) }),
        Body::Multipart { fields } => json!({ "mode": "formdata", "formdata": fields.iter().map(|f| {
            let mut o = Map::new();
            o.insert("key".into(), json!(f.key));
            if f.kind == FieldType::File {
                o.insert("type".into(), json!("file"));
                o.insert("src".into(), json!(f.src.as_deref().unwrap_or("")));
            } else {
                o.insert("type".into(), json!("text"));
                o.insert("value".into(), json!(f.value));
            }
            if !f.enabled { o.insert("disabled".into(), json!(true)); }
            Value::Object(o)
        }).collect::<Vec<_>>() }),
    })
}

static URL_PARTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^([a-z][a-z0-9+.-]*)://([^/?#]*)(/[^?#]*)?").unwrap());

fn pm_url(url: &str, params: &[Kv]) -> Value {
    let enabled: Vec<&Kv> = params.iter().filter(|p| p.enabled).collect();
    let raw = if enabled.is_empty() {
        url.to_string()
    } else {
        let q: Vec<String> = enabled.iter().map(|p| if p.value.is_empty() { p.key.clone() } else { format!("{}={}", p.key, p.value) }).collect();
        format!("{url}?{}", q.join("&"))
    };
    let m = URL_PARTS.captures(url);
    let (proto, host, path) = match &m {
        Some(c) => (Some(c[1].to_string()), c[2].to_string(), c.get(3).map(|x| x.as_str().to_string()).unwrap_or_default()),
        None => {
            let h = url.split('/').next().unwrap_or("").to_string();
            let p = url[h.len()..].to_string();
            (None, h, p)
        }
    };
    let mut o = Map::new();
    o.insert("raw".into(), json!(raw));
    if let Some(p) = proto {
        o.insert("protocol".into(), json!(p));
    }
    o.insert("host".into(), json!(host.split('.').collect::<Vec<_>>()));
    o.insert("path".into(), json!(path.split('/').filter(|x| !x.is_empty()).collect::<Vec<_>>()));
    if !params.is_empty() {
        o.insert("query".into(), pm_kv(params));
    }
    Value::Object(o)
}

fn pm_items(nodes: &[Node]) -> Value {
    Value::Array(
        nodes
            .iter()
            .map(|n| {
                let mut o = Map::new();
                match n {
                    Node::Folder { settings, children } => {
                        o.insert("name".into(), json!(settings.name));
                        o.insert("item".into(), pm_items(children));
                        if let Some(a) = pm_auth(&settings.auth) {
                            o.insert("auth".into(), a);
                        }
                        if let Some(e) = pm_events(&settings.scripts) {
                            o.insert("event".into(), e);
                        }
                        if !settings.variables.is_empty() {
                            o.insert("variable".into(), pm_kv(&settings.variables));
                        }
                        if let Some(d) = settings.docs.as_ref().filter(|d| !d.is_empty()) {
                            o.insert("description".into(), json!(d));
                        }
                    }
                    Node::Request { request: r } => {
                        o.insert("name".into(), json!(r.name));
                        if let Some(e) = pm_events(&r.scripts) {
                            o.insert("event".into(), e);
                        }
                        let mut q = Map::new();
                        q.insert("method".into(), json!(r.method));
                        q.insert("header".into(), pm_kv(&r.headers));
                        if let Some(b) = pm_body(&r.body) {
                            q.insert("body".into(), b);
                        }
                        if let Some(a) = pm_auth(&r.auth) {
                            q.insert("auth".into(), a);
                        }
                        q.insert("url".into(), pm_url(&r.url, &r.params));
                        if let Some(d) = r.docs.as_ref().filter(|d| !d.is_empty()) {
                            q.insert("description".into(), json!(d));
                        }
                        o.insert("request".into(), Value::Object(q));
                        o.insert("response".into(), json!([]));
                    }
                }
                Value::Object(o)
            })
            .collect(),
    )
}

pub fn export_collection(settings: &FolderSettings, children: &[Node]) -> Value {
    let mut info = Map::new();
    info.insert("_postman_id".into(), json!(uuid::Uuid::new_v4().to_string()));
    info.insert("name".into(), json!(settings.name));
    info.insert("schema".into(), json!(SCHEMA_V21));
    if let Some(d) = settings.docs.as_ref().filter(|d| !d.is_empty()) {
        info.insert("description".into(), json!(d));
    }
    let mut o = Map::new();
    o.insert("info".into(), Value::Object(info));
    o.insert("item".into(), pm_items(children));
    if !matches!(settings.auth, Auth::Inherit | Auth::None) {
        o.insert("auth".into(), pm_auth(&settings.auth).unwrap());
    }
    if let Some(e) = pm_events(&settings.scripts) {
        o.insert("event".into(), e);
    }
    if !settings.variables.is_empty() {
        o.insert("variable".into(), pm_kv(&settings.variables));
    }
    Value::Object(o)
}

/// Secrets are exported empty: a keychain value never leaves the machine through a file.
pub fn export_environment(env: &Environment) -> Value {
    json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "name": env.name,
        "values": env.variables.iter().map(|v| json!({
            "key": v.key,
            "value": if v.secret { "" } else { v.value.as_str() },
            "type": if v.secret { "secret" } else { "default" },
            "enabled": v.enabled,
        })).collect::<Vec<_>>(),
        "_postman_variable_scope": "environment",
    })
}
