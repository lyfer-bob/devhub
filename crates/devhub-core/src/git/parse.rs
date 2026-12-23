//! Parsers for git's machine-readable output (same results as the old TypeScript parsers).

use serde_json::{json, Map, Value};

pub const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%at%x1f%s%x1e";

/// `[sha, parents[], author, unixTime, subject]` — the compact LogCommit row.
pub fn parse_log_record(rec: &str) -> Option<Value> {
    let r = rec.trim_start_matches('\n');
    if r.is_empty() {
        return None;
    }
    let mut it = r.split('\x1f');
    let sha = it.next().filter(|s| !s.is_empty())?;
    let parents = it.next().unwrap_or("");
    let author = it.next().unwrap_or("");
    let at = it.next()?;
    let subject = it.next().unwrap_or("");
    let parents: Vec<&str> = if parents.is_empty() { vec![] } else { parents.split(' ').collect() };
    Some(json!([sha, parents, author, num(at), subject]))
}

/// Like JS `Number(s)`: integer if it parses, else null (NaN serialises as null).
pub fn num(s: &str) -> Value {
    s.trim().parse::<i64>().map(Value::from).unwrap_or(Value::Null)
}

pub fn parse_log(out: &str) -> Vec<Value> {
    out.split('\x1e').filter_map(parse_log_record).collect()
}

const STATUS: &str = "AMDRCTUX";

/// `--name-status -z` and `--numstat -z` of the same diff (same order) → one file list.
pub fn parse_file_changes(name_status: &str, numstat: &str) -> Vec<Value> {
    let ns: Vec<&str> = name_status.split('\0').collect();
    let mut files: Vec<Map<String, Value>> = Vec::new();
    let mut i = 0;
    while i < ns.len() {
        let code = ns[i];
        i += 1;
        if code.is_empty() {
            continue;
        }
        let s = code.chars().next().unwrap();
        let status = if STATUS.contains(s) { s } else { 'M' };
        let mut f = Map::new();
        f.insert("status".into(), json!(status.to_string()));
        if status == 'R' || status == 'C' {
            let old = ns.get(i).copied().unwrap_or("");
            let new = ns.get(i + 1).copied().unwrap_or("");
            i += 2;
            f.insert("path".into(), json!(new));
            f.insert("oldPath".into(), json!(old));
        } else {
            f.insert("path".into(), json!(ns.get(i).copied().unwrap_or("")));
            i += 1;
            f.insert("oldPath".into(), Value::Null);
        }
        f.insert("added".into(), Value::Null);
        f.insert("deleted".into(), Value::Null);
        files.push(f);
    }
    let nm: Vec<&str> = numstat.split('\0').collect();
    let (mut i, mut fi) = (0, 0);
    while i < nm.len() && fi < files.len() {
        let head = nm[i];
        i += 1;
        if head.is_empty() {
            continue;
        }
        let mut parts = head.split('\t');
        let a = parts.next().unwrap_or("");
        let d = parts.next().unwrap_or("");
        if parts.next() == Some("") {
            i += 2; // rename: old\0new\0 follow
        }
        let f = &mut files[fi];
        fi += 1;
        f.insert("added".into(), if a == "-" { Value::Null } else { num(a) });
        f.insert("deleted".into(), if d == "-" { Value::Null } else { num(d) });
    }
    // Same key order as the TS objects (status, path, oldPath, added, deleted).
    files
        .into_iter()
        .map(|f| {
            json!({
                "status": f["status"], "path": f["path"], "oldPath": f["oldPath"],
                "added": f["added"], "deleted": f["deleted"],
            })
        })
        .collect()
}

pub struct Track {
    pub ahead: Option<i64>,
    pub behind: Option<i64>,
    pub gone: bool,
}

pub fn parse_track(track: &str) -> Track {
    if track == "gone" {
        return Track { ahead: None, behind: None, gone: true };
    }
    let grab = |word: &str| -> i64 {
        track
            .split(", ")
            .find_map(|p| p.strip_prefix(word).and_then(|n| n.trim().parse().ok()))
            .unwrap_or(0)
    };
    Track { ahead: Some(grab("ahead ")), behind: Some(grab("behind ")), gone: false }
}

/// `git blame --porcelain`.
pub fn parse_blame_porcelain(out: &str) -> (Map<String, Value>, Vec<Value>) {
    let mut commits: Map<String, Value> = Map::new();
    let mut lines = Vec::new();
    let mut cur: Option<(String, i64)> = None;
    for row in out.split('\n') {
        if let Some(text) = row.strip_prefix('\t') {
            if let Some((sha, orig)) = &cur {
                lines.push(json!([sha, orig, text]));
            }
            continue;
        }
        let mut f = row.split(' ');
        if let (Some(sha), Some(orig), Some(fin)) = (f.next(), f.next(), f.next()) {
            if (40..=64).contains(&sha.len())
                && sha.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && orig.parse::<i64>().is_ok()
                && fin.parse::<i64>().is_ok()
            {
                let orig = orig.parse().unwrap();
                commits
                    .entry(sha.to_string())
                    .or_insert_with(|| json!({ "author": "", "time": 0, "summary": "" }));
                cur = Some((sha.to_string(), orig));
                continue;
            }
        }
        let Some((sha, _)) = &cur else { continue };
        let c = commits.get_mut(sha).unwrap();
        if let Some(v) = row.strip_prefix("author ") {
            c["author"] = json!(v);
        } else if let Some(v) = row.strip_prefix("author-time ") {
            c["time"] = num(v);
        } else if let Some(v) = row.strip_prefix("summary ") {
            c["summary"] = json!(v);
        }
    }
    (commits, lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_records() {
        let out = "a\x1fb c\x1fDev\x1f100\x1fhello\x1e\nd\x1f\x1fDev\x1f90\x1froot\x1e";
        let v = parse_log(out);
        assert_eq!(v[0], json!(["a", ["b", "c"], "Dev", 100, "hello"]));
        assert_eq!(v[1], json!(["d", [], "Dev", 90, "root"]));
        assert_eq!(parse_log_record(""), None);
    }

    #[test]
    fn file_changes_with_rename() {
        let ns = "M\0a.txt\0R100\0old.txt\0new.txt\0A\0bin.png\0";
        let nm = "1\t2\ta.txt\0" .to_string() + "0\t0\t\0old.txt\0new.txt\0-\t-\tbin.png\0";
        let f = parse_file_changes(ns, &nm);
        assert_eq!(f[0], json!({"status":"M","path":"a.txt","oldPath":null,"added":1,"deleted":2}));
        assert_eq!(f[1], json!({"status":"R","path":"new.txt","oldPath":"old.txt","added":0,"deleted":0}));
        assert_eq!(f[2], json!({"status":"A","path":"bin.png","oldPath":null,"added":null,"deleted":null}));
    }

    #[test]
    fn track() {
        let t = parse_track("ahead 2, behind 3");
        assert_eq!((t.ahead, t.behind, t.gone), (Some(2), Some(3), false));
        let t = parse_track("");
        assert_eq!((t.ahead, t.behind), (Some(0), Some(0)));
        assert!(parse_track("gone").gone);
    }

    #[test]
    fn blame() {
        let sha = "a".repeat(40);
        let out = format!("{sha} 1 1 2\nauthor Dev\nauthor-time 5\nsummary init\n\tline one\n{sha} 2 2\n\tline two\n");
        let (c, l) = parse_blame_porcelain(&out);
        assert_eq!(c[&sha], json!({"author":"Dev","time":5,"summary":"init"}));
        assert_eq!(l, vec![json!([sha, 1, "line one"]), json!([sha, 2, "line two"])]);
    }
}
