//! Claude's questions on the phone, answered like on DevHub's own card: tap an option of each
//! question, then Send. One question at a time in one message; a single question with one choice
//! is answered by the tap itself. The user can also type an answer of their own.

use std::sync::Arc;

use serde_json::{json, Map, Value};

use super::api::Keyboard;
use super::bot::{js_string, Callback};
use super::text::{redact_secrets, TG_MAX_TEXT};
use super::Outcome;
use crate::api::model::{js_len, js_take};
use crate::claude::question::MAX_ANSWER;
use crate::{i18n, Core};

const KEYS: [&str; 6] = ["A", "B", "C", "D", "E", "F"];

/// One open question card.
#[derive(Clone, Debug)]
pub struct Card {
    questions: Vec<Value>,
    /// Picked options of each question.
    picks: Vec<Vec<usize>>,
    /// The user's own answer, instead of the options.
    own: Vec<Option<String>>,
    /// The question on the screen; past the last one: the answers, ready to send.
    at: usize,
    /// On the summary: choosing which answer to change.
    changing: bool,
}

/// What a button of the card does.
#[derive(Clone, Debug)]
pub enum Step {
    Pick(usize, usize),
    Show(usize),
    Own(usize),
    Change,
    Send,
    Skip,
}

impl Card {
    pub fn new(approval: &Value) -> Self {
        let questions = approval["questions"].as_array().cloned().unwrap_or_default();
        let n = questions.len();
        Self { questions, picks: vec![vec![]; n], own: vec![None; n], at: 0, changing: false }
    }

    fn many(&self, q: usize) -> bool {
        self.questions[q]["multiSelect"] == true
    }

    /// The tap is the answer: one question, one choice.
    fn one_tap(&self) -> bool {
        self.questions.len() == 1 && !self.many(0)
    }

    fn options(&self, q: usize) -> &[Value] {
        self.questions[q]["options"].as_array().map(Vec::as_slice).unwrap_or_default()
    }

    /// The answer as sent (`value`) or shown (`label`); empty = not answered.
    fn answer(&self, q: usize, field: &str) -> String {
        if let Some(own) = &self.own[q] {
            return own.clone();
        }
        self.picks[q].iter().filter_map(|o| self.options(q).get(*o)).map(|o| js_string(o.get(field))).collect::<Vec<_>>().join(", ")
    }

    fn answered(&self, q: usize) -> bool {
        self.own[q].is_some() || !self.picks[q].is_empty()
    }

    fn ready(&self) -> bool {
        (0..self.questions.len()).all(|q| self.answered(q))
    }

    /// To the next question without an answer, else to the summary.
    fn forward(&mut self) {
        let n = self.questions.len();
        self.at = (self.at + 1..n).chain(0..self.at.min(n)).find(|q| !self.answered(*q)).unwrap_or(n);
    }

    fn name(&self, q: usize) -> String {
        let h = js_string(self.questions[q].get("header"));
        if h.is_empty() { js_take(&js_string(self.questions[q].get("question")), 40) } else { h }
    }

    /// Takes a tap. `true`: everything is answered and goes to Claude now.
    fn step(&mut self, s: &Step) -> bool {
        self.changing = matches!(s, Step::Change) && self.ready();
        match *s {
            Step::Pick(q, o) if q < self.questions.len() && o < self.options(q).len() => {
                self.own[q] = None;
                self.at = q;
                if self.many(q) {
                    match self.picks[q].iter().position(|x| *x == o) {
                        Some(i) => {
                            self.picks[q].remove(i);
                        }
                        None => self.picks[q].push(o),
                    }
                    self.picks[q].sort_unstable();
                    return false;
                }
                self.picks[q] = vec![o];
                self.forward();
                self.one_tap()
            }
            Step::Show(q) => {
                self.at = q.min(self.questions.len());
                false
            }
            Step::Send => self.ready(),
            _ => false,
        }
    }

    /// The user's own words for question `q`.
    fn write(&mut self, q: usize, text: &str) -> bool {
        self.own[q] = Some(text.to_string());
        self.picks[q].clear();
        self.at = q;
        self.forward();
        self.questions.len() == 1
    }

    fn summary(&self) -> String {
        (0..self.questions.len()).map(|q| format!("{}. {}\n     ✅ {}", q + 1, self.name(q), js_take(&self.answer(q, "label"), 400))).collect::<Vec<_>>().join("\n")
    }

