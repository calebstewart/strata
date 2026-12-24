//! Glob patterns as file filters and shared-mime-info write them: `*`,
//! `?`, `[abc]`, `[a-z]`, `[!abc]` (or `[^abc]`) and `\` before a character
//! to take it as itself. Matched against a file's name, never a path, so
//! `*` crosses nothing it shouldn't. Case-sensitive, as the portal spec
//! says filters are (`*.[iI][cC][oO]` for any case).

/// Whether `name` matches `pattern`.
pub fn matches(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    // Backtracking to the last `*`: linear for patterns with one star,
    // and never exponential.
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() {
            match p[pi] {
                '*' => {
                    star = Some((pi, ni));
                    pi += 1;
                    continue;
                }
                '?' => {
                    pi += 1;
                    ni += 1;
                    continue;
                }
                '[' => {
                    if let Some((hit, next)) = class(&p, pi, n[ni]) {
                        if hit {
                            pi = next;
                            ni += 1;
                            continue;
                        }
                    } else if n[ni] == '[' {
                        // No closing `]`: a plain `[`.
                        pi += 1;
                        ni += 1;
                        continue;
                    }
                }
                '\\' if pi + 1 < p.len() => {
                    if p[pi + 1] == n[ni] {
                        pi += 2;
                        ni += 1;
                        continue;
                    }
                }
                c => {
                    if c == n[ni] {
                        pi += 1;
                        ni += 1;
                        continue;
                    }
                }
            }
        }
        match star {
            Some((sp, sn)) => {
                pi = sp + 1;
                ni = sn + 1;
                star = Some((sp, sn + 1));
            }
            None => return false,
        }
    }
    p[pi..].iter().all(|&c| c == '*')
}

/// The class starting at `p[at]` (a `[`) against `c`: whether it matched
/// and where the pattern goes on. `None` when the class never closes.
fn class(p: &[char], at: usize, c: char) -> Option<(bool, usize)> {
    let mut i = at + 1;
    let negated = matches!(p.get(i), Some('!' | '^'));
    if negated {
        i += 1;
    }
    let mut hit = false;
    let mut first = true;
    loop {
        let here = *p.get(i)?;
        // A `]` first is a member, not the end.
        if here == ']' && !first {
            return Some((hit != negated, i + 1));
        }
        first = false;
        let (lo, mut next) = if here == '\\' {
            (*p.get(i + 1)?, i + 2)
        } else {
            (here, i + 1)
        };
        if p.get(next) == Some(&'-') && p.get(next + 1).is_some_and(|&e| e != ']') {
            let hi_at = next + 1;
            let (hi, after) = if p[hi_at] == '\\' {
                (*p.get(hi_at + 1)?, hi_at + 2)
            } else {
                (p[hi_at], hi_at + 1)
            };
            hit |= lo <= c && c <= hi;
            next = after;
        } else {
            hit |= lo == c;
        }
        i = next;
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn stars_and_questions() {
        assert!(matches("*.png", "shot.png"));
        assert!(matches("*.png", ".png"));
        assert!(!matches("*.png", "shot.png.txt"));
        assert!(matches("*", ""));
        assert!(matches("a*b*c", "aXXbYYc"));
        assert!(!matches("a*b*c", "aXXbYY"));
        assert!(matches("?.rs", "a.rs"));
        assert!(!matches("?.rs", "ab.rs"));
        assert!(matches("Makefile", "Makefile"));
        assert!(!matches("Makefile", "makefile"));
    }

    #[test]
    fn case_matters_unless_the_pattern_says_otherwise() {
        assert!(!matches("*.ico", "FAVICON.ICO"));
        assert!(matches("*.[iI][cC][oO]", "FAVICON.ICO"));
        assert!(matches("*.[iI][cC][oO]", "favicon.ico"));
    }

    #[test]
    fn classes() {
        assert!(matches("[a-c]x", "bx"));
        assert!(!matches("[a-c]x", "dx"));
        assert!(matches("[!a-c]x", "dx"));
        assert!(matches("[^a-c]x", "dx"));
        assert!(!matches("[!a-c]x", "ax"));
        assert!(matches("[]]", "]"));
        assert!(matches("[a-]", "-"));
        // Never closed: a plain `[`.
        assert!(matches("[ab", "[ab"));
    }

    #[test]
    fn escapes() {
        assert!(matches(r"\*.txt", "*.txt"));
        assert!(!matches(r"\*.txt", "a.txt"));
        assert!(matches(r"a\?", "a?"));
    }

    #[test]
    fn many_stars_stay_fast() {
        let name = "a".repeat(200);
        assert!(!matches("*a*a*a*a*a*a*a*a*b", &name));
    }
}
