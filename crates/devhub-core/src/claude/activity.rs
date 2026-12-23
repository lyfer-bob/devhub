//! What Claude is running right now in one run: tool calls of the current turn, and background
//! tasks (commands, subagents) that can outlive it. The UI shows these as the running bar.
//!
//! Background tasks follow `background_tasks_changed`, which always carries the full live set, so
//! a missed start/end message can never leave a stale entry. `task_started` only adds details
//! (which tool call it came from) and may arrive before or after the set changes.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{json, Value};

use super::chat::short;

const DESCRIPTION: usize = 200;
const DETAIL: usize = 500;

#[derive(Clone, Default)]
struct Entry {
    name: String,
    description: String,
    detail: String,
    started_at: i64,
    tool_id: Option<String>,
}

impl Entry {
    fn json(&self, id: &str, background: bool) -> Value {
        json!({
            "id": id,
            "name": self.name,
            "description": self.description,
            "detail": self.detail,
            "startedAt": self.started_at,
            "background": background,
        })
    }
}

#[derive(Default)]
pub struct Activity {
    /// Tool calls of the current turn, by tool-use id.
    tools: IndexMap<String, Entry>,
    /// Tool calls waiting for the user's approval: not running yet.
    waiting: HashSet<String>,
    /// Live background tasks, by task id.
    tasks: IndexMap<String, Entry>,
    /// Details from `task_started`, by task id (foreground tasks can move to the background).
    started: HashMap<String, Entry>,
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn task_name(task_type: &str) -> &str {
    match task_type {
        "local_bash" => "Bash",
        "local_agent" => "Agent",
        "" => "Task",
        other => other,
    }
}

impl Activity {
    pub fn json(&self) -> Vec<Value> {
        let in_background: HashSet<&str> = self.tasks.values().filter_map(|t| t.tool_id.as_deref()).collect();
        self.tools
            .iter()
            .filter(|(id, _)| !self.waiting.contains(*id) && !in_background.contains(id.as_str()))
            .map(|(id, e)| e.json(id, false))
            .chain(self.tasks.iter().map(|(id, e)| e.json(id, true)))
            .collect()
    }

    pub fn has_task(&self, task_id: &str) -> bool {
        self.tasks.contains_key(task_id)
    }

    /// A chat tool row changed: starts or ends the entry. Returns whether anything changed.
    pub fn tool_row(&mut self, row: &Value, now: i64) -> bool {
        if row["kind"] != "tool" {
            return false;
        }
        let id = str_of(row, "id");
        if row["status"] != "running" {
            self.waiting.remove(&id);
            return self.tools.shift_remove(&id).is_some();
        }
        if self.tools.contains_key(&id) {
            return false;
        }
        let input = &row["input"];
        let detail = ["command", "file_path", "notebook_path", "pattern", "url", "query"]
            .iter()
            .map(|k| str_of(input, k))
            .find(|s| !s.is_empty())
            .unwrap_or_default();
        self.tools.insert(
            id.clone(),
            Entry {
                name: str_of(row, "name"),
                description: short(&str_of(input, "description"), DESCRIPTION),
                detail: short(&detail, DETAIL),
                started_at: now,
                tool_id: Some(id),
            },
        );
        true
    }

    /// The user is being asked about this call.
    pub fn wait(&mut self, tool_id: &str) {
        self.waiting.insert(tool_id.to_string());
    }

    /// The user answered: the call starts now.
    pub fn go(&mut self, tool_id: &str, now: i64) {
        if self.waiting.remove(tool_id) {
            if let Some(e) = self.tools.get_mut(tool_id) {
                e.started_at = now;
            }
        }
    }

    /// The turn is over: only background tasks go on.
    pub fn turn_done(&mut self) {
        self.tools.clear();
        self.waiting.clear();
    }

