//! Connection rows (state / account / verified) shared with the Connections page. The keychain
//! is the source of truth for "has a credential"; these rows only carry what to show.

use serde_json::{json, Value};

use crate::secrets::names;
use crate::{Body, Core, Response};

pub fn mask_token(token: &str) -> String {
    let tail: String = token.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("••••{tail}")
}

/// Patch of a row; `None` fields are left as they are.
#[derive(Default)]
pub struct Patch<'a> {
    pub state: Option<&'a str>,
    pub account: Option<Option<&'a str>>,
    pub verified: Option<bool>,
}

pub fn upsert(core: &Core, id: &str, p: Patch) -> rusqlite::Result<()> {
    let c = core.db.conn();
    let now = crate::now_iso_ms();
    c.execute("INSERT OR IGNORE INTO connections (id, updated_at) VALUES (?1, ?2)", (id, &now))?;
    if let Some(s) = p.state {
        c.execute("UPDATE connections SET state = ?2 WHERE id = ?1", (id, s))?;
    }
    if let Some(a) = p.account {
        c.execute("UPDATE connections SET account = ?2 WHERE id = ?1", (id, a))?;
    }
    if let Some(v) = p.verified {
        c.execute("UPDATE connections SET verified = ?2 WHERE id = ?1", (id, v))?;
    }
    c.execute("UPDATE connections SET updated_at = ?2 WHERE id = ?1", (id, &now))?;
    Ok(())
}

/// A call with the stored credential worked: show the account name.
pub fn mark_verified(core: &Core, id: &str, account: &str) {
    let account: String = account.chars().take(120).collect();
    let _ = upsert(core, id, Patch { state: Some("on"), account: Some(Some(&account)), verified: Some(true) });
    core.events.emit(json!({ "type": "connections.changed" }));
}

pub fn row(core: &Core, id: &str) -> Option<(String, Option<String>)> {
    core.db
        .conn()
        .query_row("SELECT state, account FROM connections WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .ok()
}

/// Order used by the Connections page and the Setup wizard.
pub const IDS: [&str; 5] = ["notion", "google", "github", "claude", "telegram"];

/// Pasted-token services and where the token lives.
fn token_secret(id: &str) -> Option<&'static str> {
    match id {
        "notion" => Some(names::NOTION_TOKEN),
        "telegram" => Some(names::TELEGRAM_TOKEN),
        "claude" => Some(names::CLAUDE_API_KEY),
        _ => None,
    }
}

/// The credential that makes a connection "on" (Google's comes from OAuth).
fn state_secret(id: &str) -> Option<&'static str> {
    token_secret(id).or((id == "google").then_some(names::GOOGLE_REFRESH_TOKEN))
}

/// What the UI may know about each connection: state and non-secret labels only (rule 1).
pub fn list(core: &Core, claude_local: bool) -> Value {
    type Row = (String, Option<String>, bool, Option<String>, String);
    let rows: Vec<(String, Row)> = {
        let c = core.db.conn();
        let mut st = match c.prepare("SELECT id, state, account, verified, claude_mode, updated_at FROM connections") {
            Ok(st) => st,
            Err(_) => return json!([]),
        };
        st.query_map([], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))))
            .and_then(|rows| rows.collect())
            .unwrap_or_default()
    };
    let out: Vec<Value> = IDS
        .iter()
        .map(|id| {
            let r = rows.iter().find(|(k, _)| k == id).map(|(_, r)| r);
            // The keychain is the source of truth for "has a credential".
            let has = state_secret(id).is_some_and(|s| core.secrets.has(s).unwrap_or(false));
            // GitHub keeps no secret: it uses the gh CLI login, so the row alone says "on".
            let row_only = *id == "github";
            let row_state = r.map(|r| r.0.as_str());
            let state = if row_only {
                row_state.unwrap_or("off")
            } else if row_state == Some("pending") {
                "pending"
            } else if has {
                "on"
            } else {
                "off"
            };
            let show = has || row_only;
            let mut v = json!({
                "id": id,
                "state": state,
                "account": if show { json!(r.and_then(|r| r.1.clone())) } else { Value::Null },
                "verified": show && r.is_some_and(|r| r.2),
                "updatedAt": r.map(|r| json!(r.4)).unwrap_or(Value::Null),
            });
            if *id == "claude" {
                v["claudeMode"] = json!(r.and_then(|r| r.3.clone()).unwrap_or_else(|| "local".into()));
                v["claudeLocal"] = json!(claude_local);
            }
            v
        })
        .collect();
    json!(out)
}

/// `PUT /connections/claude/mode`. `Some` is an error response.
pub fn set_claude_mode(core: &Core, body: &Body) -> Option<Response> {
    let mode = match body {
        Body::Json(v) => v.get("mode").and_then(Value::as_str).unwrap_or(""),
        _ => "",
    };
    if mode != "local" && mode != "api" {
        return Some(Response::error(400, "bad_request"));
    }
    let c = core.db.conn();
    let now = crate::now_iso_ms();
    let r = c
        .execute("INSERT OR IGNORE INTO connections (id, updated_at) VALUES ('claude', ?1)", [&now])
        .and_then(|_| c.execute("UPDATE connections SET claude_mode = ?1, updated_at = ?2 WHERE id = 'claude'", (mode, &now)));
    drop(c);
    if r.is_err() {
        return Some(Response::error(500, "internal"));
    }
    core.events.emit(json!({ "type": "connections.changed" }));
    None
}

/// `PUT /connections/{notion|telegram|claude}/token`. `None` for services without a pasted
/// token (the router answers 400 / 404).
pub async fn save_token(core: &Core, id: &str, body: &Body) -> Option<Response> {
    let secret = token_secret(id)?;
    // Telegram stays "pending" until the phone is paired.
    let state = if id == "telegram" { "pending" } else { "on" };
    let token = match body {
        Body::Json(Value::Object(o)) => o.get("token").and_then(Value::as_str).map(str::trim).unwrap_or(""),
        _ => "",
    };
    if token.chars().count() < 8 {
        return Some(Response::json(400, json!({ "error": "bad_request", "message": crate::i18n::t("The token is too short", "token สั้นเกินไป") })));
    }
    if token.len() > 4096 {
        return Some(Response::json(400, json!({ "error": "bad_request", "message": crate::i18n::t("The token is too long", "token ยาวเกินไป") })));
    }
    if core.secrets.set(secret, token).is_err() {
        return Some(Response::error(500, "internal"));
    }
    let account = format!("token {}", mask_token(token));
    let _ = upsert(core, id, Patch { state: Some(state), account: Some(Some(&account)), verified: Some(false) });
    core.events.emit(json!({ "type": "connections.changed" }));
    Some(Response::json(200, Value::Null))
}

/// Removes the credential from the keychain immediately and resets the row.
pub fn disconnect(core: &Core, id: &str) {
    if let Some(s) = token_secret(id) {
        let _ = core.secrets.delete(s);
    }
    if id == "notion" {
        core.notion.images.clear();
    }
    let _ = upsert(core, id, Patch { state: Some("off"), account: Some(None), verified: Some(false) });
    core.events.emit(json!({ "type": "connections.changed" }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn masks() {
        assert_eq!(super::mask_token("ntn_12345678"), "••••5678");
        assert_eq!(super::mask_token("ab"), "••••ab");
    }
}
