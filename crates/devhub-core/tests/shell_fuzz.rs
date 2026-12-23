//! The deny rules under random disguises: a blocked command that is quoted, escaped, wrapped or
//! chained in any combination must never come out as "allow", and no text at all may panic or
//! stall the reader.

use std::time::{Duration, Instant};

use devhub_core::claude::shell::{check, Verdict};
use proptest::prelude::*;

const BLOCKED: &[&[&str]] = &[
    &["rm", "-rf", "build"],
    &["rm", "-fr", "/tmp/x"],
    &["rm", "-r", "-f", "a b"],
    &["rm", "--recursive", "--force", "dist"],
    &["git", "push", "--force", "origin", "main"],
    &["git", "push", "-f"],
    &["git", "push", "origin", "+main"],
    &["git", "-C", "repo", "push", "--force-with-lease"],
    &["cat", ".env"],
    &["head", "-5", "config/.env.local"],
    &["grep", "KEY", "./.env"],
    &["cp", ".env", "out.txt"],
];

/// One word written another way that the shell reads as the same word.
fn disguise(word: &str, how: u8, at: usize) -> String {
    let at = at % word.len().max(1);
    let (a, b) = word.split_at(at);
    let plain = !word.contains(' ');
    match how % 8 {
        0 if plain => word.to_string(),
        1 => format!("'{word}'"),
        2 => format!("\"{word}\""),
        3 if plain => format!("{a}''{b}"),
        4 if plain => format!("{a}\"\"{b}"),
        5 if plain && !b.starts_with(|c: char| c.is_whitespace()) => format!("{a}\\{b}"),
        6 => format!("$'{}'", word.bytes().map(|c| format!("\\x{c:02x}")).collect::<String>()),
        7 if plain => format!("{a}\\\n{b}"),
        _ => format!("'{word}'"),
    }
}

/// The whole command inside something that runs it.
fn wrap(cmd: &str, how: u8) -> String {
    match how % 24 {
        0 => format!("echo hi; {cmd}"),
        1 => format!("true && {cmd}"),
        2 => format!("false || {cmd}"),
        3 => format!("( {cmd} )"),
        4 => format!("{{ {cmd}; }}"),
        5 => format!("echo $( {cmd} )"),
        6 => format!("echo \"x $( {cmd} )\""),
        7 => format!("if true; then {cmd}; fi"),
        8 => format!("for i in 1 2; do {cmd}; done"),
        9 => format!("sudo {cmd}"),
        10 => format!("env A=1 {cmd}"),
        11 => format!("nohup {cmd} &"),
        12 => format!("f() {{ {cmd}; }}; f"),
        13 => format!("ls\n{cmd}"),
        14 => format!("bash <<'EOT'\n{cmd}\nEOT"),
        15 => format!("cat <( {cmd} )"),
        16 => format!("while true; do {cmd}; break; done"),
        17 => format!("time {cmd}"),
        19 => format!("case x in a) ls;; x) {cmd};; esac"),
        20 => format!("case $1 in\n(x)\n{cmd}\n;;\nesac"),
        21 => format!("function g {{ {cmd}; }}; g"),
        22 => format!("echo \"$(case x in *) {cmd};; esac)\""),
        18 => format!("A=1 B=2 {cmd} > /dev/null 2>&1"),
        _ => format!("command {cmd}"),
    }
}

/// `sudo ( … )` and the like are not shell at all: bash refuses them, so nothing runs.
fn takes_simple_command_only(how: u8) -> bool {
    matches!(how % 24, 9 | 10 | 11 | 17 | 18 | 23)
}

