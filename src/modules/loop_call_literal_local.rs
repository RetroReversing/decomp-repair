//! A literal argument a loop's calls pass, held in an `s16` local set at the top: GCC 2.7.2 copies the local's
//! sign extension into a pseudo, loop.c moves it to the preheader and cse folds it to the literal there, so the target
//! keeps `li $s5, K` (or `lui $s2, K` + `sra`) in a saved register (1081 -> 0). Calls outside loops keep the literal.
//! A rule can't tell a call inside a loop from one outside it.

use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_call_literal_local",
    families: &["loop_call_literal_local"],
    needs: &["source", "name"],
    order: 2004,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_call_literal_local";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// `K`, or m2c's `0xA50000 >> 0x10`.
fn value(text: &str) -> Option<i64> {
    match text.split_once(">>") {
        Some((a, b)) => Some(number(a)? >> number(b)?.clamp(0, 31)),
        None => number(text),
    }
}

/// The arguments of the call whose `(` is at `open`, as spans.
fn arguments(clean: &[char], open: usize, stop: usize) -> Vec<(usize, usize)> {
    let (mut depth, mut from, mut out) = (0, open + 1, vec![]);
    for i in open + 1..stop - 1 {
        match clean[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push((from, i));
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push((from, stop - 1));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let region = slice(clean, lo, hi);
    let head = re(r"\b(?:for\s*\([^;{}]*;[^;{}]*;[^{}]*?\)|while\s*\([^{};]*\)|do)\s*\{");
    let loops: Vec<(usize, usize)> = finditer(&head, region, 0, region.len())
        .iter()
        .filter_map(|m| {
            let open = lo + m[1]? - 1;
            Some((open, close(clean, open, '{', '}')?))
        })
        .collect();
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    // (callee, position, value) -> argument spans inside loops
    let mut groups: Vec<((String, usize, i64), Vec<(usize, usize)>)> = vec![];
    for m in finditer(&call, region, 0, region.len()) {
        let callee = st(group(region, &m, 1));
        if ["if", "for", "while", "switch", "sizeof", "return", "__typeof__", "M2C_FIELD"].contains(&callee.as_str()) {
            continue;
        }
        let Some(open) = m[1].map(|b| lo + b - 1) else { continue };
        if !loops.iter().any(|&(a, b)| a < open && open < b) {
            continue;
        }
        let Some(stop) = close(clean, open, '(', ')') else { continue };
        for (position, (a, b)) in arguments(clean, open, stop).into_iter().enumerate() {
            let Some(v) = value(&st(&clean[a..b])) else { continue };
            if !(-0x8000..0x8000).contains(&v) || v == 0 {
                continue;
            }
            let key = (callee.clone(), position, v);
            match groups.iter_mut().find(|g| g.0 == key) {
                Some(g) => g.1.push((a, b)),
                None => groups.push((key, vec![(a, b)])),
            }
        }
    }
    // Every loop call that passes the value, of any callee, then each callee's own.
    let mut choices: Vec<(i64, Vec<(usize, usize)>)> = vec![];
    for ((_, _, v), spans) in &groups {
        match choices.iter_mut().find(|c| c.0 == *v) {
            Some(c) => c.1.extend(spans),
            None => choices.push((*v, spans.clone())),
        }
    }
    choices.extend(groups.iter().map(|g| (g.0 .2, g.1.clone())));
    let mut result: Vec<(Text, Text)> = vec![];
    for (v, mut spans) in choices {
        spans.sort();
        let local = "argumentValue";
        let mut text = source[..lo].to_vec();
        text.extend(cs(&format!("\n    s16 {local};")));
        // The assignment goes before the first statement, after the declarations.
        let declaration = re(&format!(r"^\s*(?:(?:unsigned|signed|struct|const|volatile)\s+)*{IDENT}(?:\s*\*+\s*|\s+){IDENT}\s*(?:\[[^\]]*\]\s*)*;"));
        let mut first = lo;
        while let Some(d) = declaration.match_at(slice(clean, first, hi), 0) {
            let end = first + d[1].unwrap();
            if st(&clean[first..end]).trim_start().starts_with("return") {
                break;
            }
            first = end;
        }
        text.extend_from_slice(&source[lo..first]);
        text.extend(cs(&format!("\n    {local} = {v};")));
        let mut at = first;
        for (a, b) in spans {
            let lead = source[a..b].iter().take_while(|c| c.is_whitespace()).count();
            text.extend_from_slice(&source[at..a + lead]);
            text.extend(cs(local));
            at = b;
        }
        text.extend_from_slice(&source[at..]);
        if !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_call_literal_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_calls_pass_a_local_and_the_call_outside_keeps_the_literal() {
        let out = variants(&cs("void f(void) {\n    s32 i;\n    g(1, 0xA5);\n    for (i = 0; i < 8; i++) {\n        g(x(i, 0xA50000 >> 0x10), y);\n    }\n}\n"), &cs("f"));
        let text = st(&out[0].1);
        assert!(text.contains("s16 argumentValue;\n    s32 i;\n    argumentValue = 165;\n    g(1, 0xA5);") && text.contains("x(i, argumentValue)"), "{text}");
    }
}
