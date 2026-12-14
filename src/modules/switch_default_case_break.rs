//! Separate empty `case` label(s) immediately preceding a non-empty `default:`
//! arm by inserting `break;` before `default:`.
//!
//! When a switch jump table sends an unused or no-op case (such as `case 0:`)
//! to the post-switch merge right after the `default:` arm's code, m2c can
//! merge that case label with `default:` (`case 0:\ndefault:\n    ...;`),
//! causing the compiler to route `case 0` into `default:` instead of skipping
//! it. On IDO 7.1 `-O2`, separating `case 0: break;` from `default:` also lets
//! the scheduler hoist `default:`'s address load before the switch guard
//! (`beqz`), matching both the jump table entries and the hoisted `lui`.
//!
//! Case: `aero-fighters-assaul` `func_802DA1B0` (IDO 7.1 `-O2`, 94 insns):
//! inserting `break;` between `case 0:` and `default:` drops saved best
//! 72 -> 2 (leaving only the 0x48 -> 0x38 frame size from dead/redundant m2c
//! local declarations).

use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, slice, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "switch_default_case_break";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

fn brace_depth_at(clean: &[char], from: usize, to: usize) -> usize {
    let mut depth = 0usize;
    for &c in &clean[from..to] {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

fn default_has_nonempty_body(clean: &[char], after_colon: usize, end: usize) -> bool {
    let mut i = after_colon;
    while i < end && clean[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= end || clean[i] == '}' {
        return false;
    }
    let rest: String = clean[i..end.min(i + 16)].iter().collect();
    if let Some(after_break) = rest.strip_prefix("break") {
        let next = after_break.chars().next();
        if next.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_') {
            let mut j = i + "break".len();
            while j < end && clean[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < end && clean[j] == ';' {
                return false;
            }
        }
    }
    true
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let switch_re = re(r"\bswitch\s*\([^{};]*\)\s*\{");
    let run_re = re(
        r"(?P<run>(?:[ \t]*(?<![\w.])case[ \t]+[^:\n;{}]+[ \t]*:[ \t]*\n(?:[ \t]*\n)*)+)(?P<indent>[ \t]*)(?<![\w.])default[ \t]*:",
    );

    let mut out: Vec<Text> = Vec::new();
    for hit in finditer(&switch_re, &clean, sp.0, sp.1) {
        let open_at = hit[1].unwrap() - 1;
        let Some(stop) = close(&clean, open_at, '{', '}') else {
            continue;
        };
        if stop <= open_at + 1 {
            continue;
        }
        let body_start = open_at + 1;
        let body_end = stop - 1;
        let block = slice(&clean, body_start, body_end);

        for found in finditer(&run_re, block, 0, block.len()) {
            let (is, ie) = span(&found, 2);
            let default_at = body_start + is;
            let after_colon = body_start + found[1].unwrap();
            if brace_depth_at(&clean, body_start, default_at) != 0 {
                continue;
            }
            if !default_has_nonempty_body(&clean, after_colon, body_end) {
                continue;
            }
            let indent: String = source[body_start + is..body_start + ie].iter().collect();
            let insert = cs(&format!("{indent}    break;\n"));
            let mut child = Vec::with_capacity(source.len() + insert.len());
            child.extend_from_slice(&source[..default_at]);
            child.extend_from_slice(&insert);
            child.extend_from_slice(&source[default_at..]);
            if !out.contains(&child) {
                out.push(child);
                if out.len() >= LIMIT {
                    break;
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }

    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "switch_default_case_break.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .map(|(fam, child)| {
                assert_eq!(fam, cs(FAMILY));
                child.into_iter().collect()
            })
            .collect()
    }

    #[test]
    fn splits_single_case_before_nonempty_default() {
        let source = "\
void f(int x) {
    switch (x) {
    case 1:
        g();
        break;
    case 0:
    default:
        h();
        break;
    }
}
";
        let expected = "\
void f(int x) {
    switch (x) {
    case 1:
        g();
        break;
    case 0:
        break;
    default:
        h();
        break;
    }
}
";
        assert_eq!(run(source), vec![expected.to_string()]);
    }

    #[test]
    fn splits_multiple_cases_before_nonempty_default() {
        let source = "\
void f(int x) {
    switch (x) {
    case 0:
    case 6:
    default:
        h();
        break;
    }
}
";
        let expected = "\
void f(int x) {
    switch (x) {
    case 0:
    case 6:
        break;
    default:
        h();
        break;
    }
}
";
        assert_eq!(run(source), vec![expected.to_string()]);
    }

    #[test]
    fn skips_empty_or_break_only_default() {
        let source1 = "\
void f(int x) {
    switch (x) {
    case 0:
    default:
        break;
    }
}
";
        assert!(run(source1).is_empty());

        let source2 = "\
void f(int x) {
    switch (x) {
    case 0:
    default:
    }
}
";
        assert!(run(source2).is_empty());
    }

    #[test]
    fn handles_nested_switch_once_each() {
        let source = "\
void f(int x, int y) {
    switch (x) {
    case 1:
        switch (y) {
        case 0:
        default:
            inner();
            break;
        }
        break;
    case 0:
    default:
        outer();
        break;
    }
}
";
        let out = run(source);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("    case 0:\n        break;\n    default:\n        outer();"));
        assert!(out[1].contains("        case 0:\n            break;\n        default:\n            inner();"));
    }
}
