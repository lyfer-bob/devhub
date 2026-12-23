//! OAuth 2.0 for installed apps (RFC 8252): system browser, loopback redirect on a one-off
//! port, PKCE S256, state check. The listener lives only until the callback, a timeout or a
//! cancel.

use std::time::Duration;

use base64::Engine;
use rand::RngCore;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub const GOOGLE_SCOPE: &str = "https://www.googleapis.com/auth/calendar.readonly";

#[derive(Clone, Debug)]
pub struct Endpoints {
    pub auth: String,
    pub token: String,
    pub revoke: String,
    pub api: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            api: "https://www.googleapis.com/calendar/v3".into(),
        }
    }
}

fn b64url(b: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

pub fn random_b64url(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::rngs::OsRng.fill_bytes(&mut b);
    b64url(&b)
}

/// (verifier, challenge): 64-char verifier, S256 challenge.
pub fn pkce_pair() -> (String, String) {
    let verifier = random_b64url(48);
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

pub fn auth_url(ep: &Endpoints, client_id: &str, redirect_uri: &str, state: &str, challenge: &str) -> String {
    let mut u = url::Url::parse(&ep.auth).expect("auth endpoint");
    u.query_pairs_mut()
        .clear()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", GOOGLE_SCOPE)
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        // Needed for a refresh token; `consent` makes Google return one again on re-login.
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    u.to_string()
}

#[derive(Debug, PartialEq)]
pub struct OAuthError(pub String);

fn page(title: &str, msg: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>DevHub</title>\
         <body style=\"font-family:system-ui;background:#0b0c10;color:#e8eaf0;display:grid;place-items:center;height:100vh;margin:0\">\
         <div style=\"text-align:center\"><h2>{title}</h2><p style=\"color:#8a90a2\">{msg}</p></div></body>"
    )
}

pub struct Loopback {
    pub redirect_uri: String,
    pub code: oneshot::Receiver<Result<String, OAuthError>>,
    pub cancel: CancellationToken,
}

async fn respond(sock: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let head = if body.is_empty() {
        format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
    } else {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\n\
             content-security-policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
             cache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        )
    };
    let _ = sock.write_all(head.as_bytes()).await;
    let _ = sock.write_all(body.as_bytes()).await;
    let _ = sock.shutdown().await;
}

/// Starts a listener on 127.0.0.1 (random port). `code` resolves once Google redirects back
/// with the matching state; anything else gets 404/400 and is ignored.
pub async fn loopback(state: String, timeout: Duration) -> std::io::Result<Loopback> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let (tx, rx) = oneshot::channel();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    tokio::spawn(async move {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            let accepted = tokio::select! {
                _ = &mut deadline => { let _ = tx.send(Err(OAuthError("timeout".into()))); return; }
                _ = stop.cancelled() => { let _ = tx.send(Err(OAuthError("cancelled".into()))); return; }
                a = listener.accept() => a,
            };
            let Ok((mut sock, _)) = accepted else { continue };
            let mut buf = vec![0u8; 8192];
            let mut n = 0;
            // Read the request head (bounded, with a short timeout).
            let read = tokio::time::timeout(Duration::from_secs(5), async {
                while n < buf.len() {
                    match sock.read(&mut buf[n..]).await {
                        Ok(0) | Err(_) => break,
                        Ok(k) => {
                            n += k;
                            if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
            })
            .await;
            if read.is_err() {
                continue;
            }
            let head = String::from_utf8_lossy(&buf[..n]);
            let target = head.lines().next().and_then(|l| {
                let mut p = l.split(' ');
                (p.next() == Some("GET")).then(|| p.next()).flatten().map(str::to_string)
            });
            let Some(target) = target else {
                respond(&mut sock, "404 Not Found", "").await;
                continue;
            };
            let Ok(u) = url::Url::parse(&format!("http://127.0.0.1{target}")) else {
                respond(&mut sock, "404 Not Found", "").await;
                continue;
            };
            if u.path() != "/callback" {
                respond(&mut sock, "404 Not Found", "").await;
                continue;
            }
            let q: std::collections::HashMap<String, String> = u.query_pairs().into_owned().collect();
            if q.get("state") != Some(&state) {
                respond(&mut sock, "400 Bad Request", &page(
                        crate::i18n::t("Invalid link", "ลิงก์ไม่ถูกต้อง"),
                        crate::i18n::t("Click Sign in with Google again in DevHub", "ลองกด Sign in with Google ใหม่จาก DevHub"),
                    )).await;
                continue;
            }
            match (q.get("error"), q.get("code")) {
                (None, Some(c)) if !c.is_empty() => {
                    respond(&mut sock, "200 OK", &page(
                            crate::i18n::t("Google connected", "เชื่อมต่อ Google แล้ว"),
                            crate::i18n::t("You can go back to DevHub and close this page", "กลับไปที่ DevHub ได้เลย ปิดหน้านี้ได้"),
                        )).await;
                    let _ = tx.send(Ok(c.clone()));
                }
                (err, _) => {
                    respond(&mut sock, "200 OK", &page(
                            crate::i18n::t("Not connected", "ไม่ได้เชื่อมต่อ"),
                            crate::i18n::t("Access was declined; you can close this page", "ยกเลิกการอนุญาตแล้ว ปิดหน้านี้ได้"),
                        )).await;
                    let _ = tx.send(Err(OAuthError(err.cloned().unwrap_or_else(|| "no_code".into()))));
                }
            }
            return; // the listener closes here
        }
    });
    Ok(Loopback { redirect_uri: format!("http://127.0.0.1:{port}/callback"), code: rx, cancel })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_and_consent_url() {
        let (v, c) = pkce_pair();
        assert_eq!(v.len(), 64);
        assert!(v.chars().all(|x| x.is_ascii_alphanumeric() || x == '-' || x == '_'));
        assert_eq!(c, b64url(&Sha256::digest(v.as_bytes())));
        let u = url::Url::parse(&auth_url(&Endpoints::default(), "x.apps.googleusercontent.com", "http://127.0.0.1:5000/callback", "s", &c)).unwrap();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["scope"], GOOGLE_SCOPE);
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["access_type"], "offline");
    }

    #[tokio::test]
    async fn loopback_only_accepts_the_matching_state_on_127_0_0_1() {
        let lb = loopback("good-state".into(), Duration::from_secs(5)).await.unwrap();
        assert!(lb.redirect_uri.starts_with("http://127.0.0.1:") && lb.redirect_uri.ends_with("/callback"));
        let c = reqwest::Client::new();
        assert_eq!(c.get(lb.redirect_uri.replace("/callback", "/other")).send().await.unwrap().status(), 404);
        assert_eq!(c.get(format!("{}?state=evil&code=x", lb.redirect_uri)).send().await.unwrap().status(), 400);
        let ok = c.get(format!("{}?state=good-state&code=abc", lb.redirect_uri)).send().await.unwrap();
        assert!(ok.text().await.unwrap().contains("Google connected"));
        assert_eq!(lb.code.await.unwrap(), Ok("abc".into()));
        // Closed after the callback.
        assert!(c.get(&lb.redirect_uri).send().await.is_err());
    }

    #[tokio::test]
    async fn loopback_times_out_and_cancels() {
        let lb = loopback("s".into(), Duration::from_millis(50)).await.unwrap();
        assert_eq!(lb.code.await.unwrap(), Err(OAuthError("timeout".into())));
        let lb = loopback("s".into(), Duration::from_secs(5)).await.unwrap();
        lb.cancel.cancel();
        assert_eq!(lb.code.await.unwrap(), Err(OAuthError("cancelled".into())));
    }
}
