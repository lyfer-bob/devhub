//! Notion API JSON ⇄ PropValue. Unknown or computed types become read-only text.

use serde_json::{json, Value};

use super::types::*;

fn s(v: &Value) -> String {
    v.as_str().unwrap_or("").to_string()
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn plain(rich: &Value) -> String {
    arr(rich).iter().map(|r| s(&r["plain_text"])).collect()
}

/// Like JS `String(v)` for JSON scalars.
fn js_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(x) => x.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.as_f64().map(crate::export::js_num).unwrap_or_default(),
        _ => String::new(),
    }
}

fn option(o: &Value) -> Option<NotionOption> {
    let name = o.get("name").and_then(Value::as_str).filter(|n| !n.is_empty())?;
    let color = s(&o["color"]);
    Some(NotionOption { id: s(&o["id"]), name: name.into(), color: if color.is_empty() { "default".into() } else { color } })
}

fn readonly_text(p: &Value) -> String {
    let t = s(&p["type"]);
    let v = &p[t.as_str()];
    match t.as_str() {
        "formula" => {
            let ft = s(&v["type"]);
            let fv = &v[ft.as_str()];
            if ft == "date" {
                s(&fv["start"])
            } else {
                js_string(fv)
            }
        }
        "rollup" => match s(&v["type"]).as_str() {
            "number" => js_string(&v["number"]),
            "date" => s(&v["date"]["start"]),
            "array" => crate::tr!("{} items", "{} รายการ", arr(&v["array"]).len()),
            _ => String::new(),
        },
        "created_time" | "last_edited_time" => s(v),
        "created_by" | "last_edited_by" => s(&v["name"]),
        "files" => arr(&p["files"]).iter().map(|f| s(&f["name"])).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

pub fn decode_prop(x: &Value) -> PropValue {
    let t = s(&x["type"]);
    match t.as_str() {
        "title" => PropValue::Title { text: plain(&x["title"]) },
        "rich_text" => PropValue::RichText { text: plain(&x["rich_text"]) },
        "status" => PropValue::Status { option: option(&x["status"]) },
        "select" => PropValue::Select { option: option(&x["select"]) },
        "multi_select" => PropValue::MultiSelect { options: arr(&x["multi_select"]).iter().filter_map(option).collect() },
        "people" => PropValue::People {
            people: arr(&x["people"])
                .iter()
                .map(|u| {
                    let n = s(&u["name"]);
                    NotionUser { id: s(&u["id"]), name: if n.is_empty() { crate::i18n::t("Unknown", "ไม่ทราบชื่อ").into() } else { n } }
                })
                .collect(),
        },
        "date" => {
            let d = &x["date"];
            let start = s(&d["start"]);
            PropValue::Date {
                date: (!start.is_empty()).then(|| {
                    let end = s(&d["end"]);
                    DateRange { start, end: (!end.is_empty()).then_some(end) }
                }),
            }
        }
        "number" => PropValue::Number { number: x["number"].as_f64() },
        "checkbox" => PropValue::Checkbox { checkbox: x["checkbox"] == Value::Bool(true) },
        "relation" => PropValue::Relation { ids: arr(&x["relation"]).iter().map(|r| s(&r["id"])).collect() },
        "url" => PropValue::Url { text: s(&x["url"]) },
        "email" => PropValue::Email { text: s(&x["email"]) },
        "phone_number" => PropValue::PhoneNumber { text: s(&x["phone_number"]) },
        "unique_id" => {
            let u = &x["unique_id"];
            let text = match &u["number"] {
                Value::Null => String::new(),
                n => {
                    let prefix = s(&u["prefix"]);
                    format!("{}{}", if prefix.is_empty() { String::new() } else { format!("{prefix}-") }, js_string(n))
                }
            };
            PropValue::UniqueId { text }
        }
        _ => PropValue::Readonly { text: readonly_text(x) },
    }
}

fn rich_text(text: &str) -> Value {
    if text.is_empty() {
        json!([])
    } else {
        json!([{ "type": "text", "text": { "content": text.chars().take(2000).collect::<String>() } }])
    }
}

fn or_null(t: &str) -> Value {
    if t.is_empty() {
        Value::Null
    } else {
        json!(t)
    }
}

/// PropValue → body for `PATCH /pages/{id}` `properties[id]`. `None` for read-only types.
pub fn encode_prop(v: &PropValue) -> Option<Value> {
    Some(match v {
        PropValue::Title { text } => json!({ "title": rich_text(text) }),
        PropValue::RichText { text } => json!({ "rich_text": rich_text(text) }),
        PropValue::Status { option } => json!({ "status": option.as_ref().map(|o| json!({ "id": o.id })) }),
        PropValue::Select { option } => json!({ "select": option.as_ref().map(|o| json!({ "id": o.id })) }),
        PropValue::MultiSelect { options } => json!({ "multi_select": options.iter().map(|o| json!({ "id": o.id })).collect::<Vec<_>>() }),
        PropValue::People { people } => json!({ "people": people.iter().map(|p| json!({ "id": p.id })).collect::<Vec<_>>() }),
        PropValue::Date { date } => json!({ "date": date.as_ref().map(|d| json!({ "start": d.start, "end": d.end })) }),
        PropValue::Number { number } => json!({ "number": number }),
        PropValue::Checkbox { checkbox } => json!({ "checkbox": checkbox }),
        PropValue::Relation { ids } => json!({ "relation": ids.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() }),
        PropValue::Url { text } => json!({ "url": or_null(text) }),
        PropValue::Email { text } => json!({ "email": or_null(text) }),
        PropValue::PhoneNumber { text } => json!({ "phone_number": or_null(text) }),
        PropValue::UniqueId { .. } | PropValue::Readonly { .. } => return None,
    })
}

/// A page object → Task (keyed by property id).
pub fn decode_page(p: &Value) -> Task {
    let mut props = indexmap::IndexMap::new();
    let mut title = String::new();
    if let Some(o) = p["properties"].as_object() {
        for r in o.values() {
            let v = decode_prop(r);
            if let PropValue::Title { text } = &v {
                title = text.clone();
            }
            props.insert(s(&r["id"]), v);
        }
    }
    Task { id: s(&p["id"]), url: s(&p["url"]), title, last_edited: s(&p["last_edited_time"]), props }
}

/// A data source object → property list.
pub fn decode_schema(ds: &Value) -> Vec<PropertyMeta> {
    let mut out = Vec::new();
    let Some(o) = ds["properties"].as_object() else { return out };
    for (name, r) in o {
        let kind = s(&r["type"]);
        let conf = &r[kind.as_str()];
        let n = s(&r["name"]);
        let mut meta = PropertyMeta {
            id: s(&r["id"]),
            name: if n.is_empty() { name.clone() } else { n },
            kind: kind.clone(),
            options: None,
            groups: None,
            relation_to: None,
        };
        if matches!(kind.as_str(), "status" | "select" | "multi_select") {
            meta.options = Some(arr(&conf["options"]).iter().filter_map(option).collect());
        }
        if kind == "status" {
            meta.groups = Some(
                arr(&conf["groups"])
                    .iter()
                    .map(|g| StatusGroup { name: s(&g["name"]), option_ids: arr(&g["option_ids"]).iter().map(js_string).collect() })
                    .collect(),
            );
        }
        if kind == "relation" {
            let to = s(&conf["data_source_id"]);
            if !to.is_empty() {
                meta.relation_to = Some(to);
            }
        }
        out.push(meta);
    }
    out
}

pub fn title_of(item: &Value) -> String {
    let t = plain(&item["title"]);
    if !t.is_empty() {
        return t;
    }
    let n = s(&item["name"]);
    if !n.is_empty() {
        n
    } else {
        crate::i18n::t("Untitled", "ไม่มีชื่อ").into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_encodes() {
        let page = json!({
            "id": "p1", "url": "u", "last_edited_time": "2026-12-01T00:00:00.000Z",
            "properties": {
                "Name": { "id": "title", "type": "title", "title": [{ "plain_text": "Fix " }, { "plain_text": "bug" }] },
                "ID": { "id": "uid", "type": "unique_id", "unique_id": { "prefix": "DEV", "number": 142 } },
                "F": { "id": "f", "type": "formula", "formula": { "type": "number", "number": 2.5 } },
                "R": { "id": "r", "type": "rollup", "rollup": { "type": "array", "array": [1, 2] } },
                "S": { "id": "s", "type": "status", "status": { "id": "o", "name": "Done", "color": "" } },
                "D": { "id": "d", "type": "date", "date": null },
            }
        });
        let t = decode_page(&page);
        assert_eq!(t.title, "Fix bug");
        assert_eq!(t.props["uid"], PropValue::UniqueId { text: "DEV-142".into() });
        assert_eq!(t.props["f"], PropValue::Readonly { text: "2.5".into() });
        assert_eq!(t.props["r"], PropValue::Readonly { text: "2 items".into() });
        assert_eq!(prop_text(t.props.get("s")), "Done");
        assert_eq!(t.props["s"].option_id(), Some("o"));
        assert_eq!(t.props["d"], PropValue::Date { date: None });
        let keys: Vec<&String> = t.props.keys().collect();
        assert_eq!(keys, ["title", "uid", "f", "r", "s", "d"]);
        assert_eq!(encode_prop(&PropValue::Url { text: String::new() }), Some(json!({ "url": null })));
        assert_eq!(encode_prop(&PropValue::Readonly { text: "x".into() }), None);
    }

    #[test]
    fn decodes_schema_in_order() {
        let ds = json!({ "properties": {
            "Status": { "id": "st", "name": "Status", "type": "status", "status": {
                "options": [{ "id": "a", "name": "Todo", "color": "gray" }],
                "groups": [{ "name": "To-do", "option_ids": ["a"] }] } },
            "Sprint": { "id": "sp", "name": "Sprint", "type": "relation", "relation": { "data_source_id": "ds2" } },
            "Name": { "id": "title", "type": "title", "title": {} },
        }});
        let s = decode_schema(&ds);
        assert_eq!(s.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Status", "Sprint", "Name"]);
        assert_eq!(s[0].groups.as_ref().unwrap()[0].option_ids, ["a"]);
        assert_eq!(s[1].relation_to.as_deref(), Some("ds2"));
        assert_eq!(serde_json::to_value(&s[2]).unwrap(), json!({ "id": "title", "name": "Name", "type": "title" }));
    }
}
