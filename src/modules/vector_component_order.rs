//! vector_component_order.py: restore the target order of three independent stack-vector updates.
//! Complete for every argument (no keep-Python domain); `asm` of `None` is read as empty.
use super::goto_structure_repairs::{paths, Arena};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, re, re_m, slice, py_int};
use super::vector_output_capture::{buffer_uses_are_reads_or_calls, local_array};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "vector_component_order";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";
const FPR: &str = r"\$f(?:[asvt]?\d+)";
const SAVED: &str = r"\$(?:fp|s[0-7])";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// `int(text, 0)` for the `NUMBER` pattern.
pub(crate) fn number(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') { py_int(t, 16) } else { py_int(t, 10) }
}

type Desired = Vec<(i128, (Text, &'static str))>;

fn target_order(rows: &[Text], memory: &[(i128, i128)], desired: &Desired) -> Vec<i128> {
    let control = re(r"(?:b\w*|j\w*|break|syscall)\b");
    let keep = format!(r"mfc1\s+({SAVED}),\s*({FPR})");
    let read = format!(r"lwc1\s+({FPR}),\s*({NUMBER})\(\$sp\)");
    let (keep, read) = (re(&format!(r"(?:{keep})\Z")), re(&format!(r"(?:{read})\Z")));
    let mtc1 = re(r"(?:mtc1\s+(\$\w+),\s*(\$f\w+))\Z");
    let arith = re(r"(?:(add|sub)\.s\s+(\$f\w+),\s*\2,\s*(\$f\w+))\Z");
    let written_re = re(r"(?:l[wd]c1|\w+\.[sdw])\s+(\$f\w+),");
    let mut loaded: Vec<(Text, i128)> = vec![];
    let mut held: Vec<(Text, Text)> = vec![];
    let mut computed: Vec<(Text, (Text, i128, &'static str))> = vec![];
    let mut ordered: Vec<i128> = vec![];
    fn put<T>(v: &mut Vec<(Text, T)>, k: Text, x: T) {
        if let Some(s) = v.iter_mut().find(|(n, _)| *n == k) { s.1 = x } else { v.push((k, x)) }
    }
    fn get<'a, T>(v: &'a [(Text, T)], k: &[char]) -> Option<&'a T> {
        v.iter().find(|(n, _)| n == k).map(|(_, x)| x)
    }
    for row in rows {
        if control.match_at(row, 0).is_some() {
            break;
        }
        if let Some(store) = keep.match_at(row, 0) {
            let (s1, s2) = (grp(row, &store, 1).unwrap(), grp(row, &store, 2).unwrap());
            if let Some((saved, component, operation)) = get(&computed, s2) {
                let want = desired.iter().find(|(k, _)| k == component).map(|(_, v)| v);
                if saved == s1 && want.is_some_and(|(a, b)| a == saved && b == operation) && !ordered.contains(component) {
                    ordered.push(*component);
                }
            }
        }
        let load = read.match_at(row, 0);
        let transfer = mtc1.match_at(row, 0);
        let math = arith.match_at(row, 0);
        let written = written_re.match_at(row, 0);
        let mut result = None;
        if let Some(m) = &math {
            let (op, d, s) = (grp(row, m, 1).unwrap(), grp(row, m, 2).unwrap(), grp(row, m, 3).unwrap());
            if let (Some(h), Some(l)) = (get(&held, d), get(&loaded, s)) {
                result = Some((h.clone(), *l, if op == ['a', 'd', 'd'] { "add" } else { "sub" }));
            }
        }
        let fpr: Option<Text> = if let Some(t) = &transfer {
            grp(row, t, 2).map(|x| x.to_vec())
        } else {
            written.as_ref().and_then(|w| grp(row, w, 1)).map(|x| x.to_vec())
        };
        if let Some(f) = fpr {
            loaded.retain(|(k, _)| *k != f);
            held.retain(|(k, _)| *k != f);
            computed.retain(|(k, _)| *k != f);
        }
        if let Some(l) = &load {
            if let Some(offset) = number(grp(row, l, 2).unwrap()) {
                if let Some((_, c)) = memory.iter().find(|(o, _)| *o == offset) {
                    put(&mut loaded, grp(row, l, 1).unwrap().to_vec(), *c);
                }
            }
        }
        if let Some(t) = &transfer {
            put(&mut held, grp(row, t, 2).unwrap().to_vec(), grp(row, t, 1).unwrap().to_vec());
        }
        if let (Some(r), Some(m)) = (result, &math) {
            put(&mut computed, grp(row, m, 2).unwrap().to_vec(), r);
        }
    }
    ordered
}

/// The statements' spans by component (insertion order) and the desired `{component: (saved, op)}`.
fn source_order(part: &View, arena: &Arena, buffer: &[char], siblings: &[usize]) -> Option<(Vec<(i128, (usize, usize))>, Desired)> {
    let update = re(&format!(r"(?:{}\s*\[\s*([012])\s*\])\Z", st(&escape(buffer))));
    let update_stmt = re(r"(?:(var_(?:s[0-7]|fp))\s*([+-])=\s*([^;]+);)\Z");
    let mut groups: Vec<(i128, (usize, usize))> = vec![];
    let mut operands: Vec<(Text, (i128, char))> = vec![];
    let mut pending: Option<(Text, usize)> = None;
    let clean = &part.clean;
    for &sid in siblings.iter().take(6) {
        let stmt = &arena.sts[sid];
        let text = slice(clean, stmt.start, stmt.end);
        let m = if stmt.kind == "simple" { update_stmt.match_at(text, 0) } else { None };
        let Some(m) = m else { break };
        let dest = grp(text, &m, 1).unwrap().to_vec();
        let op = grp(text, &m, 2).unwrap()[0];
        let rhs = super::wave3_m_util::strip(grp(text, &m, 3).unwrap());
        let Some(field) = update.match_at(rhs, 0) else {
            if op != '+' || pending.is_some() || fm(IDENT, rhs).is_none() {
                return None;
            }
            let ext = re(&format!(r"\bextern\s+(?:f32|float)\s+{}\s*;", st(rhs)));
            if ext.search(slice(clean, 0, part.opening), 0).is_none() {
                return None;
            }
            pending = Some((dest, stmt.start));
            continue;
        };
        let index = (grp(rhs, &field, 1).unwrap()[0] as u8 - b'0') as i128;
        if groups.iter().any(|(k, _)| *k == index)
            || operands.iter().any(|(k, _)| *k == dest)
            || pending.as_ref().is_some_and(|p| p.0 != dest)
        {
            return None;
        }
        groups.push((index, (pending.as_ref().map_or(stmt.start, |p| p.1), stmt.end)));
        operands.push((dest, (index, op)));
        pending = None;
        if groups.len() == 3 {
            break;
        }
    }
    if groups.len() != 3 {
        return None;
    }
    for (dest, _) in &operands {
        let d = st(dest);
        if re_m(&format!(r"^\s*(?:f32|float)\s+{d}\s*;")).search(part.body(), 0).is_none()
            || re(&format!(r"(?&)\s*\(*\s*{d}\b")).search(part.body(), 0).is_some()
        {
            return None;
        }
    }
    let desired: Desired = operands
        .iter()
        .map(|(dest, (index, op))| {
            let mut saved = cs("$");
            saved.extend_from_slice(&dest[4..]);
            (*index, (saved, if *op == '+' { "add" } else { "sub" }))
        })
        .collect();
    Some((groups, desired))
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let has = |n: &str| super::pattern_repairs::contains(asm, n);
    let part = if !asm.is_empty() && has("sub.s") && has("add.s") { view(source, name) } else { None };
    let Some(part) = part else { return vec![] };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let mut arena = Arena::empty();
    let Ok(root) = arena.parse(&part.clean, part.opening + 1, end - 1) else { return vec![] };
    let mut all = vec![];
    paths(&arena, root, &[], &mut all);
    let rows = instructions(asm);
    let call_re = re(&format!(r"(?P<name>{IDENT})\s*\(\s*(?P<buf>{IDENT}(?:\.{IDENT})?)\s*,"));
    let mut calls: Vec<(Text, Vec<(usize, Vec<super::goto_structure_repairs::TI>, Text)>)> = vec![];
    for (sid, trail) in &all {
        let stmt = &arena.sts[*sid];
        if stmt.kind != "simple" {
            continue;
        }
        let m = call_re.match_at(slice(&part.clean, 0, stmt.end), stmt.start);
        if let Some(m) = m {
            let (callee, buf) = (grp(&part.clean, &m, 1).unwrap().to_vec(), grp(&part.clean, &m, 2).unwrap().to_vec());
            if let Some(slot) = calls.iter_mut().find(|(n, _)| *n == callee) {
                slot.1.push((*sid, trail.clone(), buf));
            } else {
                calls.push((callee, vec![(*sid, trail.clone(), buf)]));
            }
        }
    }
    let argument = re(&format!(r"(?:addiu\s+\$a0,\s*\$sp,\s*({NUMBER}))\Z"));
    let mut choices = vec![];
    for (callee, sites) in &calls {
        let jal: Text = cs(&format!("jal {}", st(callee)));
        let targets: Vec<usize> = rows.iter().take(rows.len().saturating_sub(1)).enumerate().filter(|(_, r)| **r == jal).map(|(i, _)| i).collect();
        if targets.len() != sites.len() {
            continue;
        }
        for (target, (_, trail, buffer)) in targets.iter().zip(sites) {
            let Some(slot) = argument.match_at(&rows[target + 1], 0) else { continue };
            if !local_array(part.body(), buffer) || !buffer_uses_are_reads_or_calls(&part, callee, buffer) {
                continue;
            }
            let ti = trail.last().unwrap();
            let siblings = &arena.lists[ti.list];
            let Some((groups, desired)) = source_order(&part, &arena, buffer, &siblings[(ti.idx + 1).min(siblings.len())..]) else { continue };
            let Some(base) = number(grp(&rows[target + 1], &slot, 1).unwrap()) else { continue };
            let memory: Vec<(i128, i128)> = (0..3).map(|i| (base + 4 * i, i)).collect();
            let hi = (target + 27).min(rows.len());
            let order = target_order(&rows[(target + 2).min(hi)..hi], &memory, &desired);
            let keys: Vec<i128> = groups.iter().map(|g| g.0).collect();
            if order.len() != 3 || order == keys {
                continue;
            }
            let spans: Vec<(usize, usize)> = groups.iter().map(|g| g.1).collect();
            let separator = &source[spans[0].1..spans[1].0.max(spans[0].1)];
            let separator: Text = if spans[0].1 <= spans[1].0 { separator.to_vec() } else { vec![] };
            let mut text: Text = vec![];
            for (n, index) in order.iter().enumerate() {
                if n > 0 {
                    text.extend_from_slice(&separator);
                }
                let span = groups.iter().find(|(k, _)| k == index).unwrap().1;
                text.extend_from_slice(&source[span.0..span.1]);
            }
            choices.push((FAMILY.to_string(), edit(source, &[(spans[0].0, spans[2].1, text)])));
        }
    }
    choices.truncate(3);
    choices
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "vector_component_order.variants" => {
            let asm = if a[2] == "none" { vec![] } else { text(a[2]) };
            let r = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
