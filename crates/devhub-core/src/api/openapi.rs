//! OpenAPI 3 (Swagger) → Postman v2.1 collection + environment, so a backend's own API docs
//! (e.g. NestJS `/api-json`) become a working collection through the existing importer.
//!
//! - One folder per tag (spec order), one request per operation.
//! - URL `{{baseUrl}}/path`, path parameters as `{{name}}`, query parameters listed but off.
//! - JSON bodies filled from `example`/`default`/schema (with `$ref`, cycles cut).
//! - Bearer security → collection auth `Bearer {{access_token}}`; operations with
//!   `security: []` get no auth.
//! - An environment with `baseUrl` (from `servers` or where the spec was downloaded) and a
//!   secret `access_token` (kept in the keychain once filled in).

use serde_json::{json, Map, Value};

#[derive(Debug)]
pub struct Converted {
    pub collection: Value,
    pub environment: Value,
    pub operations: usize,
}

const METHODS: [&str; 7] = ["get", "post", "put", "patch", "delete", "head", "options"];

/// `source`: where the spec came from (resolves relative `servers` and is the fallback base).
pub fn convert(spec: &Value, source: Option<&str>, name: Option<&str>) -> Result<Converted, String> {
    let version = spec.get("openapi").and_then(Value::as_str).unwrap_or("");
    if !version.starts_with('3') {
        return Err(if spec.get("swagger").is_some() {
            crate::i18n::t("Only OpenAPI 3 is supported (this file is Swagger 2)", "รองรับ OpenAPI 3 เท่านั้น (ไฟล์นี้เป็น Swagger 2)").into()
        } else {
            crate::i18n::t("Not an OpenAPI file (no openapi: 3.x)", "ไม่ใช่ไฟล์ OpenAPI (ไม่มี openapi: 3.x)").into()
        });
    }
    let paths = spec.get("paths").and_then(Value::as_object).ok_or(crate::i18n::t("The OpenAPI file has no paths", "ไฟล์ OpenAPI ไม่มี paths"))?;
    let title = name
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .or(spec.pointer("/info/title").and_then(Value::as_str))
        .unwrap_or("OpenAPI")
        .to_string();
    let base = base_url(spec, source);
    let schemes = spec.pointer("/components/securitySchemes").and_then(Value::as_object);
    let bearer_names: Vec<String> = schemes
        .map(|s| {
            s.iter()
                .filter(|(_, v)| {
                    v.get("type").and_then(Value::as_str) == Some("http")
                        && v.get("scheme").and_then(Value::as_str).is_some_and(|x| x.eq_ignore_ascii_case("bearer"))
                        || v.get("type").and_then(Value::as_str) == Some("oauth2")
                        || v.get("type").and_then(Value::as_str) == Some("openIdConnect")
                })
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default();
    let global_security = spec.get("security");
    let uses_bearer = |sec: Option<&Value>| match sec.and_then(Value::as_array) {
        Some(list) => list.iter().any(|req| req.as_object().is_some_and(|o| o.keys().any(|k| bearer_names.contains(k)))),
        None => false,
    };

    // Folders in the spec's tag order, then any tag first seen on an operation.
    let mut folders: Vec<(String, Vec<Value>)> = spec
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| t.get("name").and_then(Value::as_str).map(|n| (n.to_string(), vec![])))
        .collect();
    let mut loose: Vec<Value> = vec![];
    let mut operations = 0;
    let mut any_bearer = false;

    for (path, item) in paths {
        let Some(item) = item.as_object() else { continue };
        let shared_params: Vec<Value> = item.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default();
        for m in METHODS {
            let Some(op) = item.get(m).filter(|o| o.is_object()) else { continue };
            operations += 1;
            let mut params = shared_params.clone();
            params.extend(op.get("parameters").and_then(Value::as_array).cloned().unwrap_or_default());
            let params: Vec<Value> = params.iter().map(|p| deref(spec, p, 0)).collect();

            let url_path = path_template(path);
            let query: Vec<Value> = params
                .iter()
                .filter(|p| p.get("in").and_then(Value::as_str) == Some("query"))
                .map(|p| {
                    let mut o = json!({
                        "key": p.get("name").and_then(Value::as_str).unwrap_or(""),
                        "value": scalar(&param_example(spec, p)),
                        "disabled": !p.get("required").and_then(Value::as_bool).unwrap_or(false),
                    });
                    if let Some(d) = p.get("description").and_then(Value::as_str) {
                        o["description"] = json!(d);
                    }
                    o
                })
                .collect();
            let mut headers: Vec<Value> = params
                .iter()
                .filter(|p| p.get("in").and_then(Value::as_str) == Some("header"))
                .map(|p| {
                    json!({
                        "key": p.get("name").and_then(Value::as_str).unwrap_or(""),
                        "value": scalar(&param_example(spec, p)),
                        "disabled": !p.get("required").and_then(Value::as_bool).unwrap_or(false),
                    })
                })
                .collect();

            let raw_url = format!("{{{{baseUrl}}}}{url_path}");
            let mut url = json!({ "raw": raw_url });
            if !query.is_empty() {
                let qs: Vec<String> = query
                    .iter()
                    .filter(|q| !q["disabled"].as_bool().unwrap_or(false))
                    .map(|q| format!("{}={}", q["key"].as_str().unwrap_or(""), q["value"].as_str().unwrap_or("")))
                    .collect();
                if !qs.is_empty() {
                    url["raw"] = json!(format!("{raw_url}?{}", qs.join("&")));
                }
                url["query"] = json!(query);
            }

            let mut request = json!({ "method": m.to_uppercase(), "url": url });
            if let Some(body) = op.get("requestBody").map(|b| deref(spec, b, 0)) {
                if let Some((body, content_type)) = request_body(spec, &body) {
                    if let Some(ct) = content_type {
                        headers.push(json!({ "key": "Content-Type", "value": ct }));
                    }
                    request["body"] = body;
                }
            }
            if !headers.is_empty() {
                request["header"] = json!(headers);
            }
            let sec = op.get("security").or(global_security);
            if sec.and_then(Value::as_array).is_some_and(Vec::is_empty) {
                request["auth"] = json!({ "type": "noauth" });
            } else if uses_bearer(sec) {
                any_bearer = true;
            }
            let doc = [op.get("summary"), op.get("description")]
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            if !doc.is_empty() {
                request["description"] = json!(doc);
            }
            let name = op
                .get("summary")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string())
                .or_else(|| op.get("operationId").and_then(Value::as_str).map(|s| s.split('_').next_back().unwrap_or(s).to_string()))
                .unwrap_or_else(|| path.to_string());
            let entry = json!({ "name": format!("{} {name}", m.to_uppercase()), "request": request });

            match op.get("tags").and_then(Value::as_array).and_then(|t| t.first()).and_then(Value::as_str) {
                Some(tag) => match folders.iter_mut().find(|(n, _)| n == tag) {
                    Some((_, items)) => items.push(entry),
                    None => folders.push((tag.to_string(), vec![entry])),
                },
                None => loose.push(entry),
            }
        }
    }
    if operations == 0 {
        return Err(crate::i18n::t("The OpenAPI file has no endpoints", "ไฟล์ OpenAPI ไม่มี endpoint").into());
    }
    // A spec that declares bearer auth but sets it per controller (NestJS) still wants it.
    any_bearer |= !bearer_names.is_empty();

    let mut items: Vec<Value> = folders
        .into_iter()
        .filter(|(_, items)| !items.is_empty())
        .map(|(name, items)| json!({ "name": name, "item": items }))
        .collect();
    items.extend(loose);
    let mut collection = json!({
        "info": {
            "name": title,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
        },
        "item": items,
    });
    if let Some(d) = spec.pointer("/info/description").and_then(Value::as_str).filter(|d| !d.is_empty()) {
        collection["info"]["description"] = json!(d);
    }
    let mut values = vec![json!({ "key": "baseUrl", "value": base, "type": "default", "enabled": true })];
    if any_bearer {
        collection["auth"] = json!({ "type": "bearer", "bearer": [{ "key": "token", "value": "{{access_token}}", "type": "string" }] });
        values.push(json!({ "key": "access_token", "value": "", "type": "secret", "enabled": true }));
    }
    let environment = json!({ "name": env_name(&base), "values": values });
    Ok(Converted { collection, environment, operations })
}

