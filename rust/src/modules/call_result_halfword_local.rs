//! call_result_halfword_local.py: a halfword call result held in a `u16` local and the sum around it staged.
//! Complete for every argument (the typed kernels answer as the pure-Python loops ported here).
use super::add_helper_operand_swap::helpers;
use super::csource::rfind_char;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, slice, slice_from, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const HOIST: &str = "call_result_halfword_local";
const STAGE: &str = "call_result_sum_stage";
const HELPER: &str = "call_result_sum_helper";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "return", "sizeof"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_kw(n: &[char]) -> bool {
    KEYWORDS.iter().any(|k| cs(k) == n)
}

fn statement_start(clean: &[char], at: usize, floor: usize) -> usize {
    let mut depth = 0i64;
    let mut pos = at;
    while pos > floor + 1 {
        pos -= 1;
        let c = clean[pos];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            depth -= 1;
        } else if depth <= 0 && ";{}".contains(c) {
            return pos + 1;
        }
    }
    floor + 1
}

fn outer_argument(clean: &[char], at: usize, skip: &[Text]) -> Option<(usize, usize)> {
    let mut depth = 0i64;
    let tail = re(&format!(r"({IDENT})\s*$"));
    for pos in (0..at).rev() {
        let c = clean[pos];
        if c == ')' {
            depth += 1;
        } else if c == '(' {
            if depth > 0 {
                depth -= 1;
                continue;
            }
            let prefix = &clean[..pos];
            let Some(name) = tail.search(prefix, 0) else { continue };
            let n = group(prefix, &name, 1);
            if skip.iter().any(|s| s == n) || is_kw(n) {
                continue;
            }
            return close_paren(clean, pos).map(|end| (pos + 1, end - 1));
        } else if ";{}".contains(c) {
            return None;
        }
    }
    None
}

fn top_plus(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i64, start);
    for at in start..end {
        let c = clean[at];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '+' && depth == 0 && clean[at.wrapping_sub(1).min(clean.len() - 1)] != '+' && clean.get(at + 1) != Some(&'+') {
            spans.push((begin, at));
            begin = at + 1;
        }
    }
    spans.push((begin, end));
    spans
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let adders: Vec<Text> = helpers(clean).into_iter().map(|h| h.0).collect();
    let mut pure: Vec<Text> = vec![];
    for m in re(&format!(r"\binline\b[^;{{}}]*?\b({IDENT})\s*\(")).find_all(clean) {
        pure.push(group(clean, &m, 1).to_vec());
    }
    pure.extend(adders.iter().cloned());
    let taken: Vec<Text> = re(IDENT).find_all(slice(clean, part.opening, part.end)).iter().map(|m| clean[part.opening + m[0].unwrap()..part.opening + m[1].unwrap()].to_vec()).collect();
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let occ = re(&format!(r"\(\s*\(\s*u16\s*\)\s*({IDENT}\s*\([^()]*\))\s*\)"));
    let (mut out, mut hoists): (Vec<(String, Text)>, Vec<(String, Text)>) = (vec![], vec![]);
    for m in finditer(&occ, clean, part.opening, part.end) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let start = statement_start(clean, ms, part.opening);
        let mut at = start;
        while at < ms && py_isspace(clean[at]) {
            at += 1;
        }
        let statement = slice(clean, at, ms);
        if re(r"\b(?:else|do)\b").search(statement, 0).is_some()
            || re(r"\b(?:if|while|for|switch)\s*\(").find_all(statement).iter().any(|k| close_paren(clean, at + k[1].unwrap() - 1).unwrap_or(0) <= ms)
        {
            continue;
        }
        if call_re.find_all(statement).iter().any(|c| {
            let n = group(statement, c, 1);
            !pure.iter().any(|p| p == n) && !is_kw(n) && close_paren(clean, at + c[1].unwrap() - 1).unwrap_or(0) <= ms
        }) {
            continue;
        }
        let mut n = 0;
        let tag = |n: usize| if n == 0 { String::new() } else { n.to_string() };
        while taken.contains(&cs(&format!("temp_call{}", tag(n)))) {
            n += 1;
        }
        let (local, offset) = (format!("temp_call{}", tag(n)), format!("temp_sum{}", tag(n)));
        let ls = (rfind_char(clean, '\n', at) + 1) as usize;
        let rest = slice_from(source, ls);
        let indent = rest[..rest.iter().take_while(|&&c| c == ' ' || c == '\t').count()].to_vec();
        let call = slice(source, m[2].unwrap(), m[3].unwrap());
        let mut hoist = cs(&format!("{local} = "));
        hoist.extend_from_slice(call);
        hoist.extend(cs(";\n"));
        hoist.extend_from_slice(&indent);
        let top = part.opening + 1;
        hoists.push((HOIST.to_string(), edit(source, &[(top, top, cs(&format!("\n  u16 {local};"))), (ms, me, cs(&local)), (at, at, hoist.clone())])));
        let spans = match outer_argument(clean, ms, &pure) {
            Some((a, b)) => top_plus(clean, a, b),
            None => vec![],
        };
        let holds: Vec<usize> = spans.iter().enumerate().filter(|(_, &(a, b))| a <= ms && me <= b).map(|(k, _)| k).collect();
        if spans.len() != 2 || holds.len() != 1 {
            continue;
        }
        let (held_a, held_b) = spans[holds[0]];
        let (other_a, other_b) = spans[1 - holds[0]];
        if call_re.find_all(slice(clean, other_a, other_b)).iter().any(|c| {
            let n = group(slice(clean, other_a, other_b), c, 1);
            !pure.iter().any(|p| p == n)
        }) {
            continue;
        }
        let mut held_t = slice(source, held_a, ms).to_vec();
        held_t.extend(cs(&local));
        held_t.extend_from_slice(slice(source, me, held_b));
        let held = st(super::csource::strip(&held_t));
        let addend = st(super::csource::strip(slice(source, other_a, other_b)));
        let mut stage = hoist.clone();
        stage.extend(cs(&format!("{offset} = {addend};\n")));
        stage.extend_from_slice(&indent);
        let declare: Edit = (top, top, cs(&format!("\n  u16 {local};\n  s32 {offset};")));
        let first = (spans[0].0, spans[1].1);
        let base: Vec<Edit> = vec![declare, (at, at, stage)];
        let mut sums: Vec<(&str, String)> = vec![(STAGE, if holds[0] == 0 { format!("{held} + {offset}") } else { format!("{offset} + {held}") })];
        if let Some(a0) = adders.first() {
            let a = st(a0);
            sums.push((HELPER, format!("{a}({held}, {offset})")));
            sums.push((HELPER, format!("{a}({offset}, {held})")));
        }
        for (family, t) in sums {
            let mut edits = base.clone();
            edits.push((first.0, first.1, cs(&t)));
            out.push((family.to_string(), edit(source, &edits)));
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut result = vec![];
    out.extend(hoists);
    for (family, t) in out {
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            result.push((family, t));
        }
    }
    let _ = escape;
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_halfword_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => Some("ni".to_string()),
    }
}
