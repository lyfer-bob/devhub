//! Claude writes Markdown; Telegram shows text plus "entities" (bold from here to there). This
//! turns one into the other. Entities, not Telegram's own Markdown or HTML: text is never parsed
//! again on the other side, so nothing Claude writes can break a message or be read as markup.
//! Tables become lists: a phone is too narrow for columns.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use super::text::{redact_secrets, split_message};
use crate::api::model::js_len;

/// Telegram looks at this many per message.
const MAX_ENTITIES: usize = 100;

/// `at` and `len` count UTF-16 units, as Telegram does.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    pub kind: &'static str,
    pub at: usize,
    pub len: usize,
    /// The link's address or the code block's language.
    pub more: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub text: String,
    pub entities: Vec<Entity>,
}

#[derive(Clone, Copy, Default)]
struct Style<'a> {
    bold: bool,
    italic: bool,
    strike: bool,
    quote: bool,
    link: Option<&'a str>,
}

impl Rich {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), entities: vec![] }
    }

    pub fn units(&self) -> usize {
        js_len(&self.text)
    }

    /// Adds `other` behind this one.
    pub fn join(mut self, other: Rich) -> Self {
        let by = self.units();
        self.text += &other.text;
        self.entities.extend(other.entities.into_iter().map(|e| Entity { at: e.at + by, ..e }));
        self
    }

    /// From unit `from` to `to`; a character (an emoji is two units) is never cut in half.
    pub fn slice(&self, from: usize, to: usize) -> Self {
        let (mut at, mut start, mut text) = (0, None, String::new());
        for c in self.text.chars() {
            let n = c.len_utf16();
            if at >= from && at + n <= to {
                start.get_or_insert(at);
                text.push(c);
            }
            at += n;
        }
        let start = start.unwrap_or(from);
        let end = start + js_len(&text);
        let entities = self
            .entities
            .iter()
            .filter_map(|e| {
                let (a, b) = (e.at.max(start), (e.at + e.len).min(end));
                (a < b).then(|| Entity { at: a - start, len: b - a, ..e.clone() })
            })
            .collect();
        Self { text, entities }
    }

    pub fn split(&self, max: usize) -> Vec<Self> {
        let units: Vec<u16> = self.text.encode_utf16().collect();
        let mut at = 0;
        split_message(&self.text, max)
            .into_iter()
            .map(|p| {
                let part = self.slice(at, at + js_len(&p));
                at += js_len(&p);
                // `split_message` leaves out the line break it cut at.
                if units.get(at) == Some(&(b'\n' as u16)) {
                    at += 1;
                }
                part
            })
            .collect()
    }

    /// Without secrets. The marks can hide one (`**TOKEN**=…`), so it is the finished text that
    /// is checked; then the places no longer fit, and it goes out plain.
    pub fn safe(self) -> Self {
        let clean = redact_secrets(&self.text);
        if clean == self.text { self } else { Self::plain(clean) }
    }

    pub fn json(&self) -> Value {
        json!(self
            .entities
            .iter()
            .take(MAX_ENTITIES)
            .map(|e| {
                let mut v = json!({ "type": e.kind, "offset": e.at, "length": e.len });
                match e.kind {
                    "text_link" => v["url"] = json!(e.more),
                    "pre" if !e.more.is_empty() => v["language"] = json!(e.more),
                    _ => {}
                }
                v
            })
            .collect::<Vec<_>>())
    }

    fn mark(&mut self, kind: &'static str, at: usize, more: &str) {
        let len = self.units() - at;
        if len == 0 {
            return;
        }
        // One long entity instead of many short ones.
        if let Some(e) = self.entities.iter_mut().rev().take(6).find(|e| e.kind == kind && e.at + e.len == at && e.more == more && kind != "code" && kind != "pre") {
            e.len += len;
            return;
        }
        self.entities.push(Entity { kind, at, len, more: more.to_string() });
    }

    fn push(&mut self, text: &str, s: Style) {
        let at = self.units();
        self.text += text;
        for (on, kind) in [(s.quote, "blockquote"), (s.bold, "bold"), (s.italic, "italic"), (s.strike, "strikethrough")] {
            if on {
                self.mark(kind, at, "");
            }
        }
        if let Some(url) = s.link {
            self.mark("text_link", at, url);
        }
    }

    /// Code takes no other style (Telegram's rule).
    fn code(&mut self, kind: &'static str, text: &str, lang: &str) {
        let at = self.units();
        self.text += text;
        self.mark(kind, at, lang);
    }

    fn inline(&mut self, s: &str, st: Style) {
        let mut plain = String::new();
        let mut at = 0;
        // A mark without its partner is looked for once per line, not at every place.
        let mut dead: Vec<&str> = vec![];
        while let Some(c) = s[at..].chars().next() {
            let rest = &s[at..];
            let before = s[..at].chars().next_back();
            let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
            if c == '\\' {
                if let Some(n) = rest[1..].chars().next().filter(char::is_ascii_punctuation) {
                    plain.push(n);
                    at += 2;
                    continue;
                }
            }
            if c == '`' {
                let n = rest.bytes().take_while(|b| *b == b'`').count();
                if let Some(len) = ticks(&rest[n..], n) {
                    self.push(&std::mem::take(&mut plain), st);
                    let body = &rest[n..n + len];
                    self.code("code", if body.trim().is_empty() { body } else { body.trim() }, "");
                    at += n + len + n;
                } else {
                    plain.push_str(&rest[..n]);
                    at += n;
                }
                continue;
            }
            if c == '[' && st.link.is_none() {
                if let Some((label, url, len)) = link(rest) {
                    self.push(&std::mem::take(&mut plain), st);
                    let web = url.starts_with("https://") || url.starts_with("http://");
                    self.inline(label, Style { link: web.then_some(url), ..st });
                    at += len;
                    continue;
                }
            }
            let open = [("**", st.bold), ("~~", st.strike), ("*", st.italic), ("_", st.italic)]
                .into_iter()
                .find(|(m, on)| !on && rest.starts_with(m) && !dead.contains(m) && (m.len() == 2 || !word(before)));
            if let Some((m, _)) = open {
                if let Some(len) = closing(&rest[m.len()..], m) {
                    self.push(&std::mem::take(&mut plain), st);
                    let next = match m {
                        "**" => Style { bold: true, ..st },
                        "~~" => Style { strike: true, ..st },
                        _ => Style { italic: true, ..st },
                    };
                    self.inline(&rest[m.len()..m.len() + len], next);
                    at += len + 2 * m.len();
                    continue;
                }
                dead.push(m);
                plain.push_str(m);
                at += m.len();
                continue;
            }
            plain.push(c);
            at += c.len_utf8();
        }
        self.push(&plain, st);
    }

    fn table(&mut self, rows: &[&str]) {
        let head = cells(rows[0]);
        for (i, row) in rows[2..].iter().enumerate() {
            let row = cells(row);
            if i > 0 {
                self.text.push('\n');
            }
            self.text += "• ";
            self.inline(row.first().map_or("", |c| c), Style { bold: true, ..Style::default() });
            for (n, c) in row.iter().enumerate().skip(1).filter(|(_, c)| !c.is_empty()) {
                if head.len() <= 2 {
                    self.text += ": ";
                } else {
                    self.text += "\n     ";
                    if let Some(h) = head.get(n).filter(|h| !h.is_empty()) {
                        self.inline(h, Style::default());
                        self.text += ": ";
                    }
                }
                self.inline(c, Style::default());
            }
        }
    }
}

