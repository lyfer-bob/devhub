//! Postman pre-request / test scripts in QuickJS (security rule 4).
//!
//! Each run gets a fresh QuickJS runtime with a memory cap, a stack cap and a deadline. The
//! context has the ECMAScript built-ins only: no fs, no network, no timers, no host functions.
//! Data goes in as one JSON string and comes back as one JSON string.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const PRELUDE: &str = include_str!("js/pm.js");
pub const TIMEOUT: Duration = Duration::from_secs(3);
pub const MEMORY: usize = 32 * 1024 * 1024;
pub const MAX_SCRIPT_CHARS: usize = 200_000;

#[derive(Serialize, Clone)]
pub struct Script {
    /// "collection", "folder Auth", "request" — prefixes error messages.
    #[serde(rename = "where")]
    pub at: String,
    pub code: String,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VarsIn {
    pub environment: BTreeMap<String, String>,
    pub collection: BTreeMap<String, String>,
    pub globals: BTreeMap<String, String>,
    pub environment_name: Option<String>,
}

#[derive(Serialize)]
pub struct RequestIn {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResponseIn {
    pub code: u16,
    pub status: String,
    pub headers: Vec<(String, String)>,
    pub text: Option<String>,
    pub response_time: f64,
    pub size: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TestResult {
    pub name: String,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skipped: bool,
}

/// `null` = unset.
pub type Changes = BTreeMap<String, Option<String>>;

#[derive(Deserialize, Default, Debug)]
pub struct VarChanges {
    #[serde(default)]
    pub environment: Changes,
    #[serde(default)]
    pub collection: Changes,
    #[serde(default)]
    pub globals: Changes,
    #[serde(default)]
    pub local: Changes,
}

#[derive(Deserialize, Default, Debug)]
pub struct Outcome {
    #[serde(default)]
    pub tests: Vec<TestResult>,
    #[serde(default)]
    pub logs: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
    #[serde(default)]
    pub changes: VarChanges,
    /// Pre-request only: the request headers after the scripts changed them.
    #[serde(default)]
    pub headers: Option<Vec<(String, String)>>,
}

pub struct Input<'a> {
    pub event: &'a str,
    pub scripts: Vec<Script>,
    pub vars: VarsIn,
    pub request: RequestIn,
    pub response: Option<ResponseIn>,
}

/// Runs the scripts on a blocking thread. Never fails: problems come back in `errors`.
pub async fn run(input: Input<'_>) -> Outcome {
    let total: usize = input.scripts.iter().map(|s| s.code.len()).sum();
    if total > MAX_SCRIPT_CHARS * 4 {
        return Outcome { errors: vec![crate::i18n::t("Script is too long", "script ยาวเกินไป").into()], ..Default::default() };
    }
    let data = json!({
        "event": input.event,
        "scripts": input.scripts,
        "vars": input.vars,
        "request": input.request,
        "response": input.response,
        "th": crate::i18n::is_th(),
    })
    .to_string();
    tokio::task::spawn_blocking(move || run_blocking(&data))
        .await
        .unwrap_or_else(|_| Outcome { errors: vec![crate::i18n::t("Script stopped unexpectedly", "script หยุดทำงานผิดปกติ").into()], ..Default::default() })
}

fn run_blocking(data: &str) -> Outcome {
    let fail = |m: String| Outcome { errors: vec![m], ..Default::default() };
    let rt = match rquickjs::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => return fail(crate::tr!("Could not start the sandbox: {e}", "เริ่ม sandbox ไม่ได้: {e}")),
    };
    rt.set_memory_limit(MEMORY);
    rt.set_max_stack_size(512 * 1024);
    let deadline = Instant::now() + TIMEOUT;
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let ctx = match rquickjs::Context::full(&rt) {
        Ok(c) => c,
        Err(e) => return fail(crate::tr!("Could not start the sandbox: {e}", "เริ่ม sandbox ไม่ได้: {e}")),
    };
    let res: Result<String, String> = ctx.with(|ctx| {
        let to_msg = |e: rquickjs::Error, ctx: &rquickjs::Ctx| -> String {
            if Instant::now() > deadline {
                return crate::tr!("Script ran longer than {} s and was stopped", "script ทำงานนานเกิน {} วินาที จึงถูกหยุด", TIMEOUT.as_secs());
            }
            let caught = ctx.catch();
            let detail = caught
                .as_exception()
                .and_then(|x| x.message())
                .or_else(|| caught.as_string().and_then(|s| s.to_string().ok()))
                .unwrap_or_else(|| e.to_string());
            if detail.contains("out of memory") || matches!(e, rquickjs::Error::Allocation) {
                crate::tr!("Script used more than {} MB of memory", "script ใช้หน่วยความจำเกิน {} MB", MEMORY / 1024 / 1024)
            } else {
                detail
            }
        };
        ctx.globals().set("__input", data).map_err(|e| to_msg(e, &ctx))?;
        ctx.eval::<(), _>(PRELUDE).map_err(|e| to_msg(e, &ctx))?;
        ctx.eval::<String, _>("JSON.stringify(globalThis.__out)").map_err(|e| to_msg(e, &ctx))
    });
    match res {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| fail(crate::tr!("Could not read the script result: {e}", "อ่านผลของ script ไม่ได้: {e}"))),
        Err(m) => fail(m),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(event: &str, code: &str, response: Option<ResponseIn>) -> Input<'static> {
        let mut vars = VarsIn::default();
        vars.environment.insert("token".into(), "t-123".into());
        vars.globals.insert("g".into(), "G".into());
        Input {
            event: if event == "test" { "test" } else { "prerequest" },
            scripts: vec![Script { at: "request".into(), code: code.into() }],
            vars,
            request: RequestIn { name: "r".into(), method: "GET".into(), url: "{{base}}/a".into(), headers: vec![("Accept".into(), "*/*".into())], body: Value::Null },
            response,
        }
    }

