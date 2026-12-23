//! Claude's `AskUserQuestion` tool: multiple-choice questions the user answers by picking an
//! option (or typing their own), the same as in Claude Code. The SDK sends it through
//! `canUseTool`; answering means allowing the call with `answers` added to its input.

use serde_json::{json, Map, Value};

pub const TOOL: &str = "AskUserQuestion";
const MAX_QUESTIONS: usize = 4;
const MAX_OPTIONS: usize = 6;
const MAX_TEXT: usize = 2_000;
const MAX_PREVIEW: usize = 4_000;
/// Longest answer the user can type.
pub const MAX_ANSWER: usize = 2_000;

fn clip(v: &Value, n: usize) -> String {
    v.as_str().unwrap_or_default().trim().chars().take(n).collect()
}

/// Claude marks its pick with "(Recommended)" at the end of the label, as Claude Code shows it
/// (or "(แนะนำ)" when it writes in Thai).
fn recommended(label: &str) -> Option<&str> {
    let l = label.trim_end();
    for tag in ["(Recommended)", "(recommended)", "(แนะนำ)"] {
        if let Some(rest) = l.strip_suffix(tag) {
            return Some(rest.trim_end());
        }
    }
    None
}

/// The questions as the UI shows them, or `None` when the input isn't a usable question.
/// `value` is the exact text sent back as the answer; `label` is it without the tag.
pub fn parse(input: &Map<String, Value>) -> Option<Vec<Value>> {
    let qs = input.get("questions")?.as_array()?;
    let out: Vec<Value> = qs
        .iter()
        .take(MAX_QUESTIONS)
        .filter_map(|q| {
            let question = clip(&q["question"], MAX_TEXT);
            let options: Vec<Value> = q["options"]
                .as_array()?
                .iter()
                .take(MAX_OPTIONS)
                .filter_map(|o| {
                    let value = clip(&o["label"], MAX_TEXT);
                    if value.is_empty() {
                        return None;
                    }
                    let (label, rec) = match recommended(&value) {
                        Some(l) if !l.is_empty() => (l.to_string(), true),
                        _ => (value.clone(), false),
                    };
                    let mut opt = json!({
                        "label": label,
                        "value": value,
                        "description": clip(&o["description"], MAX_TEXT),
                        "recommended": rec,
                    });
                    let preview = clip(&o["preview"], MAX_PREVIEW);
                    if !preview.is_empty() {
                        opt["preview"] = json!(preview);
                    }
                    Some(opt)
                })
                .collect();
            if question.is_empty() || options.is_empty() {
                return None;
            }
            Some(json!({
                "question": question,
                "header": clip(&q["header"], 40),
                "multiSelect": q["multiSelect"].as_bool().unwrap_or(false),
                "options": options,
            }))
        })
        .collect();
    (!out.is_empty()).then_some(out)
}

/// The tool input with the user's answers, or why the answers can't be used. Every question
/// needs an answer: one of its options, several joined by ", " (multi-select), or the user's
/// own text.
pub fn answered_input(input: &Value, questions: &[Value], answers: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    for q in questions {
        let key = q["question"].as_str().unwrap_or_default();
        let a = answers.get(key).and_then(Value::as_str).map(str::trim).unwrap_or_default();
        if a.is_empty() {
            return Err(crate::tr!("Not answered: {key}", "ยังไม่ได้ตอบ: {key}"));
        }
        if a.chars().count() > MAX_ANSWER {
            return Err(crate::tr!("Answers can be at most {MAX_ANSWER} characters", "คำตอบยาวเกิน {MAX_ANSWER} ตัวอักษร"));
        }
        out.insert(key.to_string(), json!(a));
    }
    if answers.keys().any(|k| !out.contains_key(k)) {
        return Err(crate::i18n::t("There is an answer to a question that was not asked", "มีคำตอบของคำถามที่ไม่ได้ถาม").into());
    }
    let mut input = input.as_object().cloned().unwrap_or_default();
    input.insert("answers".into(), Value::Object(out));
    Ok(Value::Object(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({ "questions": [
            { "question": "Base branch?", "header": "Base", "multiSelect": false, "options": [
                { "label": "release-2.4 (Recommended)", "description": "same release as DEV-151" },
                { "label": "next-major", "description": "the next major version" },
            ]},
            { "question": "Which checks?", "header": "Checks", "multiSelect": true, "options": [
                { "label": "Unit", "description": "" }, { "label": "E2E", "description": "", "preview": "x" },
            ]},
        ]})
    }

    #[test]
    fn options_keep_the_exact_label_and_show_the_recommended_one() {
        let qs = parse(input().as_object().unwrap()).unwrap();
        assert_eq!(qs.len(), 2);
        let o = &qs[0]["options"][0];
        assert_eq!((o["label"].as_str(), o["value"].as_str(), o["recommended"].as_bool()), (Some("release-2.4"), Some("release-2.4 (Recommended)"), Some(true)));
        assert_eq!(qs[0]["options"][1]["recommended"], false);
        assert_eq!(qs[1]["multiSelect"], true);
        assert_eq!(qs[1]["options"][1]["preview"], "x");
        // Not a question: nothing to show.
        assert!(parse(json!({ "questions": [] }).as_object().unwrap()).is_none());
        assert!(parse(json!({ "command": "ls" }).as_object().unwrap()).is_none());
    }

    #[test]
    fn oversized_input_is_cut_down() {
        let many: Vec<Value> = (0..10).map(|i| json!({ "label": format!("o{i}"), "description": "d".repeat(9_000) })).collect();
        let qs: Vec<Value> = (0..9).map(|i| json!({ "question": format!("q{i}"), "header": "h".repeat(99), "options": many })).collect();
        let p = parse(json!({ "questions": qs }).as_object().unwrap()).unwrap();
        assert_eq!(p.len(), MAX_QUESTIONS);
        assert_eq!(p[0]["options"].as_array().unwrap().len(), MAX_OPTIONS);
        assert_eq!(p[0]["options"][0]["description"].as_str().unwrap().chars().count(), MAX_TEXT);
        assert_eq!(p[0]["header"].as_str().unwrap().len(), 40);
    }

    #[test]
    fn every_question_needs_an_answer() {
        let i = input();
        let qs = parse(i.as_object().unwrap()).unwrap();
        let a = |v: Value| answered_input(&i, &qs, v.as_object().unwrap());
        let ok = a(json!({ "Base branch?": "release-2.4 (Recommended)", "Which checks?": "Unit, E2E" })).unwrap();
        assert_eq!(ok["answers"]["Which checks?"], "Unit, E2E");
        assert_eq!(ok["questions"], i["questions"], "the original questions go back unchanged");
        assert!(a(json!({ "Base branch?": "x" })).unwrap_err().contains("Which checks?"));
        assert!(a(json!({ "Base branch?": " ", "Which checks?": "Unit" })).is_err());
        assert!(a(json!({ "Base branch?": "x", "Which checks?": "y", "Other?": "z" })).is_err());
        assert!(a(json!({ "Base branch?": "x".repeat(MAX_ANSWER + 1), "Which checks?": "y" })).is_err());
        // Their own words are fine.
        assert!(a(json!({ "Base branch?": "ตัดจาก main", "Which checks?": "ไม่ต้อง" })).is_ok());
    }
}
