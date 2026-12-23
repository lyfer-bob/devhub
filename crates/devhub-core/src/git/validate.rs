//! Values that end up in git argv. Even without a shell, a value starting with `-` would be read
//! as an option, so revs are checked here and `--end-of-options` / `--` are used too.

pub fn is_safe_rev(rev: &str) -> bool {
    let mut chars = rev.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    first_ok
        && rev.len() <= 256
        && chars.all(|c| c.is_ascii_alphanumeric() || "._/-~^@{}".contains(c))
        && !rev.contains("..")
        && !rev.contains("@{-")
}

/// Repo-relative path: no NUL, not absolute, no parent traversal, not an option.
pub fn is_safe_repo_path(p: &str) -> bool {
    if p.is_empty() || p.len() > 4096 || p.contains('\0') {
        return false;
    }
    let b = p.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'/' || b[2] == b'\\');
    if p.starts_with('/') || p.starts_with('-') || drive {
        return false;
    }
    !p.split(['/', '\\']).any(|s| s == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revs() {
        for ok in ["main", "feature/DEV-1-x", "HEAD~2", "v1.0^{}", "a1b2c3", "origin/main", "HEAD@{1}"] {
            assert!(is_safe_rev(ok), "{ok}");
        }
        for bad in ["-x", "--all", "a..b", "@{-1}", "a b", "a;b", "", ".hidden", "main@{-1}", "a\nb"] {
            assert!(!is_safe_rev(bad), "{bad}");
        }
    }

    #[test]
    fn paths() {
        for ok in ["src/a.ts", "a b/c.txt", "ไทย.md"] {
            assert!(is_safe_repo_path(ok), "{ok}");
        }
        for bad in ["", "/etc/passwd", "-x", "../a", "a/../../b", "C:\\x", "c:/x", "a\0b", "a\\..\\b"] {
            assert!(!is_safe_repo_path(bad), "{bad}");
        }
    }
}