/// Bytes up to the closing run of exactly `n` backticks.
fn ticks(s: &str, n: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(i) = s[at..].find('`') {
        let run = s[at + i..].bytes().take_while(|b| *b == b'`').count();
        if run == n {
            return Some(at + i);
        }
        at += i + run;
    }
    None
}

/// `[label](address)` at the start of `s`: label, address and its whole length.
fn link(s: &str) -> Option<(&str, &str, usize)> {
    let mid = s.find("](")?;
    let label = &s[1..mid];
    if label.is_empty() || label.contains('[') {
        return None;
    }
    let url = &s[mid + 2..];
    let mut deep = 0;
    let end = url.char_indices().find_map(|(i, c)| match c {
        '(' => {
            deep += 1;
            None
        }
        ')' if deep == 0 => Some(i),
        ')' => {
            deep -= 1;
            None
        }
        _ => None,
    })?;
    // `(address "title")`
    let bare = url[..end].split_whitespace().next()?;
    Some((label, bare, mid + 2 + end + 1))
}

/// Bytes up to the partner of an opening mark, skipping code. More forgiving than CommonMark:
/// Thai has no spaces between words, so `**ชื่อ:**ค่า` must end where it looks like it ends.
fn closing(s: &str, m: &str) -> Option<usize> {
    if s.chars().next().is_none_or(char::is_whitespace) {
        return None;
    }
    let mut at = 0;
    while let Some(c) = s[at..].chars().next() {
        let rest = &s[at..];
        match c {
            '\\' => at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
            '`' => {
                let n = rest.bytes().take_while(|b| *b == b'`').count();
                at += n + ticks(&rest[n..], n).map_or(0, |l| l + n);
            }
            _ if at > 0 && rest.starts_with(m) && !s[..at].ends_with(char::is_whitespace) => {
                let after = &rest[m.len()..];
                if m.len() == 2 {
                    return Some(at + usize::from(after.starts_with(&m[..1]) && !after.starts_with(m)));
                }
                // "**" inside "*…*" belongs to something else.
                if after.starts_with(m) {
                    at += 2;
                } else if after.chars().next().is_some_and(char::is_alphanumeric) {
                    at += 1;
                } else {
                    return Some(at);
                }
            }
            _ => at += c.len_utf8(),
        }
    }
    None
}

