//! measured_kmc_stack_pointer.py: pair a measured pointer spill rewrite with nearby C scheduling scopes.
//! Domain: `rows` are (kind, old, new) triples of str; an immediate or an array size that Python's `int(..., 0)` rejects
//! (a decimal with a leading zero) or that is over 2^100 makes `variants` answer `None` (keep the Python).
use super::csource::{blank, find, splitlines, splitlines_keep, strip};
use super::wave3_m_util::{fullmatch, grp, int0, join, rstrip, span};
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::HashMap;

const FAMILY: &str = "measured_kmc_stack_pointer_scope";
const IMM: &str = r"(?:0x[0-9a-fA-F]+|[0-9]+)";
const DECL: &str = r"(\w+)(?:\s+(volatile))?\s*(\*)?\s*(volatile\s+)?\s*(\w+)(?:\[(\d+)\])?;";

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn re(p: &str, flags: u32) -> Regex { rx(&[&cs(p)], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn num(t: &[char]) -> Result<i128, ()> {
    match int0(t) { Ok(Some(v)) if v <= 1u128 << 100 => Ok(v as i128), _ => Err(()) }
}
fn fm(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(p)], 0, t) }

/// `_slot(rows)`: (address, spill, reloads) or None.
fn slot(rows: &[Row]) -> Result<Option<(i128, i128, usize)>, ()> {
    let changed: Vec<usize> = rows.iter().enumerate().filter(|(_, r)| r.0 != [' ']).map(|(i, _)| i).collect();
    if changed.len() != 2 || changed[1] != changed[0] + 1 { return Ok(None); }
    let (i, j) = (changed[0], changed[1]);
    let addr = format!(r"addiu (\$\w+), \$sp, ({IMM})");
    let stor = format!(r"sw (\$\w+), ({IMM})\(\$sp\)");
    let (t, c) = (fm(&addr, &rows[i].1), fm(&addr, &rows[i].2));
    let (s, o) = (fm(&stor, &rows[j].1), fm(&stor, &rows[j].2));
    let (Some(t), Some(c), Some(s), Some(o)) = (t, c, s, o) else { return Ok(None) };
    let g = |text: &[char], m: &Vec<Option<usize>>, n| grp(text, m, n).unwrap().to_vec();
    let (t1, t2) = (g(&rows[i].1, &t, 1), g(&rows[i].1, &t, 2));
    let (c1, c2) = (g(&rows[i].2, &c, 1), g(&rows[i].2, &c, 2));
    let (s1, s2) = (g(&rows[j].1, &s, 1), g(&rows[j].1, &s, 2));
    let (o1, o2) = (g(&rows[j].2, &o, 1), g(&rows[j].2, &o, 2));
    if t1 != s1 || c1 != o1 || t1 == c1 || t2 != c2 || s2 != o2 { return Ok(None); }
    let tail = cs(&format!(", {}($sp)", st(&s2)));
    let accesses: Vec<&Text> = rows[j + 1..].iter().map(|r| &r.1).filter(|op| op.ends_with(&tail)).collect();
    if accesses.len() < 2 || accesses.iter().any(|op| !op.starts_with(&cs("lw "))) { return Ok(None); }
    Ok(Some((num(&t2)?, num(&s2)?, accesses.len())))
}

/// `_layout(members)`: (fields name -> (offset, type or None), size) or None.
fn layout(members: &[char]) -> Result<Option<(HashMap<Text, (i128, Option<Text>)>, i128)>, ()> {
    let mut offset: i128 = 0;
    let mut fields = HashMap::new();
    for line in splitlines(members) {
        let line = strip(line);
        if line.is_empty() { continue; }
        let Some(f) = fm(DECL, line) else { return Ok(None) };
        let ty = grp(line, &f, 1).unwrap();
        let width: i128 = if grp(line, &f, 3).is_some() { 4 } else {
            match st(ty).as_str() { "s8" | "u8" => 1, "s16" | "u16" => 2, "s32" | "u32" | "f32" | "float" | "int" => 4, _ => 0 }
        };
        if width == 0 { return Ok(None); }
        offset = (offset + width - 1) / width * width;
        let dim = grp(line, &f, 6);
        let kind = if grp(line, &f, 3).is_some() || dim.is_some() { None } else { Some(ty.to_vec()) };
        fields.insert(grp(line, &f, 5).unwrap().to_vec(), (offset, kind));
        let count = match dim { Some(d) => num(d)?, None => 1 };
        offset += width * count;
    }
    Ok(Some((fields, (offset + 3) / 4 * 4)))
}

fn has_word(w: &str, text: &[char]) -> bool { re(&format!(r"\b{w}\b"), 0).search(text, 0).is_some() }

