//! opposing_float_bounds_repairs.py: stage opposite float distances when the target computes both before a bound check.
//! Public: [`variants`]`(source, name, asm)`. Complete; a literal offset beyond `i128` is handed back (`Err`, answered `ni`).
use super::goto_structure_repairs::{indent_of, paths, Arena, TI};
use super::integer_repair_support::{edit, view, View, INTEGER};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, close_paren, finditer, group, py_int, re, re_m, slice};
use super::wave21a_util::encode;
use super::wave24a_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "opposing_float_bounds";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9]\d*)";
const F32: &str = r"(?:f32|float)";
const FPR: &str = r"\$f[astv]?\d+";

#[derive(Debug)]
pub struct Bail;

#[derive(Clone, PartialEq)]
struct Bound {
    center: Text,
    base: Text,
    offset: i128,
    limit: Text,
    field_at: usize,
    opening: usize,
    end: usize,
}

fn int0(t: &[char]) -> Result<i128, Bail> {
    let hex = t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X');
    if hex { py_int(&t[2..], 16) } else { py_int(t, 10) }.ok_or(Bail)
}

fn bound(part: &View, a: &Arena, id: usize) -> Result<Option<Bound>, Bail> {
    let s = &a.sts[id];
    if s.kind != "if" {
        return Ok(None);
    }
    let (start, stop) = s.cond.unwrap();
    let cond = slice(&part.clean, start, stop);
    let Some(begin) = re(r"\s*!\s*\(\s*\(").match_at(cond, 0) else { return Ok(None) };
    let opening = start + begin[1].unwrap() - 1;
    let Some(end) = close_paren(&part.clean, opening) else { return Ok(None) };
    let rest = slice(&part.clean, end, stop);
    let Some(limit) = fullmatch(r"\s*<=\s*(\d+\.\d+[fF])\s*\)\s*$", rest) else { return Ok(None) };
    let expression = slice(&part.clean, opening + 1, end - 1);
    let squeezed: Text = expression.iter().copied().filter(|&c| !(c == '(' || c == ')' || crate::scan::py_isspace(c))).collect();
    let operands: Vec<Text> = squeezed.split(|&c| c == '-').map(|x| x.to_vec()).collect();
    if operands.len() != 2 {
        return Ok(None);
    }
    for field_at in 0..2 {
        let field = fullmatch(&format!(r"\*{F32}\*char\*({IDENT})\+({NUMBER})"), &operands[field_at]);
        let center = &operands[1 - field_at];
        if let Some(f) = field {
            if fullmatch(IDENT, center).is_some() {
                return Ok(Some(Bound {
                    center: center.clone(),
                    base: group(&operands[field_at], &f, 1).to_vec(),
                    offset: int0(group(&operands[field_at], &f, 2))?,
                    limit: group(rest, &limit, 1).to_vec(),
                    field_at,
                    opening,
                    end,
                }));
            }
        }
    }
    Ok(None)
}

fn load(row: &[char]) -> Option<(Text, Text, Text)> {
    let m = fullmatch(&format!(r"lwc1\s+({FPR}),\s*({NUMBER})\((\$\w+)\)"), row)?;
    Some((group(row, &m, 1).to_vec(), group(row, &m, 2).to_vec(), group(row, &m, 3).to_vec()))
}

fn subtraction(rows: &[Text], index: usize, field: &[char], operand: usize) -> Option<(usize, Text, Text)> {
    for at in index + 1..(index + 9).min(rows.len()) {
        if let Some(l) = load(&rows[at]) {
            if l.0 == field {
                break;
            }
        }
        if let Some(m) = fullmatch(&format!(r"sub\.s\s+({FPR}),\s*({FPR}),\s*({FPR})"), &rows[at]) {
            if group(&rows[at], &m, 2 + operand) == field {
                return Some((at, group(&rows[at], &m, 1).to_vec(), group(&rows[at], &m, 3 - operand).to_vec()));
            }
        }
    }
    None
}

fn target_order(rows: &[Text], left: &Bound, right: &Bound) -> Result<Option<(Bound, Bound)>, Bail> {
    for (index, row) in rows.iter().enumerate() {
        let Some(first) = load(row) else { continue };
        let off = int0(&first.1)?;
        // by_offset: later entries override earlier ones when offsets are equal (never here: the caller checked)
        let a = if off == right.offset { right } else if off == left.offset { left } else { continue };
        let b = if std::ptr::eq(a, left) { right } else { left };
        let Some(delta_a) = subtraction(rows, index, &first.0, a.field_at) else { continue };
        for at in delta_a.0 + 1..(index + 11).min(rows.len()) {
            let Some(second) = load(&rows[at]) else { continue };
            if second.2 != first.2 || int0(&second.1)? != b.offset {
                continue;
            }
            let Some(delta_b) = subtraction(rows, at, &second.0, b.field_at) else { continue };
            if delta_b.1 == delta_a.1 || delta_b.2 != delta_a.2 {
                continue;
            }
            let lo = delta_b.0 + 1;
            let hi = (delta_b.0 + 35).min(rows.len());
            let mut comparisons: Vec<Text> = vec![];
            for later in rows.iter().take(hi).skip(lo) {
                if let Some(m) = fullmatch(&format!(r"c\.le\.s\s+({FPR}),\s*({FPR})"), later) {
                    comparisons.push(group(later, &m, 1).to_vec());
                }
            }
            if [&delta_a, &delta_b].iter().all(|d| comparisons.contains(&d.1)) {
                return Ok(Some((a.clone(), b.clone())));
            }
        }
    }
    Ok(None)
}