    /// The message and what each button does.
    fn screen(&self, label: &str) -> (String, Vec<Vec<(String, Step)>>) {
        let n = self.questions.len();
        let head = crate::tr!("❓ Claude asks · {label}", "❓ Claude ถาม · {label}");
        let skip = (i18n::t("Skip", "ข้าม").to_string(), Step::Skip);
        let send = (i18n::t("📤 Send answer", "📤 ส่งคำตอบ").to_string(), Step::Send);
        if self.at >= n {
            let (ask, kb) = if self.changing {
                let mut kb: Vec<_> = (0..n).map(|q| vec![(js_take(&format!("{} · {}", q + 1, self.name(q)), 60), Step::Show(q))]).collect();
                kb.push(vec![(i18n::t("‹ Back", "‹ กลับ").to_string(), Step::Show(n))]);
                (i18n::t("Which answer do you want to change?", "อยากแก้คำตอบข้อไหน?"), kb)
            } else {
                let change = (i18n::t("✏️ Change an answer", "✏️ แก้คำตอบ").to_string(), Step::Change);
                (i18n::t("Send these answers?", "ส่งคำตอบนี้เลยไหม?"), vec![vec![send], vec![change], vec![skip]])
            };
            return (format!("{head}\n\n{}\n\n{ask}", self.summary()), kb);
        }
        let q = self.at;
        let mut text = if n > 1 { crate::tr!("{head}\nQuestion {} of {n}", "{head}\nข้อ {} จาก {n}", q + 1) } else { head };
        text += &format!("\n\n{}\n", js_take(&js_string(self.questions[q].get("question")), 1000));
        let mut kb = vec![];
        for (i, o) in self.options(q).iter().enumerate() {
            let on = self.picks[q].contains(&i);
            let key = KEYS.get(i).unwrap_or(&"•");
            let name = js_string(o.get("label"));
            let rec = o["recommended"] == true;
            text += &format!("\n{}{key}. {}{}", if on { "✅ " } else { "" }, js_take(&name, 200), if rec { i18n::t(" ⭐ Recommended", " ⭐ แนะนำ") } else { "" });
            let more = js_string(o.get("description"));
            if !more.is_empty() {
                text += &format!("\n     {}", js_take(&more, 250));
            }
            let icon = if on { "✅ " } else if rec { "⭐ " } else { "" };
            kb.push(vec![(js_take(&format!("{icon}{key} · {name}"), 60), Step::Pick(q, i))]);
        }
        if let Some(own) = &self.own[q] {
            text += &format!("\n\n✏️ {}", js_take(own, 400));
        }
        if self.many(q) {
            text += i18n::t("\n\nYou can pick several.", "\n\nเลือกได้หลายข้อ");
        }
        kb.push(vec![(i18n::t("✏️ Type my own answer", "✏️ พิมพ์คำตอบเอง").into(), Step::Own(q))]);
        let mut nav = vec![];
        if n > 1 && q > 0 {
            nav.push((i18n::t("‹ Back", "‹ กลับ").to_string(), Step::Show(q - 1)));
        }
        nav.push(skip);
        if n == 1 && self.many(q) && self.answered(q) {
            nav.push(send);
        } else if n > 1 && self.answered(q) {
            let mut next = self.clone();
            next.forward();
            nav.push((i18n::t("Next ›", "ต่อไป ›").to_string(), Step::Show(next.at)));
        }
        kb.push(nav);
        (text, kb)
    }
}

fn drawn(core: &Core, run_id: &str, aid: &str, card: &Card, label: &str) -> (String, Keyboard) {
    let (text, rows) = card.screen(label);
    let mut b = core.telegram.bot.lock().unwrap();
    let kb = rows
        .into_iter()
        .map(|r| r.into_iter().map(|(t, step)| (t, b.callback(Callback::Ask { run_id: run_id.into(), approval_id: aid.into(), step }))).collect())
        .collect();
    (js_take(&redact_secrets(&text), TG_MAX_TEXT), kb)
}

/// Puts a new question on the phone.
pub async fn send(core: &Arc<Core>, chat: i64, run_id: &str, approval: &Value, label: &str) -> Result<i64, String> {
    let aid = approval["id"].as_str().unwrap_or("");
    let card = Card::new(approval);
    if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(run_id) {
        t.cards.insert(aid.to_string(), card.clone());
    }
    let (text, kb) = drawn(core, run_id, aid, &card, label);
    core.telegram.send(chat, &text, Some(&kb)).await
}

fn gone() -> (String, Outcome) {
    (i18n::t("Already answered", "ตอบไปแล้ว").into(), Outcome::error(i18n::t("question already answered", "คำถามตอบไปแล้ว")))
}

