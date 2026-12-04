//! constant_minuend_split.py: a constant minus a call's result plus a step, the constant kept in a local set before an
//! early return. Complete; `variants` answers `ni` where Python raises, and where an integer literal in the assembly
//! or source exceeds what `hand_found_support::number` reads (30 digits).
use super::arm_block_support::statements;
use super::hand_found_support::{blocks, declare, fresh, instructions, number};
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, group, re, re_m};
use super::wave3_m_util::{fullmatch, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "constant_minuend_split";
const HEAD_FAMILY: &str = "constant_minuend_head";
const LIMIT: usize = 4;
const WINDOW: usize = 8;

fn promoted(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "s32" | "int" | "long" | "s16" | "u16" | "s8" | "u8" | "short" | "unsigned short" | "char" | "unsigned char"
        | "signed char" | "M2C_UNK" => "s32",
        "u32" | "unsigned" | "unsigned int" | "unsigned long" => "u32",
        _ => return None,
    })
}

/// `number` where Python's `int()` raising `ValueError` means "skip" (`Ok(None)`); `Err` when only the width differs.
fn try_number(t: &[char]) -> Result<Option<i128>, ()> {
    match number(t) {
        Ok(v) => Ok(Some(v)),
        Err(()) if t.len() > 30 => Err(()),
        Err(()) => Ok(None),
    }
}

/// `evidence(asm)`: `(constant, step)` pairs the target builds after a call; `Err` where only 128-bit width differs.
pub fn evidence(asm: &[char]) -> Result<Vec<(i128, i128)>, ()> {
    let ops = instructions(asm);
    let mut found: Vec<(i128, i128)> = vec![];
    let s = |t: &Text| -> String { t.iter().collect() };
    for (index, (op, _)) in ops.iter().enumerate() {
        let op = s(op);
        if op != "jal" && op != "jalr" { continue; }
        let window: Vec<_> = ops.iter().skip(index + 1).take(WINDOW).collect();
        for (at, (op2, a2)) in window.iter().enumerate() {
            let op2 = s(op2);
            if !["addiu", "ori", "li"].contains(&op2.as_str()) || a2.len() < 2
                || (op2 != "li" && (a2.len() != 3 || s(&a2[1]) != "$zero")) { continue; }
            let Some(value) = try_number(a2.last().unwrap())? else { continue };
            for (later, (op3, a3)) in window.iter().enumerate().skip(at + 1) {
                if s(op3) != "subu" || a3.len() != 3 || a3[1] != a2[0] { continue; }
                for (op4, a4) in &window[..later] {
                    if s(op4) == "addiu" && a4.len() == 3 && a4[0] == a3[2] && s(&a4[1]) != "$zero" {
                        if let Some(step) = try_number(&a4[2])? {
                            if !found.contains(&(value, step)) { found.push((value, step)); }
                        }
                    }
                }
            }
        }
    }
    Ok(found)
}

fn prototypes(clean: &[char], upto: usize) -> Vec<(Text, &'static str)> {
    let mut found: Vec<(Text, &'static str)> = vec![];
    let hay = &clean[..upto.min(clean.len())];
    let r = re_m(&format!(r"^[ \t]*((?:unsigned\s+)?{IDENT}(?:\s+{IDENT})?)\s+({IDENT})\s*\([^;{{}}]*\)\s*;"));
    for m in r.find_all(hay) {
        let mut ret: String = String::new();
        for (i, w) in group(hay, &m, 1).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).enumerate() {
            if i > 0 { ret.push(' '); }
            ret.extend(w.iter());
        }
        if let Some(kind) = promoted(&ret) {
            let n = group(hay, &m, 2).to_vec();
            if let Some(e) = found.iter_mut().find(|e| e.0 == n) { e.1 = kind } else { found.push((n, kind)) }
        }
    }
    found
}

