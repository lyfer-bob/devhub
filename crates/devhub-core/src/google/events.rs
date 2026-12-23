//! Google Calendar event JSON → CalEvent. Untrusted strings become plain text; links must be https.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

pub fn https_only(u: &str) -> Option<String> {
    url::Url::parse(u).ok().filter(|x| x.scheme() == "https").map(|_| u.to_string())
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

static BR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
static BLOCK_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</(p|div|li|h\d)>").unwrap());
static LI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<li[^>]*>").unwrap());
static A: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<a\s[^>]*href="([^"]*)"[^>]*>(.*?)</a>"#).unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
static ENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(amp|lt|gt|quot|#39|apos|nbsp);").unwrap());
static BLANKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());

/// Google descriptions are HTML: keep the text and line breaks only.
pub fn html_to_text(html: &str) -> String {
    let t = BR.replace_all(html, "\n");
    let t = BLOCK_END.replace_all(&t, "\n");
    let t = LI.replace_all(&t, "• ");
    let t = A.replace_all(&t, |c: &regex::Captures| {
        let (href, text) = (&c[1], &c[2]);
        if !text.is_empty() && text != href {
            format!("{text} ({href})")
        } else {
            href.to_string()
        }
    });
    let t = TAG.replace_all(&t, "");
    let t = ENT.replace_all(&t, |c: &regex::Captures| {
        match &c[1] {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "#39" | "apos" => "'",
            _ => " ",
        }
        .to_string()
    });
    let t = BLANKS.replace_all(&t, "\n\n");
    t.trim().chars().take(20_000).collect()
}

pub fn meet_link(e: &Value) -> Option<String> {
    if let Some(u) = https_only(s(&e["hangoutLink"])) {
        return Some(u);
    }
    arr(&e["conferenceData"]["entryPoints"])
        .iter()
        .filter(|ep| ep["entryPointType"] == "video")
        .find_map(|ep| https_only(s(&ep["uri"])))
}

fn first_non_empty<'a>(xs: &[&'a str]) -> &'a str {
    xs.iter().copied().find(|x| !x.is_empty()).unwrap_or("")
}

/// `None` for cancelled events (removed from the cache).
pub fn normalize_event(e: &Value) -> Option<Value> {
    let id = s(&e["id"]);
    if e["status"] == "cancelled" || id.is_empty() {
        return None;
    }
    let (st, en) = (&e["start"], &e["end"]);
    let all_day = s(&st["dateTime"]).is_empty() && !s(&st["date"]).is_empty();
    let attendees: Vec<Value> = arr(&e["attendees"])
        .iter()
        .filter(|a| !a["resource"].as_bool().unwrap_or(false) && !a["resource"].is_object())
        .map(|a| {
            let mut o = json!({
                "name": first_non_empty(&[s(&a["displayName"]), s(&a["email"]), crate::i18n::t("Unknown", "ไม่ทราบชื่อ")]),
            });
            if !s(&a["email"]).is_empty() {
                o["email"] = json!(s(&a["email"]));
            }
            o["status"] = json!(first_non_empty(&[s(&a["responseStatus"]), "needsAction"]));
            if a["self"].as_bool().unwrap_or(false) {
                o["self"] = json!(true);
            }
            if a["organizer"].as_bool().unwrap_or(false) {
                o["organizer"] = json!(true);
            }
            o
        })
        .collect();
    let my = attendees.iter().find(|a| a["self"] == true).map(|a| a["status"].clone()).unwrap_or(Value::Null);
    let start = first_non_empty(&[s(&st["dateTime"]), s(&st["date"])]);
    let end = first_non_empty(&[s(&en["dateTime"]), s(&en["date"]), s(&st["dateTime"]), s(&st["date"])]);
    let attachments: Vec<Value> = arr(&e["attachments"])
        .iter()
        .filter_map(|a| {
            https_only(s(&a["fileUrl"])).map(|u| json!({ "title": first_non_empty(&[s(&a["title"]), crate::i18n::t("Attachment", "ไฟล์แนบ")]), "url": u }))
        })
        .collect();
    let loc = s(&e["location"]);
    Some(json!({
        "id": id,
        "title": first_non_empty(&[s(&e["summary"]), crate::i18n::t("(no title)", "(ไม่มีชื่อ)")]),
        "start": start,
        "end": end,
        "allDay": all_day,
        "location": if loc.is_empty() { Value::Null } else { json!(loc) },
        "description": html_to_text(s(&e["description"])),
        "meetUrl": meet_link(e),
        "htmlLink": https_only(s(&e["htmlLink"])),
        "attendees": attendees,
        "myStatus": my,
        "attachments": attachments,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_finds_meet_keeps_https_only() {
        assert_eq!(html_to_text("<p>a &amp; b</p><ul><li>x</li></ul><script>alert(1)</script>"), "a & b\n• x\nalert(1)");
        assert_eq!(html_to_text(r#"see <a href="https://x.y">doc</a>"#), "see doc (https://x.y)");
        let ev = normalize_event(&json!({
            "id": "1", "summary": "S",
            "start": { "dateTime": "2026-12-04T07:00:00Z" }, "end": { "dateTime": "2026-12-04T08:00:00Z" },
            "conferenceData": { "entryPoints": [{ "entryPointType": "video", "uri": "https://meet.google.com/a" }] },
            "htmlLink": "javascript:alert(1)",
            "attachments": [{ "title": "f", "fileUrl": "http://insecure" }],
            "attendees": [{ "email": "me@x", "self": true, "responseStatus": "tentative" }, { "resource": true }],
        }))
        .unwrap();
        assert_eq!(ev["meetUrl"], "https://meet.google.com/a");
        assert_eq!(ev["htmlLink"], Value::Null);
        assert_eq!(ev["attachments"], json!([]));
        assert_eq!(ev["attendees"].as_array().unwrap().len(), 1);
        assert_eq!(ev["myStatus"], "tentative");
        assert!(normalize_event(&json!({ "id": "2", "status": "cancelled" })).is_none());
    }
}
