//! Tasks in a locked status (`DEVHUB_LOCKED_STATUSES`, e.g. "Ready to Deploy") belong to the lead:
//! DevHub changes nothing on them, and moves no task into such a status. The same holds for Claude
//! in DevHub: before it writes to Notion, the pages its call names are looked up here. The status is
//! read from Notion each time, because the lead may have changed it a moment ago. When that is not
//! possible the write is refused.

use std::sync::LazyLock;

use regex::Regex;
use reqwest::Method;
use serde_json::{Map, Value};

use super::client::NotionError;
use super::props::decode_page;
use super::types::{PropValue, PropertyMeta, Task};
use super::{Notion, TasksError, R};
use crate::{i18n, Core};

/// What a tool call wants to change in Notion.
#[derive(Debug, Default, PartialEq)]
pub struct Targets {
    /// Page or block ids, as written.
    ids: Vec<String>,
    /// Whole values that could be a status (its name or option id).
    values: Vec<String>,
    /// Free text (a shell command) that may name a status.
    text: String,
    /// A reply to a discussion does not say which page it is on.
    discussion: bool,
}

static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[0-9a-f]{8}-?[0-9a-f]{4}-?[0-9a-f]{4}-?[0-9a-f]{4}-?[0-9a-f]{12}").unwrap());
static READS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(^|[-_])(get|retrieve|search|query|list|fetch|view|download|find|read)([-_]|$)").unwrap());
static WRITES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|[-_])(update|patch|create|delete|move|append|add|set|insert|archive|trash|restore|duplicate|convert|upload|edit|resolve|write|put|remove|link)([-_]|$)").unwrap()
});

/// "READY TO DEPLOY", "Ready-to-deploy" and "ready to deploy" are one status.
fn same(a: &str, b: &str) -> bool {
    let words = |s: &str| s.to_lowercase().split(|c: char| c.is_whitespace() || c == '-' || c == '_').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    words(a) == words(b)
}

