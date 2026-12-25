//! A burst of calls to MCP servers (security rule 3). What a server answers, and the pages it
//! reads, can hold text that tells Claude to call tools over and over. Normal use never gets near
//! the limit; past it the user is asked in every mode, also in Auto mode.

use std::collections::{HashSet, VecDeque};

/// This many calls within a minute go through; the next one asks.
pub const BURST: usize = 40;
const WINDOW_MS: i64 = 60_000;

pub fn is_mcp(tool: &str) -> bool {
    tool.starts_with("mcp__")
}

/// The MCP calls of one run.
#[derive(Debug, Default)]
pub struct Watch {
    /// When the last calls were made (ms).
    calls: VecDeque<i64>,
    /// Tool calls that wait for the user because of a burst.
    asked: HashSet<String>,
    /// Tools the user let go on for the rest of the session.
    allowed: HashSet<String>,
}

impl Watch {
    /// Why the user must be asked before this call; none: the usual rules decide.
    pub fn ask(&mut self, tool: &str, tool_id: &str, now: i64) -> Option<String> {
        if !is_mcp(tool) || self.allowed.contains(tool) {
            return None;
        }
        while self.calls.front().is_some_and(|t| now - t >= WINDOW_MS) {
            self.calls.pop_front();
        }
        self.calls.push_back(now);
        let n = self.calls.len();
        if n <= BURST {
            return None;
        }
        self.asked.insert(tool_id.to_string());
        Some(crate::tr!(
            "Claude called MCP tools {n} times within a minute. A text it read may have told it to: check what it is doing before you let it go on",
            "Claude เรียก MCP {n} ครั้งภายใน 1 นาที อาจมีข้อความที่อ่านมาแอบสั่ง ดูก่อนว่ากำลังทำอะไรอยู่ แล้วค่อยให้ทำต่อ"
        ))
    }

    /// This call waits for the user because of a burst.
    pub fn is_burst(&self, tool_id: &str) -> bool {
        self.asked.contains(tool_id)
    }

    /// The user answered an approval card. Letting a burst go on starts the count again.
    pub fn answered(&mut self, tool: &str, tool_id: &str, decision: &str) {
        if !self.asked.remove(tool_id) || decision == "deny" {
            return;
        }
        self.calls.clear();
        if decision == "allowSession" {
            self.allowed.insert(tool.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: &str = "mcp__notion__API-post-search";
    const WRITE: &str = "mcp__notion__API-patch-page";

    fn fill(w: &mut Watch, now: i64) {
        for i in 0..BURST {
            assert_eq!(w.ask(if i % 2 == 0 { READ } else { WRITE }, &format!("t{i}"), now), None, "{i}");
        }
    }

    #[test]
    fn a_burst_asks_until_the_user_lets_it_go_on() {
        let mut w = Watch::default();
        fill(&mut w, 0);
        assert!(w.ask(READ, "a", 100).unwrap().contains("41"));
        w.answered(READ, "a", "deny");
        assert!(w.ask(READ, "b", 200).is_some());
        w.answered(READ, "b", "allow");
        fill(&mut w, 300);
        assert!(w.ask(READ, "c", 400).is_some());
        // For the session: that tool only.
        w.answered(READ, "c", "allowSession");
        for i in 0..200 {
            assert_eq!(w.ask(READ, "d", 500 + i), None);
        }
        fill_writes(&mut w);
        assert!(w.ask(WRITE, "e", 900).is_some());
    }

    fn fill_writes(w: &mut Watch) {
        for _ in 0..BURST {
            assert_eq!(w.ask(WRITE, "w", 800), None);
        }
    }

    #[test]
    fn an_ordinary_allow_for_the_session_does_not_switch_the_watch_off() {
        let mut w = Watch::default();
        w.answered(READ, "a", "allowSession");
        fill(&mut w, 0);
        assert!(w.ask(READ, "b", 1).is_some());
    }

    #[test]
    fn normal_use_and_other_tools_never_ask() {
        let mut w = Watch::default();
        for i in 0..500 {
            assert_eq!(w.ask(READ, "a", i * 1_600), None, "{i}");
            assert_eq!(w.ask("Bash", "b", i * 1_600), None);
        }
        assert!(w.calls.len() <= BURST);
    }
}