/// `variants(source, name, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let slot = slot(rows).ok()?;
    let span_ = find(source, name);
    let (Some((address, spill, reloads)), Some(sp)) = (slot, span_) else { return Some(vec![]) };
    let body = &source[sp.0.min(source.len())..sp.1.min(source.len())];
    let clean = blank(body);
    let mut choices: Vec<(Text, Text)> = vec![];
    let groups = re(r"(?ms)^    struct \{\n([^{}]+)^    \} (\w+);", 0).find_all(&clean);
    for group in groups {
        let gend = group[1].unwrap();
        let Some((fields, size)) = layout(grp(&clean, &group, 1).unwrap()).ok()? else { continue };
        let obj = st(grp(&clean, &group, 2).unwrap());
        let rest = &clean[gend..];
        for assignment in re(&format!(r"(?m)^( +)(\w+) = &{obj}\.(\w+);$"), 0).find_all(rest) {
            let indent = st(grp(rest, &assignment, 1).unwrap());
            let pointer = st(grp(rest, &assignment, 2).unwrap());
            let field = grp(rest, &assignment, 3).unwrap().to_vec();
            let Some((field_offset, field_type)) = fields.get(&field).cloned() else { continue };
            let gap = spill - (address - field_offset + size);
            let decl = re(&format!(r"(?m)^    (\w+) \*{pointer};\n"), 0).search(rest, 0);
            let Some(decl) = decl else { continue };
            let dtype = grp(rest, &decl, 1).unwrap().to_vec();
            if Some(&dtype) != field_type.as_ref() || gap < 0 || gap > 16 || gap % 4 != 0 { continue; }
            let (start, end) = (gend + assignment[0].unwrap(), gend + assignment[1].unwrap());
            let (decl_start, decl_end) = (gend + decl[0].unwrap(), gend + decl[1].unwrap());
            let occurrences = re(&format!(r"\b{pointer}\b"), 0).find_all(&clean).len();
            if occurrences != reloads + 2 && occurrences != reloads + 3 { continue; }
            if has_word(&pointer, &clean[decl_end.min(start)..start]) && decl_end <= start { continue; }
            let tail0 = &body[end..];
            let duplicate = re(&format!(r"(?m)^( +)(\w+\([^;\n]*), {pointer}, {pointer}\);$"), 0);
            let dups = duplicate.find_all(tail0).len();
            if occurrences != reloads + 2 + dups
                || re(&format!(r"(?:(?&)\s*{pointer}\b|\b{pointer}\s*=)"), 0).search(&blank(tail0), 0).is_some() { continue; }
            let (member, local, padding) = ("spillPointer", "spillArgument", "spillPadding");
            if [member, local, padding].iter().any(|w| has_word(w, &clean)) { continue; }
            let access = format!("{obj}.{member}");
            let ctype = st(&dtype);
            let mut tail = vec![];
            let mut last = 0;
            for m in duplicate.find_all(tail0) {
                tail.extend_from_slice(&tail0[last..m[0].unwrap()]);
                let (m1, m2) = (st(grp(tail0, &m, 1).unwrap()), st(grp(tail0, &m, 2).unwrap()));
                tail.extend(cs(&format!("{m1}{{ {ctype} *{local} = {access}; {m2}, {local}, {local}); }}")));
                last = m[1].unwrap();
            }
            tail.extend_from_slice(&tail0[last..]);
            let tail = super::csource::sub(&re(&format!(r"\b{pointer}\b"), 0), &tail, &cs(&access));
            // A pointer reloaded from this record and overwritten before its next use is a short-lived carrier.
            let carriers = re(&format!(r"(?m)^{indent}void \*(\w+) = {obj}\.\w+;"), 0);
            for carrier in carriers.find_all(&clean[..start]) {
                let var = st(grp(&clean, &carrier, 1).unwrap());
                if re(&format!(r"(?&)\s*{var}\b"), 0).search(&clean, 0).is_some() { continue; }
                let Some(next_use) = re(&format!(r"\b{var}\b"), 0).search(&blank(&tail), 0) else { continue };
                let nu = next_use[0].unwrap();
                let line_start = tail[..nu].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                if re(&format!(r"{indent}{var}\s*=\s*{obj}\.\w+;"), 0).match_at(&tail[line_start..], 0).is_none() { continue; }
                let mut prefix = join(&[&body[..decl_start], &body[decl_end..start]]);
                let member_at = gend_of(&group);
                let pad = if gap != 0 { format!("        unsigned int {padding}[{}];\n", gap / 4) } else { String::new() };
                let ins = cs(&format!("{pad}        {ctype} * volatile {member};\n"));
                prefix = join(&[&prefix[..member_at.min(prefix.len())], &ins, &prefix[member_at.min(prefix.len())..]]);
                let staged = cs(&format!("{indent}{var} = &{obj}.{}; {access} = {var};", st(&field)));
                let lines = splitlines_keep(&prefix);
                let lo = (lines.len() as isize - 36).max(-1);
                let mut stop = lines.len() as isize - 1;
                while stop > lo {
                    let sidx = stop as usize;
                    stop -= 1;
                    if fullmatch(&[&cs(&format!(r"{indent}\w+\([^;{{}}]*\);\n"))], 0, lines[sidx]).is_none() { continue; }
                    for count in [5isize, 4, 6, 3, 7, 8, 2] {
                        let first = sidx as isize + 1 - count;
                        if first < 0 { continue; }
                        let block = &lines[first as usize..=sidx];
                        let stmt = cs(&format!(r"{indent}\S[^;{{}}]*;\n"));
                        if !block.iter().all(|l| fullmatch(&[&stmt], 0, l).is_some()) { continue; }
                        let bad = re(&format!(r"{indent}(?:\w+\s+\*?\w+\s*=|goto |return |break\b|continue\b)"), 0);
                        if block.iter().any(|l| bad.match_at(l, 0).is_some()) { continue; }
                        let mut scoped: Text = lines[..first as usize].concat();
                        scoped.extend(cs(&format!("{indent}do {{\n")));
                        for l in block { scoped.extend(cs("    ")); scoped.extend_from_slice(l); }
                        scoped.extend(cs(&format!("{indent}}} while (0);\n")));
                        scoped.extend(lines[sidx + 1..].concat());
                        choices.push((cs(FAMILY), join(&[&source[..sp.0], &scoped, &staged, &tail, &source[sp.1..]])));
                        if choices.len() == 32 { return Some(choices); }
                    }
                }
            }
        }
    }
    let _ = (span, rstrip);
    Some(choices)
}

/// `group.end(1)`: where the struct's member list ends, within `clean`.
fn gend_of(group: &[Option<usize>]) -> usize { group[3].unwrap() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_stack_pointer.variants" => {
            let rows: Vec<Row> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