/// A tap on the card: the toast and the log entry.
pub async fn tap(core: &Arc<Core>, chat: i64, mid: i64, run_id: &str, aid: &str, step: Step) -> (String, Outcome) {
    let changed = {
        let mut b = core.telegram.bot.lock().unwrap();
        b.typing.remove(&chat);
        b.runs.get_mut(run_id).and_then(|t| {
            let label = t.label.clone();
            let c = t.cards.get_mut(aid)?;
            let send = c.step(&step);
            Some((c.clone(), label, send))
        })
    };
    let Some((card, label, send)) = changed else {
        return gone();
    };
    match step {
        Step::Skip => {
            close(core, run_id, aid);
            if core.claude.decide(core, run_id, aid, "deny").await.is_err() {
                return gone();
            }
            let _ = core.telegram.edit(chat, mid, &crate::tr!("⏭ Skipped · {label}", "⏭ ข้ามคำถาม · {label}"), None).await;
            return (i18n::t("Skipped", "ข้ามแล้ว").into(), Outcome::ok(i18n::t("skipped a question", "ข้ามคำถาม")));
        }
        Step::Own(q) if q < card.questions.len() => {
            core.telegram.bot.lock().unwrap().typing.insert(chat, (run_id.into(), aid.into(), q));
            let ask = crate::tr!("✏️ Type your answer to: {}", "✏️ พิมพ์คำตอบของคำถาม: {}", js_take(&js_string(card.questions[q].get("question")), 600));
            let _ = core.telegram.send(chat, &ask, None).await;
            return (i18n::t("Type your answer", "พิมพ์คำตอบได้เลย").into(), Outcome::ok(i18n::t("types an answer", "พิมพ์คำตอบเอง")));
        }
        _ => {}
    }
    if send {
        return finish(core, chat, mid, run_id, aid, &card, &label).await;
    }
    let (text, kb) = drawn(core, run_id, aid, &card, &label);
    let _ = core.telegram.edit(chat, mid, &text, Some(&kb)).await;
    (String::new(), Outcome::ok(i18n::t("answers a question", "กำลังตอบคำถาม")))
}

fn close(core: &Core, run_id: &str, aid: &str) {
    if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(run_id) {
        t.cards.shift_remove(aid);
        t.answered.insert(aid.to_string());
    }
}

async fn finish(core: &Arc<Core>, chat: i64, mid: i64, run_id: &str, aid: &str, card: &Card, label: &str) -> (String, Outcome) {
    let answers: Map<String, Value> = (0..card.questions.len()).map(|q| (js_string(card.questions[q].get("question")), json!(card.answer(q, "value")))).collect();
    close(core, run_id, aid);
    if core.claude.answer(core, run_id, aid, &answers).await.is_err() {
        let _ = core.telegram.edit(chat, mid, i18n::t("This question has already been answered", "คำถามนี้ตอบไปแล้ว"), None).await;
        return gone();
    }
    let text = crate::tr!("✅ Answered · {label}\n\n{}", "✅ ตอบแล้ว · {label}\n\n{}", card.summary());
    let _ = core.telegram.edit(chat, mid, &js_take(&redact_secrets(&text), TG_MAX_TEXT), None).await;
    let said = (0..card.questions.len()).map(|q| card.answer(q, "label")).collect::<Vec<_>>().join(" · ");
    (i18n::t("Answered", "ตอบแล้ว").into(), Outcome::ok(crate::tr!("answered: {said}", "ตอบคำถาม: {said}")))
}