    /// The Claude Code process is gone, and every task with it.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `system` messages about tasks. Returns whether the list changed.
    pub fn system(&mut self, m: &Value, now: i64) -> bool {
        let id = str_of(m, "task_id");
        match m.get("subtype").and_then(Value::as_str) {
            Some("background_tasks_changed") => {
                let live = m.get("tasks").and_then(Value::as_array).cloned().unwrap_or_default();
                let mut next = IndexMap::new();
                for t in live.iter().filter(|t| t["ambient"] != true) {
                    let id = str_of(t, "task_id");
                    if id.is_empty() {
                        continue;
                    }
                    let e = self.tasks.get(&id).or_else(|| self.started.get(&id)).cloned().unwrap_or_else(|| Entry {
                        name: task_name(&str_of(t, "task_type")).to_string(),
                        description: short(&str_of(t, "description"), DESCRIPTION),
                        started_at: now,
                        ..Default::default()
                    });
                    next.insert(id, e);
                }
                let changed = !next.keys().eq(self.tasks.keys());
                self.tasks = next;
                changed
            }
            Some("task_started") if !id.is_empty() => {
                let tool_id = str_of(m, "tool_use_id");
                let mut e = self.tools.get(&tool_id).cloned().unwrap_or_else(|| Entry {
                    name: task_name(&str_of(m, "task_type")).to_string(),
                    started_at: now,
                    ..Default::default()
                });
                if e.description.is_empty() {
                    e.description = short(&str_of(m, "description"), DESCRIPTION);
                }
                // Claude Code describes a command without a description by the command itself.
                if e.description == e.detail {
                    e.description.clear();
                }
                e.tool_id = Some(tool_id).filter(|t| !t.is_empty());
                self.started.insert(id.clone(), e.clone());
                match self.tasks.get_mut(&id) {
                    Some(t) => {
                        *t = e;
                        true
                    }
                    None => false,
                }
            }
            Some("task_notification") => {
                self.started.remove(&id);
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(id: &str, status: &str) -> Value {
        json!({ "kind": "tool", "id": id, "name": "Bash", "status": status, "input": { "command": "pnpm dev", "description": "Start the dev server" } })
    }
    fn started(task: &str, tool: &str) -> Value {
        json!({ "subtype": "task_started", "task_id": task, "tool_use_id": tool, "task_type": "local_bash", "description": "Start the dev server" })
    }
    fn live(ids: &[&str]) -> Value {
        let tasks: Vec<Value> = ids.iter().map(|i| json!({ "task_id": i, "task_type": "local_bash", "description": "Start the dev server" })).collect();
        json!({ "subtype": "background_tasks_changed", "tasks": tasks })
    }

    #[test]
    fn a_tool_call_runs_until_its_result() {
        let mut a = Activity::default();
        assert!(a.tool_row(&bash("t1", "running"), 10));
        assert!(!a.tool_row(&bash("t1", "running"), 20), "a repeated row keeps its start time");
        let l = a.json();
        assert_eq!(l, vec![json!({ "id": "t1", "name": "Bash", "description": "Start the dev server", "detail": "pnpm dev", "startedAt": 10, "background": false })]);
        assert!(a.tool_row(&bash("t1", "ok"), 30));
        assert!(a.json().is_empty());
    }

    #[test]
    fn a_call_waiting_for_approval_is_not_running() {
        let mut a = Activity::default();
        // The question can reach the core before or after the tool row.
        a.wait("t1");
        a.tool_row(&bash("t1", "running"), 10);
        assert!(a.json().is_empty());
        a.go("t1", 500);
        assert_eq!(a.json()[0]["startedAt"], 500);
    }

    #[test]
    fn a_background_task_outlives_the_turn_in_either_message_order() {
        for set_first in [true, false] {
            let mut a = Activity::default();
            a.tool_row(&bash("t1", "running"), 10);
            let msgs = if set_first { [live(&["b1"]), started("b1", "t1")] } else { [started("b1", "t1"), live(&["b1"])] };
            for m in &msgs {
                a.system(m, 15);
            }
            assert_eq!(a.json().len(), 1, "the call and its task are one entry");
            a.tool_row(&bash("t1", "ok"), 20);
            a.turn_done();
            let l = a.json();
            assert_eq!((&l[0]["id"], &l[0]["background"], &l[0]["detail"], &l[0]["startedAt"]), (&json!("b1"), &json!(true), &json!("pnpm dev"), &json!(10)));
            assert!(a.has_task("b1") && !a.has_task("t1"));
            assert!(a.system(&live(&[]), 30));
            assert!(a.json().is_empty());
        }
    }

    #[test]
    fn a_foreground_command_can_move_to_the_background() {
        let mut a = Activity::default();
        a.tool_row(&bash("t1", "running"), 10);
        assert!(!a.system(&started("b1", "t1"), 11));
        assert_eq!(a.json()[0]["background"], false);
        a.system(&live(&["b1"]), 90);
        assert_eq!((&a.json()[0]["background"], &a.json()[0]["startedAt"]), (&json!(true), &json!(10)));
    }

    #[test]
    fn housekeeping_tasks_are_hidden_and_text_is_cut() {
        let mut a = Activity::default();
        let long = "x".repeat(5000);
        a.system(&json!({ "subtype": "background_tasks_changed", "tasks": [
            { "task_id": "w", "task_type": "watch", "description": "watcher", "ambient": true },
            { "task_id": "g", "task_type": "local_agent", "description": long },
        ] }), 1);
        let l = a.json();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0]["name"], "Agent");
        assert!(l[0]["description"].as_str().unwrap().len() < 300);
    }
}