fn assignment(part: &View, a: &Arena, id: usize) -> Option<Text> {
    let s = &a.sts[id];
    if s.kind != "simple" {
        return None;
    }
    let t = slice(&part.clean, s.start, s.end);
    let m = re(&format!(r"\s*({IDENT})\s*=(?!=)")).match_at(t, 0)?;
    Some(group(t, &m, 1).to_vec())
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: Option<&[char]>) -> Result<Vec<(&'static str, Text)>, Bail> {
    let has = |w: &str| asm.is_some_and(|t| super::pattern_repairs::contains(t, w));
    let asm = match asm {
        Some(t) if !t.is_empty() && has("lwc1") && has("sub.s") => t,
        _ => return Ok(vec![]),
    };
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Ok(vec![]) };
    let mut a = Arena { sts: vec![], lists: vec![] };
    let Ok(root) = a.parse(&part.clean, part.opening + 1, end - 1) else { return Ok(vec![]) };
    let mut all: Vec<(usize, Vec<TI>)> = vec![];
    paths(&a, root, &[], &mut all);
    let mut bounds: Vec<(usize, Vec<TI>, Bound)> = vec![];
    for (id, trail) in &all {
        if let Some(b) = bound(&part, &a, *id)? {
            bounds.push((*id, trail.clone(), b));
        }
    }
    let rows = instructions(asm);
    let local_re = re_m(&format!(r"^[ \t]*(?:{INTEGER}|{F32})\s+({IDENT})\s*;"));
    let body = part.body();
    let locals_: BTreeSet<Text> = finditer(&local_re, body, 0, body.len()).iter().map(|m| group(body, m, 1).to_vec()).collect();
    for i in 0..bounds.len() {
        let (_, left_path, left) = &bounds[i];
        let last = left_path[left_path.len() - 1];
        let (parent, index) = (last.list, last.idx);
        for j in i + 1..bounds.len() {
            let (second, right_path, right) = &bounds[j];
            if right_path[right_path.len() - 1].list != parent
                || left.center != right.center
                || left.base != right.base
                || left.offset == right.offset
                || left.limit != right.limit
                || left.field_at == right.field_at
            {
                continue;
            }
            let (center, base) = (&left.center, &left.base);
            let decl_re = re_m(&format!(r"^[ \t]*({F32})\s+{}\s*;", esc(center)));
            let declaration = finditer(&decl_re, body, 0, body.len());
            if declaration.len() != 1 {
                continue;
            }
            let decl_type = group(body, &declaration[0], 1).to_vec();
            let Some(anchor) = a.lists[parent][..index].iter().rev().copied().find(|&s| assignment(&part, &a, s).as_ref() == Some(center)) else { continue };
            let between = slice(&part.clean, a.sts[anchor].end, a.sts[*second].start);
            let calls = finditer(&re(&format!(r"\b({IDENT})\s*\(")), between, 0, between.len());
            if calls.iter().any(|m| group(between, m, 1) != cs("if").as_slice()) {
                continue;
            }
            let mut safe = locals_.clone();
            safe.remove(center);
            safe.remove(base);
            let blocked = all.iter().any(|(sid, _)| {
                let s = &a.sts[*sid];
                a.sts[anchor].end <= s.start
                    && s.start < a.sts[*second].start
                    && (s.kind == "label"
                        || s.kind == "case"
                        || (s.kind == "simple" && !assignment(&part, &a, *sid).is_some_and(|n| safe.contains(&n))))
            });
            if blocked {
                continue;
            }
            let Some(ordered) = target_order(&rows, left, right)? else { continue };
            let mut names: Vec<Text> = vec![cs("repair_upper_delta"), cs("repair_lower_delta")];
            for n in names.iter_mut() {
                while re(&format!(r"\b{}\b", esc(n))).search(&part.clean, 0).is_some() {
                    n.push('_');
                }
            }
            let indentation = indent_of(source, a.sts[anchor].start);
            let mut declarations = vec!['\n'];
            for label in &names {
                declarations.extend(cs("    "));
                declarations.extend_from_slice(&decl_type);
                declarations.push(' ');
                declarations.extend_from_slice(label);
                declarations.extend(cs(";\n"));
            }
            let mut initialization: Text = vec![];
            let two = [&ordered.0, &ordered.1];
            for b in two {
                initialization.push('\n');
                initialization.extend_from_slice(&indentation);
                initialization.extend_from_slice(&names[b.field_at]);
                initialization.extend(cs(" = "));
                initialization.extend_from_slice(slice(source, b.opening, b.end));
                initialization.push(';');
            }
            let mut changes = vec![(part.opening + 1, part.opening + 1, declarations), (a.sts[anchor].end, a.sts[anchor].end, initialization)];
            for b in two {
                changes.push((b.opening, b.end, names[b.field_at].clone()));
            }
            return Ok(vec![(FAMILY, edit(source, &changes))]);
        }
    }
    Ok(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "opposing_float_bounds_repairs.variants" => {
            if a.len() != 3 || a[0] == "none" || a[1] == "none" {
                return Some("ni".into());
            }
            let asm = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(match variants(&text(a[0]), &text(a[1]), asm.as_deref()) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
