//! loop_guard_counter_compare.py: a loop's entry guard written as the compare its own counter makes. Complete;
//! `variants` is `None` (Python raises IndexError) only when the guard's whitespace runs off the end of the text.
use super::disjoint_local_merge_repairs::text_order as merges;
use super::frame_padding_repairs::drop_variants as padding_drops;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re};
use super::wave3_m_util::span;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "loop_guard_counter_compare";
const LIMIT: usize = 6;

fn kind_re() -> String {
    format!(r"(?:(?:unsigned|signed)\s+)?(?:(?:long|short)\s+)?{IDENT}")
}

fn esc(n: &[char]) -> String {
    escape(n).iter().collect()
}

fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_space = false;
    for &c in t {
        if py_isspace(c) {
            if !in_space { out.push(' '); }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    while out.last() == Some(&' ') { out.pop(); }
    while out.first() == Some(&' ') { out.remove(0); }
    out
}

fn declared(part: &View, name: &[char]) -> Text {
    let r = re(&format!(r"(?:^|[;{{}}])\s*({})\s+{}\s*;", kind_re(), esc(name)));
    let hay = &part.clean[(part.opening + 1).min(part.clean.len())..part.end.min(part.clean.len())];
    match r.search(hay, 0) {
        Some(m) => squash(group(hay, &m, 1)),
        None => vec![],
    }
}

fn unsigned_kind(kind: &[char]) -> bool {
    re(r"unsigned\b|u(?:8|16|32|64)$").match_at(kind, 0).is_some()
}

fn global_declared(source: &[char], name: &[char]) -> Text {
    let r = re(&format!(r"(?:^|[;{{}}])\s*(?:extern\s+)?({})\s+{}\s*;", kind_re(), esc(name)));
    match r.search(source, 0) {
        Some(m) => squash(group(source, &m, 1)),
        None => vec![],
    }
}

/// `variants(source, name, header='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut result: Vec<Text> = vec![];
    let mut edits = vec![];
    let guard_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*(!=|>)\s*0\s*\)"));
    for guard in finditer(&guard_re, clean, part.opening, part.end) {
        let count = group(clean, &guard, 1).to_vec();
        let op = group(clean, &guard, 2);
        let (gs, ge) = span(&guard, 0);
        let mut kind = declared(&part, &count);
        if kind.is_empty() {
            kind = global_declared(&source[..part.opening], &count);
        }
        if kind.is_empty() || (op == ['!', '='] && !unsigned_kind(&kind)) {
            continue;
        }
        let mut brace = ge;
        while py_isspace(*clean.get(brace)?) {
            brace += 1;
        }
        if *clean.get(brace)? != '{' { continue; }
        let Some(stop) = close(clean, brace, '{', '}') else { continue };
        let block = &clean[brace..stop];
        let before = &clean[part.opening..gs];
        let zero_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*0\s*;"));
        for zero in zero_re.find_all(before) {
            let counter = group(before, &zero, 1).to_vec();
            if counter == count || declared(&part, &counter).is_empty() { continue; }
            let c = esc(&counter);
            let n = esc(&count);
            let loop_re = re(&format!(r"\b(?:while|if)\s*\(\s*{c}\s*<\s*(?:\(\s*\w+\s*\)\s*)?{n}\s*\)(?:\s*goto\b|\s*;|\s*\{{)"));
            if loop_re.search(block, 0).is_none() { continue; }
            let rest = &before[zero[1].unwrap()..];
            let w = re(&format!(
                r"(?<![\w.>]){c}\s*(?:[-+*/|&^%]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{c}\b|(?<![\w.>]){c}\s*(?:\+\+|--)"
            ));
            let addr = re(&format!(r"(?&)\s*{c}\b"));
            if w.search(rest, 0).is_some() || addr.search(&clean[part.opening..part.end], 0).is_some() { continue; }
            let mut rep = cs("if (");
            rep.extend_from_slice(&counter);
            rep.extend(cs(" < "));
            rep.extend_from_slice(&count);
            rep.push(')');
            let one = (gs, ge, rep);
            let changed = edit(source, &[one.clone()]);
            if !result.contains(&changed) {
                result.push(changed);
                edits.push(one);
            }
            break;
        }
        if result.len() >= LIMIT { break; }
    }
    let mut combined: Vec<Text> = vec![];
    for text in &result {
        combined.extend(merges(text, name).into_iter().map(|(_, c)| c).filter(|c| c != text));
    }
    // The frame slot is made per guard, so a function with several such loops needs every guard rewritten at once: no single
    // one scores better. The unused padding that stood in for the slots goes in one more child.
    if edits.len() > 1 {
        let everything = edit(source, &edits);
        let drops = padding_drops(&everything, name);
        combined.push(everything);
        combined.extend(drops.into_iter().map(|(_, c)| c));
    }
    Some(result.into_iter().chain(combined).filter(|t| t != source).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_counter_compare.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATCH: &str = "extern void g(int);\nvoid f(int n, int m)\n{\n    volatile u64 scratch[3];\n    s32 count;\n    s32 total;\n    s32 i;\n    count = n;\n    total = m;\n    i = 0;\n    if (count > 0) {\n    first: {\n            g(i);\n            i += 1;\n        }\n        if (i < count) goto first;\n    }\n    i = 0;\n    if (total > 0) {\n    second: {\n            g(i + 1);\n            i += 1;\n        }\n        if (i < total) goto second;\n    }\n}\n";

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).unwrap().into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn every_guard_is_one_child_and_the_padding_goes_in_another() {
        let all: Vec<String> = texts(LATCH).into_iter().filter(|t| t.contains("if (i < count) {") && t.contains("if (i < total) {")).collect();
        assert!(all.iter().any(|t| t.contains("scratch")), "{all:?}");
        assert!(all.iter().any(|t| !t.contains("scratch")), "{all:?}");
    }

    #[test]
    fn one_guard_has_no_child_for_all() {
        let one = LATCH.replace("if (total > 0)", "if (total > 1)");
        assert!(texts(&one).iter().all(|t| t.contains("if (total > 1)") && t.contains("scratch")));
    }
}
