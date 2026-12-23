//! YAML for collection files. Reading uses serde_yaml; writing is our own emitter that produces
//! the same text as the `yaml` npm package (`stringify(data, { lineWidth: 0, blockQuote:
//! 'literal' })`), so collections kept in git do not change when the app is upgraded.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

pub fn parse(text: &str) -> Result<Value, String> {
    let v: Value = serde_yaml::from_str(text).map_err(super::model::short)?;
    Ok(v)
}

/// `stringify(v)` + trailing newline, like the npm package.
pub fn stringify(v: &Value) -> String {
    let mut out = match v {
        Value::Object(m) if !m.is_empty() => map(m, ""),
        Value::Array(a) if !a.is_empty() => seq(a, ""),
        _ => item(v, "  "),
    };
    out.push('\n');
    out
}

fn map(m: &serde_json::Map<String, Value>, indent: &str) -> String {
    let inner = format!("{indent}  ");
    let lines: Vec<String> = m
        .iter()
        .map(|(k, v)| {
            let key = key_scalar(k);
            match v {
                Value::Object(o) if !o.is_empty() => format!("{key}:\n{inner}{}", map(o, &inner)),
                Value::Array(a) if !a.is_empty() => format!("{key}:\n{inner}{}", seq(a, &inner)),
                _ => format!("{key}: {}", item(v, &inner)),
            }
        })
        .collect();
    lines.join(&format!("\n{indent}"))
}

fn seq(a: &[Value], indent: &str) -> String {
    let inner = format!("{indent}  ");
    let lines: Vec<String> = a
        .iter()
        .map(|v| match v {
            Value::Object(o) if !o.is_empty() => format!("- {}", map(o, &inner)),
            Value::Array(x) if !x.is_empty() => format!("- {}", seq(x, &inner)),
            _ => format!("- {}", item(v, &inner)),
        })
        .collect();
    lines.join(&format!("\n{indent}"))
}

/// A scalar or empty collection; `indent` is where a block scalar's lines go.
fn item(v: &Value, indent: &str) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.as_f64().map(crate::export::js_num).unwrap_or_else(|| n.to_string()),
        Value::String(s) => scalar(s, indent),
        Value::Array(_) => "[]".into(),
        Value::Object(_) => "{}".into(),
    }
}

fn key_scalar(k: &str) -> String {
    let plain = !k.is_empty()
        && k.chars().all(|c| c.is_alphanumeric() || "_-.$/".contains(c))
        && !k.starts_with(['-', '.', '$'])
        && !needs_quote_as_type(k);
    if plain {
        k.to_string()
    } else {
        serde_json::to_string(k).unwrap()
    }
}

static CONTROL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\x00-\x08\x0b-\x1f\x7f-\u{9f}]").unwrap());
static NOT_PLAIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[\n\t ,\[\]{}#&*!|>'"%@`]|^[?-]$|^[?-][ \t]|[\n:][ \t]|[ \t]\n|[\n\t ]#|[\n\t :]$"#).unwrap()
});
static CORE_TAGS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"^(?:~|[Nn]ull|NULL)?$",
        r"^(?:[Tt]rue|TRUE|[Ff]alse|FALSE)$",
        r"^0o[0-7]+$",
        r"^[-+]?[0-9]+$",
        r"^0x[0-9a-fA-F]+$",
        r"^(?:[-+]?\.(?:inf|Inf|INF)|\.nan|\.NaN|\.NAN)$",
        r"^[-+]?(?:\.[0-9]+|[0-9]+(?:\.[0-9]*)?)[eE][-+]?[0-9]+$",
        r"^[-+]?(?:\.[0-9]+|[0-9]+\.[0-9]*)$",
    ]
    .iter()
    .map(|r| Regex::new(r).unwrap())
    .collect()
});

fn needs_quote_as_type(s: &str) -> bool {
    CORE_TAGS.iter().any(|r| r.is_match(s))
}

fn scalar(s: &str, indent: &str) -> String {
    // The one deliberate difference from the npm package: U+2028/U+2029 are line breaks to
    // YAML 1.1 readers (serde_yaml/libyaml), so they are always written escaped.
    if CONTROL.is_match(s) || s.contains(['\u{2028}', '\u{2029}']) {
        return double_quoted(s, indent);
    }
    if NOT_PLAIN.is_match(s) {
        return if s.contains('\n') { block(s, indent) } else { quoted(s, indent) };
    }
    if s.contains('\n') {
        return block(s, indent);
    }
    if needs_quote_as_type(s) {
        return quoted(s, indent);
    }
    s.to_string()
}

fn quoted(s: &str, indent: &str) -> String {
    if s.contains('"') && !s.contains('\'') {
        single_quoted(s, indent)
    } else {
        double_quoted(s, indent)
    }
}

static WS_AROUND_NL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]\n|\n[ \t]").unwrap());
static NL_RUN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n+").unwrap());

fn single_quoted(s: &str, indent: &str) -> String {
    if WS_AROUND_NL.is_match(s) {
        return double_quoted(s, indent);
    }
    let body = s.replace('\'', "''");
    let body = NL_RUN.replace_all(&body, |c: &regex::Captures| format!("{}\n{indent}", &c[0]));
    format!("'{body}'")
}

const MIN_MULTILINE: usize = 40;

