//! Google Calendar (read-only): sign-in, incremental sync with syncToken, cache-first state.
//! Same JSON as the old /api/calendar routes.

pub mod events;
pub mod oauth;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::secrets::names;
use crate::{Body, Core, Response};
use events::normalize_event;
use oauth::{Endpoints, OAuthError};

const K_CLIENT_ID: &str = "google.clientId";
const K_SYNC_TOKEN: &str = "google.syncToken";
const K_ACCOUNT: &str = "google.account";
const K_FULL_DAY: &str = "google.fullSyncDay";
const K_WINDOW: &str = "google.window";
const K_SYNCED_AT: &str = "google.syncedAt";

/// Window kept in the cache: ~13 months back (a year of leave / Break Down), ~3 months ahead.
pub const BACK_MS: i64 = 396 * 86_400_000;
pub const AHEAD_MS: i64 = 92 * 86_400_000;
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug)]
pub struct CalendarError(pub u16, pub String, pub Option<u16>);

impl CalendarError {
    fn new(status: u16, m: impl Into<String>) -> Self {
        Self(status, m.into(), None)
    }
    fn response(self) -> Response {
        let code = match self.0 {
            404 => "not_found",
            409 => "conflict",
            502 => "upstream",
            500 => "internal",
            _ => "bad_request",
        };
        Response::json(self.0, json!({ "error": code, "message": self.1 }))
    }
}

type R<T> = Result<T, CalendarError>;

#[derive(Clone, Debug, Default)]
pub struct GoogleOpts {
    pub endpoints: Option<Endpoints>,
    /// Fake mode (E2E): the auth URL points straight at the loopback callback.
    pub fake_consent: bool,
    /// Fixed client ID (fake mode), else the one the user saved.
    pub client_id: Option<String>,
}

struct Pending {
    id: u64,
    cancel: CancellationToken,
}

pub struct Calendar {
    http: reqwest::Client,
    ep: Endpoints,
    opts: GoogleOpts,
    access: std::sync::Mutex<Option<(String, Instant)>>,
    pending: std::sync::Mutex<Option<Pending>>,
    next_pending: std::sync::atomic::AtomicU64,
    sync_lock: tokio::sync::Mutex<()>,
    last_error: std::sync::Mutex<Option<String>>,
}

/// JS `encodeURIComponent`.
fn encode_uri_component(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn now_ms() -> i64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}

/// `Date.prototype.toISOString()`.
pub fn iso_ms(ms: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp_nanos(ms as i128 * 1_000_000).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    t.format(time::macros::format_description!("[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"))
        .unwrap_or_default()
}

/// `Date.parse` for RFC 3339 date-times and YYYY-MM-DD (UTC midnight).
pub fn parse_ms(s: &str) -> Option<i64> {
    if let Ok(t) = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339) {
        return Some((t.unix_timestamp_nanos() / 1_000_000) as i64);
    }
    let d = time::Date::parse(s, time::macros::format_description!("[year]-[month]-[day]")).ok()?;
    Some(d.midnight().assume_utc().unix_timestamp() * 1000)
}

fn changed(core: &Core) {
    core.events.emit(json!({ "type": "calendar.changed" }));
}

fn sign_in_message(e: &OAuthError) -> String {
    match e.0.as_str() {
        "access_denied" => crate::i18n::t("Access was declined in Google", "ยกเลิกการอนุญาตใน Google").into(),
        "timeout" => crate::i18n::t("Timed out waiting for sign-in (5 min); try again", "หมดเวลารอการ login (5 นาที) ลองใหม่อีกครั้ง").into(),
        "invalid_client" => crate::i18n::t("Invalid Client ID / secret; check them in Google Cloud Console", "Client ID / secret ไม่ถูกต้อง ตรวจใน Google Cloud Console").into(),
        "no_refresh_token" => crate::i18n::t("Google did not return a refresh token; try again", "Google ไม่ส่ง refresh token กลับมา ลองใหม่อีกครั้ง").into(),
        "calendar" => crate::i18n::t("Google sign-in failed", "login Google ไม่สำเร็จ").into(),
        m => crate::tr!("Google sign-in failed ({m})", "login Google ไม่สำเร็จ ({m})"),
    }
}

struct Tokens {
    access: String,
    expires_in: i64,
    refresh: Option<String>,
}

