//! Minimal Telegram Bot API client (https://core.telegram.org/bots/api). The token is part of
//! every URL, so errors are built from Telegram's description only, never from the URL or a
//! transport error (which would print the URL).

use std::time::Duration;

use serde_json::{json, Value};

use super::rich::Rich;
use crate::i18n;

#[derive(Debug, Clone)]
pub struct TgError {
    pub message: String,
    pub code: Option<i64>,
    pub retry_after: Option<u64>,
}

impl TgError {
    fn new(message: impl Into<String>, code: Option<i64>) -> Self {
        Self { message: message.into(), code, retry_after: None }
    }
}

pub type TgResult<T> = Result<T, TgError>;

/// One inline-keyboard button: (text, callback_data).
pub type Keyboard = Vec<Vec<(String, String)>>;

/// Longest wait (seconds) asked by Telegram that a message waits out.
const RETRY_AFTER_MAX: u64 = 30;

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

fn markup(kb: Option<&Keyboard>) -> Option<Value> {
    kb.map(|rows| {
        let rows: Vec<Vec<Value>> = rows
            .iter()
            .map(|r| r.iter().map(|(t, d)| json!({ "text": t, "callback_data": d })).collect())
            .collect();
        json!({ "inline_keyboard": rows })
    })
}

impl Client {
    pub fn new(base: &str, token: &str) -> Self {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self { http, base: base.trim_end_matches('/').to_string(), token: token.to_string() }
    }

    async fn parse(res: Result<reqwest::Response, reqwest::Error>, offline: &str) -> TgResult<Value> {
        let res = res.map_err(|_| TgError::new(offline, None))?;
        let status = res.status().as_u16() as i64;
        let data: Value = res.json().await.unwrap_or(Value::Null);
        if data["ok"] != json!(true) {
            return Err(TgError {
                message: data["description"].as_str().map(str::to_string).unwrap_or_else(|| crate::tr!("Telegram answered HTTP {status}", "Telegram ตอบ HTTP {status}")),
                code: Some(data["error_code"].as_i64().unwrap_or(status)),
                retry_after: data.pointer("/parameters/retry_after").and_then(Value::as_u64),
            });
        }
        Ok(data["result"].clone())
    }

    pub async fn call(&self, method: &str, params: Value, timeout: Duration) -> TgResult<Value> {
        let url = format!("{}/bot{}/{method}", self.base, self.token);
        let res = self.http.post(url).json(&params).timeout(timeout).send().await;
        Self::parse(res, i18n::t("Cannot reach Telegram (check the internet connection)", "ติดต่อ Telegram ไม่ได้ (ตรวจอินเทอร์เน็ต)")).await
    }

    pub async fn get_me(&self) -> TgResult<Value> {
        self.call("getMe", json!({}), Duration::from_secs(30)).await
    }

    pub async fn delete_webhook(&self) -> TgResult<Value> {
        self.call("deleteWebhook", json!({ "drop_pending_updates": false }), Duration::from_secs(30)).await
    }

    pub async fn get_updates(&self, offset: i64, timeout_secs: u64) -> TgResult<Vec<Value>> {
        let r = self
            .call(
                "getUpdates",
                json!({ "offset": offset, "timeout": timeout_secs, "allowed_updates": ["message", "callback_query"] }),
                Duration::from_secs(timeout_secs + 15),
            )
            .await?;
        Ok(r.as_array().cloned().unwrap_or_default())
    }

    /// The commands in the chat's menu button.
    pub async fn set_commands(&self, list: &[(&str, &str)]) -> TgResult<()> {
        let list: Vec<Value> = list.iter().map(|(c, d)| json!({ "command": c.trim_start_matches('/'), "description": d })).collect();
        self.call("setMyCommands", json!({ "commands": list }), Duration::from_secs(30)).await.map(|_| ())
    }

    pub async fn send_message(&self, chat_id: i64, text: &Rich, kb: Option<&Keyboard>) -> TgResult<i64> {
        let mut p = json!({ "chat_id": chat_id, "text": text.text, "entities": text.json(), "link_preview_options": { "is_disabled": true } });
        if let Some(m) = markup(kb) {
            p["reply_markup"] = m;
        }
        let mut r = self.call("sendMessage", p.clone(), Duration::from_secs(30)).await;
        // Too many messages at once: Telegram says how long to wait. An approval must not get lost.
        if let Some(wait) = r.as_ref().err().and_then(|e| e.retry_after).filter(|s| *s <= RETRY_AFTER_MAX) {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            r = self.call("sendMessage", p, Duration::from_secs(30)).await;
        }
        let r = r?;
        Ok(r["message_id"].as_i64().unwrap_or(0))
    }

    pub async fn edit_message(&self, chat_id: i64, message_id: i64, text: &Rich, kb: Option<&Keyboard>) -> TgResult<()> {
        let mut p = json!({ "chat_id": chat_id, "message_id": message_id, "text": text.text, "entities": text.json(), "link_preview_options": { "is_disabled": true } });
        if let Some(m) = markup(kb) {
            p["reply_markup"] = m;
        }
        self.call("editMessageText", p, Duration::from_secs(30)).await.map(|_| ())
    }

    pub async fn answer_callback(&self, id: &str, text: Option<&str>) -> TgResult<()> {
        let mut p = json!({ "callback_query_id": id });
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            p["text"] = json!(t);
        }
        self.call("answerCallbackQuery", p, Duration::from_secs(30)).await.map(|_| ())
    }

    pub async fn send_document(&self, chat_id: i64, name: &str, bytes: Vec<u8>, caption: Option<&str>) -> TgResult<()> {
        let mut form = reqwest::multipart::Form::new().text("chat_id", chat_id.to_string());
        if let Some(c) = caption {
            form = form.text("caption", c.to_string());
        }
        let part = reqwest::multipart::Part::bytes(bytes).file_name(name.to_string());
        form = form.part("document", part);
        let url = format!("{}/bot{}/sendDocument", self.base, self.token);
        let res = self.http.post(url).multipart(form).timeout(Duration::from_secs(60)).send().await;
        Self::parse(res, i18n::t("Cannot reach Telegram", "ติดต่อ Telegram ไม่ได้")).await.map(|_| ())
    }
}
