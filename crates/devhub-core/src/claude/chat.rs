//! Agent SDK messages (transcript history and live stream) → chat rows. Ids are
//! stable across both paths, so a live row replaces its streamed draft and a reload shows the same
//! rows:
//!   text   `<message.id>:text:<n>`  (n = n-th text block of that API message)
//!   tool   the tool_use id
//!   user   the transcript entry uuid

use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::api::model::{js_len, js_take};

pub const TOOL_TEXT: usize = 4000;
pub const INPUT_STRING: usize = 2000;
/// Longest line about background work.
const NOTE: usize = 200;

/// `s.slice(0, n) + "… (len chars)"` when longer than `n` (JS lengths).
pub fn short(s: &str, n: usize) -> String {
    let len = js_len(s);
    if len > n {
        crate::tr!("{}… ({len} chars)", "{}… ({len} ตัวอักษร)", js_take(s, n))
    } else {
        s.to_string()
    }
}

/// Long string values (file contents, big commands) shortened so rows stay small.
pub fn shrink_input(input: &Value, keep_full: bool) -> Value {
    let Some(o) = input.as_object() else {
        return json!({});
    };
    if keep_full {
        return input.clone();
    }
    let mut out = Map::new();
    for (k, v) in o {
        out.insert(k.clone(), match v {
            Value::String(s) => Value::String(short(s, INPUT_STRING)),
            other => other.clone(),
        });
    }
    Value::Object(out)
}

/// Lines an edit adds and removes; `None` for a tool that changes no file. Counted on the whole
/// text, which the row does not keep. A `Write` does not say what was there before.
fn changed_lines(name: &str, input: &Value) -> Option<[usize; 2]> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let edit = |v: &Value| line_diff(&text(v, "old_string"), &text(v, "new_string"));
    match name {
        "Edit" => Some(edit(input)),
        "MultiEdit" => Some(input.get("edits")?.as_array()?.iter().map(edit).fold([0, 0], |a, b| [a[0] + b[0], a[1] + b[1]])),
        "Write" => Some([text(input, "content").lines().count(), 0]),
        _ => None,
    }
}

