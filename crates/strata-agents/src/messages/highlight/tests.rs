use std::time::Duration;

use super::*;

/// Checks the spans of `text` cover it exactly, and returns them.
fn covered(lang: &str, text: &str) -> Vec<Span> {
    let spans = spans(lang, text).expect("spans");
    let total: usize = spans.iter().map(|s| s.0).sum();
    assert_eq!(total, text.encode_utf16().count(), "{lang}: {text:?}");
    assert!(spans.iter().all(|s| s.0 > 0), "empty run: {spans:?}");
    assert!(
        spans.windows(2).all(|w| w[0].1 != w[1].1),
        "unmerged runs: {spans:?}"
    );
    spans
}

/// The role of `needle` (its first occurrence) in `text`, which it must
/// have throughout.
fn role_of(lang: &str, text: &str, needle: &str) -> Role {
    let roles: Vec<Role> = covered(lang, text)
        .into_iter()
        .flat_map(|Span(len, role)| std::iter::repeat_n(role, len))
        .collect();
    let at = text.find(needle).expect("needle in text");
    let start = text[..at].encode_utf16().count();
    let len = needle.encode_utf16().count();
    let role = roles[start];
    assert!(
        roles[start..start + len].iter().all(|&r| r == role),
        "{lang}: {needle:?} is in more than one role"
    );
    role
}

fn assert_roles(lang: &str, text: &str, expected: &[(&str, Role)]) {
    for &(needle, role) in expected {
        assert_eq!(role_of(lang, text, needle), role, "{lang}: {needle:?}");
    }
}

#[test]
fn rust() {
    let text = "#[derive(Debug)]\nfn main() {\n    let x = 42; // hi\n    \
                println!(\"s\\n\");\n    Foo::new(true)\n}\n";
    assert_roles(
        "rust",
        text,
        &[
            ("#[derive(Debug)]", Role::Meta),
            ("fn", Role::Keyword),
            ("let", Role::Keyword),
            ("main", Role::Function),
            ("42", Role::Constant),
            ("true", Role::Constant),
            ("// hi", Role::Comment),
            ("println!", Role::Meta),
            ("\"s", Role::String),
            ("\\n", Role::Meta),
            (" x ", Role::Plain),
        ],
    );
    // By extension too.
    assert_eq!(role_of("rs", "fn f() {}", "fn"), Role::Keyword);
}

#[test]
fn shell() {
    let text = "if true; then echo \"hi\"; fi # c\n";
    for lang in ["sh", "bash"] {
        assert_roles(
            lang,
            text,
            &[
                ("if", Role::Keyword),
                ("then", Role::Keyword),
                ("echo", Role::Function),
                ("\"hi\"", Role::String),
                ("# c", Role::Comment),
            ],
        );
    }
}

#[test]
fn python() {
    let text = "@dec\ndef greet(x):\n    return \"a\" + str(None) # c\n";
    assert_roles(
        "python",
        text,
        &[
            ("@dec", Role::Meta),
            ("def", Role::Keyword),
            ("return", Role::Keyword),
            ("greet", Role::Function),
            ("\"a\"", Role::String),
            ("str", Role::Type),
            ("None", Role::Constant),
            ("# c", Role::Comment),
        ],
    );
}

#[test]
fn toml() {
    let text = "[a]\nkey = \"v\"\nn = 1\nb = true\n# c\n";
    assert_roles(
        "toml",
        text,
        &[
            ("\"v\"", Role::String),
            ("1", Role::Constant),
            ("true", Role::Constant),
            ("# c", Role::Comment),
            ("key", Role::Plain),
        ],
    );
}

#[test]
fn nix() {
    let text = "{ pkgs, ... }:\nlet x = \"s\"; in { z = true; n = 1; } # c\n";
    assert_roles(
        "nix",
        text,
        &[
            ("let", Role::Keyword),
            ("in", Role::Keyword),
            ("\"s\"", Role::String),
            ("true", Role::Constant),
            ("1", Role::Constant),
            ("# c", Role::Comment),
        ],
    );
}