fn line_indent(source: &[char], at: usize) -> Text {
    let start = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn first_statement(clean: &[char], top: &[(usize, usize)]) -> Option<usize> {
    let decl = re(&format!(
        r"\s*(?:(?:unsigned|signed|const|struct|union)\s+)*{IDENT}(?:\s+{IDENT})*\s+\**\s*{IDENT}(?:\s*,\s*\**\s*{IDENT})*\s*;"
    ));
    let jump = re(r"\s*(?:return|goto|break|continue)\b");
    for &(a, b) in top {
        let text = &clean[a..b];
        if decl.match_at(text, 0).is_some() && jump.match_at(text, 0).is_none() { continue; }
        let lead = text.iter().take_while(|&&c| py_isspace(c)).count();
        return Some(a + lead);
    }
    None
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='', arch='mips', asm='')`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    if arch != cs("mips").as_slice() { return Some(vec![]); }
    let wanted = evidence(asm).ok()?;
    let part = if !wanted.is_empty() { view(source, name) } else { None };
    let Some(part) = part else { return Some(vec![]) };
    let clean = &part.clean;
    let top = statements(clean, part.opening as isize + 1, part.end as isize - 1)?;
    let if_re = re(r"if\b");
    let ret_re = re(r"\breturn\b");
    let early = top.iter().position(|&(a, b)| {
        let t = &clean[a..b];
        let lead = t.iter().take_while(|&&c| py_isspace(c)).count();
        if_re.match_at(&t[lead..], 0).is_some() && ret_re.search(t, 0).is_some()
    });
    let Some(early) = early else { return Some(vec![]) };
    let protos = prototypes(clean, part.opening);
    let mut taken: Vec<Text> = vec![];
    for t in [source, header] {
        for m in re(IDENT).find_all(t) { taken.push(group(t, &m, 0).to_vec()); }
    }
    let stmt = re(&format!(r"\s*(?:return\b|([^=;{{}}]+?)\s*=(?!=))\s*(-?{NUMBER})\s*-\s*\(\s*({IDENT})\s*\("));
    let mut children: Vec<(String, Text)> = vec![];
    for (lo, hi) in blocks(&part)? {
        for (a, b) in statements(clean, lo as isize, hi as isize)? {
            let Some(hit) = stmt.match_at(&clean[..b], a) else { continue };
            let callee = group(clean, &hit, 3).to_vec();
            let Some(kind) = protos.iter().find(|p| p.0 == callee).map(|p| p.1) else { continue };
            if a < top[early].1 { continue; }
            let closing = close_paren(clean, hit[1].unwrap() - 1).filter(|&c| c != 0);
            let Some(closing) = closing else { continue };
            let tail_text = &clean[closing..b];
            let Some(tail) = fullmatch(&[&cs(&format!(r"\s*([+-])\s*({NUMBER})\s*\)\s*;\s*"))], 0, tail_text) else { continue };
            let sign = group(tail_text, &tail, 1).to_vec();
            let k = group(tail_text, &tail, 2).to_vec();
            let step = number(&k).ok()? * if sign == ['-'] { -1 } else { 1 };
            let c_text = group(clean, &hit, 2).to_vec();
            if step == 0 || !wanted.contains(&(number(&c_text).ok()?, step)) { continue; }
            // _children
            let constant = fresh(&cs("minuend"), &taken, &cs("c"));
            let total = fresh(&cs("minuend"), &taken, &cs("sum"));
            let kind_t = cs(kind);
            let d1 = join(&[&kind_t, &cs(" "), &constant, &cs(";")]);
            let d2 = join(&[&kind_t, &cs(" "), &total, &cs(";")]);
            let declaration = declare(source, &part, &[d1, d2])?;
            let indent = line_indent(source, a);
            let lhs = super::wave3_m_util::grp(clean, &hit, 1);
            let head: Text = match lhs {
                None => cs("return "),
                Some(l) => { let mut t = super::wave3_m_util::strip(l).to_vec(); t.extend(cs(" = ")); t }
            };
            let call = &source[span(&hit, 3).0..closing];
            let replaced = (a, b, join(&[&total, &cs(" = "), call, &cs(" "), &sign, &cs(" "), &k, &cs(";\n"), &indent, &head, &constant, &cs(" - "), &total, &cs(";")]));
            let first = first_statement(clean, &top);
            for (family, at) in [(FAMILY, Some(top[early].0)), (HEAD_FAMILY, first)] {
                let Some(at) = at else { continue };
                if family == HEAD_FAMILY && at == top[early].0 { continue; }
                let spot = line_indent(source, at);
                let t = edit(source, &[declaration.clone(), (at, at, join(&[&constant, &cs(" = "), &c_text, &cs(";\n"), &spot])), replaced.clone()]);
                children.push((family.to_string(), t));
            }
        }
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for c in children {
        if !uniq.contains(&c) { uniq.push(c); }
    }
    uniq.truncate(LIMIT);
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_minuend_split.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
