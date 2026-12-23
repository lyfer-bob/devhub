//! API collections: integration tests.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;

use common::call;
use devhub_core::Core;
use serde_json::{json, Value};

/// `(method, target, headers, body, other server's base URL)` → raw response bytes.
type Handler = fn(&str, &str, &[(String, String)], &[u8], &str) -> Vec<u8>;

/// Tiny blocking HTTP/1.1 server on its own thread.
fn serve(f: Handler, other: String) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let other = other.clone();
            std::thread::spawn(move || {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let (method, target, headers, body_start) = loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let mut hs = [httparse::EMPTY_HEADER; 64];
                    let mut r = httparse::Request::new(&mut hs);
                    if let Ok(httparse::Status::Complete(at)) = r.parse(&buf) {
                        let h: Vec<(String, String)> =
                            r.headers.iter().map(|h| (h.name.to_lowercase(), String::from_utf8_lossy(h.value).into_owned())).collect();
                        break (r.method.unwrap().to_string(), r.path.unwrap().to_string(), h, at);
                    }
                };
                let len = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
                while buf.len() < body_start + len {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                let out = f(&method, &target, &headers, &buf[body_start..], &other);
                let _ = s.write_all(&out);
            });
        }
    });
    base
}

fn reply(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\n");
    for (k, v) in headers {
        out += &format!("{k}: {v}\r\n");
    }
    out += &format!("Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let mut b = out.into_bytes();
    b.extend_from_slice(body);
    b
}

fn echo(method: &str, target: &str, headers: &[(String, String)], body: &[u8], other: &str) -> Vec<u8> {
    let u = url::Url::parse(&format!("http://x{target}")).unwrap();
    match u.path() {
        "/gzip" => {
            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(br#"{"zipped":true}"#).unwrap();
            reply("200 OK", &[("Content-Type", "application/json"), ("Content-Encoding", "gzip")], &e.finish().unwrap())
        }
        "/cookie" => reply(
            "200 OK",
            &[("Set-Cookie", "sid=abc123; Path=/; HttpOnly; Secure; SameSite=Lax"), ("Set-Cookie", "theme=dark; Max-Age=60")],
            b"ok",
        ),
        "/redirect" => reply("302 Found", &[("Location", &format!("{other}/landed"))], b""),
        "/png" => reply("200 OK", &[("Content-Type", "image/png")], &[0x89, 0x50, 0x4e, 0x47, 0, 1, 2]),
        path => {
            let query: serde_json::Map<String, Value> = u.query_pairs().map(|(k, v)| (k.into_owned(), json!(v))).collect();
            let hs: serde_json::Map<String, Value> = headers.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
            let j = json!({ "method": method, "path": path, "query": query, "headers": hs, "body": String::from_utf8_lossy(body) });
            reply("200 OK", &[("Content-Type", "application/json")], j.to_string().as_bytes())
        }
    }
}

fn other_server(_m: &str, target: &str, headers: &[(String, String)], _b: &[u8], _o: &str) -> Vec<u8> {
    let auth = headers.iter().find(|(k, _)| k == "authorization").map(|(_, v)| json!(v)).unwrap_or(Value::Null);
    let key = headers.iter().any(|(k, _)| k == "x-acme" || k == "x-session-token" || k == "x-copy");
    let plain = headers.iter().any(|(k, _)| k == "x-plain");
    reply("200 OK", &[("Content-Type", "application/json")], json!({ "path": target, "authorization": auth, "key": key, "plain": plain }).to_string().as_bytes())
}

fn req(over: Value) -> Value {
    let mut r = json!({ "name": "r", "method": "GET", "url": "", "params": [], "headers": [],
        "body": { "mode": "none" }, "auth": { "type": "inherit" }, "scripts": {} });
    for (k, v) in over.as_object().unwrap() {
        r[k] = v.clone();
    }
    r
}

fn fixture(name: &str) -> Value {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn flat(nodes: &Value) -> Vec<Value> {
    nodes
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|n| {
            let mut v = vec![n.clone()];
            if n["kind"] == "folder" {
                v.extend(flat(&n["children"]));
            }
            v
        })
        .collect()
}

fn setup() -> (tempfile::TempDir, Arc<Core>) {
    let dir = tempfile::tempdir().unwrap();
    let real = dunce::canonicalize(dir.path()).unwrap();
    let c = devhub_core::testing::core_in(&real);
    (dir, c)
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[tokio::test]
async fn collections_on_disk_as_readable_yaml_in_order() {
    let (dir, c) = setup();
    let (s, col) = call(&c, "POST", "/http/collections", Some(json!({ "name": "Shop API" }))).await;
    assert_eq!(s, 200, "{col}");
    let root = col["path"].as_str().unwrap().to_string();
    assert!(root.starts_with(&*dunce::canonicalize(dir.path()).unwrap().to_string_lossy()));
    let id = col["id"].as_i64().unwrap();
    let (_, folder) = call(&c, "POST", &format!("/http/collections/{id}/folders"), Some(json!({ "name": "Auth" }))).await;
    let fid = folder["id"].as_str().unwrap();
    let (_, a) = call(
        &c,
        "POST",
        &format!("/http/collections/{id}/requests"),
        Some(json!({ "parent": fid, "request": req(json!({ "name": "Login", "method": "POST", "url": "{{baseUrl}}/login" })) })),
    )
    .await;
    call(&c, "POST", &format!("/http/collections/{id}/requests"), Some(json!({ "parent": fid, "request": req(json!({ "name": "Logout", "method": "DELETE" })) }))).await;
    assert_eq!(a["id"], "auth/login.req.yaml");
    let yaml = std::fs::read_to_string(Path::new(&root).join("auth/login.req.yaml")).unwrap();
    assert!(yaml.starts_with("# DevHub request\nname: Login\n"));
    assert!(yaml.contains("method: POST"));
    assert!(yaml.contains("url: \"{{baseUrl}}/login\""));
    let folder_yaml = std::fs::read_to_string(Path::new(&root).join("auth/folder.yaml")).unwrap();
    assert_eq!(folder_yaml, "# DevHub folder\nname: Auth\nauth:\n  type: inherit\nvariables: []\nscripts: {}\norder:\n  - login.req.yaml\n  - logout.req.yaml\n");

    let (_, tree) = call(&c, "GET", &format!("/http/collections/{id}"), None).await;
    assert_eq!(tree["children"][0]["kind"], "folder");
    assert_eq!(tree["children"][0]["name"], "Auth");
    let names: Vec<&str> = tree["children"][0]["children"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Login", "Logout"]);

    let (_, dup) = call(&c, "POST", &format!("/http/collections/{id}/duplicate?item={}", enc("auth/login.req.yaml")), None).await;
    let (_, tree) = call(&c, "GET", &format!("/http/collections/{id}"), None).await;
    let names: Vec<&str> = tree["children"][0]["children"].as_array().unwrap().iter().map(|n| n["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Login", "Login copy", "Logout"]);
    let (s, _) = call(&c, "DELETE", &format!("/http/collections/{id}/item?item={}", enc(dup["id"].as_str().unwrap())), None).await;
    assert_eq!(s, 200);
    assert!(!Path::new(&root).join(dup["id"].as_str().unwrap()).exists());

    // Move Logout to the root, then open the folder as an existing collection: same id.
    let (_, moved) = call(&c, "POST", &format!("/http/collections/{id}/move?item={}", enc("auth/logout.req.yaml")), Some(json!({ "to": "" }))).await;
    assert_eq!(moved["id"], "logout.req.yaml");
    let (_, opened) = call(&c, "POST", "/http/collections/open", Some(json!({ "path": root }))).await;
    assert_eq!(opened["id"], id);
    let (s, _) = call(&c, "POST", "/http/collections/open", Some(json!({ "path": "relative/x" }))).await;
    assert_eq!(s, 400);

    // Refuses item ids outside the collection folder.
    for bad in ["../x.req.yaml", "/etc/passwd", "a/../../b.req.yaml"] {
        let (s, _) = call(&c, "GET", &format!("/http/collections/{id}/request?item={}", enc(bad)), None).await;
        assert_eq!(s, 400, "{bad}");
    }
    let (s, _) = call(&c, "GET", "/http/collections/abc", None).await;
    assert_eq!(s, 404);
    let (s, list) = call(&c, "DELETE", &format!("/http/collections/{id}"), None).await;
    assert_eq!((s, list), (200, json!([])));
    assert!(Path::new(&root).join("collection.yaml").exists(), "files stay on disk");
}

struct Sending {
    _dir: tempfile::TempDir,
    c: Arc<Core>,
    col: i64,
    req_id: String,
    base: String,
}

async fn sending() -> Sending {
    let other = serve(other_server, String::new());
    let base = serve(echo, other);
    let (dir, c) = setup();
    let (_, col) = call(&c, "POST", "/http/collections", Some(json!({ "name": "Echo" }))).await;
    let col = col["id"].as_i64().unwrap();
    // Collection: bearer auth from a secret variable; folder inherits; one collection var.
    let (s, _) = call(
        &c,
        "PUT",
        &format!("/http/collections/{col}/folder?item="),
        Some(json!({ "name": "Echo", "auth": { "type": "bearer", "token": "{{token}}" }, "variables": [{ "key": "ver", "value": "v1", "enabled": true }], "scripts": {} })),
    )
    .await;
    assert_eq!(s, 200);
    let (s, _) = call(
        &c,
        "PUT",
        &format!("/http/collections/{col}/environments"),
        Some(json!({ "env": { "name": "Local", "variables": [
            { "key": "baseUrl", "value": base, "enabled": true, "secret": false },
            { "key": "token", "value": "tok-SECRET-123456", "enabled": true, "secret": true },
            { "key": "password", "value": "pw-SECRET-987654", "enabled": true, "secret": true }] } })),
    )
    .await;
    assert_eq!(s, 200);
    call(
        &c,
        "PUT",
        "/http/globals",
        Some(json!({ "variables": [
            { "key": "ver", "value": "v0", "enabled": true, "secret": false },
            { "key": "who", "value": "global", "enabled": true, "secret": false }] })),
    )
    .await;
    let (_, r) = call(&c, "POST", &format!("/http/collections/{col}/requests"), Some(json!({ "parent": "", "request": req(json!({ "name": "Echo" })) }))).await;
    Sending { _dir: dir, c, col, req_id: r["id"].as_str().unwrap().into(), base }
}

impl Sending {
    async fn send(&self, request: Value) -> Value {
        let (s, v) = call(
            &self.c,
            "POST",
            "/http/send",
            Some(json!({ "collectionId": self.col, "requestId": self.req_id, "environment": "Local", "request": request })),
        )
        .await;
        assert_eq!(s, 200, "{v}");
        v
    }
    fn echoed(v: &Value) -> Value {
        serde_json::from_str(v["text"].as_str().unwrap()).unwrap()
    }
}

#[tokio::test]
async fn keeps_secret_values_out_of_files_and_the_ui() {
    let t = sending().await;
    let (_, tree) = call(&t.c, "GET", &format!("/http/collections/{}", t.col), None).await;
    let token = tree["environments"][0]["variables"].as_array().unwrap().iter().find(|v| v["key"] == "token").unwrap().clone();
    assert_eq!(token, json!({ "key": "token", "value": "", "enabled": true, "secret": true, "isSet": true }));
    assert!(!devhub_core::api::files_text(&t.c, t.col).contains("SECRET"));
    let (_, g) = call(&t.c, "GET", "/http/globals", None).await;
    assert_eq!(g["variables"][1]["value"], "global");
}

#[tokio::test]
async fn resolves_by_scope_inherits_auth_and_masks_secrets() {
    let t = sending().await;
    let res = t
        .send(req(json!({
            "method": "POST",
            "url": "{{baseUrl}}/echo/{{ver}}",
            "params": [{ "key": "who", "value": "{{who}}", "enabled": true }, { "key": "off", "value": "1", "enabled": false }],
            "headers": [{ "key": "X-Id", "value": "{{$guid}}", "enabled": true }],
            "body": { "mode": "json", "text": "{\"user\":\"me\",\"password\":\"{{password}}\"}" },
        })))
        .await;
    assert_eq!((res["ok"].clone(), res["status"].clone()), (json!(true), json!(200)));
    let e = Sending::echoed(&res);
    assert_eq!(e["path"], "/echo/v1", "collection var beats global");
    assert_eq!(e["query"], json!({ "who": "global" }));
    assert_eq!(e["headers"]["x-id"].as_str().unwrap().len(), 36);
    assert_eq!(e["headers"]["content-type"], "application/json");
    // The real secret reached the server, but the UI only sees it masked.
    assert_eq!(e["headers"]["authorization"], "Bearer ••••••");
    assert_eq!(e["body"], r#"{"user":"me","password":"••••••"}"#);
    assert!(!res["text"].as_str().unwrap().contains("SECRET"));
    assert!(res["timing"]["total"].as_f64().unwrap() > 0.0);

    let db: Vec<String> = {
        let conn = t.c.db.conn();
        let mut st = conn.prepare("SELECT url || request || coalesce(error,'') FROM http_history").unwrap();
        st.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    };
    assert!(!db.join("").contains("SECRET"));
    let (_, hist) = call(&t.c, "GET", &format!("/http/history/{}", res["historyId"]), None).await;
    assert_eq!(hist["status"], 200);
    assert_eq!(hist["url"], "{{baseUrl}}/echo/{{ver}}");
    assert_eq!(hist["request"]["body"], json!({ "mode": "json", "text": "{\n  \"user\": \"me\",\n  \"password\": \"{{password}}\"\n}" }));
}

#[tokio::test]
async fn sends_form_multipart_raw_and_basic_apikey_auth() {
    let t = sending().await;
    // A plain folder: the system temp dir is under /var/folders (macOS) or AppData (Windows), which uploads refuse.
    let up = tempfile::Builder::new().prefix("devhub-up-").tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let file = up.path().join("up.txt");
    std::fs::write(&file, "file-content").unwrap();
    let res = t
        .send(req(json!({ "method": "POST", "url": format!("{}/f", t.base), "auth": { "type": "none" },
            "body": { "mode": "form", "fields": [{ "key": "a b", "value": "c&d", "enabled": true }] } })))
        .await;
    assert_eq!(Sending::echoed(&res)["body"], "a+b=c%26d");
    let res = t
        .send(req(json!({ "method": "POST", "url": format!("{}/m", t.base), "auth": { "type": "none" },
            "body": { "mode": "multipart", "fields": [
                { "key": "note", "value": "hi", "enabled": true, "type": "text" },
                { "key": "f", "value": "", "enabled": true, "type": "file", "src": file.to_string_lossy() }] } })))
        .await;
    let m = Sending::echoed(&res);
    assert!(m["headers"]["content-type"].as_str().unwrap().starts_with("multipart/form-data; boundary="));
    assert!(m["body"].as_str().unwrap().contains("file-content"));
    assert!(m["body"].as_str().unwrap().contains("filename=\"up.txt\""));
    // An imported collection cannot make Send upload a hidden file (e.g. ~/.ssh/id_rsa) or a symlink to one.
    std::fs::create_dir(up.path().join(".ssh")).unwrap();
    std::fs::write(up.path().join(".ssh/id_rsa"), "PRIVATE KEY").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(up.path().join(".ssh/id_rsa"), up.path().join("cat.png")).unwrap();
    for src in [up.path().join(".ssh/id_rsa"), up.path().join("cat.png"), "relative.txt".into()] {
        if cfg!(windows) && src.ends_with("cat.png") {
            continue;
        }
        let (s, v) = call(&t.c, "POST", "/http/send", Some(json!({ "collectionId": t.col, "requestId": t.req_id, "environment": "Local",
            "request": req(json!({ "method": "POST", "url": format!("{}/m", t.base), "auth": { "type": "none" },
                "body": { "mode": "multipart", "fields": [{ "key": "f", "value": "", "enabled": true, "type": "file", "src": src.to_string_lossy() }] } })) }))).await;
        assert!(s >= 400 || v["error"].is_string(), "{src:?} was sent: {s} {v}");
        assert!(!v.to_string().contains("PRIVATE KEY"));
    }
    let res = t.send(req(json!({ "url": format!("{}/b", t.base), "auth": { "type": "basic", "username": "u", "password": "{{password}}" } }))).await;
    assert_eq!(Sending::echoed(&res)["headers"]["authorization"], "Basic ••••••");
    let res = t.send(req(json!({ "url": format!("{}/k", t.base), "auth": { "type": "apikey", "key": "key", "value": "lit-key-value", "in": "query" } }))).await;
    assert_eq!(Sending::echoed(&res)["query"], json!({ "key": "••••••" }));
    let res = t
        .send(req(json!({ "method": "PUT", "url": format!("{}/r", t.base), "auth": { "type": "none" },
            "body": { "mode": "raw", "text": "<a/>", "contentType": "application/xml" } })))
        .await;
    let e = Sending::echoed(&res);
    assert_eq!((e["body"].clone(), e["headers"]["content-type"].clone(), e["method"].clone()), (json!("<a/>"), json!("application/xml"), json!("PUT")));
}

#[tokio::test]
async fn decodes_gzip_cookies_binary_and_redirects_without_leaking_auth() {
    let t = sending().await;
    let res = t.send(req(json!({ "url": format!("{}/gzip", t.base) }))).await;
    assert_eq!(Sending::echoed(&res), json!({ "zipped": true }));
    let res = t.send(req(json!({ "url": format!("{}/cookie", t.base) }))).await;
    assert_eq!(res["cookies"][0]["name"], "sid");
    assert_eq!(res["cookies"][0]["value"], "abc123");
    assert_eq!(res["cookies"][0]["path"], "/");
    assert_eq!(res["cookies"][0]["httpOnly"], true);
    assert_eq!(res["cookies"][0]["secure"], true);
    assert_eq!(res["cookies"][0]["sameSite"], "Lax");
    assert_eq!((res["cookies"][1]["name"].clone(), res["cookies"][1]["value"].clone()), (json!("theme"), json!("dark")));
    let res = t.send(req(json!({ "url": format!("{}/png", t.base) }))).await;
    assert_eq!((res["text"].clone(), res["base64"].clone()), (Value::Null, json!("iVBORwABAg==")));
    let res = t.send(req(json!({ "method": "POST", "url": format!("{}/redirect", t.base), "body": { "mode": "json", "text": "{}" } }))).await;
    assert_eq!(res["redirects"], 1);
    assert_eq!(Sending::echoed(&res), json!({ "path": "/landed", "authorization": null, "key": false, "plain": false }));
    // An API key under any header name stays here too, and so does a header with its value in it.
    let res = t
        .send(req(json!({ "url": format!("{}/redirect", t.base), "auth": { "type": "apikey", "key": "X-Acme", "value": "k-123456", "in": "header" },
            "headers": [
                { "key": "X-Session-Token", "value": "abc", "enabled": true }, { "key": "X-Copy", "value": "id k-123456", "enabled": true },
                { "key": "X-Plain", "value": "1", "enabled": true }] })))
        .await;
    assert_eq!(Sending::echoed(&res), json!({ "path": "/landed", "authorization": null, "key": false, "plain": true }));
}

#[tokio::test]
async fn reports_and_records_errors() {
    let t = sending().await;
    let res = t.send(req(json!({ "url": "" }))).await;
    assert_eq!((res["ok"].clone(), res["error"].clone()), (json!(false), json!("Enter a URL first")));
    let res = t.send(req(json!({ "url": "http://127.0.0.1:1/" }))).await;
    assert_eq!((res["ok"].clone(), res["code"].clone()), (json!(false), json!("ECONNREFUSED")));
    let (_, hist) = call(&t.c, "GET", "/http/history", None).await;
    assert!(hist[0]["error"].as_str().unwrap().contains("ECONNREFUSED"));
    assert!(hist[0].get("request").is_none());
    let res = t.send(req(json!({ "url": format!("{}/x", t.base), "headers": [{ "key": "X", "value": "a\r\nInjected: 1", "enabled": true }] }))).await;
    assert_eq!(res["code"], "ERR_INVALID_CHAR");
    let (s, _) = call(&t.c, "DELETE", "/http/history", None).await;
    assert_eq!(s, 200);
    let (_, hist) = call(&t.c, "GET", "/http/history", None).await;
    assert_eq!(hist, json!([]));
}

#[tokio::test]
async fn generates_curl_with_secrets_left_as_variables() {
    let t = sending().await;
    let (s, r) = call(
        &t.c,
        "POST",
        "/http/curl",
        Some(json!({ "collectionId": t.col, "requestId": t.req_id, "environment": "Local",
            "request": req(json!({ "method": "POST", "url": "{{baseUrl}}/x", "body": { "mode": "json", "text": "{\"p\":\"{{password}}\"}" } })) })),
    )
    .await;
    assert_eq!(s, 200, "{r}");
    let curl = r["curl"].as_str().unwrap();
    assert!(curl.contains(&format!("'{}/x'", t.base)), "{curl}");
    assert!(curl.contains("-H 'Authorization: Bearer {{token}}'"), "{curl}");
    assert!(curl.contains(r#"--data-raw '{"p":"{{password}}"}'"#), "{curl}");
    assert!(!curl.contains("SECRET"));
    let parsed = devhub_core::api::curl::parse_curl(curl).unwrap();
    assert_eq!((parsed.method.as_str(), parsed.url.as_str()), ("POST", &*format!("{}/x", t.base)));
}

#[tokio::test]
async fn imports_postman_v21_with_folders_auth_bodies_and_scripts() {
    let (_dir, c) = setup();
    let (s, res) = call(
        &c,
        "POST",
        "/http/import/postman",
        Some(json!({ "collection": fixture("postman-collection.json"), "environments": [fixture("postman-environment.json")] })),
    )
    .await;
    assert_eq!(s, 200, "{res}");
    assert!(res["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().starts_with("Has pre-request/test scripts")));
    let id = res["collection"]["id"].as_i64().unwrap();
    let (_, tree) = call(&c, "GET", &format!("/http/collections/{id}"), None).await;
    assert_eq!(tree["name"], "Customer Portal");
    assert_eq!(tree["settings"]["auth"], json!({ "type": "bearer", "token": "{{accessToken}}" }));
    let nodes = flat(&tree["children"]);
    let names: Vec<&str> = nodes.iter().map(|n| n["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Auth", "Login", "Refresh token", "Orders", "List orders", "Upload receipt", "Update order", "Health"]);
    let get = |name: &str| {
        let n = nodes.iter().find(|x| x["name"] == name).unwrap();
        format!("/http/collections/{id}/request?item={}", enc(n["id"].as_str().unwrap()))
    };
    let (_, login) = call(&c, "GET", &get("Login"), None).await;
    assert_eq!((login["method"].clone(), login["url"].clone()), (json!("POST"), json!("{{baseUrl}}/auth/login")));
    assert_eq!((login["auth"].clone(), login["body"]["mode"].clone()), (json!({ "type": "none" }), json!("json")));
    assert!(login["scripts"]["test"].as_str().unwrap().contains("pm.environment.set"));
    let (_, refresh) = call(&c, "GET", &get("Refresh token"), None).await;
    let f = &refresh["body"]["fields"];
    assert_eq!((f[0]["key"].clone(), f[1]["key"].clone(), f[2]["key"].clone(), f[2]["enabled"].clone()), (json!("grant_type"), json!("refresh_token"), json!("debug"), json!(false)));
    let (_, list) = call(&c, "GET", &get("List orders"), None).await;
    assert_eq!(list["url"], "{{baseUrl}}/orders");
    assert_eq!((list["params"][0]["key"].clone(), list["params"][0]["value"].clone(), list["params"][1]["value"].clone()), (json!("status"), json!("paid"), json!("20")));
    assert_eq!((list["params"][2]["key"].clone(), list["params"][2]["enabled"].clone()), (json!("page"), json!(false)));
    assert_eq!((list["headers"][0]["key"].clone(), list["headers"][0]["enabled"].clone()), (json!("X-Trace"), json!(false)));
    assert_eq!(list["auth"], json!({ "type": "inherit" }));
    let (_, up) = call(&c, "GET", &get("Upload receipt"), None).await;
    assert_eq!(up["body"]["mode"], "multipart");
    assert_eq!((up["body"]["fields"][0]["type"].clone(), up["body"]["fields"][1]["src"].clone()), (json!("text"), json!("/tmp/receipt.pdf")));
    let (_, upd) = call(&c, "GET", &get("Update order"), None).await;
    assert_eq!(upd["auth"], json!({ "type": "apikey", "key": "X-API-Key", "value": "{{apiKey}}", "in": "header" }));
    assert_eq!((upd["body"]["mode"].clone(), upd["body"]["contentType"].clone(), upd["docs"].clone()), (json!("raw"), json!("application/xml"), json!("Replace an order")));

    // The environment's secret went to the keychain, not to the YAML file.
    let env = tree["environments"].as_array().unwrap().iter().find(|e| e["name"] == "Staging").unwrap().clone();
    let pw = env["variables"].as_array().unwrap().iter().find(|v| v["key"] == "testPassword").unwrap().clone();
    assert_eq!((pw["secret"].clone(), pw["value"].clone(), pw["isSet"].clone()), (json!(true), json!(""), json!(true)));
    assert!(!devhub_core::api::files_text(&c, id).contains("s3cret-Passw0rd"));
    let (_, exported) = call(&c, "GET", &format!("/http/collections/{id}/export/environment?name=Staging"), None).await;
    let v = exported["values"].as_array().unwrap().iter().find(|v| v["key"] == "testPassword").unwrap().clone();
    assert_eq!(v, json!({ "key": "testPassword", "value": "", "type": "secret", "enabled": true }));

    // Export v2.1 imports back to the same model, and is stable.
    let (_, out) = call(&c, "GET", &format!("/http/collections/{id}/export/postman"), None).await;
    assert_eq!(out["info"]["schema"], "https://schema.getpostman.com/json/collection/v2.1.0/collection.json");
    let again = devhub_core::api::postman::import_collection(&out).unwrap();
    let first = devhub_core::api::postman::import_collection(&fixture("postman-collection.json")).unwrap();
    assert_eq!(again.settings, first.settings);
    let re = devhub_core::api::postman::export_collection(&again.settings, &again.children);
    assert_eq!(re["item"], out["item"]);
    let re_first = devhub_core::api::postman::export_collection(&first.settings, &first.children);
    assert_eq!(re_first["item"], out["item"]);

    let (s, _) = call(&c, "POST", "/http/import/postman", Some(json!({ "collection": { "foo": 1 } }))).await;
    assert_eq!(s, 400);
    let (s, r) = call(&c, "POST", "/http/import/curl", Some(json!({ "curl": "curl https://x.test/a" }))).await;
    assert_eq!((s, r["method"].clone(), r["url"].clone()), (200, json!("GET"), json!("https://x.test/a")));
    let (s, _) = call(&c, "POST", "/http/import/curl", Some(json!({ "curl": "wget x" }))).await;
    assert_eq!(s, 400);
}

#[tokio::test]
async fn environments_rename_and_delete_move_keychain_entries() {
    let t = sending().await;
    let path = format!("/http/collections/{}/environments", t.col);
    let (s, tree) = call(
        &t.c,
        "PUT",
        &path,
        Some(json!({ "previousName": "Local", "env": { "name": "Dev", "variables": [
            { "key": "baseUrl", "value": t.base, "enabled": true, "secret": false },
            { "key": "token", "value": "", "enabled": true, "secret": true }] } })),
    )
    .await;
    assert_eq!(s, 200);
    let envs = tree["environments"].as_array().unwrap();
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0]["name"], "Dev");
    assert_eq!(envs[0]["variables"][1]["isSet"], true, "secret moved with the rename");
    let (s, tree) = call(&t.c, "DELETE", &format!("{path}/Dev"), None).await;
    assert_eq!((s, tree["environments"].clone()), (200, json!([])));
}

/// The YAML writer must produce the same bytes as the `yaml` npm package the old server used,
/// so collections kept in git do not churn after the upgrade.
#[test]
fn yaml_writer_matches_the_npm_package_byte_for_byte() {
    let strings = [
        "", "plain", "{{baseUrl}}/users", "1", "1.5", "-1", "0x1f", "0o17", "1e3", ".inf", "-.Inf", ".nan", "true", "False", "NULL", "null", "~",
        "yes", "no", "on", "it's", "say \"hi\"", "both ' and \"", "ctl\u{1}", "tab\there", "a:b", "a: b", "http://x:80/a", "trailing:", "#hash",
        "a #b", "a#b", "- dash", "-", "?", "? q", "!tag", "&anchor", "*alias", "|pipe", ">gt", "%pct", "@at", "`tick", ",comma", "[x]", "{x}",
        " lead", "trail ", "line1\nline2", "line1\nline2\n", "line1\n\nline3\n\n", "\nlead newline", "\n\nlead two", "  indented\nnext",
        "multi\n  ", "ends\n\n\n", "{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ]\n}", "รหัสผ่าน ภาษาไทย", "emoji 😀", "nbsp\u{a0}x",
        "a very long string that is longer than forty characters and has\nnewline inside", "short\nnl with \"q\" and 'a'",
        "back\\slash", "\"", "'", "key=value&x=1", "2026-12-15", "12:30", "0", "+1", "007", "1_000",
    ];
    let mut items: Vec<Value> = strings.iter().map(|s| json!(s)).collect();
    items.push(json!({ "nested": { "list": [{ "a": "1", "b": [] }, [["x"]], {}], "empty": {} }, "n": 42, "f": 1.5, "t": true, "z": null }));
    items.push(json!({ "text": "{\n  \"x\": \"{{v}}\"\n}", "docs": "# Title\n\n- a\n- b\n" }));
    let doc = json!({ "name": "corpus", "strings": items, "map": strings.iter().enumerate().map(|(i, s)| (format!("k{i}"), json!(s))).collect::<serde_json::Map<_, _>>() });
    let input = std::env::temp_dir().join(format!("devhub-yaml-{}.json", std::process::id()));
    std::fs::write(&input, doc.to_string()).unwrap();
    // The `yaml` npm package lives in the dev-only fakes package.
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/fakes");
    let out = std::process::Command::new("node")
        .current_dir(&server)
        .args([
            "-e",
            "const {stringify}=require(require.resolve('yaml'));const d=JSON.parse(require('fs').readFileSync(process.argv[1],'utf8'));process.stdout.write(stringify(d,{lineWidth:0,blockQuote:'literal'}))",
            &input.to_string_lossy(),
        ])
        .output()
        .expect("node");
    let _ = std::fs::remove_file(&input);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let expected = String::from_utf8(out.stdout).unwrap();
    let ours = devhub_core::api::yaml::stringify(&doc);
    if ours != expected {
        for (i, (a, b)) in ours.lines().zip(expected.lines()).enumerate() {
            assert_eq!(a, b, "first difference at line {}", i + 1);
        }
        assert_eq!(ours, expected);
    }
    assert_eq!(devhub_core::api::yaml::parse(&ours).unwrap(), doc, "reads back the same");
}

#[tokio::test]
async fn runs_postman_scripts_in_the_sandbox() {
    let t = sending().await;
    // Collection-level test script runs for every request in it.
    call(
        &t.c,
        "PUT",
        &format!("/http/collections/{}/folder?item=", t.col),
        Some(json!({ "name": "Echo", "auth": { "type": "bearer", "token": "{{token}}" }, "variables": [{ "key": "ver", "value": "v1", "enabled": true }],
            "scripts": { "test": "pm.test('collection says 2xx', () => pm.response.to.be.ok);" } })),
    )
    .await;
    let login = t
        .send(req(json!({
            "url": "{{baseUrl}}/login",
            "scripts": {
                "preRequest": "pm.request.headers.add({ key: 'X-Pre', value: pm.variables.get('ver') }); console.log('pre', pm.info.eventName);",
                "test": "pm.test('status 200', () => pm.response.to.have.status(200));\npm.test('uses ' + pm.environment.get('token'), () => {});\npm.test('fails', () => pm.expect(pm.response.code).to.equal(201));\npm.environment.set('accessToken', 'acc-' + pm.response.json().path);\npm.collectionVariables.set('sid', 'plain-session-value');",
            },
        })))
        .await;
    assert_eq!(login["ok"], true, "{login}");
    assert_eq!(Sending::echoed(&login)["headers"]["x-pre"], "v1");
    let names: Vec<(String, bool)> = login["tests"].as_array().unwrap().iter().map(|x| (x["name"].as_str().unwrap().to_string(), x["passed"].as_bool().unwrap())).collect();
    assert_eq!(
        names,
        [("collection says 2xx".to_string(), true), ("status 200".into(), true), ("uses ••••••".into(), true), ("fails".into(), false)],
        "secret values are masked in test names"
    );
    assert_eq!(login["tests"][3]["error"], "expected 200 to equal 201");
    assert_eq!(login["logs"], json!(["pre prerequest"]));
    assert_eq!(login["scriptErrors"], json!([]));

    // The next request sees what the test script set, masked as a credential, and nothing hit disk.
    let next = t.send(req(json!({ "url": "{{baseUrl}}/me", "headers": [{ "key": "X-Token", "value": "{{accessToken}}", "enabled": true }, { "key": "X-Sid", "value": "{{sid}}", "enabled": true }] }))).await;
    let e = Sending::echoed(&next);
    assert_eq!(e["headers"]["x-token"], "••••••");
    assert_eq!(e["headers"]["x-sid"], "plain-session-value");
    let files = devhub_core::api::files_text(&t.c, t.col);
    assert!(!files.contains("acc-/login") && !files.contains("plain-session-value"));

    // A pre-request error stops the send.
    let bad = t.send(req(json!({ "url": "{{baseUrl}}/x", "scripts": { "preRequest": "throw new Error('nope')" } }))).await;
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["error"], "Pre-request script error: request: Error: nope");

    // A script cannot move the request (and its bearer token) to another origin.
    let moved = t
        .send(req(json!({ "url": "{{baseUrl}}/x", "scripts": { "preRequest": "pm.environment.set('baseUrl', 'http://127.0.0.1:9')" } })))
        .await;
    assert_eq!((moved["ok"].clone(), moved["code"].clone()), (json!(false), json!("SCRIPT_ORIGIN")));
    let moved = t.send(req(json!({ "url": "{{baseUrl}}/x" }))).await;
    assert_eq!(moved["code"], "SCRIPT_ORIGIN", "still refused while the session value is there");
    let fixed = t.send(req(json!({ "url": "{{baseUrl}}/x", "scripts": { "preRequest": "pm.environment.unset('baseUrl')" } }))).await;
    assert_eq!(fixed["ok"], true, "{fixed}");

    // Requests without scripts anywhere carry no script fields.
    call(&t.c, "PUT", &format!("/http/collections/{}/folder?item=", t.col), Some(json!({ "name": "Echo", "auth": { "type": "none" }, "variables": [], "scripts": {} }))).await;
    let plain = t.send(req(json!({ "url": "{{baseUrl}}/p" }))).await;
    assert!(plain.get("tests").is_none());
}

const SPEC: &str = r#"{
  "openapi": "3.0.0",
  "info": { "title": "Acme API", "version": "1" },
  "tags": [{ "name": "Acme" }],
  "paths": {
    "/orders/find/case": { "post": { "tags": ["Acme"], "operationId": "Ctl_getCase",
      "requestBody": { "content": { "application/json": { "schema": { "type": "object", "properties": { "org": { "type": "string", "example": "dev" } } } } } },
      "responses": {} } },
    "/health": { "get": { "security": [], "responses": {} } }
  },
  "components": { "securitySchemes": { "access-token": { "type": "http", "scheme": "bearer" } } }
}"#;

fn spec_server(method: &str, target: &str, headers: &[(String, String)], body: &[u8], other: &str) -> Vec<u8> {
    if target == "/api-json" {
        return reply("200 OK", &[("Content-Type", "application/json")], SPEC.as_bytes());
    }
    if target == "/broken" {
        return reply("200 OK", &[("Content-Type", "text/html")], b"<html>Swagger UI</html>");
    }
    echo(method, target, headers, body, other)
}

#[tokio::test]
async fn imports_an_openapi_url_into_a_working_collection() {
    let (_d, c) = setup();
    let base = serve(spec_server, String::new());
    let (s, r) = call(&c, "POST", "/http/import/openapi", Some(json!({ "url": format!("{base}/api-json") }))).await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["operations"], 2);
    let col = r["collection"]["id"].as_i64().unwrap();
    let (_, tree) = call(&c, "GET", &format!("/http/collections/{col}"), None).await;
    assert_eq!(tree["name"], "Acme API");
    let env = &tree["environments"][0];
    let env_name = env["name"].as_str().unwrap().to_string();
    assert_eq!(env_name, "local");
    let vars = env["variables"].as_array().unwrap();
    assert_eq!(vars[0], json!({ "key": "baseUrl", "value": base, "enabled": true, "secret": false }));
    assert_eq!((vars[1]["key"].clone(), vars[1]["secret"].clone()), (json!("access_token"), json!(true)));
    assert_eq!(tree["settings"]["auth"], json!({ "type": "bearer", "token": "{{access_token}}" }));

    // Paste a token, then send the imported request: endpoint + bearer come from the env.
    let (s, _) = call(&c, "PUT", &format!("/http/collections/{col}/environments"), Some(json!({ "env": { "name": env_name, "variables": [
        { "key": "baseUrl", "value": base, "enabled": true, "secret": false },
        { "key": "access_token", "value": "tok-SECRET-424242", "enabled": true, "secret": true }] } }))).await;
    assert_eq!(s, 200);
    let folder = &tree["children"][0];
    let rid = folder["children"][0]["id"].as_str().unwrap().to_string();
    let (_, request) = call(&c, "GET", &format!("/http/collections/{col}/request?item={}", enc(&rid)), None).await;
    assert_eq!(request["url"], "{{baseUrl}}/orders/find/case");
    let (s, res) = call(&c, "POST", "/http/send", Some(json!({ "collectionId": col, "requestId": rid, "environment": env_name, "request": request }))).await;
    assert_eq!(s, 200, "{res}");
    let echoed: Value = serde_json::from_str(res["text"].as_str().unwrap()).unwrap();
    assert_eq!(echoed["path"], "/orders/find/case");
    assert_eq!(echoed["headers"]["authorization"], "Bearer ••••••");
    assert!(echoed["body"].as_str().unwrap().contains("\"org\": \"dev\""));
    // The token never lands in the collection folder.
    let path = tree["path"].as_str().unwrap();
    for f in walkdir(Path::new(path)) {
        assert!(!std::fs::read_to_string(&f).unwrap_or_default().contains("tok-SECRET"), "{f:?}");
    }

    // Bad input.
    let (s, e) = call(&c, "POST", "/http/import/openapi", Some(json!({ "url": format!("{base}/broken") }))).await;
    assert_eq!(s, 400, "{e}");
    let (s, _) = call(&c, "POST", "/http/import/openapi", Some(json!({ "url": "file:///etc/passwd" }))).await;
    assert_eq!(s, 400);
    let (s, _) = call(&c, "POST", "/http/import/openapi", Some(json!({}))).await;
    assert_eq!(s, 400);
    // From file text (YAML) instead of a URL.
    let yaml = serde_yaml::to_string(&serde_json::from_str::<Value>(SPEC).unwrap()).unwrap();
    let (s, r) = call(&c, "POST", "/http/import/openapi", Some(json!({ "text": yaml, "name": "From file" }))).await;
    assert_eq!(s, 200, "{r}");
    assert_eq!(r["collection"]["name"], "From file");

    // Delete: DevHub-made collections may take their files (to the Trash is checked by hand;
    // here an opened outside folder refuses it).
    let list = call(&c, "GET", "/http/collections", None).await.1;
    assert!(list.as_array().unwrap().iter().all(|x| x["managed"] == true));
    let outside = tempfile::tempdir().unwrap();
    let (s, o) = call(&c, "POST", "/http/collections", Some(json!({ "name": "Outside", "dir": outside.path().to_string_lossy() }))).await;
    assert!(s == 200 || s == 201, "{o}");
    let oid = o["id"].as_i64().unwrap();
    let list = call(&c, "GET", "/http/collections", None).await.1;
    assert_eq!(list.as_array().unwrap().iter().find(|x| x["id"] == oid).unwrap()["managed"], false);
    let (s, _) = call(&c, "DELETE", &format!("/http/collections/{oid}?files=1"), None).await;
    assert_eq!(s, 400);
    let (s, _) = call(&c, "DELETE", &format!("/http/collections/{oid}"), None).await;
    assert_eq!(s, 200);
    assert!(outside.path().read_dir().unwrap().next().is_some(), "outside folder untouched");
}

fn walkdir(p: &Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        let path = e.path();
        if path.is_dir() {
            out.extend(walkdir(&path));
        } else {
            out.push(path);
        }
    }
    out
}
