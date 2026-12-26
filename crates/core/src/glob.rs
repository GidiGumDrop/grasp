//! The patterns that name files in rules: `applies`, `exclude`.

/// Python's `fnmatch.fnmatchcase`: `*` matches anything, `/` included; `?` one character;
/// `[seq]` and `[!seq]` a set.
pub fn glob(pattern: &str, s: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), s.chars().collect());
    // Positions to resume from after the last `*`.
    let (mut i, mut j, mut star) = (0, 0, None::<(usize, usize)>);
    while j < t.len() {
        let step = match p.get(i) {
            Some('*') => {
                star = Some((i, j));
                i += 1;
                continue;
            }
            Some('?') => Some(1),
            Some('[') => set(&p[i..], t[j]),
            Some(&c) => (c == t[j]).then_some(1),
            None => None,
        };
        match (step, star) {
            (Some(n), _) => {
                i += n;
                j += 1;
            }
            (None, Some((si, sj))) => {
                i = si + 1;
                j = sj + 1;
                star = Some((si, sj + 1));
            }
            (None, None) => return false,
        }
    }
    p[i..].iter().all(|&c| c == '*')
}

/// The pattern that matches `text` alone, whatever characters are in it.
pub fn literal(text: &str) -> String {
    let one = |c: char| match c {
        '*' | '?' | '[' => format!("[{c}]"),
        _ => c.to_string(),
    };
    text.chars().map(one).collect()
}

/// Whether `[..]` at the start of `p` matches `c`: the pattern length it used, or None. A `[`
/// with no closing `]` is a literal `[`.
fn set(p: &[char], c: char) -> Option<usize> {
    let mut k = 1;
    let neg = matches!(p.get(k), Some('!'));
    k += usize::from(neg);
    let start = k;
    let mut hit = false;
    while k < p.len() && (p[k] != ']' || k == start) {
        if p.get(k + 1) == Some(&'-') && p.get(k + 2).is_some_and(|&e| e != ']') {
            hit |= p[k] <= c && c <= p[k + 2];
            k += 3;
        } else {
            hit |= p[k] == c;
            k += 1;
        }
    }
    if k >= p.len() {
        return (c == '[').then_some(1);
    }
    (hit != neg).then_some(k + 1)
}

#[cfg(test)]
mod tests {
    use super::{glob, literal};

    #[test]
    fn a_path_is_a_pattern_for_itself_alone() {
        for path in ["app/[slug]/x", "a*b", "a?", "[!a]", "a]b"] {
            assert!(glob(&literal(path), path), "{path}");
        }
        assert!(!glob(&literal("app/[slug]"), "app/s"));
        assert!(!glob(&literal("a*b"), "axb") && !glob(&literal("a?"), "ab"));
    }

    #[test]
    fn globs_match_as_fnmatchcase_does() {
        let cases = [
            ("migrations/*", "migrations/a/b.py", true),
            ("*.py", "a/b.py", true),
            ("src/*.py", "src/grasp/x.py", true),
            ("tests/*.py", "src/tests/x.py", false),
            ("a?c", "abc", true),
            ("a?c", "ac", false),
            ("[ab]x", "bx", true),
            ("[!ab]x", "bx", false),
            ("[a-c]x", "cx", true),
            ("[x", "[x", true),
            ("*", "", true),
            ("a*b*c", "aXbYbc", true),
            ("a*b*c", "aXbY", false),
        ];
        for (p, s, want) in cases {
            assert_eq!(glob(p, s), want, "{p} {s}");
        }
    }
}