impl Calendar {
    pub fn new(opts: GoogleOpts) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("http client"),
            ep: opts.endpoints.clone().unwrap_or_default(),
            opts,
            access: Default::default(),
            pending: Default::default(),
            next_pending: Default::default(),
            sync_lock: Default::default(),
            last_error: Default::default(),
        }
    }

    fn client_id(&self, core: &Core) -> Option<String> {
        self.opts.client_id.clone().or_else(|| core.db.setting_str(K_CLIENT_ID))
    }

    fn connected(core: &Core) -> bool {
        core.secrets.has(names::GOOGLE_REFRESH_TOKEN).unwrap_or(false)
    }

    fn set_client(&self, core: &Core, body: &Body) -> R<()> {
        let Body::Json(Value::Object(o)) = body else { return Err(CalendarError::new(400, "invalid body")) };
        let id = o.get("clientId").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let ok = id
            .strip_suffix(".apps.googleusercontent.com")
            .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)));
        if !ok {
            return Err(CalendarError::new(400, crate::i18n::t("The Client ID must end with .apps.googleusercontent.com", "Client ID ต้องลงท้ายด้วย .apps.googleusercontent.com")));
        }
        let secret = match o.get("clientSecret") {
            None => "",
            Some(Value::String(s)) if s.trim().chars().count() <= 200 => s.trim(),
            _ => return Err(CalendarError::new(400, crate::i18n::t("Invalid client secret", "client secret ไม่ถูกต้อง"))),
        };
        core.db.put_setting(K_CLIENT_ID, &json!(id)).map_err(|_| CalendarError::new(500, "internal"))?;
        let r = if secret.is_empty() {
            core.secrets.delete(names::GOOGLE_CLIENT_SECRET).map(|_| ())
        } else {
            core.secrets.set(names::GOOGLE_CLIENT_SECRET, secret)
        };
        r.map_err(|_| CalendarError::new(500, "internal"))?;
        changed(core);
        Ok(())
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<Tokens, OAuthError> {
        let res = self.http.post(&self.ep.token).form(form).send().await.map_err(|_| OAuthError("network".into()))?;
        let ok = res.status().is_success();
        let status = res.status().as_u16();
        let j: Value = res.json().await.unwrap_or(Value::Null);
        match j["access_token"].as_str() {
            Some(a) if ok && !a.is_empty() => Ok(Tokens {
                access: a.into(),
                expires_in: j["expires_in"].as_i64().unwrap_or(3600),
                refresh: j["refresh_token"].as_str().map(str::to_string),
            }),
            _ => Err(OAuthError(j["error"].as_str().map(str::to_string).unwrap_or_else(|| format!("http_{status}")))),
        }
    }

    fn keep_access(&self, t: &Tokens) {
        let ttl = Duration::from_secs((t.expires_in - 60).max(0) as u64);
        *self.access.lock().unwrap() = Some((t.access.clone(), Instant::now() + ttl));
    }

    async fn access_token(&self, core: &Core, force: bool) -> R<String> {
        if !force {
            if let Some((t, exp)) = self.access.lock().unwrap().clone() {
                if exp > Instant::now() {
                    return Ok(t);
                }
            }
        }
        let rt = core.secrets.get(names::GOOGLE_REFRESH_TOKEN).ok().flatten();
        let (Some(rt), Some(cid)) = (rt, self.client_id(core)) else {
            return Err(CalendarError::new(409, crate::i18n::t("Google is not connected", "ยังไม่ได้เชื่อม Google")));
        };
        let secret = core.secrets.get(names::GOOGLE_CLIENT_SECRET).ok().flatten();
        let mut form = vec![("grant_type", "refresh_token"), ("refresh_token", rt.as_str()), ("client_id", cid.as_str())];
        if let Some(s) = &secret {
            form.push(("client_secret", s));
        }
        match self.token_request(&form).await {
            Ok(t) => {
                self.keep_access(&t);
                Ok(t.access)
            }
            Err(OAuthError(e)) if e == "invalid_grant" => {
                // Revoked, expired (Testing apps: 7 days) or password changed: sign in again.
                self.forget(core);
                core.events.emit(json!({ "type": "connections.changed" }));
                Err(CalendarError::new(409, crate::i18n::t("Google access has expired; click Sign in with Google again", "สิทธิ์ Google หมดอายุ กด Sign in with Google อีกครั้ง")))
            }
            Err(_) => Err(CalendarError::new(502, crate::i18n::t("Could not reach Google", "ติดต่อ Google ไม่ได้"))),
        }
    }

    async fn api(&self, core: &Core, path: &str, params: &[(&str, String)]) -> R<Value> {
        let mut retried = false;
        loop {
            let mut u = url::Url::parse(&format!("{}{path}", self.ep.api)).map_err(|_| CalendarError::new(500, "internal"))?;
            {
                let mut q = u.query_pairs_mut();
                for (k, v) in params {
                    q.append_pair(k, v);
                }
            }
            let token = self.access_token(core, false).await?;
            let res = self
                .http
                .get(u)
                .bearer_auth(&token)
                .header("accept", "application/json")
                .send()
                .await
                .map_err(|_| CalendarError::new(502, crate::i18n::t("Could not reach Google", "ติดต่อ Google ไม่ได้")))?;
            let st = res.status().as_u16();
            if st == 401 && !retried {
                retried = true;
                self.access_token(core, true).await?;
                continue;
            }
            if !res.status().is_success() {
                return Err(CalendarError(502, crate::tr!("Google replied {st}", "Google ตอบกลับ {st}"), Some(st)));
            }
            return res.json().await.map_err(|_| CalendarError::new(502, crate::i18n::t("Could not reach Google", "ติดต่อ Google ไม่ได้")));
        }
    }

    // --- sign-in ---------------------------------------------------------------------------

    /// Opens a one-off loopback listener and returns the consent URL for the browser.
    pub async fn start_auth(self: &Arc<Self>, core: &Arc<Core>) -> R<Value> {
        let cid = self.client_id(core).ok_or_else(|| CalendarError::new(409, crate::i18n::t("No Google OAuth Client ID entered yet", "ยังไม่ได้ใส่ OAuth Client ID ของ Google")))?;
        self.cancel_pending();
        let state = oauth::random_b64url(24);
        let (verifier, challenge) = oauth::pkce_pair();
        let lb = oauth::loopback(state.clone(), SIGN_IN_TIMEOUT).await.map_err(|_| CalendarError::new(500, "internal"))?;
        let id = self.next_pending.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        *self.pending.lock().unwrap() = Some(Pending { id, cancel: lb.cancel.clone() });
        let redirect = lb.redirect_uri.clone();
        let url = if self.opts.fake_consent {
            format!("{redirect}?state={}&code=fake-code", encode_uri_component(&state))
        } else {
            oauth::auth_url(&self.ep, &cid, &redirect, &state, &challenge)
        };
        let (me, core2) = (self.clone(), core.clone());
        tokio::spawn(async move {
            let res = match lb.code.await {
                Ok(Ok(code)) => me.finish_sign_in(&core2, &cid, &code, &verifier, &redirect).await,
                Ok(Err(e)) => Err(e),
                Err(_) => Err(OAuthError("cancelled".into())),
            };
            match res {
                Ok(()) => {}
                Err(OAuthError(e)) if e == "cancelled" => {}
                Err(e) => {
                    *me.last_error.lock().unwrap() = Some(sign_in_message(&e));
                    eprintln!("[google] sign-in failed: {}", e.0);
                }
            }
            let mut p = me.pending.lock().unwrap();
            if p.as_ref().is_some_and(|p| p.id == id) {
                *p = None;
            }
            drop(p);
            changed(&core2);
            core2.events.emit(json!({ "type": "connections.changed" }));
        });
        changed(core);
        Ok(json!({ "authUrl": url }))
    }

    async fn finish_sign_in(&self, core: &Core, cid: &str, code: &str, verifier: &str, redirect: &str) -> Result<(), OAuthError> {
        let secret = core.secrets.get(names::GOOGLE_CLIENT_SECRET).ok().flatten();
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
            ("client_id", cid),
        ];
        if let Some(s) = &secret {
            form.push(("client_secret", s));
        }
        let t = self.token_request(&form).await?;
        let rt = t.refresh.clone().ok_or_else(|| OAuthError("no_refresh_token".into()))?;
        core.secrets.set(names::GOOGLE_REFRESH_TOKEN, &rt).map_err(|_| OAuthError("keychain".into()))?;
        self.keep_access(&t);
        let cal = self.api(core, "/calendars/primary", &[]).await.map_err(|_| OAuthError("calendar".into()))?;
        let account = [cal["id"].as_str(), cal["summary"].as_str()]
            .into_iter()
            .flatten()
            .find(|s| !s.is_empty())
            .unwrap_or("Google")
            .to_string();
        let _ = core.db.put_setting(K_ACCOUNT, &json!(account));
        crate::connections::mark_verified(core, "google", &account);
        *self.last_error.lock().unwrap() = None;
        let _ = self.sync(core, true).await;
        Ok(())
    }

    fn cancel_pending(&self) {
        if let Some(p) = self.pending.lock().unwrap().take() {
            p.cancel.cancel();
        }
    }

    /// Revoke at Google (best effort), forget the token and the cache.
    pub async fn sign_out(&self, core: &Core) {
        if let Some(rt) = core.secrets.get(names::GOOGLE_REFRESH_TOKEN).ok().flatten() {
            let _ = self
                .http
                .post(format!("{}?token={}", self.ep.revoke, encode_uri_component(&rt)))
                .header("content-type", "application/x-www-form-urlencoded")
                .send()
                .await;
        }
        self.forget(core);
    }

    fn forget(&self, core: &Core) {
        let _ = core.secrets.delete(names::GOOGLE_REFRESH_TOKEN);
        *self.access.lock().unwrap() = None;
        let _ = core.db.conn().execute("DELETE FROM calendar_events", []);
        for k in [K_SYNC_TOKEN, K_ACCOUNT, K_FULL_DAY, K_WINDOW] {
            let _ = core.db.delete_setting(k);
        }
        changed(core);
    }

    /// The Test button: a real sync, so it also proves the calendar can be read.
    pub(crate) async fn check(&self, core: &Core) -> Result<String, String> {
        if !Self::connected(core) {
            return Err(crate::i18n::t("Not signed in with Google", "ยังไม่ได้ลงชื่อเข้าใช้ Google").into());
        }
        self.sync(core, false).await.map_err(|e| e.1)?;
        Ok(crate::i18n::t("the calendar was read", "อ่านปฏิทินได้").into())
    }

    // --- sync ------------------------------------------------------------------------------

    pub async fn sync(&self, core: &Core, force_full: bool) -> R<()> {
        let Ok(_g) = self.sync_lock.try_lock() else {
            let _w = self.sync_lock.lock().await;
            return match self.last_error.lock().unwrap().clone() {
                Some(e) => Err(CalendarError::new(502, e)),
                None => Ok(()),
            };
        };
        let mut force = force_full;
        loop {
            if !Self::connected(core) {
                return Ok(());
            }
            let today = &iso_ms(now_ms())[..10];
            let window = format!("{BACK_MS}/{AHEAD_MS}");
            let token = core.db.setting_str(K_SYNC_TOKEN);
            // Slide the window once a day with a fresh full sync; a changed window needs one too.
            let full = force
                || token.is_none()
                || core.db.setting_str(K_FULL_DAY).as_deref() != Some(today)
                || core.db.setting_str(K_WINDOW).as_deref() != Some(window.as_str());
            match self.pull(core, if full { None } else { token }).await {
                Ok(any) => {
                    if full {
                        let _ = core.db.put_setting(K_FULL_DAY, &json!(today));
                        let _ = core.db.put_setting(K_WINDOW, &json!(window));
                    }
                    *self.last_error.lock().unwrap() = None;
                    if any {
                        changed(core);
                    }
                    return Ok(());
                }
                Err(CalendarError(_, _, Some(410))) => {
                    let _ = core.db.delete_setting(K_SYNC_TOKEN);
                    force = true;
                    continue;
                }
                Err(e) => {
                    *self.last_error.lock().unwrap() = Some(e.1.clone());
                    changed(core);
                    return Err(CalendarError::new(if e.0 == 409 { 409 } else { 502 }, e.1));
                }
            }
        }
    }

    /// One full (window) or incremental (sync token) pull; returns whether anything changed.
    async fn pull(&self, core: &Core, sync_token: Option<String>) -> R<bool> {
        let now = now_ms();
        let mut base: Vec<(&str, String)> = vec![("singleEvents", "true".into()), ("maxResults", "250".into())];
        // Sync-token requests must not repeat timeMin/timeMax.
        match &sync_token {
            Some(t) => base.push(("syncToken", t.clone())),
            None => {
                base.push(("timeMin", iso_ms(now - BACK_MS)));
                base.push(("timeMax", iso_ms(now + AHEAD_MS)));
            }
        }
        let mut seen: Vec<Value> = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        let mut page: Option<String> = None;
        let mut next: Option<String> = None;
        loop {
            let mut params = base.clone();
            if let Some(p) = &page {
                params.push(("pageToken", p.clone()));
            }
            let r = self.api(core, "/calendars/primary/events", &params).await?;
            for raw in r["items"].as_array().into_iter().flatten() {
                match normalize_event(raw) {
                    Some(ev) => seen.push(ev),
                    None => {
                        if let Some(id) = raw["id"].as_str() {
                            removed.push(id.into());
                        }
                    }
                }
            }
            page = r["nextPageToken"].as_str().map(str::to_string);
            if let Some(n) = r["nextSyncToken"].as_str() {
                next = Some(n.into());
            }
            if page.is_none() {
                break;
            }
        }
        let mut any = !removed.is_empty();
        {
            let c = core.db.conn();
            let db = |e: rusqlite::Error| CalendarError::new(500, e.to_string());
            if sync_token.is_none() {
                c.execute("DELETE FROM calendar_events", []).map_err(db)?;
                any = true;
            }
            for id in &removed {
                c.execute("DELETE FROM calendar_events WHERE id = ?1", [id]).map_err(db)?;
            }
            for ev in &seen {
                any = true;
                c.execute(
                    "INSERT INTO calendar_events (id, start, \"end\", data) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(id) DO UPDATE SET start = excluded.start, \"end\" = excluded.\"end\", data = excluded.data",
                    (ev["id"].as_str(), ev["start"].as_str(), ev["end"].as_str(), ev.to_string()),
                )
                .map_err(db)?;
            }
        }
        match next {
            Some(n) => core.db.put_setting(K_SYNC_TOKEN, &json!(n)),
            None => core.db.delete_setting(K_SYNC_TOKEN),
        }
        .map_err(|_| CalendarError::new(500, "internal"))?;
        let _ = core.db.put_setting(K_SYNCED_AT, &json!(iso_ms(now_ms())));
        Ok(any)
    }

    // --- read ------------------------------------------------------------------------------

    pub fn state(&self, core: &Core) -> Value {
        let connected = Self::connected(core);
        let mut events: Vec<Value> = Vec::new();
        if connected {
            let c = core.db.conn();
            let rows: Vec<String> = c
                .prepare("SELECT data FROM calendar_events")
                .and_then(|mut st| st.query_map([], |r| r.get::<_, String>(0))?.collect())
                .unwrap_or_default();
            events = rows.iter().filter_map(|s| serde_json::from_str(s).ok()).collect();
        }
        let (from, to) = (now_ms() - BACK_MS, now_ms() + AHEAD_MS);
        events.retain(|e| {
            parse_ms(e["end"].as_str().unwrap_or("")).is_some_and(|x| x >= from)
                && parse_ms(e["start"].as_str().unwrap_or("")).is_some_and(|x| x <= to)
        });
        events.sort_by(|a, b| a["start"].as_str().cmp(&b["start"].as_str()));
        json!({
            "hasClient": self.client_id(core).is_some(),
            "connected": connected,
            "account": if connected { json!(core.db.setting_str(K_ACCOUNT)) } else { Value::Null },
            "events": events,
            "syncedAt": if connected { json!(core.db.setting_str(K_SYNCED_AT)) } else { Value::Null },
            "error": self.last_error.lock().unwrap().clone(),
            "signingIn": self.pending.lock().unwrap().is_some(),
        })
    }
}

