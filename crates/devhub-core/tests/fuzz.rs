//! IPC fuzzing: every input the UI can send through the one `api` command —
//! any method, any path (traversal, unicode, very long, odd query strings), any JSON body —
//! gets an HTTP-style status and a JSON (or empty) answer. The core never panics, never
//! hangs, and never reaches a real service (every endpoint points at a closed local port).

use std::sync::Arc;
use std::time::Duration;

use devhub_core::{Body, Core, Request};
use proptest::prelude::*;
use serde_json::{Map, Value};

const DEAD: &str = "http://127.0.0.1:9";

fn core(dir: &std::path::Path) -> Arc<Core> {
    let services = devhub_core::Services {
        notion_base: DEAD.into(),
        notion_gap: Duration::ZERO,
        google: devhub_core::google::GoogleOpts {
            endpoints: Some(devhub_core::google::oauth::Endpoints {
                auth: format!("{DEAD}/auth"),
                token: format!("{DEAD}/token"),
                revoke: format!("{DEAD}/revoke"),
                api: format!("{DEAD}/calendar/v3"),
            }),
            fake_consent: false,
            client_id: None,
        },
        github: devhub_core::github::GitHubOpts { api_base: Some(DEAD.into()), fake_gh: true, fake_token: None },
        // No sidecar: a fuzzed /claude call must not start a process.
        claude: devhub_core::claude::ClaudeOpts { sidecar: None, fake_auth: true, ..Default::default() },
        telegram: devhub_core::telegram::TelegramOpts { base: DEAD.into(), poll_timeout: 0, tick: std::time::Duration::from_millis(300), retry: std::time::Duration::from_millis(200) },
    };
    devhub_core::testing::core_with(dir, services)
}

const ROOTS: &[&str] = &[
    "connections", "settings", "health", "repos", "tasks", "calendar", "github", "dashboard", "http", "claude",
    "telegram", "timesheet", "points", "",
];
const WORDS: &[&str] = &[
    "..", ".", "", "1", "0", "-1", "999999999999999999999", "abc", "token", "notion", "google", "github", "claude", "telegram",
    "collections", "requests", "request", "item", "folder", "environments", "globals", "history", "send", "import", "export",
    "curl", "projects", "sessions", "runs", "messages", "approvals", "mode", "auth", "start", "client", "state", "sync",
    "board", "filter", "mapping", "pages", "schema", "sources", "attachments", "log", "pairing", "enabled", "unpair",
    "%2e%2e", "%2F", "..%2f..%2fetc%2fpasswd", "/etc/passwd", "C:\\Windows", "\u{0}", "ๆ", "🙂", "a\nb", "<script>",
];

fn segment() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => prop::sample::select(WORDS).prop_map(str::to_string),
        1 => "[a-zA-Z0-9._%~-]{0,16}",
        1 => any::<String>().prop_map(|s| s.chars().take(24).collect()),
        1 => Just("x".repeat(5000)),
    ]
}

fn path() -> impl Strategy<Value = String> {
    (
        prop::sample::select(ROOTS),
        prop::collection::vec(segment(), 0..5),
        prop::option::of(prop::collection::vec((segment(), segment()), 1..4)),
    )
        .prop_map(|(root, segs, q)| {
            let mut p = format!("/{root}");
            for s in segs {
                p.push('/');
                p.push_str(&s);
            }
            if let Some(q) = q {
                p.push('?');
                p.push_str(&q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&"));
            }
            p
        })
}

fn json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<f64>().prop_filter("finite", |f| f.is_finite()).prop_map(Value::from),
        prop::sample::select(WORDS).prop_map(|s| Value::String(s.into())),
        ".{0,40}".prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 48, 8, |inner| {
        let keys = prop_oneof![
            prop::sample::select(&[
                "name", "path", "token", "id", "url", "method", "body", "mode", "request", "collectionId", "requestId", "items",
                "date", "amount", "files", "text", "prompt", "projectId", "conds", "on", "env", "variables", "clientId", "enabled",
            ][..])
            .prop_map(str::to_string),
            "[a-z]{1,8}",
        ];
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::vec((keys, inner), 0..8).prop_map(|kv| Value::Object(kv.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1500, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn the_router_answers_every_input_without_panicking(
        method in prop::sample::select(&["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "get", "", "TRACE"][..]),
        path in path(),
        body in prop::option::of(json()),
    ) {
        thread_local! {
            static RT: tokio::runtime::Runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            static DIR: tempfile::TempDir = tempfile::tempdir().unwrap();
            static CORE: Arc<Core> = DIR.with(|d| core(d.path()));
        }
        let c = CORE.with(Arc::clone);
        let req = Request { method: method.to_string(), path: path.clone(), body: body.map(Body::Json).unwrap_or_default() };
        let res = RT.with(|rt| rt.block_on(async { tokio::time::timeout(Duration::from_secs(10), c.handle(req)).await }));
        let res = res.map_err(|_| TestCaseError::fail(format!("hung: {method} {path}")))?;
        prop_assert!((200..600).contains(&res.status), "{} {} -> {}", method, path, res.status);
        if res.status >= 500 {
            // A server error is allowed only with a JSON error body, never a crash dump.
            let j = res.clone().into_value();
            prop_assert!(j.get("error").is_some(), "{} {} -> {} {}", method, path, res.status, j);
        }
    }
}