/// The statuses only the lead may set or leave.
pub fn names(core: &Core) -> Vec<String> {
    core.db.setting(crate::envfile::LOCKED_KEY).ok().flatten().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

pub fn is_locked(names: &[String], status: &str) -> bool {
    names.iter().any(|n| same(n, status))
}

/// The options of the tasks database that are locked.
pub fn option_ids(names: &[String], schema: &[PropertyMeta]) -> Vec<String> {
    let options = schema.iter().filter(|p| matches!(p.kind.as_str(), "status" | "select")).flat_map(|p| p.options.iter().flatten());
    options.filter(|o| is_locked(names, &o.name)).map(|o| o.id.clone()).collect()
}

fn status_of(t: &Task) -> impl Iterator<Item = &str> {
    t.props.values().filter_map(|v| match v {
        PropValue::Status { option } | PropValue::Select { option } => option.as_ref().map(|o| o.name.as_str()),
        _ => None,
    })
}

pub(crate) fn refused(status: &str) -> String {
    crate::tr!(
        "Tasks in \"{status}\" are the lead's: DevHub does not change them, and does not move a task there",
        "task ที่อยู่ใน \"{status}\" หัวหน้าปรับได้คนเดียว: DevHub จะไม่แก้ และไม่ย้าย task ไปสถานะนี้"
    )
}

fn unsure() -> String {
    i18n::t(
        "DevHub could not check in Notion whether this is one of the lead's tasks, so nothing was changed",
        "DevHub เช็กใน Notion ไม่ได้ว่าเป็น task ที่หัวหน้าปรับได้คนเดียวหรือไม่ จึงไม่ได้แก้อะไร",
    )
    .into()
}

/// What a tool call of Claude would write to Notion; none: nothing, as far as can be seen.
pub fn targets(tool: &str, input: &Map<String, Value>) -> Option<Targets> {
    let mut t = Targets::default();
    if let Some(cmd) = input.get("command").and_then(Value::as_str) {
        if !cmd.to_lowercase().contains("api.notion.com") {
            return None;
        }
        t.ids = ID.find_iter(cmd).map(|m| m.as_str().to_string()).collect();
        t.text = cmd.into();
        return Some(t);
    }
    if !tool.starts_with("mcp__") || !tool.to_lowercase().contains("notion") {
        return None;
    }
    let action = tool.rsplit("__").next().unwrap_or(tool);
    if READS.is_match(action) && !WRITES.is_match(action) {
        return None;
    }
    collect(&Value::Object(input.clone()), &mut t, 0);
    Some(t)
}

fn collect(v: &Value, t: &mut Targets, depth: usize) {
    if depth > 24 {
        return;
    }
    match v {
        Value::Object(m) => {
            t.discussion |= m.get("discussion_id").is_some_and(|d| !d.is_null());
            m.values().for_each(|x| collect(x, t, depth + 1));
        }
        Value::Array(l) => l.iter().for_each(|x| collect(x, t, depth + 1)),
        Value::String(s) => {
            let s = s.trim();
            // Some clients send objects as text.
            if s.starts_with(['{', '[']) {
                if let Ok(inner) = serde_json::from_str::<Value>(s) {
                    return collect(&inner, t, depth + 1);
                }
            }
            // An id or a link by itself; one inside a longer text is only a mention.
            if s.len() < 400 && !s.contains(char::is_whitespace) {
                if let Some(m) = ID.find_iter(s.split(['?', '#']).next().unwrap_or(s)).last() {
                    t.ids.push(m.as_str().into());
                }
                // A link to a block, or to a page opened over a list (`?p=`).
                if s.contains("://") {
                    t.ids.extend(ID.find_iter(s).map(|m| m.as_str().to_string()));
                }
            }
            if s.len() < 200 {
                t.values.push(s.into());
            }
        }
        _ => {}
    }
}

impl Notion {
    /// Before DevHub writes to a page: an error when it is in a locked status.
    pub(super) async fn unlocked(&self, core: &Core, page_id: &str) -> R<()> {
        let names = names(core);
        if names.is_empty() {
            return Ok(());
        }
        match self.locked_status(core, &names, page_id).await {
            Ok(None) => Ok(()),
            Ok(Some(s)) => Err(TasksError(409, refused(&s))),
            Err(()) => Err(TasksError(502, unsure())),
        }
    }

    /// An error when `name` is a status DevHub may not set.
    pub(super) fn settable(core: &Core, name: &str) -> R<()> {
        if is_locked(&names(core), name) {
            return Err(TasksError(409, refused(name)));
        }
        Ok(())
    }

    /// Why Claude may not make this change; none: it may.
    pub(crate) async fn refuses(&self, core: &Core, t: &Targets) -> Option<String> {
        let names = names(core);
        if names.is_empty() {
            return None;
        }
        let mapping = Self::mapping(core);
        let schema = mapping.and_then(|m| Self::cached_schema(core, &m.tasks.data_source_id).ok().flatten()).unwrap_or_default();
        let options = option_ids(&names, &schema);
        let text = t.text.to_lowercase();
        if let Some(n) = names.iter().find(|n| t.values.iter().any(|v| same(n, v)) || (!text.is_empty() && text.contains(&n.to_lowercase()))) {
            return Some(refused(n));
        }
        if t.values.iter().any(|v| options.contains(v)) || options.iter().any(|o| text.contains(&format!("\"{}\"", o.to_lowercase()))) {
            return Some(refused(&names[0]));
        }
        if t.discussion {
            return Some(unsure());
        }
        let mut seen = std::collections::HashSet::new();
        for id in t.ids.iter().filter(|id| seen.insert(id.replace('-', "").to_lowercase())) {
            match self.locked_status(core, &names, id).await {
                Ok(None) => {}
                Ok(Some(s)) => return Some(refused(&s)),
                Err(()) => return Some(unsure()),
            }
        }
        None
    }

    /// The locked status of the task that holds this page or block, as Notion has it now. `Err`: it
    /// could not be read. An id Notion does not know as either (a database, a user) is not a task.
    async fn locked_status(&self, core: &Core, names: &[String], id: &str) -> Result<Option<String>, ()> {
        let mut id = dashed(id);
        for _ in 0..12 {
            let page = self.lookup(core, &format!("/v1/pages/{id}")).await?;
            let v = match page {
                Some(p) => {
                    let task = decode_page(&p);
                    if let Some(s) = status_of(&task).find(|s| is_locked(names, s)) {
                        return Ok(Some(s.to_string()));
                    }
                    p
                }
                None => match self.lookup(core, &format!("/v1/blocks/{id}")).await? {
                    Some(b) => b,
                    None => return Ok(None),
                },
            };
            let parent = &v["parent"];
            match parent["page_id"].as_str().or(parent["block_id"].as_str()) {
                Some(up) => id = dashed(up),
                None => return Ok(None),
            }
        }
        Err(())
    }

    async fn lookup(&self, core: &Core, path: &str) -> Result<Option<Value>, ()> {
        let token = Self::token(core).map_err(|_| ())?;
        match self.client.call(&token, Method::GET, path, None).await {
            Ok(v) => Ok(Some(v)),
            Err(NotionError::Api { status: 400 | 404, .. }) => Ok(None),
            Err(_) => Err(()),
        }
    }
}

fn dashed(id: &str) -> String {
    let h: String = id.chars().filter(|c| *c != '-').collect::<String>().to_lowercase();
    if h.len() != 32 || !h.is_ascii() {
        return id.into();
    }
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "aaaaaaaa-1111-4111-8111-111111111111";

    fn of(tool: &str, v: Value) -> Option<Targets> {
        targets(tool, v.as_object().unwrap())
    }

    #[test]
    fn only_writes_to_notion_are_looked_at() {
        for tool in ["mcp__notion__API-retrieve-a-page", "mcp__notion__API-post-search", "mcp__notion__API-query-data-source",
            "mcp__notion__API-get-block-children", "mcp__claude_ai_Notion__notion-fetch", "Read", "mcp__github__update_issue"] {
            assert_eq!(of(tool, json!({ "page_id": A })), None, "{tool}");
        }
        for tool in ["mcp__notion__API-patch-page", "mcp__notion__API-update-page-markdown", "mcp__notion__API-delete-a-block",
            "mcp__notion__API-create-a-comment", "mcp__claude_ai_Notion__notion-update-page", "mcp__notion__API-move-page", "mcp__notion__something-new"] {
            assert_eq!(of(tool, json!({ "page_id": A })).unwrap().ids, [A], "{tool}");
        }
        assert_eq!(of("Bash", json!({ "command": "ls" })), None);
        assert_eq!(of("Bash", json!({ "command": format!("curl -X PATCH https://api.notion.com/v1/pages/{A}") })).unwrap().ids, [A]);
    }

    #[test]
    fn finds_ids_and_statuses_wherever_they_are() {
        let plain = A.replace('-', "");
        let t = of("mcp__notion__x-update", json!({ "data": format!("{{\"page_id\":\"{A}\"}}"), "properties": { "Status": { "status": { "name": "Ready to deploy" } } },
            "url": format!("https://www.notion.so/team/Fix-login-{plain}?v=1"), "body": format!("see {A} for more") })).unwrap();
        assert!(t.ids.contains(&A.to_string()) && t.ids.contains(&plain), "{t:?}");
        assert!(!t.ids.is_empty() && t.values.iter().any(|v| same(v, "READY TO DEPLOY")));
        assert_eq!(of("mcp__notion__x-update", json!({ "body": format!("see {A} for more") })).unwrap().ids, Vec::<String>::new());
        assert!(of("mcp__notion__API-create-a-comment", json!({ "discussion_id": A })).unwrap().discussion);
    }

    #[test]
    fn one_status_however_it_is_written() {
        let n = ["Ready to Deploy".to_string()];
        for s in ["READY TO DEPLOY", "ready-to-deploy", " Ready  to_Deploy "] {
            assert!(is_locked(&n, s), "{s}");
        }
        assert!(!is_locked(&n, "Deployed") && !is_locked(&[], "Ready to Deploy"));
    }
}
