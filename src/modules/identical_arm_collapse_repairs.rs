//! identical_arm_collapse_repairs.py: an `if (c) { S } else { S }` whose two arms are the same statements, written once.
use super::csource::sub;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, rstrip, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "identical_arm_collapse";
const LIMIT: usize = 8;

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn strip(t: &[char]) -> &[char] {
    super::pattern_repairs::lstrip(rstrip(t))
}

/// `variants(source, name, header='', depth=True)`; the header is not read.
pub fn variants(source: &[char], name: &[char], depth: bool) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let arms = re(r"(\bif\s*\(([^;{}]*)\)\s*)\{([^{}]*)\}\s*else\s*\{([^{}]*)\}");
    let cast = re(r"\(\s*(?:u|s)(?:8|16|32)\s*\)\s*");
    let effects = re(r"[A-Za-z_]\w*\s*\(|(?<![=!<>])=(?!=)|\+\+|--");
    let mut out: Vec<Text> = vec![];
    for m in finditer(&arms, &part.clean, part.opening, part.end) {
        let cond = sub(&cast, group(&part.clean, &m, 2), &[]);
        if effects.search(&cond, 0).is_some() {
            continue;
        }
        // compared as written: two strings or characters are blank alike once cleaned
        let written = |k: usize| {
            let (from, to) = span(&m, k);
            squeeze(&source[from..to])
        };
        let (a, b) = (written(3), written(4));
        if part.clean[m[0].unwrap()..m[1].unwrap()].windows(8).any(|w| w == &cs("volatile")[..]) {
            continue;
        }
        if a.is_empty() || a != b {
            continue;
        }
        let (bs, be) = span(&m, 3);
        let body = &source[bs..be];
        let start = m[0].unwrap();
        let line_start = part.clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent: Text = part.clean[line_start..start].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let lines: Vec<Text> = strip(body).split(|&c| c == '\n').map(|l| strip(l).to_vec()).filter(|l| !l.is_empty()).collect();
        let mut sep = vec!['\n'];
        sep.extend_from_slice(&indent);
        let mut text: Text = lines.join(&sep[..]);
        let before = rstrip(&part.clean[..start]);
        if lines.len() > 1 && (before.ends_with(&cs("else")) || before.ends_with(&cs(")"))) {
            // the `if` is the unbraced body of an `else` or another statement: the arm's statements need their braces
            let mut sep2 = sep.clone();
            sep2.extend(cs("  "));
            text = cs("{");
            text.extend_from_slice(&sep2);
            text.extend(lines.join(&sep2[..]));
            text.extend_from_slice(&sep);
            text.push('}');
        }
        out.push(edit(source, &[(start, m[1].unwrap(), text)]));
    }
    let mut found: Vec<(Text, Text)> = out.into_iter().take(LIMIT).filter(|c| c != source).map(|c| (cs(FAMILY), c)).collect();
    if depth && !found.is_empty() {
        let (mut text, mut steps) = (source.to_vec(), 0);
        while steps < 12 {
            let step = variants(&text, name, false);
            if step.is_empty() {
                break;
            }
            text = step[0].1.clone();
            steps += 1;
        }
        if steps > 1 && found.iter().all(|(_, c)| &text != c) {
            found.push((cs(FAMILY), text));
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "identical_arm_collapse_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), true), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn arms_that_differ_in_a_string_stay() {
        let src = "void f(s32 c) {\n    char *s;\n    if (c) {\n        s = \"%d %d\";\n    } else {\n        s = \"%d.%d\";\n    }\n    g(s);\n}\n";
        assert!(variants(&cs(src), &cs("f"), true).is_empty());
        assert!(!variants(&cs(&src.replace("%d.%d", "%d %d")), &cs("f"), true).is_empty());
    }
}
