//! Shapes shared with the UI (same JSON as packages/shared/src/tasks.ts and task-filter.ts).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotionOption {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NotionUser {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DateRange {
    pub start: String,
    pub end: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PropValue {
    Title { text: String },
    RichText { text: String },
    Status { option: Option<NotionOption> },
    Select { option: Option<NotionOption> },
    MultiSelect { options: Vec<NotionOption> },
    People { people: Vec<NotionUser> },
    Date { date: Option<DateRange> },
    Number { number: Option<f64> },
    Checkbox { checkbox: bool },
    Relation { ids: Vec<String> },
    Url { text: String },
    Email { text: String },
    PhoneNumber { text: String },
    UniqueId { text: String },
    Readonly { text: String },
}

impl PropValue {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Title { .. } => "title",
            Self::RichText { .. } => "rich_text",
            Self::Status { .. } => "status",
            Self::Select { .. } => "select",
            Self::MultiSelect { .. } => "multi_select",
            Self::People { .. } => "people",
            Self::Date { .. } => "date",
            Self::Number { .. } => "number",
            Self::Checkbox { .. } => "checkbox",
            Self::Relation { .. } => "relation",
            Self::Url { .. } => "url",
            Self::Email { .. } => "email",
            Self::PhoneNumber { .. } => "phone_number",
            Self::UniqueId { .. } => "unique_id",
            Self::Readonly { .. } => "readonly",
        }
    }

    /// Types the UI may edit (security: everything else is read-only).
    pub fn editable(&self) -> bool {
        !matches!(self, Self::UniqueId { .. } | Self::Readonly { .. })
    }

    /// The option of a status / select value.
    pub fn option_id(&self) -> Option<&str> {
        match self {
            Self::Status { option } | Self::Select { option } => option.as_ref().map(|o| o.id.as_str()),
            _ => None,
        }
    }

    pub fn option_ids(&self) -> Vec<&str> {
        match self {
            Self::Status { option } | Self::Select { option } => option.iter().map(|o| o.id.as_str()).collect(),
            Self::MultiSelect { options } => options.iter().map(|o| o.id.as_str()).collect(),
            _ => vec![],
        }
    }
}