/// `[added, removed]`: the lines outside the longest common run of lines.
fn line_diff(old: &str, new: &str) -> [usize; 2] {
    let (mut a, mut b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    while !a.is_empty() && a.last() == b.last() {
        a.pop();
        b.pop();
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    // Huge replacements count as all new: comparing every pair of lines would take too long.
    if a.len().saturating_mul(b.len()) > 250_000 {
        return [b.len(), a.len()];
    }
    let mut row = vec![0usize; b.len() + 1];
    for x in a {
        let mut diag = 0;
        for (j, y) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if x == y { diag + 1 } else { up.max(row[j]) };
            diag = up;
        }
    }
    let common = row[b.len()];
    [b.len() - common, a.len() - common]
}

fn tool_result_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .map(|b| match b.get("type").and_then(Value::as_str) {
                Some("text") => text_of(b.get("text")),
                Some(t) if !t.is_empty() => format!("[{t}]"),
                _ => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// JS `String(x ?? '')`.
fn text_of(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// Claude Code stores command wrappers and reminders as user text; hide them in the chat.
fn is_internal_text(s: &str) -> bool {
    let t = s.trim_start();
    ["<command-", "<local-command", "<system-reminder>", "Caveat: The messages below"]
        .iter()
        .any(|p| t.starts_with(p))
}

/// What Claude Code tells Claude about background work (a command, a subagent) comes as user text.
/// Nobody typed it: the chat shows one short line for each.
fn background_note(s: &str) -> Option<String> {
    if !s.trim_start().starts_with("<task-notification>") {
        return None;
    }
    let line = |part: &str| {
        let sum = part.split_once("<summary>").and_then(|(_, r)| r.split_once("</summary>")).map_or("", |(s, _)| s.trim());
        let sum = sum.strip_prefix("Background command ").unwrap_or(sum).lines().next().unwrap_or("");
        let sum = sum.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&");
        if sum.is_empty() {
            crate::i18n::t("Background work finished", "งานเบื้องหลังจบแล้ว").to_string()
        } else {
            let sum = if js_len(&sum) > NOTE { format!("{}…", js_take(&sum, NOTE)) } else { sum };
            crate::tr!("Background work: {sum}", "งานเบื้องหลัง: {sum}")
        }
    };
    Some(s.split("<task-notification>").skip(1).map(line).collect::<Vec<_>>().join("\n"))
}

fn notice(id: &str, text: &str) -> Value {
    json!({ "kind": "notice", "id": id, "text": text, "error": false })
}

/// The user's bubble: what was typed, and the attached files apart from it.
pub fn user_row(id: &str, message: &str) -> Value {
    let (text, files) = super::attach::split(message);
    let mut row = json!({ "kind": "user", "id": id, "text": text });
    if !files.is_empty() {
        row["files"] = json!(files);
    }
    row
}

static DENIED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)permission|denied|rejected|ปฏิเสธ").unwrap());

#[derive(Default)]
pub struct ChatBuilder {
    pub items: Vec<Value>,
    index: HashMap<String, usize>,
    text_count: HashMap<String, usize>,
    /// Live streaming: API message id → (content block index → row id), in start order.
    streamed: HashMap<String, Vec<(u64, String)>>,
    streamed_used: HashMap<String, usize>,
}

impl ChatBuilder {
    /// Insert or replace a row by id; returns the stored row.
    pub fn upsert(&mut self, item: Value) -> Value {
        let id = item["id"].as_str().unwrap_or_default().to_string();
        match self.index.get(&id) {
            Some(&i) => self.items[i] = item.clone(),
            None => {
                self.index.insert(id, self.items.len());
                self.items.push(item.clone());
            }
        }
        item
    }

    pub fn get(&self, id: &str) -> Option<&Value> {
        self.index.get(id).map(|&i| &self.items[i])
    }

    fn text_id(&mut self, mid: &str) -> String {
        let n = self.text_count.entry(mid.to_string()).or_insert(0);
        let id = format!("{mid}:text:{n}");
        *n += 1;
        id
    }

    /// A text block started streaming (live runs, includePartialMessages).
    pub fn stream_start(&mut self, mid: &str, index: u64) -> Value {
        let id = self.text_id(mid);
        let m = self.streamed.entry(mid.to_string()).or_default();
        // A repeated index (should not happen) replaces the old mapping, like a JS Map.
        m.retain(|(i, _)| *i != index);
        m.push((index, id.clone()));
        self.upsert(json!({ "kind": "assistant", "id": id, "text": "", "streaming": true }))
    }

    pub fn stream_delta(&mut self, mid: &str, index: u64, text: &str) -> Option<Value> {
        let id = self.streamed.get(mid)?.iter().find(|(i, _)| *i == index)?.1.clone();
        let prev = self.get(&id)?;
        if prev["kind"] != "assistant" {
            return None;
        }
        let mut row = prev.clone();
        let t = format!("{}{text}", row["text"].as_str().unwrap_or(""));
        row["text"] = json!(t);
        row["streaming"] = json!(true);
        Some(self.upsert(row))
    }

    /// Row id for the next final text block: reuse the streamed row if there was one.
    fn final_text_id(&mut self, mid: &str) -> String {
        let ids: Vec<String> = self.streamed.get(mid).map(|v| v.iter().map(|(_, id)| id.clone()).collect()).unwrap_or_default();
        let used = self.streamed_used.get(mid).copied().unwrap_or(0);
        if used < ids.len() {
            self.streamed_used.insert(mid.to_string(), used + 1);
            return ids[used].clone();
        }
        self.text_id(mid)
    }

    /// An assistant API message (one or more content blocks). Returns changed rows.
    pub fn assistant(&mut self, message: &Value, fallback_id: &str) -> Vec<Value> {
        let mid = message.get("id").and_then(Value::as_str).unwrap_or(fallback_id).to_string();
        let mut out = vec![];
        let blocks = message.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
        for b in &blocks {
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let text = text_of(b.get("text"));
                    if text.trim().is_empty() {
                        continue;
                    }
                    let id = self.final_text_id(&mid);
                    out.push(self.upsert(json!({ "kind": "assistant", "id": id, "text": text })));
                }
                Some("tool_use") => {
                    let id = text_of(b.get("id"));
                    let name = match b.get("name") {
                        None | Some(Value::Null) => "tool".to_string(),
                        v => text_of(v),
                    };
                    let prev = self.get(&id).filter(|p| p["kind"] == "tool").cloned();
                    let input = shrink_input(b.get("input").unwrap_or(&Value::Null), name == "TodoWrite");
                    let mut row = json!({
                        "kind": "tool",
                        "id": id,
                        "name": name,
                        "input": input,
                        "status": prev.as_ref().map(|p| p["status"].clone()).unwrap_or(json!("running")),
                    });
                    if let Some(n) = changed_lines(&name, b.get("input").unwrap_or(&Value::Null)) {
                        row["lines"] = json!(n);
                    }
                    if let Some(r) = prev.as_ref().and_then(|p| p.get("result")).and_then(Value::as_str).filter(|r| !r.is_empty()) {
                        row["result"] = json!(r);
                    }
                    out.push(self.upsert(row));
                }
                _ => {}
            }
        }
        out
    }

    /// A user API message: typed prompt or tool results. Returns changed rows.
    pub fn user(&mut self, message: &Value, uuid: &str, is_meta: bool) -> Vec<Value> {
        let c = message.get("content").unwrap_or(&Value::Null);
        if let Value::String(s) = c {
            if let Some(n) = background_note(s) {
                return vec![self.upsert(notice(uuid, &n))];
            }
            if is_meta || is_internal_text(s) {
                return vec![];
            }
            return vec![self.upsert(user_row(uuid, s))];
        }
        let mut out = vec![];
        let mut texts: Vec<String> = vec![];
        for b in c.as_array().map(Vec::as_slice).unwrap_or_default() {
            match b.get("type").and_then(Value::as_str) {
                Some("tool_result") => {
                    let id = text_of(b.get("tool_use_id"));
                    let prev = self.get(&id).filter(|p| p["kind"] == "tool").cloned();
                    let text = tool_result_text(b.get("content").unwrap_or(&Value::Null));
                    let is_error = b.get("is_error") == Some(&Value::Bool(true));
                    let status = if is_error {
                        if DENIED.is_match(&text) { "denied" } else { "error" }
                    } else {
                        "ok"
                    };
                    let mut row = json!({
                        "kind": "tool",
                        "id": id,
                        "name": prev.as_ref().map(|p| p["name"].clone()).unwrap_or(json!("tool")),
                        "input": prev.as_ref().map(|p| p["input"].clone()).unwrap_or(json!({})),
                        "status": status,
                        "result": short(&text, TOOL_TEXT),
                    });
                    if let Some(n) = prev.as_ref().and_then(|p| p.get("lines")) {
                        row["lines"] = n.clone();
                    }
                    out.push(self.upsert(row));
                }
                Some("text") => {
                    let Some(t) = b.get("text").and_then(Value::as_str) else { continue };
                    match background_note(t) {
                        Some(n) => {
                            let id = format!("{uuid}:note:{}", out.len());
                            out.push(self.upsert(notice(&id, &n)));
                        }
                        None => texts.push(t.to_string()),
                    }
                }
                _ => {}
            }
        }
        let text = texts.join("\n").trim().to_string();
        if !text.is_empty() && !is_meta && !is_internal_text(&text) {
            out.push(self.upsert(user_row(uuid, &text)));
        }
        out
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cost: Option<f64>,
}

impl Usage {
    pub fn add(&mut self, raw: Option<&Value>) {
        let Some(r) = raw.and_then(Value::as_object) else {
            return;
        };
        let n = |k: &str| r.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0) as u64;
        self.input += n("input_tokens") + n("cache_creation_input_tokens");
        self.output += n("output_tokens");
        self.cache_read += n("cache_read_input_tokens");
    }

    pub fn json(&self) -> Value {
        json!({
            "inputTokens": self.input,
            "outputTokens": self.output,
            "cacheReadTokens": self.cache_read,
            "costUsd": self.cost,
        })
    }
}

/// Transcript entries from getSessionMessages() → rows + token totals.
pub fn history_to_chat(entries: &[Value]) -> (Vec<Value>, Usage) {
    let mut b = ChatBuilder::default();
    let mut usage = Usage::default();
    let mut seen = std::collections::HashSet::new();
    for e in entries {
        let m = e.get("message").filter(|m| m.is_object()).cloned().unwrap_or(json!({}));
        let uuid = text_of(e.get("uuid"));
        match e.get("type").and_then(Value::as_str) {
            Some("assistant") => {
                b.assistant(&m, &uuid);
                // One API message can be split over several entries that repeat its usage.
                if let Some(id) = m.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    if seen.insert(id.to_string()) {
                        usage.add(m.get("usage"));
                    }
                }
            }
            // Claude Code wrote this one for Claude, in place of the messages before it.
            Some("user") if e.get("isCompactSummary") == Some(&Value::Bool(true)) => {
                b.upsert(notice(&uuid, crate::i18n::t(
                    "The conversation got long: Claude goes on from a summary of the earlier messages",
                    "บทสนทนายาวแล้ว: Claude ทำงานต่อจากสรุปของข้อความก่อนหน้า",
                )));
            }
            Some("user") => {
                let meta = ["is_meta", "isMeta"].iter().any(|k| e.get(k) == Some(&Value::Bool(true)));
                b.user(&m, &uuid, meta);
            }
            _ => {}
        }
    }
    (b.items, usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_merges_split_messages_and_hides_internal_text() {
        let e = |t: &str, m: Value, u: &str| json!({ "type": t, "uuid": u, "message": m });
        let (items, usage) = history_to_chat(&[
            e("user", json!({ "role": "user", "content": "สวัสดี" }), "u1"),
            e("user", json!({ "role": "user", "content": "<command-name>/clear</command-name>" }), "u2"),
            e("assistant", json!({ "id": "m1", "content": [{ "type": "thinking", "thinking": "" }], "usage": { "input_tokens": 10, "output_tokens": 5 } }), "a1"),
            e("assistant", json!({ "id": "m1", "content": [{ "type": "text", "text": "ดูไฟล์ก่อน" }], "usage": { "input_tokens": 10, "output_tokens": 5 } }), "a2"),
            e("assistant", json!({ "id": "m1", "content": [{ "type": "tool_use", "id": "t1", "name": "Read", "input": { "file_path": "a.ts" } }] }), "a3"),
            e("user", json!({ "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t1", "content": "line1" }] }), "u3"),
            e("assistant", json!({ "id": "m2", "content": [{ "type": "text", "text": "เสร็จ" }], "usage": { "input_tokens": 3, "output_tokens": 2, "cache_read_input_tokens": 7 } }), "a4"),
        ]);
        let ids: Vec<(String, String)> = items.iter().map(|i| (i["kind"].as_str().unwrap().into(), i["id"].as_str().unwrap().into())).collect();
        assert_eq!(ids, vec![
            ("user".into(), "u1".into()),
            ("assistant".into(), "m1:text:0".into()),
            ("tool".into(), "t1".into()),
            ("assistant".into(), "m2:text:0".into()),
        ]);
        assert_eq!(items[2]["status"], "ok");
        assert_eq!(items[2]["result"], "line1");
        assert_eq!(items[2]["name"], "Read");
        assert_eq!(usage.json(), json!({ "inputTokens": 13, "outputTokens": 7, "cacheReadTokens": 7, "costUsd": null }));
    }

    #[test]
    fn what_claude_code_wrote_is_no_user_bubble() {
        let done = |s: &str| format!("<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>{s}</summary>\n</task-notification>");
        let e = |u: &str, c: Value| json!({ "type": "user", "uuid": u, "message": { "role": "user", "content": c } });
        let mut meta = e("m", json!("Continue from where you left off."));
        meta["is_meta"] = json!(true);
        let mut sum = e("s", json!("This session is being continued …"));
        sum["isCompactSummary"] = json!(true);
        let cmd = "Background command \"Build &amp; run\" completed (exit code 0)";
        let (items, _) = history_to_chat(&[
            sum,
            meta,
            e("n1", json!(done(cmd))),
            e("n2", json!([{ "type": "text", "text": done("") }, { "type": "text", "text": "and now this" }])),
            e("n3", json!(format!("{}\n{}", done("a"), done(&"x".repeat(500))))),
            e("u", json!("what is a <task-notification>?")),
        ]);
        let got: Vec<(&str, &str)> = items.iter().map(|i| (i["kind"].as_str().unwrap(), i["text"].as_str().unwrap())).collect();
        assert_eq!(got[0].0, "notice");
        assert!(got[0].1.contains("summary"), "{got:?}");
        assert_eq!(got[1], ("notice", "Background work: \"Build & run\" completed (exit code 0)"));
        assert_eq!(got[2], ("notice", "Background work finished"));
        assert_eq!(got[3], ("user", "and now this"));
        let lines: Vec<&str> = got[4].1.lines().collect();
        assert_eq!((got[4].0, lines.len(), lines[0]), ("notice", 2, "Background work: a"));
        assert!(lines[1].chars().count() < 230 && lines[1].ends_with('…'));
        assert_eq!(got[5], ("user", "what is a <task-notification>?"));
        assert_eq!(items.len(), 6);
    }

    #[test]
    fn edits_count_their_lines() {
        assert_eq!(line_diff("a\nb\nc", "a\nx\ny\nc"), [2, 1]);
        assert_eq!(line_diff("a\nb\nc\nd", "b\nz\nd"), [1, 2]);
        assert_eq!(line_diff("", "a\nb"), [2, 0]);
        assert_eq!(line_diff("same", "same"), [0, 0]);
        let many = |p: &str| (0..2000).map(|i| format!("{p}{i}\n")).collect::<String>();
        assert_eq!(line_diff(&many("a"), &many("b")), [2000, 2000]);
        let e = json!({ "old_string": "a", "new_string": "b\nc" });
        assert_eq!(changed_lines("MultiEdit", &json!({ "edits": [e, e, 5] })), Some([4, 2]));
        for (name, input) in [("MultiEdit", json!({ "edits": 5 })), ("Bash", e.clone())] {
            assert_eq!(changed_lines(name, &input), None);
        }
        // More text than the row keeps, and still there after the result.
        let mut b = ChatBuilder::default();
        b.assistant(&json!({ "id": "m", "content": [{ "type": "tool_use", "id": "w", "name": "Write", "input": { "file_path": "a", "content": many("a") } }] }), "f");
        b.user(&json!({ "content": [{ "type": "tool_result", "tool_use_id": "w", "content": "ok" }] }), "u", true);
        assert_eq!((&b.get("w").unwrap()["lines"], &b.get("w").unwrap()["status"]), (&json!([2000, 0]), &json!("ok")));
    }

    #[test]
    fn streaming_reuses_the_row_and_tool_errors_classify() {
        let mut b = ChatBuilder::default();
        b.stream_start("m", 0);
        b.stream_delta("m", 0, "รับ");
        let r = b.stream_delta("m", 0, "ทราบ").unwrap();
        assert_eq!(r["text"], "รับทราบ");
        assert!(b.stream_delta("x", 0, "?").is_none());
        let rows = b.assistant(&json!({ "id": "m", "content": [{ "type": "text", "text": "รับทราบ" }] }), "f");
        assert_eq!(rows[0], json!({ "kind": "assistant", "id": "m:text:0", "text": "รับทราบ" }));
        assert_eq!(b.items.len(), 1);
        b.assistant(&json!({ "id": "m2", "content": [{ "type": "tool_use", "id": "t", "name": "Bash", "input": { "command": "x".repeat(2100) } }] }), "f");
        assert!(b.get("t").unwrap()["input"]["command"].as_str().unwrap().ends_with("… (2100 chars)"));
        let r = b.user(&json!({ "content": [{ "type": "tool_result", "tool_use_id": "t", "content": [{ "type": "text", "text": "Permission denied: no" }], "is_error": true }] }), "u", true);
        assert_eq!(r[0]["status"], "denied");
        assert_eq!(r[0]["name"], "Bash");
        let r = b.user(&json!({ "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "boom", "is_error": true }] }), "u", true);
        assert_eq!(r[0]["status"], "error");
        // Plan rows keep the full TodoWrite input.
        b.assistant(&json!({ "id": "m3", "content": [{ "type": "tool_use", "id": "p", "name": "TodoWrite", "input": { "todos": [{ "content": "y".repeat(2100) }] } }] }), "f");
        assert_eq!(b.get("p").unwrap()["input"]["todos"][0]["content"].as_str().unwrap().len(), 2100);
    }
}
