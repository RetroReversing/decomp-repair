//! scratch_frame_array.py: m2c's scratch stack array sized to the target's frame, rebased above the argument area and its
//! slots typed by the access (`variants(source, name, asm)`). `facts` is internal (it returns a dict). `ni` where Python's
//! `int(x, 0)` raises (a decimal with a leading zero) or a number exceeds 128 bits.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{find_text, finditer, group, re, re_m, span, Edit};
use super::stack_gap_padding::{argument_area, prologue};
use super::wave21a_util::*;
use super::wave3_m_util::int0;
use super::cs;
use std::collections::BTreeMap;

const FAMILY: &str = "scratch_frame_array";
const MAXIMUM: i128 = 0x2000;
const NUMBER: &str = r"(0x[0-9a-fA-F]+|\d+)";

fn num(t: &[char]) -> Result<i128, Bail> {
    int0(t).map_err(|_| Bail)?.map(|v| v as i128).ok_or(Bail)
}

fn kind_of(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        "lw" | "sw" => "int",
        "lwc1" | "swc1" => "f32",
        _ => "f64",
    }
}

type Kinds = BTreeMap<i128, Option<&'static str>>;

/// `facts(asm)`: `(frame, lowest saved offset, kinds)`, `None` for Python's `None`.
fn facts(asm: &[char]) -> Result<Option<(i128, i128, Kinds)>, Bail> {
    let frame = re(&format!(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-{NUMBER}")).search(asm, 0);
    let save = re(&format!(r"\b(?:sw|sd|swc1|sdc1)\s+\$(?:s[0-8]|ra|fp|f2[0-9]|f3[01])\s*,\s*{NUMBER}\(\$sp\)"));
    let pro = prologue(asm);
    let mut saved = vec![];
    for m in finditer(&save, &pro, 0, pro.len()) {
        saved.push(num(group(&pro, &m, 1))?);
    }
    let (Some(frame), false) = (frame, saved.is_empty()) else { return Ok(None) };
    let mut kinds: Kinds = BTreeMap::new();
    let ak = re(&format!(r"\b(lw|sw|lwc1|swc1|ldc1|sdc1)\s+\$\w+\s*,\s*{NUMBER}\(\$sp\)"));
    for hit in finditer(&ak, asm, 0, asm.len()) {
        let offset = num(group(asm, &hit, 2))?;
        let kind = kind_of(group(asm, &hit, 1));
        let entry = kinds.get(&offset).copied().unwrap_or(Some(kind));
        kinds.insert(offset, if entry == Some(kind) { Some(kind) } else { None });
    }
    let access = re(&format!(
        r"(?:\b(?:lw|ld|lh|lhu|lb|lbu|lwc1|ldc1|sw|sd|sh|sb|swc1|sdc1)\s+\$\w+\s*,\s*{NUMBER}\(\$sp\)|\baddiu\s+\$(?!sp\b)\w+\s*,\s*\$sp\s*,\s*{NUMBER})"
    ));
    for hit in finditer(&access, asm, 0, asm.len()) {
        let g = if hit[2].is_some() { group(asm, &hit, 1) } else { group(asm, &hit, 2) };
        let offset = num(g)?;
        kinds.entry(offset).or_insert(Some("addr"));
    }
    for o in &saved {
        kinds.remove(o);
    }
    Ok(Some((num(group(asm, &frame, 1))?, *saved.iter().min().unwrap(), kinds)))
}

fn retyped(current: &[char], kind: &str) -> Option<&'static str> {
    let joined = collapse(current).iter().collect::<String>();
    let j = joined.as_str();
    match kind {
        "f32" if ["s32", "u32", "int", "unsigned int", "long", "unsigned long", "M2C_UNK", "M2C_UNK32"].contains(&j) => Some("f32"),
        "int" if ["f32", "float"].contains(&j) => Some("s32"),
        "f64" if ["s64", "u64", "long long", "unsigned long long"].contains(&j) => Some("f64"),
        _ => None,
    }
}

fn combinations(n: usize, k: usize) -> Vec<Vec<usize>> {
    fn go(start: usize, n: usize, k: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if cur.len() == k {
            out.push(cur.clone());
            return;
        }
        for i in start..n {
            cur.push(i);
            go(i + 1, n, k, cur, out);
            cur.pop();
        }
    }
    let mut out = vec![];
    go(0, n, k, &mut vec![], &mut out);
    out
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let body = &part.clean[part.opening..part.end];
    let array_re = re_m(r"^([ \t]*(?:u8|s8|char|unsigned[ \t]+char)[ \t]+sp\[)(0x[0-9a-fA-F]+|\d+)(\][ \t]*;)");
    let arrays = finditer(&array_re, &part.clean, part.opening, part.end);
    if arrays.len() != 1 {
        return Ok(vec![]);
    }
    let array = &arrays[0];
    let whole = &part.clean[array[0].unwrap()..array[1].unwrap()];
    let mut stripped = body.to_vec();
    if let Some(at) = find_text(body, whole, 0) {
        stripped.drain(at..at + whole.len());
    }
    if re(r"\bsp[ \t]*\[").search(&stripped, 0).is_some() {
        return Ok(vec![]);
    }
    let Some((frame, low_saved, kinds)) = facts(asm)? else { return Ok(vec![]) };
    let macro_re = re_m(
        r"^([ \t]*#[ \t]*define[ \t]+sp([0-9A-Fa-f]+)[ \t]+\(\*\()([A-Za-z_][\w ]*?)([ \t]*\*\)[ \t]*\(sp[ \t]*\+[ \t]*)(0x[0-9A-Fa-f]+|\d+)(\)\))",
    );
    // `{int(name, 16): match}`: a repeated name keeps its first position and its last match
    let mut macros: Vec<(i128, Vec<Option<usize>>)> = vec![];
    for m in finditer(&macro_re, source, 0, source.len()) {
        let n = group(source, &m, 2);
        if re(&format!(r"\bsp{}\b", esc(n))).search(body, 0).is_none() {
            continue;
        }
        let key = i128::from_str_radix(&n.iter().collect::<String>(), 16).map_err(|_| Bail)?;
        match macros.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = m,
            None => macros.push((key, m)),
        }
    }
    let slots: Vec<&(i128, Vec<Option<usize>>)> = macros.iter().filter(|(o, _)| kinds.contains_key(o)).collect();
    if slots.is_empty() || *kinds.keys().max().unwrap() >= low_saved || low_saved >= frame {
        return Ok(vec![]);
    }
    let low = slots.iter().map(|(o, _)| *o).min().unwrap();
    let area = argument_area(asm, low).ok_or(Bail)?;
    let size = low_saved - area;
    let reach = slots.iter().map(|(o, _)| *o + if kinds[o] == Some("f64") { 8 } else { 4 }).max().unwrap() - area;
    if size < reach || size.rem_euclid(4) != 0 || !(8..=MAXIMUM).contains(&size) || low < area {
        return Ok(vec![]);
    }
    let mut edits: Vec<(&str, Vec<Edit>)> = vec![];
    let (ss, se) = span(array, 2);
    if num(group(&part.clean, array, 2))? != size {
        edits.push(("size", vec![(ss, se, cs(&size.to_string()))]));
    }
    if area != 0 {
        let mut all = true;
        for (offset, m) in &macros {
            if num(group(source, m, 5))? != *offset {
                all = false;
                break;
            }
        }
        if all && re(r"\bsp[ \t]*\+[ \t]*(?:0x[0-9A-Fa-f]+|\d+)\b").search(body, 0).is_none() && macros.iter().map(|(o, _)| *o).min().unwrap() >= area {
            let list: Vec<Edit> = macros.iter().map(|(o, m)| {
                let (a, b) = span(m, 5);
                (a, b, cs(&format!("0x{:X}", o - area)))
            }).collect();
            edits.push(("rebase", list));
        }
    }
    let mut typed: Vec<Edit> = vec![];
    for (offset, m) in &slots {
        if let Some(k) = kinds[offset] {
            if let Some(better) = retyped(group(source, m, 3), k) {
                let (a, b) = span(m, 3);
                typed.push((a, b, cs(better)));
            }
        }
    }
    if !typed.is_empty() {
        edits.push(("retype", typed));
    }
    let mut out = vec![];
    for count in (1..=edits.len()).rev() {
        for chosen in combinations(edits.len(), count) {
            let list: Vec<Edit> = chosen.iter().flat_map(|&i| edits[i].1.clone()).collect();
            out.push((FAMILY, edit(source, &list)));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "scratch_frame_array.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".to_string(), |r| encode(&r))),
        _ => None,
    }
}
