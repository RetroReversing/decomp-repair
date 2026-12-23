//! Rust-only repair: two `if`/`else` tests of one condition with statements between, written as one.
//!
//! `if (C) {A1} else {A2} M if (C) {B1} else {B2}` becomes `if (C) {A1 M B1} else {A2 M B2}`: the target branches once
//! on C, each arm holds its own copy of M, and GCC's cross-jumping joins the shared tail (an N64 per-slot vertex loop,
//! KMC GCC 2.7.2: 4031 split, 1726 merged, 0 after two more steps). Sound only when nothing in A or M can change C, a
//! walk over every statement's write that a rule cannot do. Family `same_condition_if_merge`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "same_condition_if_merge",
    families: &["same_condition_if_merge"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// The index of the bracket closing the one at `open`, in blanked code.
fn close(clean: &[char], open: usize, to: usize) -> Option<usize> {
    let (a, b) = match clean[open] {
        '(' => ('(', ')'),
        '{' => ('{', '}'),
        _ => return None,
    };
    let mut depth = 0;
    for i in open..to {
        if clean[i] == a {
            depth += 1;
        } else if clean[i] == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn skip(clean: &[char], mut at: usize, to: usize) -> usize {
    while at < to && clean[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word(clean: &[char], at: usize, text: &str) -> bool {
    let end = at + text.len();
    end <= clean.len() && clean[at..end].iter().copied().eq(text.chars()) && clean.get(end).is_none_or(|c| !(c.is_alphanumeric() || *c == '_'))
}

struct Pair {
    start: usize,
    condition: (usize, usize),
    then: (usize, usize),
    other: (usize, usize),
    end: usize,
}

/// `if (C) { .. } else { .. }` starting at `at`.
fn pair(clean: &[char], at: usize, to: usize) -> Option<Pair> {
    let open = skip(clean, at + 2, to);
    if clean.get(open) != Some(&'(') {
        return None;
    }
    let shut = close(clean, open, to)?;
    let then = skip(clean, shut + 1, to);
    if clean.get(then) != Some(&'{') {
        return None;
    }
    let then_end = close(clean, then, to)?;
    let other = skip(clean, then_end + 1, to);
    if !word(clean, other, "else") {
        return None;
    }
    let brace = skip(clean, other + 4, to);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let end = close(clean, brace, to)?;
    Some(Pair { start: at, condition: (open + 1, shut), then: (then + 1, then_end), other: (brace + 1, end), end: end + 1 })
}

/// Whether running `code` leaves the condition's value alone: no call, jump, label or declaration, and every store goes
/// to a plain name the condition doesn't mention, or to an element of a local array.
fn harmless(code: &[char], condition: &[char], locals: &str) -> bool {
    let text = st(code);
    let call = re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|sizeof)\b){IDENT}\s*\("));
    let jump = re(r"\b(?:return|goto|break|continue|case|default|static)\b|(?<!\?)\b\w+\s*:(?!:)|\+\+|--|\basm\b");
    if call.search(code, 0).is_some() || jump.search(code, 0).is_some() {
        return false;
    }
    let store = re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)|<<=|>>=");
    finditer(&store, code, 0, code.len()).iter().all(|m| {
        let before: String = st(&code[..m[0].unwrap()]);
        let start = before.rfind([';', '{', '}', ')']).map_or(0, |i| i + 1);
        let target = before[start..].trim().trim_start_matches("else").trim();
        let name: String = target.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let rest = target[name.len()..].trim();
        let mentioned = re(&format!(r"(?<![\w.>]){name}\b")).search(condition, 0).is_some();
        let array = !name.is_empty() && re(&format!(r"\b{name}\s*\[\s*(?:0x)?[0-9a-fA-F]+\s*\]\s*;")).search(&cs(locals), 0).is_some();
        !name.is_empty() && !mentioned && (rest.is_empty() || (array && rest.starts_with('[') && rest.ends_with(']')))
    }) && !text.contains('#')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let locals = st(part.body());
    let ifs: Vec<Pair> = finditer(&re(r"(?<![\w.>])if\b"), clean, from, to)
        .iter()
        .filter(|m| {
            // a statement of its own, not the `if` of an `else if` or of an unbraced body
            let before = clean[..m[0].unwrap()].iter().rev().find(|c| !c.is_whitespace());
            matches!(before, Some(';' | '{' | '}'))
        })
        .filter_map(|m| pair(clean, m[0].unwrap(), to))
        .collect();
    let squeeze = |a: (usize, usize)| clean[a.0..a.1].iter().filter(|c| !c.is_whitespace()).collect::<String>();
    let mut out = vec![];
    for (i, first) in ifs.iter().enumerate() {
        let condition = &clean[first.condition.0..first.condition.1];
        let Some(second) = ifs[i + 1..].iter().find(|s| s.start >= first.end && squeeze(s.condition) == squeeze(first.condition)) else {
            continue;
        };
        // the same block: the braces between them balance and never close it
        let between = &clean[first.end..second.start];
        let mut depth = 0i32;
        let balanced = between.iter().all(|&c| {
            depth += i32::from(c == '{') - i32::from(c == '}');
            depth >= 0
        }) && depth == 0;
        let reads_memory = condition.iter().any(|&c| c == '*' || c == '[');
        if !balanced || reads_memory || !harmless(&clean[first.then.0..first.then.1], condition, &locals)
            || !harmless(&clean[first.other.0..first.other.1], condition, &locals) || !harmless(between, condition, &locals)
        {
            continue;
        }
        // a local whose address is taken can change through any store, so the condition must not mention one
        let exposed = finditer(&re(IDENT), condition, 0, condition.len())
            .iter()
            .any(|m| re(&format!(r"(?<![&\w)\]])(?&)\s*{}\b", st(&condition[m[0].unwrap()..m[1].unwrap()]))).search(part.body(), 0).is_some());
        if exposed {
            continue;
        }
        let text = |a: usize, b: usize| st(&source[a..b]).trim_matches('\n').trim_end().to_string();
        let middle = text(first.end, second.start);
        let line = clean[..first.start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = source[line..first.start].iter().take_while(|c| c.is_whitespace()).collect();
        let arm = |a: (usize, usize), b: (usize, usize)| {
            let deeper = middle.lines().map(|l| if l.is_empty() { String::new() } else { format!("    {l}") }).collect::<Vec<_>>().join("\n");
            [text(a.0, a.1), deeper, text(b.0, b.1)].into_iter().filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n")
        };
        let merged = format!(
            "if ({}) {{\n{}\n{indent}}} else {{\n{}\n{indent}}}",
            text(first.condition.0, first.condition.1),
            arm(first.then, second.then),
            arm(first.other, second.other)
        );
        out.push((cs("same_condition_if_merge"), edit(source, &[(first.start, second.end, cs(&merged))])));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_condition_if_merge.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tests_of_one_flag_become_one_with_the_middle_in_both_arms() {
        let src = "extern u8 gMirror;\nextern s32 gCount;\nvoid f(s32 k) {\n    s32 a[3];\n    s32 base;\n\n    if (gMirror == 0) {\n        a[0] = k;\n    } else {\n        a[0] = -k;\n    }\n    if (gCount >= 2) {\n        base = 1;\n    } else {\n        base = 2;\n    }\n    if (gMirror == 0) {\n        a[1] = base;\n    } else {\n        a[1] = -base;\n    }\n    g(a);\n}\n";
        let got = variants(&cs(src), &cs("f"));
        assert_eq!(got.len(), 1);
        let text = st(&got[0].1);
        assert_eq!(text.matches("if (gMirror == 0)").count(), 1, "{text}");
        assert_eq!(text.matches("if (gCount >= 2)").count(), 2, "{text}");
        for unsafe_middle in ["gMirror = 1;", "h();", "*p = 1;"] {
            let changed = src.replace("    if (gCount >= 2) {", &format!("    {unsafe_middle}\n    if (gCount >= 2) {{"));
            assert!(variants(&cs(&changed), &cs("f")).is_empty(), "{unsafe_middle}");
        }
    }
}