/// The cells of a table row; `\|` and a bar in code do not end one.
fn cells(row: &str) -> Vec<String> {
    let row = row.trim();
    let row = row.strip_prefix('|').unwrap_or(row);
    let (mut out, mut cur, mut code, mut esc) = (vec![], String::new(), false, false);
    for c in row.chars() {
        match c {
            '|' if esc => {
                cur.pop();
                cur.push('|');
            }
            '|' if !code => out.push(std::mem::take(&mut cur)),
            _ => {
                code ^= c == '`';
                cur.push(c);
            }
        }
        esc = c == '\\' && !esc;
    }
    out.push(cur);
    let mut out: Vec<String> = out.into_iter().map(|c| c.trim().to_string()).collect();
    if out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// Markdown as Telegram shows it.
pub fn render(md: &str) -> Rich {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ {0,3}#{1,6}\s+(.*?)\s*#*$").unwrap());
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(-{3,}|\*{3,}|_{3,})\s*$").unwrap());
    static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\s*)[-*+]\s+(?:\[([ xX])\]\s+)?(.*)$").unwrap());
    static DASHES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$").unwrap());
    let lines: Vec<&str> = md.lines().collect();
    let mut out = Rich::default();
    let mut i = 0;
    let mut quoted = false;
    while i < lines.len() {
        let line = lines[i];
        let quote = line.trim_start().strip_prefix('>');
        if i > 0 {
            out.push("\n", Style { quote: quoted && quote.is_some(), ..Style::default() });
        }
        quoted = quote.is_some();
        let t = line.trim_start();
        let fence = t.chars().next().filter(|c| "`~".contains(*c)).map_or(0, |c| t.chars().take_while(|x| *x == c).count());
        if fence >= 3 && !t[fence..].contains('`') {
            let mark = &t[..fence];
            let end = (i + 1..lines.len()).find(|n| {
                let l = lines[*n].trim();
                l.starts_with(mark) && l.trim_start_matches(&mark[..1]).is_empty()
            });
            let lang: String = t[fence..].trim().chars().take_while(|c| !c.is_whitespace()).take(30).collect();
            out.code("pre", &lines[i + 1..end.unwrap_or(lines.len())].join("\n"), &lang);
            i = end.map_or(lines.len(), |e| e + 1);
            continue;
        }
        if line.contains('|') && lines.get(i + 1).is_some_and(|l| l.contains('|') && DASHES.is_match(l)) {
            let n = lines[i + 2..].iter().take_while(|l| l.contains('|')).count();
            if n > 0 {
                out.table(&lines[i..i + 2 + n]);
                i += 2 + n;
                continue;
            }
        }
        if let Some(q) = quote {
            out.inline(q.trim_start(), Style { quote: true, ..Style::default() });
        } else if let Some(h) = HEAD.captures(line) {
            out.inline(&h[1], Style { bold: true, ..Style::default() });
        } else if LINE.is_match(line) {
            out.text += "———";
        } else if let Some(it) = ITEM.captures(line) {
            let tick = match it.get(2).map(|m| m.as_str()) {
                None => "•",
                Some(" ") => "☐",
                Some(_) => "☑",
            };
            out.text += &format!("{}{tick} ", &it[1]);
            out.inline(&it[3], Style::default());
        } else {
            out.inline(line, Style::default());
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with every entity written as `<kind>…</kind>`, read by UTF-16 places as a phone does.
    fn shown(r: &Rich) -> String {
        let units: Vec<u16> = r.text.encode_utf16().collect();
        r.entities
            .iter()
            .map(|e| format!("{}:{}", e.kind, String::from_utf16(&units[e.at..e.at + e.len]).expect("an entity cuts a character")))
            .collect::<Vec<_>>()
            .join("|")
    }
    fn check(md: &str, text: &str, marks: &str) {
        let r = render(md);
        assert_eq!((r.text.as_str(), shown(&r).as_str()), (text, marks), "{md}");
    }

    #[test]
    fn the_usual_marks() {
        check("a **bold** b", "a bold b", "bold:bold");
        check("- **สีที่ชอบ:**เขียว 😀 `date`", "• สีที่ชอบ:เขียว 😀 date", "bold:สีที่ชอบ:|code:date");
        check("## Result `x`", "Result x", "bold:Result |code:x");
        check("*it* _it_ ~~no~~", "it it no", "italic:it|italic:it|strikethrough:no");
        check("**a *b* c**", "a b c", "bold:a b c|italic:b");
        check("**run `ls` now**", "run ls now", "bold:run |code:ls|bold: now");
        check("- [x] done\n- [ ] open\n  - sub\n1. one", "☑ done\n☐ open\n  • sub\n1. one", "");
        check("> a\n> b\nc", "a\nb\nc", "blockquote:a\nb");
        check("a\n---\nb", "a\n———\nb", "");
    }

    #[test]
    fn code_is_left_alone() {
        check("x\n```rust\nlet a = b ** c; // **no**\n```\ny", "x\nlet a = b ** c; // **no**\ny", "pre:let a = b ** c; // **no**");
        assert_eq!(render("```rust\nx\n```").entities[0].more, "rust");
        check("```\nstill streaming", "still streaming", "pre:still streaming");
        check("`` a`b ``", "a`b", "code:a`b");
    }

    #[test]
    fn what_only_looks_like_a_mark_stays() {
        for s in ["2*3*4", "snake_case_name", "__init__.py", "a * b * c", "**open", "`open", "5 ** 2", "[x]", "a[0](b", "~~", "**", "\\"] {
            check(s, s, "");
        }
        check(r"\*not\*", "*not*", "");
    }

    #[test]
    fn links_only_to_the_web() {
        let r = render("see [docs](https://a.dev/x_(y)) and [bot.rs:3](src/bot.rs:3) [x](javascript:alert(1))");
        assert_eq!(r.text, "see docs and bot.rs:3 x");
        assert_eq!((shown(&r).as_str(), r.entities[0].more.as_str()), ("text_link:docs", "https://a.dev/x_(y)"));
    }

    #[test]
    fn tables_are_lists() {
        check("| A | B |\n|---|:-:|\n| x | `y|z` |\n| q | |\nend", "• x: y|z\n• q\nend", "bold:x|code:y|z|bold:q");
        check("| Task | Status | Days |\n|---|---|---|\n| DEV-1 | **done** | 2 |", "• DEV-1\n     Status: done\n     Days: 2", "bold:DEV-1|bold:done");
        check("a | b\nno table", "a | b\nno table", "");
    }

    #[test]
    fn split_keeps_the_marks_in_their_places() {
        let md = (0..400).map(|i| format!("- **ข้อ {i}** 😀 `code {i}` text")).collect::<Vec<_>>().join("\n");
        let r = render(&md);
        let parts = r.split(4096);
        assert!(parts.len() > 1);
        assert_eq!(parts.iter().map(shown).collect::<Vec<_>>().join("|"), shown(&r));
        assert!(parts.iter().all(|p| p.units() <= 4096 && p.json().as_array().unwrap().len() <= MAX_ENTITIES));
        // A cut inside a mark: both halves keep it.
        let r = render(&format!("**{}**", "a".repeat(5000)));
        assert_eq!(r.split(4096).iter().map(|p| p.entities[0].len).collect::<Vec<_>>(), [4096, 904]);
    }

    #[test]
    fn marks_cannot_hide_a_secret() {
        let r = render("**API_TOKEN**=abcd1234efgh and **x**").safe();
        assert!(!r.text.contains("abcd1234") && r.entities.is_empty(), "{r:?}");
        assert_eq!(render("**x**").safe().entities.len(), 1);
    }

    #[test]
    fn hostile_text_is_quick_and_whole() {
        for s in ["*", "**", "`", "[", "[](", "~~", "_", "> ", "|", "* a", "**a", "[a](", "\\", "*a **b ", "`a ``b "] {
            let md = s.repeat(20_000 / s.len());
            let t = std::time::Instant::now();
            shown(&render(&md));
            assert!(t.elapsed().as_secs() < 3, "{s}: {:?}", t.elapsed());
        }
    }

    proptest::proptest! {
        #[test]
        fn anything_renders_with_entities_inside_the_text(s in "[ab ก😀*_`~#>|\\[\\]()\\\\\n-]{0,80}", from in 0usize..60, n in 1usize..40) {
            let r = render(&s);
            shown(&r);
            let cut = r.slice(from, from + n);
            shown(&cut);
            proptest::prop_assert!(cut.units() <= n);
            // Code and other styles never overlap.
            for c in r.entities.iter().filter(|e| e.kind == "code" || e.kind == "pre") {
                proptest::prop_assert!(r.entities.iter().all(|e| std::ptr::eq(c, e) || e.kind == "blockquote" || e.at >= c.at + c.len || e.at + e.len <= c.at));
            }
        }
    }
}
