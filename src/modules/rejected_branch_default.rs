//! rejected_branch_default.py: recover a small mode constant on the branches that actually use it.
//! Public: [`variants`]`(source, name, rows, header)`, `rows` being `[marker, target, candidate]` triples. Complete; a row that is not
//! three strings, a literal Python's `int` rejects, or a statement list `goto_structure_repairs.parse` rejects is handed back (`None`).
use super::goto_structure_repairs::{Arena, St};
use super::integer_repair_support::{edit, integer, locals_for, IDENT, NUMBER};
use super::operand_lifetime_repairs::{escaped, visible};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, Edit};
use super::wave21a_util::encode;
use super::wave3_m_util::{fullmatch, rfind_ch};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "rejected_branch_default";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

/// `_witnesses(rows)`: `(register digit, value)` pairs; `None` where Python raises.
fn witnesses(rows: &[[Text; 3]]) -> Option<BTreeSet<(Text, i128)>> {
    let target: Vec<(bool, &Text)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (r[0] != cs(" "), &r[1])).collect();
    let imm = format!(r"addiu \$s([0-7]), \$zero, ({NUMBER})");
    let mut first: Vec<((Text, i128), isize)> = vec![];
    let mut exits: Vec<((Text, i128), Vec<(isize, bool)>)> = vec![];
    for i in 0..target.len().saturating_sub(1) {
        let (branch, (different, slot)) = (target[i].1, target[i + 1]);
        let Some(m) = full(&imm, slot) else { continue };
        let key = (group(slot, &m, 1).to_vec(), integer(group(slot, &m, 2))?);
        let i = i as isize;
        if starts(branch, "bc1f ") {
            match first.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1 = i,
                None => first.push((key, i)),
            }
        } else if (starts(branch, "bnez ") || starts(branch, "bnel "))
            && i - first.iter().find(|(k, _)| *k == key).map_or(-100, |e| e.1) <= 56
        {
            match exits.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1.push((i, different)),
                None => exits.push((key, vec![(i, different)])),
            }
        }
    }
    Some(
        exits
            .into_iter()
            .filter(|(_, sites)| sites.windows(2).any(|w| {
                let d = w[1].0 - w[0].0;
                (3..=24).contains(&d) && (w[0].1 || w[1].1)
            }))
            .map(|(k, _)| k)
            .collect(),
    )
}

struct Shape {
    finish_first: usize,
    duplicate: usize,
    start: usize,
    end: usize,
    condition: Text,
}

fn text_of<'a>(part: &'a [char], s: &St) -> &'a [char] {
    slice(part, s.start, s.end)
}

/// `_shape(part, setup, mode, value)`; `Err` where `parse` raises.
fn shape(clean: &[char], part_end: usize, setup_end: usize, mode: &[char], value: &[char]) -> Result<Option<Shape>, ()> {
    let mut a = Arena::empty();
    let Some(outer) = a.statement(clean, setup_end, part_end).map_err(|_| ())? else { return Ok(None) };
    let o = &a.sts[outer];
    if o.kind != "if" { return Ok(None); }
    let (Some(then), Some(other)) = (o.then.clone(), o.other.clone()) else { return Ok(None) };
    if !then.block || !other.block { return Ok(None); }
    let true_side = &a.lists[then.list];
    let false_side = &a.lists[other.list];
    if true_side.is_empty() || false_side.len() < 2 { return Ok(None); }
    let first = &a.sts[true_side[0]];
    if full(&format!(r"{IDENT}\s*=(?!=)[^;]+;"), text_of(clean, first)).is_none() { return Ok(None); }
    let (duplicate, branch) = (&a.sts[false_side[false_side.len() - 2]], &a.sts[false_side[false_side.len() - 1]]);
    let mut want = mode.to_vec();
    want.extend(cs(" = "));
    want.extend_from_slice(value);
    want.push(';');
    if text_of(clean, duplicate) != &want[..] || branch.kind != "if" || branch.other.is_some() { return Ok(None); }
    let (start, end) = branch.cond.unwrap();
    let cond_text = slice(clean, start, end);
    let Some(condition) = full(&format!(r"\s*!\s*\(\s*({IDENT}\s*&\s*{IDENT})\s*\)\s*"), cond_text) else { return Ok(None) };
    let body = branch.then.clone().unwrap();
    if !body.block { return Ok(None); }
    let Some(following) = a.lists[body.list].iter().map(|&i| &a.sts[i]).find(|s| text_of(clean, s) == &want[..]) else { return Ok(None) };
    let m: String = mode.iter().collect();
    let word = re(&format!(r"\b{m}\b"));
    let escape = re_m(r"\b(?:goto|return|break|continue|case|default)\b|^[ \t]*\w+\s*:");
    let earlier = [
        slice(clean, o.start, then.open),
        slice(clean, then.open, then.close),
        slice(clean, other.open, duplicate.start),
        slice(clean, branch.start, body.open),
        slice(clean, body.open, following.start),
    ];
    if earlier.iter().any(|t| word.search(t, 0).is_some() || escape.search(t, 0).is_some()) { return Ok(None); }
    Ok(Some(Shape { finish_first: first.end, duplicate: duplicate.start, start, end, condition: group(cond_text, &condition, 1).to_vec() }))
}