/// Keeps the calendar fresh in the background (the top-bar pill needs it on every page).
pub fn start_background(core: &Arc<Core>) {
    let c = core.clone();
    tokio::spawn(async move {
        loop {
            let _ = c.calendar.sync(&c, false).await;
            tokio::time::sleep(Duration::from_secs(5 * 60)).await;
        }
    });
}

/// `/calendar…` routes.
pub async fn route(core: &Arc<Core>, method: &str, path: &str, q: &str, body: &Body) -> Option<Response> {
    if path != "/calendar" && !path.starts_with("/calendar/") {
        return None;
    }
    let cal = &core.calendar;
    let r: R<Response> = async {
        match (method, path) {
            ("GET", "/calendar/state") => Ok(Response::json(200, cal.state(core))),
            ("POST", "/calendar/sync") => {
                let full = crate::route::query(q).get("full").map(String::as_str) == Some("1");
                cal.sync(core, full).await?;
                Ok(Response::json(200, cal.state(core)))
            }
            ("PUT", "/calendar/client") => {
                cal.set_client(core, body)?;
                Ok(Response::json(200, cal.state(core)))
            }
            ("POST", "/calendar/auth/start") => Ok(Response::json(200, cal.start_auth(core).await?)),
            ("POST", "/calendar/auth/cancel") => {
                cal.cancel_pending();
                changed(core);
                Ok(Response::json(200, json!({ "ok": true })))
            }
            _ => Ok(Response::error(404, "not_found")),
        }
    }
    .await;
    Some(r.unwrap_or_else(CalendarError::response))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_like_js() {
        assert_eq!(parse_ms("2026-12-04"), Some(1_796_342_400_000));
        assert_eq!(parse_ms("2026-12-04T07:00:00+07:00"), Some(1_796_342_400_000));
        assert_eq!(iso_ms(1_796_342_400_123), "2026-12-04T00:00:00.123Z");
        assert_eq!(parse_ms("nope"), None);
    }
}
