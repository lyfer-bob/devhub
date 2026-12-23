//! Tiny path matcher + query parsing for the router.

use std::collections::HashMap;

/// Matches `/repos/:id/log` against `/repos/7/log`; returns the params.
pub fn matches(pattern: &str, path: &str) -> Option<HashMap<String, String>> {
    let p: Vec<&str> = pattern.trim_end_matches('/').split('/').collect();
    let a: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    if p.len() != a.len() {
        return None;
    }
    let mut out = HashMap::new();
    for (pp, aa) in p.iter().zip(a.iter()) {
        if let Some(name) = pp.strip_prefix(':') {
            if aa.is_empty() {
                return None;
            }
            let v = percent_decode(aa)?;
            out.insert(name.to_string(), v);
        } else if pp != aa {
            return None;
        }
    }
    Some(out)
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes: Vec<u8> = url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned().into_bytes())?;
    String::from_utf8(bytes).ok()
}

/// Query string → map (last value wins).
pub fn query(q: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_params() {
        let m = matches("/repos/:id/commits/:rev", "/repos/7/commits/feature%2Fx").unwrap();
        assert_eq!(m["id"], "7");
        assert_eq!(m["rev"], "feature/x");
        assert!(matches("/repos/:id", "/repos/7/log").is_none());
        assert!(matches("/repos/:id", "/repos/").is_none());
        assert_eq!(matches("/repos", "/repos/").unwrap().len(), 0);
    }

    #[test]
    fn parses_query() {
        let q = query("rev=main&path=a%20b%2Fc.txt&x=1&x=2");
        assert_eq!(q["path"], "a b/c.txt");
        assert_eq!(q["x"], "2");
    }
}