/// Port of the npm package's `doubleQuotedString` (no folding: lineWidth 0).
fn double_quoted(s: &str, indent: &str) -> String {
    let json: Vec<char> = serde_json::to_string(s)
        .unwrap()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
        .chars()
        .collect();
    let at = |i: usize| json.get(i).copied();
    let slice = |a: usize, b: usize| json[a..b.min(json.len())].iter().collect::<String>();
    let mut out = String::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < json.len() {
        let mut ch = json[i];
        if ch == ' ' && at(i + 1) == Some('\\') && at(i + 2) == Some('n') {
            out += &slice(start, i);
            out += "\\ ";
            i += 1;
            start = i;
            ch = '\\';
        }
        if ch == '\\' {
            match at(i + 1) {
                Some('u') => {
                    out += &slice(start, i);
                    let code = slice(i + 2, i + 6);
                    out += match code.as_str() {
                        "0000" => "\\0".to_string(),
                        "0007" => "\\a".to_string(),
                        "000b" => "\\v".to_string(),
                        "001b" => "\\e".to_string(),
                        "0085" => "\\N".to_string(),
                        "00a0" => "\\_".to_string(),
                        "2028" => "\\L".to_string(),
                        "2029" => "\\P".to_string(),
                        c if c.starts_with("00") => format!("\\x{}", &c[2..]),
                        _ => slice(i, i + 6),
                    }
                    .as_str();
                    i += 5;
                    start = i + 1;
                }
                Some('n') => {
                    if at(i + 2) == Some('"') || json.len() < MIN_MULTILINE {
                        i += 1;
                    } else {
                        out += &slice(start, i);
                        out += "\n\n";
                        while at(i + 2) == Some('\\') && at(i + 3) == Some('n') && at(i + 4) != Some('"') {
                            out.push('\n');
                            i += 2;
                        }
                        out += indent;
                        if at(i + 2) == Some(' ') {
                            out.push('\\');
                        }
                        i += 1;
                        start = i + 1;
                    }
                }
                _ => i += 1,
            }
        }
        i += 1;
    }
    if start > 0 {
        out += &slice(start, json.len());
        out
    } else {
        json.iter().collect()
    }
}

static TRAILING_WS_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[\t ]+$").unwrap());

/// Port of `blockString` with `blockQuote: 'literal'`.
fn block(value: &str, indent: &str) -> String {
    if TRAILING_WS_LINE.is_match(value) {
        return quoted(value, indent);
    }
    if value.is_empty() {
        return "|\n".into();
    }
    let b = value.as_bytes();
    let mut end_start = b.len();
    while end_start > 0 && matches!(b[end_start - 1], b'\n' | b'\t' | b' ') {
        end_start -= 1;
    }
    let mut end = value[end_start..].to_string();
    let chomp = match end.find('\n') {
        None => "-",
        Some(p) if value == end || p != end.len() - 1 => "+",
        Some(_) => "",
    };
    let mut value = value.to_string();
    if !end.is_empty() {
        value.truncate(value.len() - end.len());
        if end.ends_with('\n') {
            end.pop();
        }
        // Indent after each run of newlines that is not at the end.
        let mut e = String::new();
        let eb: Vec<char> = end.chars().collect();
        let mut k = 0;
        while k < eb.len() {
            if eb[k] == '\n' {
                let s = k;
                while k < eb.len() && eb[k] == '\n' {
                    k += 1;
                }
                e.extend(&eb[s..k]);
                if k < eb.len() {
                    e += indent;
                }
            } else {
                e.push(eb[k]);
                k += 1;
            }
        }
        end = e;
    }
    let vb = value.as_bytes();
    let mut start_with_space = false;
    let mut start_nl: Option<usize> = None;
    let mut start_end = 0;
    while start_end < vb.len() {
        match vb[start_end] {
            b' ' => start_with_space = true,
            b'\n' => start_nl = Some(start_end),
            _ => break,
        }
        start_end += 1;
    }
    let cut = start_nl.map(|p| p + 1).unwrap_or(0);
    let mut start = value[..cut].to_string();
    if !start.is_empty() {
        value = value[cut..].to_string();
        start = NL_RUN.replace_all(&start, |c: &regex::Captures| format!("{}{indent}", &c[0])).into_owned();
    }
    let header = format!("{}{chomp}", if start_with_space { if indent.is_empty() { "1" } else { "2" } } else { "" });
    let value = NL_RUN.replace_all(&value, |c: &regex::Captures| format!("{}{indent}", &c[0]));
    format!("|{header}\n{indent}{start}{value}{end}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_the_npm_output_for_a_request() {
        let doc = json!({ "name": "Get users", "method": "GET", "url": "{{baseUrl}}/users",
            "params": [{ "key": "page", "value": "1", "enabled": true }], "headers": [],
            "body": { "mode": "json", "text": "{\n  \"a\": 1\n}" }, "auth": { "type": "inherit" }, "scripts": {},
            "docs": "line1\n\nline3\n" });
        assert_eq!(
            stringify(&doc),
            "name: Get users\nmethod: GET\nurl: \"{{baseUrl}}/users\"\nparams:\n  - key: page\n    value: \"1\"\n    enabled: true\nheaders: []\nbody:\n  mode: json\n  text: |-\n    {\n      \"a\": 1\n    }\nauth:\n  type: inherit\nscripts: {}\ndocs: |\n  line1\n\n  line3\n"
        );
        assert_eq!(parse(&stringify(&doc)).unwrap(), doc);
        let ls = json!({ "k": "x\u{2028}y" });
        assert_eq!(stringify(&ls), "k: \"x\\Ly\"\n");
        assert_eq!(parse(&stringify(&ls)).unwrap(), ls);
    }
}