#[test]
fn json() {
    let text = "{\"a\": 1, \"b\": true, \"c\": \"s\"}\n";
    assert_roles(
        "json",
        text,
        &[
            ("\"a\"", Role::String),
            ("\"s\"", Role::String),
            ("1", Role::Constant),
            ("true", Role::Constant),
            (": ", Role::Plain),
        ],
    );
}

#[test]
fn diff() {
    let text = "--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n ctx\n-old\n+new\n";
    for lang in ["diff", "patch"] {
        assert_roles(
            lang,
            text,
            &[
                ("@@ -1,2 +1,2 @@", Role::Hunk),
                ("-old", Role::Removed),
                ("+new", Role::Added),
                (" ctx", Role::Plain),
            ],
        );
    }
}

#[test]
fn languages_resolve() {
    let langs = [
        "rust",
        "rs",
        "sh",
        "bash",
        "zsh",
        "python",
        "py",
        "js",
        "javascript",
        "ts",
        "typescript",
        "tsx",
        "json",
        "toml",
        "yaml",
        "yml",
        "nix",
        "diff",
        "patch",
        "qml",
        "sql",
        "go",
        "c",
        "cpp",
        "c++",
        "lua",
        "css",
        "dockerfile",
        "Dockerfile",
        "make",
        "makefile",
        "Makefile",
    ];
    let missing: Vec<_> = langs.iter().filter(|l| syntax(l).is_none()).collect();
    assert!(missing.is_empty(), "no grammar for {missing:?}");
    for lang in langs {
        covered(lang, "x = 1\n");
    }
}

#[test]
fn unknown_language() {
    assert_eq!(spans("", "let x = 1;"), None);
    assert_eq!(spans("no-such-language", "let x = 1;"), None);
    assert_eq!(spans(" ", "let x = 1;"), None);
}

#[test]
fn empty_text() {
    assert_eq!(spans("rust", ""), Some(Vec::new()));
}

#[test]
fn wire_format() {
    let spans = vec![Span(2, Role::Keyword), Span(1, Role::Plain)];
    assert_eq!(
        serde_json::to_value(&spans).unwrap(),
        serde_json::json!([[2, "keyword"], [1, ""]])
    );
    let roles = [
        (Role::Plain, ""),
        (Role::Keyword, "keyword"),
        (Role::Type, "type"),
        (Role::Function, "function"),
        (Role::String, "string"),
        (Role::Constant, "constant"),
        (Role::Meta, "meta"),
        (Role::Comment, "comment"),
        (Role::Added, "added"),
        (Role::Removed, "removed"),
        (Role::Hunk, "hunk"),
        (Role::Gutter, "gutter"),
    ];
    for (role, name) in roles {
        assert_eq!(serde_json::to_value(role).unwrap(), name);
    }
}

#[test]
fn caps() {
    // Bytes: at the cap is fine, past it is not.
    // One comment, one run.
    let line = "# padding padding padding padding\n";
    let at_cap = line.repeat(MAX_BYTES / line.len());
    assert!(spans("python", &at_cap).is_some());
    let over = format!("{at_cap}{}", "#".repeat(MAX_BYTES - at_cap.len() + 1));
    assert!(over.len() > MAX_BYTES);
    assert_eq!(spans("python", &over), None);

    // A line's characters, not its bytes: 1,000 CJK characters are fine.
    let wide = "中".repeat(MAX_LINE);
    assert!(spans("python", &format!("s = '{}'\n", &wide[3 * 7..])).is_some());
    assert!(spans("python", &format!("# {}\n", "x".repeat(MAX_LINE - 2))).is_some());
    assert_eq!(
        spans("python", &format!("# {}\n", "x".repeat(MAX_LINE - 1))),
        None
    );
    assert_eq!(spans("python", &format!("a\n# {wide}")), None);

    // Runs: each `1,` makes two or so, after the `x=[` that opens.
    let runs = |n: usize| format!("x=[{}]", "1,\n".repeat(n));
    let made = covered("python", &runs(10)).len();
    let per = (covered("python", &runs(20)).len() - made) / 10;
    assert!(per >= 2);
    let fits = (MAX_RUNS - made) / per;
    assert!(spans("python", &runs(fits)).is_some());
    assert_eq!(spans("python", &runs(fits + MAX_RUNS / per)), None);
}