/// A typed message while a question is open is the answer to it. `run`: the chosen session's
/// run; a question whose "Type my own answer" was tapped comes first. `None`: no question.
pub async fn typed(core: &Arc<Core>, chat: i64, run: Option<&str>, text: &str) -> Option<Result<Outcome, String>> {
    let (run_id, aid, q, mid) = {
        let mut b = core.telegram.bot.lock().unwrap();
        let asked = b.typing.remove(&chat).filter(|(r, a, _)| b.runs.get(r).is_some_and(|t| t.cards.contains_key(a)));
        let found = asked.or_else(|| {
            let (a, c) = b.runs.get(run?)?.cards.iter().next()?;
            Some((run?.to_string(), a.clone(), c.at))
        });
        let (r, a, q) = found?;
        let mid = b.runs.get(&r)?.approvals.get(&a).copied().unwrap_or(-1);
        (r, a, q, mid)
    };
    if js_len(text) > MAX_ANSWER {
        core.telegram.bot.lock().unwrap().typing.insert(chat, (run_id, aid, q));
        return Some(Err(crate::tr!("Answers can be at most {MAX_ANSWER} characters", "คำตอบยาวเกิน {MAX_ANSWER} ตัวอักษร")));
    }
    let changed = {
        let mut b = core.telegram.bot.lock().unwrap();
        b.runs.get_mut(&run_id).and_then(|t| {
            let label = t.label.clone();
            let c = t.cards.get_mut(&aid)?;
            // On the summary there is no question to answer: only the buttons.
            let send = (q < c.questions.len()).then(|| c.write(q, text));
            Some((c.clone(), label, send))
        })
    };
    let (card, label, send) = changed?;
    let Some(send) = send else {
        return Some(Err(i18n::t("Claude waits for your answers: tap Send answer or Skip first", "Claude รอคำตอบอยู่: กดส่งคำตอบหรือข้ามก่อน").into()));
    };
    if send {
        return Some(Ok(finish(core, chat, mid, &run_id, &aid, &card, &label).await.1));
    }
    // Below the user's message, where they look now; the old one keeps no buttons.
    let (body, kb) = drawn(core, &run_id, &aid, &card, &label);
    match core.telegram.send(chat, &body, Some(&kb)).await {
        Ok(new) => {
            if let Some(t) = core.telegram.bot.lock().unwrap().runs.get_mut(&run_id) {
                t.approvals.insert(aid, new);
            }
            let _ = core.telegram.edit(chat, mid, i18n::t("❓ Continued below", "❓ ตอบต่อด้านล่าง"), None).await;
            Some(Ok(Outcome::ok(i18n::t("answers a question", "กำลังตอบคำถาม"))))
        }
        Err(e) => Some(Err(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(n: usize, multi: &[usize]) -> Card {
        let q = |i: usize| json!({ "question": format!("Q{i}?"), "header": format!("H{i}"), "multiSelect": multi.contains(&i), "options": [
            { "label": "One", "value": "One (Recommended)", "description": "first", "recommended": true },
            { "label": "Two", "value": "Two", "description": "", "recommended": false },
        ]});
        Card::new(&json!({ "questions": (0..n).map(q).collect::<Vec<_>>() }))
    }

    #[test]
    fn one_question_is_answered_by_the_tap() {
        let mut c = card(1, &[]);
        assert!(c.step(&Step::Pick(0, 0)));
        // Claude gets its exact text back, the user reads it without the tag.
        assert_eq!((c.answer(0, "value").as_str(), c.answer(0, "label").as_str()), ("One (Recommended)", "One"));
    }

    #[test]
    fn several_questions_go_one_by_one_and_only_send_sends() {
        let mut c = card(3, &[1]);
        assert!(!c.step(&Step::Send), "nothing answered yet");
        assert!(!c.step(&Step::Pick(0, 1)));
        assert_eq!(c.at, 1);
        // Several choices: stays, and a second tap takes one back.
        for (o, picks) in [(1, vec![1]), (0, vec![0, 1]), (1, vec![0])] {
            assert!(!c.step(&Step::Pick(1, o)));
            assert_eq!((c.at, &c.picks[1]), (1, &picks));
        }
        assert!(!c.step(&Step::Send), "the third is open");
        c.step(&Step::Show(2));
        assert!(!c.write(2, "my own"));
        assert_eq!(c.at, 3, "all answered: the summary");
        // Changing one comes back to the summary, and an option replaces the own answer.
        c.step(&Step::Show(2));
        c.step(&Step::Pick(2, 1));
        assert_eq!((c.at, c.answer(2, "value").as_str()), (3, "Two"));
        assert!(c.step(&Step::Send));
    }

    #[test]
    fn the_summary_has_one_button_to_change_an_answer() {
        let buttons = |c: &Card| c.screen("p").1.into_iter().flatten().map(|(t, _)| t).collect::<Vec<_>>();
        let mut c = card(2, &[]);
        c.step(&Step::Change);
        assert!(!c.changing, "nothing to change before the summary");
        c.step(&Step::Pick(0, 0));
        c.step(&Step::Pick(1, 0));
        assert_eq!(buttons(&c), ["📤 Send answer", "✏️ Change an answer", "Skip"]);
        assert!(!c.step(&Step::Change));
        assert_eq!(buttons(&c), ["1 · H0", "2 · H1", "‹ Back"]);
        c.step(&Step::Show(2));
        assert_eq!(buttons(&c).len(), 3, "back on the summary");
        c.step(&Step::Change);
        c.step(&Step::Show(0));
        c.step(&Step::Pick(0, 1));
        assert_eq!((buttons(&c)[0].as_str(), c.answer(0, "label").as_str()), ("📤 Send answer", "Two"));
    }

    #[test]
    fn odd_steps_change_nothing() {
        let mut c = card(2, &[]);
        assert!(!c.step(&Step::Pick(9, 0)));
        assert!(!c.step(&Step::Pick(0, 9)));
        c.step(&Step::Show(99));
        assert_eq!(c.at, 2);
        assert!(!c.ready());
    }

    #[test]
    fn the_longest_question_fits_in_one_message() {
        let long = "x".repeat(2_000);
        let o = json!({ "label": long, "value": long, "description": long, "recommended": true });
        let c = Card::new(&json!({ "questions": [{ "question": long, "header": "H", "multiSelect": true, "options": vec![o; 6] }] }));
        let (text, kb) = c.screen("project");
        assert!(js_len(&text) <= TG_MAX_TEXT, "{}", js_len(&text));
        assert!(kb.iter().flatten().all(|(t, _)| js_len(t) <= 64));
    }
}