/// Plain text of a value for search, sort and labels (same as `propText`).
pub fn prop_text(v: Option<&PropValue>) -> String {
    let Some(v) = v else { return String::new() };
    match v {
        PropValue::Status { option } | PropValue::Select { option } => {
            option.as_ref().map(|o| o.name.clone()).unwrap_or_default()
        }
        PropValue::MultiSelect { options } => options.iter().map(|o| o.name.as_str()).collect::<Vec<_>>().join(", "),
        PropValue::People { people } => people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "),
        PropValue::Date { date } => date
            .as_ref()
            .map(|d| match &d.end {
                Some(e) => format!("{} → {e}", d.start),
                None => d.start.clone(),
            })
            .unwrap_or_default(),
        PropValue::Number { number } => number.map(crate::export::js_num).unwrap_or_default(),
        PropValue::Checkbox { checkbox } => if *checkbox { "✓".into() } else { String::new() },
        PropValue::Relation { ids } => ids.join(", "),
        PropValue::Title { text }
        | PropValue::RichText { text }
        | PropValue::Url { text }
        | PropValue::Email { text }
        | PropValue::PhoneNumber { text }
        | PropValue::UniqueId { text }
        | PropValue::Readonly { text } => text.clone(),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StatusGroup {
    pub name: String,
    #[serde(rename = "optionIds")]
    pub option_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PropertyMeta {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<NotionOption>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<StatusGroup>>,
    #[serde(default, rename = "relationTo", skip_serializing_if = "Option::is_none")]
    pub relation_to: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(rename = "lastEdited")]
    pub last_edited: String,
    pub props: indexmap::IndexMap<String, PropValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TasksMapping {
    pub data_source_id: String,
    pub title: String,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub assignee: Option<String>,
    #[serde(default)]
    pub due: Option<String>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub difficulty: Option<String>,
    #[serde(default)]
    pub task_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskMapping {
    pub tasks: TasksMapping,
    #[serde(default)]
    pub projects: Option<String>,
    #[serde(default)]
    pub leave: Option<String>,
    #[serde(default)]
    pub ot: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FilterCond {
    Checked {
        #[serde(rename = "propId")]
        prop_id: String,
        value: bool,
    },
    Option {
        #[serde(rename = "propId")]
        prop_id: String,
        #[serde(rename = "optionIds")]
        option_ids: Vec<String>,
    },
    Person {
        #[serde(rename = "propId")]
        prop_id: String,
        #[serde(rename = "userIds")]
        user_ids: Vec<String>,
    },
    Related {
        #[serde(rename = "propId")]
        prop_id: String,
        #[serde(rename = "targetPropId")]
        target_prop_id: String,
        #[serde(rename = "optionIds")]
        option_ids: Vec<String>,
    },
}

impl FilterCond {
    pub fn prop_id(&self) -> &str {
        match self {
            Self::Checked { prop_id, .. }
            | Self::Option { prop_id, .. }
            | Self::Person { prop_id, .. }
            | Self::Related { prop_id, .. } => prop_id,
        }
    }

    fn sizes_ok(&self) -> bool {
        match self {
            Self::Option { option_ids, .. } | Self::Related { option_ids, .. } => option_ids.len() <= 200,
            Self::Person { user_ids, .. } => user_ids.len() <= 50,
            Self::Checked { .. } => true,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TaskFilter {
    #[serde(default = "yes")]
    pub on: bool,
    pub conds: Vec<FilterCond>,
}

impl TaskFilter {
    pub fn valid(&self) -> bool {
        self.conds.len() <= 20 && self.conds.iter().all(FilterCond::sizes_ok)
    }
}

/// Does one task pass every condition? `related` holds the pages relations point at.
pub fn passes_filter(t: &Task, filter: Option<&TaskFilter>, related: &HashMap<String, Task>) -> bool {
    let Some(f) = filter.filter(|f| f.on) else { return true };
    f.conds.iter().all(|c| {
        let p = t.props.get(c.prop_id());
        match c {
            FilterCond::Checked { value, .. } => {
                matches!(p, Some(PropValue::Checkbox { checkbox }) if checkbox == value)
                    || (!matches!(p, Some(PropValue::Checkbox { .. })) && !value)
            }
            FilterCond::Option { option_ids, .. } => {
                option_ids.is_empty() || p.is_some_and(|p| p.option_ids().iter().any(|id| option_ids.iter().any(|w| w == id)))
            }
            FilterCond::Person { user_ids, .. } => {
                user_ids.is_empty()
                    || matches!(p, Some(PropValue::People { people }) if people.iter().any(|u| user_ids.contains(&u.id)))
            }
            FilterCond::Related { target_prop_id, option_ids, .. } => {
                if option_ids.is_empty() {
                    return true;
                }
                let Some(PropValue::Relation { ids }) = p else { return false };
                ids.iter().any(|id| {
                    related.get(id).is_some_and(|page| {
                        page.props
                            .get(target_prop_id)
                            .is_some_and(|v| v.option_ids().iter().any(|o| option_ids.iter().any(|w| w == o)))
                    })
                })
            }
        }
    })
}

/// `feature/<ID>-<slug>` from a task's id and title (ASCII slug, git-safe).
pub fn task_branch_name(task_id: Option<&str>, title: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let lower: String = title.nfkd().collect::<String>().to_lowercase();
    let mut slug = String::new();
    let mut dash = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
            dash = false;
        } else if !dash {
            slug.push('-');
            dash = true;
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = slug.trim_end_matches('-');
    let id: String = task_id.unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let name = [id.as_str(), slug].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("-");
    format!("feature/{}", if name.is_empty() { "task" } else { &name })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_names() {
        assert_eq!(task_branch_name(Some("DEV-142"), "Login page: OAuth!"), "feature/DEV-142-login-page-oauth");
        assert_eq!(task_branch_name(None, "ทำหน้า login"), "feature/login");
        assert_eq!(task_branch_name(None, "ภาษาไทยล้วน"), "feature/task");
        assert_eq!(task_branch_name(Some("A B/1"), "Café"), "feature/AB1-cafe");
    }

    #[test]
    fn prop_value_json_round_trip() {
        let v: PropValue = serde_json::from_str(r#"{"type":"status","option":{"id":"a","name":"Done","color":"green"}}"#).unwrap();
        assert_eq!(prop_text(Some(&v)), "Done");
        assert_eq!(serde_json::to_string(&PropValue::PhoneNumber { text: "1".into() }).unwrap(), r#"{"type":"phone_number","text":"1"}"#);
        assert!(serde_json::from_str::<PropValue>(r#"{"type":"formula","text":"x"}"#).is_err());
    }
}
