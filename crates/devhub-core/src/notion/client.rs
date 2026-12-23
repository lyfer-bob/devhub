//! Notion REST client: one request at a time with a minimum gap (~3 req/s), retries on
//! 429/529 (and 500/503 for reads) honouring Retry-After, 30 s timeout. Never logs bodies,
//! headers or the token.

use std::time::Duration;

use reqwest::Method;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::Instant;

pub const NOTION_VERSION: &str = "2025-09-03";
const MAX_RETRIES: u32 = 5;

#[derive(Debug)]
pub enum NotionError {
    Api { status: u16, code: String, message: String },
    Network,
}

impl NotionError {
    /// Message for the UI (in the app language); never includes the token.
    pub fn message(&self) -> String {
        match self {
            NotionError::Api { code, message, .. } => match code.as_str() {
                "unauthorized" => crate::i18n::t("The Notion token is invalid or was revoked — enter it again on the Connections page", "Notion token ไม่ถูกต้องหรือถูกยกเลิก — ใส่ใหม่ในหน้า Connections").into(),
                "restricted_resource" | "object_not_found" => {
                    crate::i18n::t("The integration has no access to this database/page yet — in Notion, click ⋯ → Connections and add the integration", "integration ยังไม่ได้รับสิทธิ์เข้าถึง database/หน้านี้ — ใน Notion กด ⋯ → Connections แล้วเพิ่ม integration").into()
                }
                "rate_limited" => crate::i18n::t("Notion is rate limiting requests; try again in a few seconds", "Notion จำกัดจำนวนคำขอ ลองใหม่อีกครั้งในไม่กี่วินาที").into(),
                "validation_error" => crate::tr!("Notion rejected this value: {}", "Notion ไม่รับค่านี้: {}", message.chars().take(200).collect::<String>()),
                c => crate::tr!("Notion returned an error ({c})", "Notion ตอบกลับผิดพลาด ({c})"),
            },
            NotionError::Network => crate::i18n::t("Could not reach Notion; check your internet connection", "ติดต่อ Notion ไม่ได้ ตรวจสอบอินเทอร์เน็ต").into(),
        }
    }
}

pub struct Client {
    http: reqwest::Client,
    base: String,
    gap: Duration,
    next: Mutex<Instant>,
}

fn retry_after(h: &reqwest::header::HeaderMap) -> Option<Duration> {
    let v = h.get("retry-after")?.to_str().ok()?.trim();
    if let Ok(secs) = v.parse::<f64>() {
        return Some(Duration::from_secs_f64(secs.clamp(0.0, 60.0)));
    }
    let at = time::OffsetDateTime::parse(v, &time::format_description::well_known::Rfc2822).ok()?;
    let d = at - time::OffsetDateTime::now_utc();
    Some(Duration::from_millis(d.whole_milliseconds().clamp(0, 60_000) as u64))
}

impl Client {
    pub fn new(base: &str, gap: Duration) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .user_agent("DevHub")
                .build()
                .expect("http client"),
            base: base.trim_end_matches('/').to_string(),
            gap,
            next: Mutex::new(Instant::now()),
        }
    }

    async fn turn(&self) {
        let mut next = self.next.lock().await;
        let now = Instant::now();
        if *next > now {
            tokio::time::sleep_until(*next).await;
        }
        *next = Instant::now() + self.gap;
    }

    /// `path` starts with `/v1/`.
    pub async fn call(&self, token: &str, method: Method, path: &str, body: Option<&Value>) -> Result<Value, NotionError> {
        let idempotent = method == Method::GET || method == Method::DELETE;
        let mut attempt = 0;
        loop {
            self.turn().await;
            let mut rb = self
                .http
                .request(method.clone(), format!("{}{path}", self.base))
                .bearer_auth(token)
                .header("Notion-Version", NOTION_VERSION);
            if let Some(b) = body {
                rb = rb.json(b);
            }
            let res = match rb.send().await {
                Ok(r) => r,
                Err(_) => {
                    if idempotent && attempt < MAX_RETRIES {
                        attempt += 1;
                        tokio::time::sleep(backoff(attempt)).await;
                        continue;
                    }
                    return Err(NotionError::Network);
                }
            };
            let status = res.status().as_u16();
            if (200..300).contains(&status) {
                return res.json::<Value>().await.map_err(|_| NotionError::Network);
            }
            let retryable = status == 429 || status == 529 || (idempotent && (status == 500 || status == 503));
            if retryable && attempt < MAX_RETRIES {
                attempt += 1;
                let wait = retry_after(res.headers()).unwrap_or_else(|| backoff(attempt));
                tokio::time::sleep(wait).await;
                continue;
            }
            let v: Value = res.json().await.unwrap_or(Value::Null);
            return Err(NotionError::Api {
                status,
                code: v["code"].as_str().unwrap_or("notionhq_client_response_error").to_string(),
                message: v["message"].as_str().unwrap_or("").to_string(),
            });
        }
    }
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis((1000u64 << (attempt - 1).min(5)).min(30_000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_after_parses_seconds_and_dates() {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("retry-after", "2".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::from_secs(2)));
        h.insert("retry-after", "Mon, 01 Jan 2001 00:00:00 GMT".parse().unwrap());
        assert_eq!(retry_after(&h), Some(Duration::ZERO));
        assert_eq!(backoff(1), Duration::from_secs(1));
        assert_eq!(backoff(9), Duration::from_secs(30));
        assert!(NotionError::Api { status: 401, code: "unauthorized".into(), message: String::new() }
            .message()
            .contains("Connections"));
    }
}