/// Shell grammar that puts a command right after other words.
#[test]
fn commands_after_headers_are_read() {
    let mut missed = vec![];
    for c in [
        "f() { f() { rm -rf b; }; f; }; f",
        "f () { rm -rf b; }; f",
        "f() { g () { rm -rf b; }; g; }; f",
        "f() ( rm -rf b ); f",
        "function f { rm -rf b; }; f",
        "function f() { rm -rf b; }; f",
        "function f () { rm -rf b; }; f",
        "function f { function g { rm -rf b; }; g; }; f",
        "function f ( rm -rf b ); f",
        "f() { if true; then rm -rf b; fi; }; f",
        "f() if true; then rm -rf b; fi; f",
        "f() for i in 1; do rm -rf b; done; f",
        "case x in x) rm -rf b;; esac",
        "case x in x) rm -rf b ;; esac",
        "case x in (x) rm -rf b;; esac",
        "case x in a|x) rm -rf b;; esac",
        "case x in a | x) rm -rf b;; esac",
        "case x in a | x ) rm -rf b;; esac",
        "case x in\nx)\nrm -rf b\n;;\nesac",
        "case x in a) ls;; x) rm -rf b;; esac",
        "case x in a) ls;; ( x ) rm -rf b;; esac",
        "case x in x) { rm -rf b; };; esac",
        "case x in x) if true; then rm -rf b; fi;; esac",
        "if case x in x) rm -rf b;; esac; then ls; fi",
        "case x in x) case y in y) rm -rf b;; esac;; esac",
        "case \"a b\" in *) cat .env;; esac",
        "case $1 in x) A=1 rm -rf b;; esac",
        "for i in 1 2; do rm -rf b; done",
        "for i in 1 2\ndo rm -rf b\ndone",
        "for ((i=0;i<1;i++)); do rm -rf b; done",
        "for ((i=0;i<1;i++)) { rm -rf b; }",
        "for i in 1 2; { rm -rf b; }",
        "select x in a; do rm -rf b; done",
        "until rm -rf b; do ls; done",
        "while ls; do rm -rf b; done",
        "! rm -rf b",
        "coproc rm -rf b",
        "coproc X { rm -rf b; }",
        "[[ -f x ]] && rm -rf b",
        "(( 1 )) && rm -rf b",
        "time -p rm -rf b",
        "if ! rm -rf b; then ls; fi",
        "if ls; then ls; elif rm -rf b; then ls; else ls; fi",
        "if ls; then ls; else rm -rf b; fi",
        "trap 'rm -rf b' EXIT",
        "alias x='rm -rf b'; x",
        "exec rm -rf b",
        "echo $(case x in x) rm -rf b;; esac)",
        "echo $(case x in a) ls;; (x) rm -rf b;; esac)",
        "echo $(f() { rm -rf b; }; f)",
        "case x in x) ls;& y) rm -rf b;; esac",
        "case x in x) ls;;& y) rm -rf b;; esac",
        "case in in in) rm -rf b;; esac",
        "case x in x) echo $(ls);; esac; rm -rf b",
        "(case x in x) ls;; esac; rm -rf b)",
        "setsid rm -rf b",
        "flock /tmp/l rm -rf b",
        "parallel rm -rf ::: a b",
        "builtin command rm -rf b",
    ] {
        if check(c).verdict == Verdict::Allow {
            missed.push(c);
        }
    }
    assert!(missed.is_empty(), "allowed: {missed:#?}");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 6000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn a_disguised_blocked_command_is_never_allowed(
        which in 0..BLOCKED.len(),
        styles in prop::collection::vec((any::<u8>(), any::<usize>()), 6),
        wraps in prop::collection::vec(any::<u8>(), 0..4),
    ) {
        let words: Vec<String> =
            BLOCKED[which].iter().zip(&styles).map(|(w, (how, at))| disguise(w, *how, *at)).collect();
        let mut cmd = words.join(" ");
        for (i, w) in wraps.iter().enumerate() {
            if i > 0 && takes_simple_command_only(*w) {
                continue;
            }
            cmd = wrap(&cmd, *w);
        }
        let verdict = check(&cmd).verdict;
        prop_assert!(verdict != Verdict::Allow, "allowed: {cmd:?}");
    }

    #[test]
    fn any_text_is_read_without_a_panic_or_a_stall(
        src in prop_oneof![
            any::<String>(),
            "[a-z{}()$`'\"\\\\;&|<>,.* \n=-]{0,300}",
        ],
    ) {
        let t = Instant::now();
        let _ = check(&src);
        prop_assert!(t.elapsed() < Duration::from_secs(2), "slow on {src:?}");
    }
}

/// Found by the test above.
#[test]
fn a_backslash_at_the_very_end_is_not_a_panic() {
    for c in ["cat <<a\\", "cat <<\\", "echo \\", "\"\\", "$'\\", "`\\", "$(\\"] {
        let _ = check(c);
    }
}