    fn resp(code: u16, text: &str) -> Option<ResponseIn> {
        Some(ResponseIn { code, status: "OK".into(), headers: vec![("Content-Type".into(), "application/json".into())], text: Some(text.into()), response_time: 12.0, size: text.len() })
    }

    #[tokio::test]
    async fn runs_tests_and_collects_variable_changes() {
        let code = r#"
            pm.test("status", () => pm.response.to.have.status(200));
            pm.test("bad status", () => pm.response.to.have.status(201));
            pm.test("json", () => { const j = pm.response.json(); pm.expect(j.token).to.be.a('string'); pm.expect(j).to.have.property('n', 2); pm.expect(j.list).to.have.lengthOf(2).and.include(3); pm.expect(j).to.eql({ token: 'abc', n: 2, list: [1, 3] }); });
            pm.test("not", () => pm.expect(1).to.not.equal(2));
            pm.test("header", () => pm.response.to.have.header('content-type'));
            pm.environment.set("accessToken", pm.response.json().token);
            pm.collectionVariables.set("n", 5);
            pm.globals.unset("g");
            console.log("got", pm.response.code, { a: 1 });
            tests["legacy"] = responseCode.code === 200;
        "#;
        let o = run(input("test", code, resp(200, r#"{"token":"abc","n":2,"list":[1,3]}"#))).await;
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        let names: Vec<(&str, bool)> = o.tests.iter().map(|t| (t.name.as_str(), t.passed)).collect();
        assert_eq!(names, [("status", true), ("bad status", false), ("json", true), ("not", true), ("header", true), ("legacy", true)]);
        assert_eq!(o.tests[1].error.as_deref(), Some("expected response to have status code 201 but got 200"));
        assert_eq!(o.changes.environment.get("accessToken"), Some(&Some("abc".into())));
        assert_eq!(o.changes.collection.get("n"), Some(&Some("5".into())));
        assert_eq!(o.changes.globals.get("g"), Some(&None));
        assert_eq!(o.logs, ["got 200 {\"a\":1}"]);
    }

    #[tokio::test]
    async fn pre_request_can_change_headers_and_variables() {
        let code = r#"
            pm.request.headers.add({ key: 'X-Sig', value: btoa(pm.environment.get('token')) });
            pm.request.headers.remove('Accept');
            pm.variables.set('base', 'http://localhost');
            if (pm.variables.replaceIn('{{g}}-{{token}}') !== 'G-t-123') throw new Error('replaceIn');
        "#;
        let o = run(input("prerequest", code, None)).await;
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(o.headers, Some(vec![("X-Sig".into(), "dC0xMjM=".into())]));
        assert_eq!(o.changes.local.get("base"), Some(&Some("http://localhost".into())));
    }

    #[tokio::test]
    async fn sandbox_has_no_host_access_and_stops_runaway_scripts() {
        for (code, want) in [
            ("require('fs')", "require"),
            ("pm.sendRequest('http://x')", "network"),
            ("fetch('http://x')", "fetch"),
            ("std.loadFile('/etc/passwd')", "std"),
            ("os.exec(['ls'])", "os"),
            ("setTimeout(() => {}, 1)", "setTimeout"),
            ("syntax error here", "SyntaxError"),
        ] {
            let o = run(input("prerequest", code, None)).await;
            assert_eq!(o.errors.len(), 1, "{code}");
            assert!(o.errors[0].contains(want), "{code}: {}", o.errors[0]);
        }
        let t0 = Instant::now();
        let o = run(input("prerequest", "while (true) {}", None)).await;
        assert!(o.errors[0].contains("longer than"), "{:?}", o.errors);
        assert!(t0.elapsed() < Duration::from_secs(6));
        let o = run(input("prerequest", "const a = []; while (true) a.push('x'.repeat(1 << 20));", None)).await;
        assert!(o.errors[0].contains("memory") || o.errors[0].contains("longer than"), "{:?}", o.errors);
        let o = run(input("prerequest", "function f() { return f(); } f();", None)).await;
        assert_eq!(o.errors.len(), 1, "stack overflow is caught: {:?}", o.errors);
        // Pentest (11.9): more ways out of the sandbox. Each either throws or finds nothing.
        for code in [
            "const g = new Function('return this')(); if (g.std || g.os || g.process || g.require) throw new Error('host');",
            "if (typeof process !== 'undefined' || typeof Deno !== 'undefined' || typeof Bun !== 'undefined') throw new Error('host');",
            "if (typeof XMLHttpRequest !== 'undefined' || typeof WebSocket !== 'undefined') throw new Error('net');",
            "if (typeof WebAssembly !== 'undefined') throw new Error('wasm');",
            "Object.getPrototypeOf(async function(){}).constructor('return 1')();",
        ] {
            let o = run(input("prerequest", code, None)).await;
            assert!(o.errors.iter().all(|e| !e.contains("host") && !e.contains("net") && !e.contains("wasm")), "{code}: {:?}", o.errors);
        }
        // No module loader: a dynamic import never resolves to a host module.
        let o = run(input("prerequest", "import('fs').then((m) => pm.environment.set('leak', String(Object.keys(m))), (e) => pm.environment.set('why', String(e)));", None)).await;
        assert!(!o.changes.environment.contains_key("leak"), "{:?}", o.changes.environment);
        let o = run(input("prerequest", "await import('os')", None)).await;
        assert_eq!(o.errors.len(), 1, "top-level await import: {:?}", o.errors);
        let t0 = Instant::now();
        let o = run(input("prerequest", "const b = new SharedArrayBuffer(16); Atomics.wait(new Int32Array(b), 0, 0);", None)).await;
        assert_eq!(o.errors.len(), 1, "Atomics.wait cannot block forever: {:?}", o.errors);
        assert!(t0.elapsed() < Duration::from_secs(6));
        let o = run(input("prerequest", "pm.environment.set('big', 'x'.repeat(64 * 1024 * 1024));", None)).await;
        assert_eq!(o.errors.len(), 1, "a 64 MB value hits the memory cap: {:?}", o.errors);
        // The prelude's own state cannot be reached to forge results.
        let o = run(input("prerequest", "if (typeof __input !== 'undefined') throw new Error('leak');", None)).await;
        assert!(o.errors.is_empty(), "{:?}", o.errors);
    }
}