/// `/users/{id}` → `/users/{{id}}`.
fn path_template(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        match rest[i..].find('}') {
            Some(j) => {
                out.push_str(&format!("{{{{{}}}}}", &rest[i + 1..i + j]));
                rest = &rest[i + j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn base_url(spec: &Value, source: Option<&str>) -> String {
    let src = source.and_then(|s| url::Url::parse(s).ok());
    if let Some(s) = spec.pointer("/servers/0/url").and_then(Value::as_str).filter(|s| !s.is_empty()) {
        if let Ok(u) = url::Url::parse(s) {
            return u.as_str().trim_end_matches('/').to_string();
        }
        if let Some(Ok(u)) = src.as_ref().map(|b| b.join(s)) {
            return u.as_str().trim_end_matches('/').to_string();
        }
    }
    match src {
        Some(u) if u.scheme().starts_with("http") => u.origin().ascii_serialization(),
        _ => "http://localhost:3000".into(),
    }
}

/// `https://acme-dev.example.com` → "acme-dev"; localhost → "local".
fn env_name(base: &str) -> String {
    let host = url::Url::parse(base).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
    if host.is_empty() || host == "localhost" || host == "127.0.0.1" {
        return "local".into();
    }
    host.split('.').next().unwrap_or(&host).to_string()
}

/// Follows `#/components/...` references (depth-limited).
fn deref(spec: &Value, v: &Value, depth: usize) -> Value {
    match v.get("$ref").and_then(Value::as_str) {
        Some(r) if depth < 20 => match r.strip_prefix('#').and_then(|p| spec.pointer(p)) {
            Some(t) => deref(spec, t, depth + 1),
            None => Value::Null,
        },
        Some(_) => Value::Null,
        None => v.clone(),
    }
}

fn param_example(spec: &Value, p: &Value) -> Value {
    if let Some(e) = p.get("example") {
        return e.clone();
    }
    match p.get("schema") {
        Some(s) => {
            let s = deref(spec, s, 0);
            s.get("example").or(s.get("default")).cloned().unwrap_or(Value::Null)
        }
        None => Value::Null,
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn request_body(spec: &Value, body: &Value) -> Option<(Value, Option<&'static str>)> {
    let content = body.get("content")?.as_object()?;
    if let Some((_, media)) = content.iter().find(|(k, _)| k.starts_with("application/json") || k.ends_with("+json")) {
        let example = media_example(spec, media);
        let text = serde_json::to_string_pretty(&example).unwrap_or_else(|_| "{}".into());
        return Some((json!({ "mode": "raw", "raw": text, "options": { "raw": { "language": "json" } } }), None));
    }
    if let Some(media) = content.get("application/x-www-form-urlencoded") {
        let fields = schema_fields(spec, media)
            .into_iter()
            .map(|(k, v, _)| json!({ "key": k, "value": scalar(&v) }))
            .collect::<Vec<_>>();
        return Some((json!({ "mode": "urlencoded", "urlencoded": fields }), None));
    }
    if let Some(media) = content.get("multipart/form-data") {
        let fields = schema_fields(spec, media)
            .into_iter()
            .map(|(k, v, file)| {
                if file {
                    json!({ "key": k, "type": "file", "src": "", "disabled": true })
                } else {
                    json!({ "key": k, "value": scalar(&v), "type": "text" })
                }
            })
            .collect::<Vec<_>>();
        return Some((json!({ "mode": "formdata", "formdata": fields }), None));
    }
    let (ct, media) = content.iter().next()?;
    let text = media_example(spec, media);
    let ct: &'static str = match ct.as_str() {
        "text/plain" => "text/plain",
        "application/xml" | "text/xml" => "application/xml",
        _ => return None,
    };
    Some((json!({ "mode": "raw", "raw": scalar(&text) }), Some(ct)))
}

fn media_example(spec: &Value, media: &Value) -> Value {
    if let Some(e) = media.get("example") {
        return e.clone();
    }
    if let Some(first) = media.get("examples").and_then(Value::as_object).and_then(|o| o.values().next()) {
        let e = deref(spec, first, 0);
        if let Some(v) = e.get("value") {
            return v.clone();
        }
    }
    match media.get("schema") {
        Some(s) => sample(spec, s, 0, &mut vec![]),
        None => json!({}),
    }
}

fn schema_fields(spec: &Value, media: &Value) -> Vec<(String, Value, bool)> {
    let Some(s) = media.get("schema").map(|s| deref(spec, s, 0)) else { return vec![] };
    s.get("properties")
        .and_then(Value::as_object)
        .map(|props| {
            props
                .iter()
                .map(|(k, p)| {
                    let p = deref(spec, p, 0);
                    let file = p.get("format").and_then(Value::as_str) == Some("binary")
                        || p.pointer("/items/format").and_then(Value::as_str) == Some("binary");
                    let v = if file { Value::Null } else { sample(spec, &p, 0, &mut vec![]) };
                    (k.clone(), v, file)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// An example value for a schema. `seen` cuts `$ref` cycles.
fn sample(spec: &Value, s: &Value, depth: usize, seen: &mut Vec<String>) -> Value {
    if depth > 8 {
        return Value::Null;
    }
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        if seen.iter().any(|x| x == r) {
            return Value::Null;
        }
        seen.push(r.to_string());
        let t = r.strip_prefix('#').and_then(|p| spec.pointer(p)).cloned().unwrap_or(Value::Null);
        let v = sample(spec, &t, depth + 1, seen);
        seen.pop();
        return v;
    }
    if let Some(e) = s.get("example").or(s.get("default")) {
        return e.clone();
    }
    if let Some(first) = s.get("enum").and_then(Value::as_array).and_then(|a| a.first()) {
        return first.clone();
    }
    for k in ["allOf"] {
        if let Some(list) = s.get(k).and_then(Value::as_array) {
            let mut out = Map::new();
            for part in list {
                if let Value::Object(o) = sample(spec, part, depth + 1, seen) {
                    out.extend(o);
                }
            }
            return Value::Object(out);
        }
    }
    for k in ["oneOf", "anyOf"] {
        if let Some(first) = s.get(k).and_then(Value::as_array).and_then(|a| a.first()) {
            return sample(spec, first, depth + 1, seen);
        }
    }
    let ty = match s.get("type") {
        Some(Value::String(t)) => t.as_str(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).find(|t| *t != "null").unwrap_or("string"),
        _ if s.get("properties").is_some() => "object",
        _ if s.get("items").is_some() => "array",
        _ => "",
    };
    match ty {
        "object" => {
            let mut out = Map::new();
            if let Some(props) = s.get("properties").and_then(Value::as_object) {
                for (k, p) in props {
                    out.insert(k.clone(), sample(spec, p, depth + 1, seen));
                }
            }
            Value::Object(out)
        }
        "array" => match s.get("items") {
            Some(i) => match sample(spec, i, depth + 1, seen) {
                Value::Null => json!([]),
                v => json!([v]),
            },
            None => json!([]),
        },
        "integer" | "number" => json!(0),
        "boolean" => json!(false),
        "string" => match s.get("format").and_then(Value::as_str) {
            Some("date-time") => json!("2026-01-01T00:00:00Z"),
            Some("date") => json!("2026-01-01"),
            Some("email") => json!("user@example.com"),
            Some("uuid") => json!("00000000-0000-4000-8000-000000000000"),
            _ => json!(""),
        },
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> Value {
        json!({
            "openapi": "3.0.0",
            "info": { "title": "Acme API", "version": "1" },
            "tags": [{ "name": "Acme Orders" }, { "name": "Acme Support" }],
            "paths": {
                "/orders/find/case": {
                    "post": {
                        "tags": ["Acme Orders"],
                        "summary": "Get case",
                        "requestBody": { "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CaseDto" } } } },
                        "responses": {}
                    }
                },
                "/supportconnect/member/{id}": {
                    "parameters": [{ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } }],
                    "get": {
                        "tags": ["Acme Support"],
                        "operationId": "SupportController_member",
                        "parameters": [
                            { "name": "org", "in": "query", "required": true, "schema": { "type": "string", "example": "dev" } },
                            { "name": "page", "in": "query", "schema": { "type": "integer" } }
                        ],
                        "responses": {}
                    }
                },
                "/health": { "get": { "security": [], "responses": {} } },
                "/upload": {
                    "post": {
                        "tags": ["Acme Orders"],
                        "requestBody": { "content": { "multipart/form-data": { "schema": { "type": "object", "properties": {
                            "file": { "type": "string", "format": "binary" }, "note": { "type": "string", "example": "hi" } } } } } },
                        "responses": {}
                    }
                }
            },
            "components": {
                "securitySchemes": { "access-token": { "type": "http", "scheme": "bearer" } },
                "schemas": {
                    "CaseDto": { "type": "object", "properties": {
                        "org": { "type": "string", "example": "dev" },
                        "invoice": { "type": "array", "items": { "type": "string" } },
                        "limit": { "type": "integer" },
                        "parent": { "$ref": "#/components/schemas/CaseDto" }
                    } }
                }
            }
        })
    }

    #[test]
    fn converts_operations_into_a_postman_collection() {
        let c = convert(&spec(), Some("https://acme-dev.example.com/api-json"), None).unwrap();
        assert_eq!(c.operations, 4);
        let items = c.collection["item"].as_array().unwrap();
        assert_eq!(items[0]["name"], "Acme Orders");
        assert_eq!(items[1]["name"], "Acme Support");
        assert_eq!(items[2]["name"], "GET /health");
        assert_eq!(items[2]["request"]["auth"]["type"], "noauth");

        let case = &items[0]["item"][0];
        assert_eq!(case["name"], "POST Get case");
        assert_eq!(case["request"]["url"]["raw"], "{{baseUrl}}/orders/find/case");
        let body: Value = serde_json::from_str(case["request"]["body"]["raw"].as_str().unwrap()).unwrap();
        assert_eq!(body, json!({ "org": "dev", "invoice": [""], "limit": 0, "parent": null }));

        let member = &items[1]["item"][0];
        assert_eq!(member["name"], "GET member");
        assert_eq!(member["request"]["url"]["raw"], "{{baseUrl}}/supportconnect/member/{{id}}?org=dev");
        assert_eq!(member["request"]["url"]["query"][1]["disabled"], true);

        let upload = &items[0]["item"][1];
        assert_eq!(upload["request"]["body"]["mode"], "formdata");
        assert_eq!(upload["request"]["body"]["formdata"][0]["type"], "file");

        assert_eq!(c.collection["auth"]["bearer"][0]["value"], "{{access_token}}");
        assert_eq!(c.environment["name"], "acme-dev");
        assert_eq!(c.environment["values"][0]["value"], "https://acme-dev.example.com");
        assert_eq!(c.environment["values"][1]["type"], "secret");
    }

    #[test]
    fn base_url_and_errors() {
        let mut s = spec();
        s["servers"] = json!([{ "url": "/v2" }]);
        let c = convert(&s, Some("http://localhost:3000/api-json"), Some("Mine")).unwrap();
        assert_eq!(c.environment["values"][0]["value"], "http://localhost:3000/v2");
        assert_eq!(c.environment["name"], "local");
        assert_eq!(c.collection["info"]["name"], "Mine");
        assert!(convert(&json!({ "swagger": "2.0" }), None, None).unwrap_err().contains("Swagger 2"));
        assert!(convert(&json!({ "info": {} }), None, None).is_err());
        assert!(convert(&json!({ "openapi": "3.0.0", "paths": {} }), None, None).is_err());
        assert_eq!(path_template("/a/{x}/b/{y}"), "/a/{{x}}/b/{{y}}");
    }

    /// The converted collection goes through the real Postman importer.
    #[test]
    fn imports_cleanly() {
        let c = convert(&spec(), Some("https://x.example.com/api-json"), None).unwrap();
        let r = super::super::postman::import_collection(&c.collection).unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let (env, secrets) = super::super::postman::import_environment(&c.environment).unwrap();
        assert_eq!(env.variables.len(), 2);
        assert!(secrets.contains_key("access_token"));
    }
}