/// `variants(source, name, rows, *, header='')`.
pub fn variants(source: &[char], name: &[char], rows: &[[Text; 3]], header: &[char]) -> Option<Vec<(String, Text)>> {
    let witnesses = witnesses(rows)?;
    let vis = if witnesses.is_empty() { None } else { visible(source, name, header) };
    let Some((part, context)) = vis else { return Some(vec![]) };
    if re(r"\btypedef\b[^;\n]*\bvolatile\b[^;\n]*\bs32\s*;").search(&context, 0).is_some() { return Some(vec![]); }
    let mut scope: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        let (n, t) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
        match scope.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => scope.push((n, t)),
        }
    }
    let setup_re = re_m(&format!(r"^[ \t]*(var_s([0-7])(?:_\d+)?)\s*=\s*({NUMBER})\s*;[ \t]*\n(?=[ \t]*if\s*\()"));
    let mut options: Vec<Text> = vec![];
    for setup in finditer(&setup_re, &part.clean, part.opening + 1, part.end) {
        let (mode, reg, value) = (group(&part.clean, &setup, 1), group(&part.clean, &setup, 2), group(&part.clean, &setup, 3));
        let (s0, s1) = (setup[0].unwrap(), setup[1].unwrap());
        let ty = scope.iter().find(|(k, _)| k == mode).map(|e| &e.1);
        if !witnesses.contains(&(reg.to_vec(), integer(value)?)) || !ty.is_some_and(|t| *t == cs("s32") || *t == cs("int")) || escaped(part.body(), mode) { continue; }
        let before = rstrip(slice(&part.clean, part.opening + 1, s0));
        if !before.last().is_some_and(|c| ";{}:".contains(*c)) { continue; }
        let Some(sh) = shape(&part.clean, part.end, s1, mode, value).ok()? else { continue };
        let mut seg = slice(source, s0, s1).to_vec();
        seg.extend_from_slice(slice(source, sh.duplicate, sh.end));
        if re(r"/[*/]|#").search(&seg, 0).is_some() { continue; }
        let mut names: Vec<String> = re(IDENT).find_all(&sh.condition).iter().map(|m| sh.condition[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect();
        names.push(mode.iter().collect());
        names.push("s32".into());
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{})\b", names.join("|"))).search(&context, 0).is_some() { continue; }
        let line_start = |p: usize| rfind_ch(source, '\n', 0, p).map_or(0, |x| x + 1);
        let pad = &source[line_start(sh.duplicate)..sh.duplicate];
        let true_pad = &source[line_start(sh.finish_first)..sh.finish_first];
        let mut assignment = mode.to_vec();
        assignment.extend(cs(" = "));
        assignment.extend_from_slice(value);
        assignment.push(';');
        let mut rep = cs("if (");
        rep.extend_from_slice(&sh.condition);
        rep.extend(cs(") {\n"));
        rep.extend_from_slice(pad);
        rep.extend(cs("  "));
        rep.extend_from_slice(&assignment);
        rep.push('\n');
        rep.extend_from_slice(pad);
        rep.extend(cs("}\n"));
        rep.extend_from_slice(pad);
        rep.extend(cs("else"));
        let mut mid = cs("\n");
        mid.extend(true_pad.iter().take_while(|c| **c == ' ' || **c == '\t'));
        mid.extend_from_slice(&assignment);
        let edits: Vec<Edit> = vec![(s0, s1, vec![]), (sh.finish_first, sh.finish_first, mid), (sh.duplicate, sh.end + 1, rep)];
        options.push(edit(source, &edits));
    }
    Some(if options.len() == 1 { vec![(FAMILY.to_string(), options.remove(0))] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, text};
    match name {
        "rejected_branch_default.variants" => {
            if a.len() < 3 || a.len() > 4 || a.iter().any(|x| *x == "none") || !a[2].starts_with('[') { return Some("ni".into()); }
            let header = if a.len() == 4 { text(a[3]) } else { vec![] };
            let mut rows: Vec<[Text; 3]> = vec![];
            for item in items(a[2]) {
                if !item.starts_with('[') { return Some("ni".into()); }
                let parts = items(item);
                if parts.len() != 3 || parts.iter().any(|p| p.starts_with('[')) { return Some("ni".into()); }
                rows.push([text(parts[0]), text(parts[1]), text(parts[2])]);
            }
            Some(match variants(&text(a[0]), &text(a[1]), &rows, &header) {
                Some(r) => encode(&r.iter().map(|(f, t)| (f.as_str(), t.clone())).collect::<Vec<_>>()),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