#[test]
fn utf16_lengths() {
    let texts = [
        "let s = \"😀 emoji\"; // 😀😀\n",
        "let s = \"中文字符\"; // 注释\n",
        "fn f() {\r\n    1\r\n}\r\n",
        "let s = \"é\u{301}\"; let t = '𝄞';",
        "no newline at the end",
    ];
    for text in texts {
        covered("rust", text);
        covered("python", text);
        covered("diff", text);
    }
    assert_eq!(role_of("rust", texts[0], "// 😀😀"), Role::Comment);
    assert_eq!(role_of("rust", texts[1], "\"中文字符\""), Role::String);
    assert_eq!(role_of("rust", texts[2], "fn"), Role::Keyword);
}

/// CPU time this thread has used. The hostile-input limits are about the
/// highlighter's work, so they count it alone: wall time also counts the
/// time spent waiting for a core, which a loaded build (every test thread
/// at once, beside other builds) stretches several times over.
fn thread_cpu_time() -> Duration {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid timespec for the call to fill in.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    assert_eq!(rc, 0, "clock_gettime: {}", std::io::Error::last_os_error());
    Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32)
}

#[test]
fn hostile_input_is_quick() {
    let long_line = "a".repeat(MAX_LINE);
    let nested = format!("{}\n", "(".repeat(MAX_LINE)).repeat(MAX_BYTES / (MAX_LINE + 1));
    let nested_lines = "[\n".repeat(MAX_BYTES / 2);
    let unterminated = format!("\"{}", "x\\".repeat(MAX_LINE / 2 - 1));
    let many_unterminated = format!("{unterminated}\n").repeat(MAX_BYTES / (MAX_LINE + 1));
    let backtrack = format!("{}!", "a".repeat(MAX_LINE - 1)).repeat(MAX_BYTES / MAX_LINE);
    let texts = [
        long_line,
        nested,
        nested_lines,
        unterminated,
        many_unterminated,
        backtrack,
    ];
    // The worst seen optimised is about 1.7 s (make, with a string left
    // open on every line); unoptimised builds are ten times slower.
    // Quadratic input at these sizes costs far more than either.
    let limit = Duration::from_secs(if cfg!(debug_assertions) { 40 } else { 5 });
    // A thread per language, so the languages take as long as the slowest
    // rather than all of them in turn. Each measures its own thread's CPU
    // time, as before, so the limit means the same.
    std::thread::scope(|scope| {
        let threads: Vec<_> = [
            "rust", "sh", "python", "js", "ts", "json", "toml", "yaml", "nix", "diff", "sql", "c",
            "cpp", "lua", "css", "make",
        ]
        .into_iter()
        .map(|lang| {
            let texts = &texts;
            scope.spawn(move || {
                for text in texts {
                    let start = thread_cpu_time();
                    let _ = spans(lang, text);
                    let took = thread_cpu_time() - start;
                    assert!(
                        took < limit,
                        "{lang} took {took:?} of CPU on {:?}...",
                        &text[..20.min(text.len())]
                    );
                }
            })
        })
        .collect();
        for thread in threads {
            if let Err(panic) = thread.join() {
                std::panic::resume_unwind(panic);
            }
        }
    });
}

#[test]
fn operators_are_plain_unless_words() {
    assert_roles(
        "rust",
        "let r = a + b && !c;\n",
        &[
            ("=", Role::Plain),
            (" + ", Role::Plain),
            ("&&", Role::Plain),
        ],
    );
    assert_roles(
        "sh",
        "a=1; ls | grep x && echo > out\n",
        &[("|", Role::Plain), ("&&", Role::Plain), (">", Role::Plain)],
    );
    assert_roles(
        "nix",
        "{ a = [ 1 ]; b = x // { }; }\n",
        &[(" = ", Role::Plain), ("//", Role::Plain)],
    );
    assert_roles(
        "python",
        "if a and not b or x in y: pass\n",
        &[
            ("and", Role::Keyword),
            ("not", Role::Keyword),
            ("in", Role::Keyword),
        ],
    );
    assert_roles(
        "js",
        "x = typeof y;\n",
        &[("=", Role::Plain), ("typeof", Role::Keyword)],
    );
}
