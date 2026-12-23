//! `/settings`: app-wide settings: `claudeUpdate` (bool: keep Claude Code up to date) and
//! `language` ("en" | "th").

use serde_json::{json, Map, Value};

use crate::db::Db;
use crate::http::{Body, Response};
use crate::i18n::{self, Lang};

pub fn read(db: &Db) -> Result<Value, crate::db::DbError> {
    let mut out = Map::new();
    let update = db.setting("claudeUpdate")?.filter(Value::is_boolean).unwrap_or(json!(true));
    out.insert("claudeUpdate".into(), update);
    out.insert("language".into(), json!(language(db).code()));
    Ok(Value::Object(out))
}

/// The saved language (English when none or unknown).
pub fn language(db: &Db) -> Lang {
    db.setting_str("language").and_then(|s| Lang::parse(&s)).unwrap_or(Lang::En)
}

/// Keep Claude Code up to date (on unless turned off).
pub fn claude_update(db: &Db) -> bool {
    !matches!(db.setting("claudeUpdate"), Ok(Some(Value::Bool(false))))
}

/// Makes the saved language the one the core writes in (call at start).
pub fn apply_language(db: &Db) {
    i18n::set(language(db));
}

pub fn get(db: &Db) -> Response {
    match read(db) {
        Ok(v) => Response::json(200, v),
        Err(_) => Response::error(500, "internal"),
    }
}

pub fn patch(db: &Db, body: &Body) -> Response {
    let Body::Json(Value::Object(p)) = body else {
        return Response::error(400, "bad_request");
    };
    // Same rule as the zod schema: only known keys with the right type.
    for (k, v) in p {
        let ok = match k.as_str() {
            "claudeUpdate" => v.is_boolean(),
            "language" => v.as_str().and_then(Lang::parse).is_some(),
            _ => false,
        };
        if !ok {
            return Response::error(400, "bad_request");
        }
    }
    for (k, v) in p {
        if db.put_setting(k, v).is_err() {
            return Response::error(500, "internal");
        }
    }
    if p.contains_key("language") {
        apply_language(db);
    }
    get(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_then_patch() {
        let db = Db::memory().unwrap();
        assert_eq!(get(&db).json, Some(json!({ "claudeUpdate": true, "language": "en" })));
        let r = patch(&db, &Body::Json(json!({ "claudeUpdate": false })));
        assert_eq!(r.json, Some(json!({ "claudeUpdate": false, "language": "en" })));
        assert_eq!(patch(&db, &Body::Json(json!({ "evil": 1 }))).status, 400);
        assert_eq!(patch(&db, &Body::Json(json!({ "claudeUpdate": "yes" }))).status, 400);
        assert_eq!(patch(&db, &Body::Json(json!({ "language": "fr" }))).status, 400);
        assert_eq!(patch(&db, &Body::None).status, 400);
        // Language is checked here without switching the app-wide value (tests run in parallel).
        db.put_setting("language", &json!("th")).unwrap();
        assert_eq!(language(&db), Lang::Th);
    }
}
