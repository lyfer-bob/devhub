//! Shared test helpers: the dev-only fake services (packages/fakes).
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use devhub_core::{Body, Core, Request};
use serde_json::Value;

pub struct Fakes {
    child: Child,
    pub url: String,
}

impl Drop for Fakes {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

impl Fakes {
    pub fn start() -> Self {
        let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/fakes");
        // node + the tsx loader directly (no wrapper process), so kill() reaches the server.
        let mut child = Command::new("node")
            .args(["--import", "tsx", "src/server.ts"])
            .current_dir(&server)
            .env("DEVHUB_FAKES_PORT", "0")
            .env("DEVHUB_FAKES_STDIN_EXIT", "1")
            .env("DEVHUB_FAKE_TG_POLL_MS", "20")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("start fake services");
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let port = line.trim().strip_prefix("FAKES_READY ").expect("FAKES_READY").to_string();
        Self { child, url: format!("http://127.0.0.1:{port}") }
    }

    pub async fn control(&self, path: &str, body: Value) -> Value {
        reqwest::Client::new()
            .post(format!("{}/_control/{path}", self.url))
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    pub fn services(&self) -> devhub_core::Services {
        let f = &self.url;
        devhub_core::Services {
            notion_base: format!("{f}/notion"),
            notion_gap: std::time::Duration::ZERO,
            google: devhub_core::google::GoogleOpts {
                endpoints: Some(devhub_core::google::oauth::Endpoints {
                    auth: format!("{f}/google/auth"),
                    token: format!("{f}/google/token"),
                    revoke: format!("{f}/google/revoke"),
                    api: format!("{f}/google/calendar/v3"),
                }),
                fake_consent: true,
                client_id: Some("fake-desktop-client.apps.googleusercontent.com".into()),
            },
            github: devhub_core::github::GitHubOpts {
                api_base: Some(format!("{f}/github")),
                fake_gh: true,
                    fake_token: Some("gho_fakeFAKEfake0123456789abcdef".into()),
            },
            claude: claude_fake(),
            telegram: devhub_core::telegram::TelegramOpts { base: format!("{f}/telegram"), poll_timeout: 0, tick: std::time::Duration::from_millis(300), retry: std::time::Duration::from_millis(200) },
        }
    }
}

pub async fn call(c: &Arc<Core>, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let r = c
        .handle(Request { method: method.into(), path: path.into(), body: body.map(Body::Json).unwrap_or_default() })
        .await;
    (r.status, r.into_value())
}

/// The real Claude sidecar (TypeScript through tsx) with the scripted fake Agent SDK.
pub fn claude_fake() -> devhub_core::claude::ClaudeOpts {
    let server = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/sidecar");
    devhub_core::claude::ClaudeOpts {
        sidecar: Some(devhub_core::claude::sidecar::SidecarCmd::dev(&dunce::canonicalize(server).unwrap(), true)),
        fake_auth: true,
        ..Default::default()
    }
}
