//! measured_loop_search_target.py: a measured invariant sum staged inside a nonempty linked-list search.
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::wave5_l_util::{answer, esc, rows, Text};
use super::cs;
use std::collections::BTreeSet;

const REG: &str = r"\$[a-z0-9]+";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `'\n'.join(' '.join(line.split()) for line in lines if line)`.
fn collapse(lines: Vec<&Text>) -> Text {
    let mut out: Text = vec![];
    let mut first = true;
    for l in lines.into_iter().filter(|l| !l.is_empty()) {
        if !first {
            out.push('\n');
        }
        first = false;
        let mut words = l.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty());
        if let Some(w) = words.next() {
            out.extend_from_slice(w);
        }
        for w in words {
            out.push(' ');
            out.extend_from_slice(w);
        }
    }
    out
}

/// `variants(source, name, header, rows)`: at most one `('measured_loop_search_target', text)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Option<Vec<(String, Text)>> {
    let target = collapse(rows.iter().map(|r| &r.1).collect());
    let candidate = collapse(rows.iter().map(|r| &r.2).collect());
    let t_re = re(&format!(
        r"beqz (?P<node>{REG}), [^\n]+\nnop\naddu (?P<sum>{REG}), (?P<a>{REG}), (?P<b>{REG})\nlw (?P<tmp>{REG}), [^\n]+\((?P=node)\)\nlw (?P<value>{REG}), [^\n]+\((?P=tmp)\)\nbeq (?P=value), (?P=sum), [^\n]+"
    ));
    let c_re = re(&format!(
        r"beqz (?P<node>{REG}), [^\n]+\nnop\nlw (?P<tmp>{REG}), [^\n]+\((?P=node)\)\nlw (?P<value>{REG}), [^\n]+\((?P=tmp)\)\naddu (?P<sum>{REG}), (?P<a>{REG}), (?P<b>{REG})\nbeq (?P=value), (?P=sum), [^\n]+"
    ));
    let (Some(t), Some(c)) = (t_re.search(&target, 0), c_re.search(&candidate, 0)) else { return Some(vec![]) };
    // target groups: node1 sum2 a3 b4 tmp5 value6; candidate: node1 tmp2 value3 sum4 a5 b6
    if (group(&target, &t, 3), group(&target, &t, 4)) != (group(&candidate, &c, 5), group(&candidate, &c, 6)) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    let mut scalars: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        let ty = d.type_(&part);
        if ty == cs("s32").as_slice() || ty == cs("u32").as_slice() || ty == cs("int").as_slice() {
            let n = d.name(&part).to_vec();
            scalars.retain(|(k, _)| *k != n);
            scalars.push((n, ty.to_vec()));
        }
    }
    let scalar = |n: &[char]| scalars.iter().find(|(k, _)| k.as_slice() == n).map(|(_, v)| v.clone());
    let guard = re(&format!(r"if\s*\(\s*(?P<node>{IDENT})\s*!=\s*NULL\s*\)\s*\{{\s*(?P<label>{IDENT})\s*:"));
    let clean = &part.clean;
    let all = cat(&[source, &cs("\n"), header]);
    for lp in finditer(&guard, clean, part.opening + 1, part.end) {
        let (ls, le) = span(&lp, 0);
        let opening = (ls..le).find(|&k| clean[k] == '{').expect("the guard has a brace");
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        let loop_body = &clean[le..end - 1];
        let label = esc(group(clean, &lp, 2));
        let goto = re(&format!(r"\bgoto\s+{label}\s*;"));
        if goto.find_all(loop_body).len() != 1 || goto.find_all(part.body()).len() != 1 {
            continue;
        }
        let mut names: BTreeSet<Text> = BTreeSet::new();
        for m in re(&format!(r"\b({IDENT})\s*\(")).find_all(loop_body) {
            names.insert(group(loop_body, &m, 1).to_vec());
        }
        names.remove(&cs("if"));
        names.remove(&cs("M2C_FIELD"));
        if !names.is_empty() {
            continue;
        }
        let sums = re(&format!(r"\(\s*(?P<a>{IDENT})\s*\+\s*(?P<b>{IDENT})\s*\)")).find_all(loop_body);
        if sums.len() != 1 {
            continue;
        }
        let hit = &sums[0];
        let (a, b) = (group(loop_body, hit, 1), group(loop_body, hit, 2));
        let (Some(ta), Some(tb)) = (scalar(a), scalar(b)) else { continue };
        if a == b {
            continue;
        }
        if [a, b].iter().any(|x| re_m(&format!(r"^\s*#\s*define\s+{}\b", esc(x))).search(&all, 0).is_some()) {
            continue;
        }
        if [a, b].iter().any(|x| {
            let x = esc(x);
            re(&format!(r"(?:\b{x}\s*(?:[+*/%&|^\-]?=|\+\+|--)|(?:\+\+|--)\s*{x}\b)")).search(loop_body, 0).is_some()
        }) {
            continue;
        }
        let (ea, eb) = (esc(a), esc(b));
        if re(&format!(r"\bif\s*\([^;{{}}]*!=\s*\(\s*{ea}\s*\+\s*{eb}\s*\)")).search(loop_body, 0).is_none() {
            continue;
        }
        let tmp = "__repair_search_target";
        if re(&format!(r"\b{tmp}\b")).search(&all, 0).is_some() {
            continue;
        }
        let typ = if ta == cs("u32") || tb == cs("u32") { "u32" } else { "s32" };
        let offset = le + hit[0].unwrap();
        let hit_len = hit[1].unwrap() - hit[0].unwrap();
        let label_at = span(&lp, 2).0;
        let edits = vec![
            (part.opening + 1, part.opening + 1, cs(&format!("\n    {typ} {tmp};"))),
            (label_at, label_at, cat(&[&cs(tmp), &cs(" = "), a, &cs(" + "), b, &cs(";\n")])),
            (offset, offset + hit_len, cs(tmp)),
        ];
        return Some(vec![("measured_loop_search_target".to_string(), edit(source, &edits))]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_loop_search_target.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows(a[3])))),
        _ => None,
    }
}
