//! stack_vector_call_reload.py: a three-float snapshot across two calls that use the same stack output.
//! `variants(source, name, asm)` answers every case; `None` (`ni`) only where Python raises: `int(x, 0)` of a decimal with
//! a leading zero in an `lwc1`/`addiu`/`swc1` offset, or a number beyond 128 bits.
use super::csource::strip;
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::mips_returns::instructions;
use super::pattern_repairs::{group, py_int, re, slice, slice_from, span, Edit};
use super::wave3_m_util::{fullmatch, grp, int0};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "stack_vector_call_reload";

/// `int(text, 0)` for `0x[\da-fA-F]+|\d+`; `None` when Python raises or the value is beyond 128 bits.
fn iv(t: &[char]) -> Option<i128> {
    match int0(t) { Ok(Some(v)) if v <= i128::MAX as u128 => Some(v as i128), _ => None }
}

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(p)], 0, t) }

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn is_load_fm(t: &[char]) -> Option<Vec<Option<usize>>> { full(r"lwc1\s+(\$\w+),\s*(0x[\da-fA-F]+|\d+)\(\$sp\)", t) }

/// `_target(asm, base, argument, expected)`; the outer `None` is a Python exception.
fn target(asm: &[char], base: i128, argument: usize, expected: &[char]) -> Option<bool> {
    let code = instructions(asm);
    let jal = format!(r"jal\s+{IDENT}");
    let mut calls: Vec<(usize, Text)> = vec![];
    for (i, line) in code.iter().enumerate() {
        if full(&jal, line).is_some() {
            let tok = line.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).nth(1).unwrap().to_vec();
            calls.push((i, tok));
        }
    }
    if calls.len() < 2 { return Some(false) }
    let (first, callee) = calls[calls.len() - 2].clone();
    let (second, repeat) = calls[calls.len() - 1].clone();
    if callee != repeat || callee != expected || second - first > 12 { return Some(false) }
    let address = format!(r"addiu\s+\$a{argument},\s*\$sp,\s*(0x[\da-fA-F]+|\d+)");
    for (call, start) in [(first, first.saturating_sub(6)), (second, first + 2)] {
        let mut ok = false;
        for line in code.get(start.min(code.len())..(call + 2).min(code.len())).unwrap_or(&[]) {
            if let Some(h) = full(&address, line) {
                if iv(group(line, &h, 1))? == base { ok = true; break }
            }
        }
        if !ok { return Some(false) }
    }
    if second < 3 { return Some(false) }
    let saved: Vec<Option<Vec<Option<usize>>>> = code[second - 3..second].iter().map(|l| is_load_fm(l)).collect();
    let after = &code[(second + 2).min(code.len())..(second + 11).min(code.len())];
    if saved.len() != 3 || saved.iter().any(|s| s.is_none()) || after.len() != 9 { return Some(false) }
    let saved: Vec<(&Text, Vec<Option<usize>>)> = saved.into_iter().enumerate().map(|(i, s)| (&code[second - 3 + i], s.unwrap())).collect();
    let mut registers: Vec<Text> = vec![];
    for (line, m) in &saved {
        let r = group(line, m, 1).to_vec();
        if !registers.contains(&r) { registers.push(r); }
    }
    if registers.len() != 3 || !registers.iter().all(|r| full(r"\$(?:fs[0-5]|f(?:2[02468]|30))", r).is_some()) { return Some(false) }
    let branch = re(r"(?:b\w*|j\w*)\b");
    if code[(first + 2).min(code.len())..second.max((first + 2).min(code.len()))].iter().any(|l| branch.match_at(l, 0).is_some()) { return Some(false) }
    let mut output: Option<Text> = None;
    for (i, (pline, prior)) in saved.iter().enumerate() {
        let (load, subtract, store) = (&after[i * 3], &after[i * 3 + 1], &after[i * 3 + 2]);
        let Some(later) = is_load_fm(load) else { return Some(false) };
        let lreg = group(load, &later, 1);
        if registers.iter().any(|r| r == lreg) { return Some(false) }
        let k = i as i128;
        if iv(group(pline, prior, 2))? != base + 4 * k || iv(group(load, &later, 2))? != base + 4 * k { return Some(false) }
        let preg = esc(group(pline, prior, 1));
        if full(&format!(r"sub\.s\s+{preg},\s*{preg},\s*{}", esc(lreg)), subtract).is_none() { return Some(false) }
        let Some(dest) = full(&format!(r"swc1\s+{preg},\s*(0x[\da-fA-F]+|\d+)\((\$\w+)\)"), store) else { return Some(false) };
        if iv(group(store, &dest, 1))? != 4 * k { return Some(false) }
        let d2 = group(store, &dest, 2).to_vec();
        if let Some(o) = &output { if !o.is_empty() && &d2 != o { return Some(false) } }
        output = Some(d2);
    }
    Some(true)
}

fn args_of(t: &[char]) -> Vec<Text> {
    split_args(t).iter().map(|&(a, b)| strip(slice(t, a, b)).to_vec()).collect()
}

fn find_text(t: &[char], needle: &[char]) -> Option<usize> {
    if needle.is_empty() { return Some(0) }
    (0..t.len().saturating_sub(needle.len() - 1)).find(|&i| t[i..].starts_with(needle))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if find_text(&part.clean, &cs("__repair_vector_before")).is_some() { return Some(vec![]) }
    let pb = part.body();
    // `body[:body.rfind("}")]`: -1 when absent drops the last character
    let cut = match pb.iter().rposition(|&c| c == '}') { Some(p) => p, None => pb.len().saturating_sub(1) };
    let body = &pb[..cut];
    let overlay_re = rx(&[&cs(r"\s*union\s*\{\s*unsigned char bytes\[\d+\];(.*?)\}\s*m2c_initial_frame\s*;")], DOTALL);
    let Some(overlay) = overlay_re.match_at(body, 0) else { return Some(vec![]) };
    let mut remainder: Text = group(body, &overlay, 1).to_vec();
    let member_re = re(r"\s*struct\s*\{\s*(?:unsigned char pad\[(\d+)\];\s*)?f32 value;\s*\}\s*(view_sp[0-9A-Fa-f]+);");
    let mut members: Vec<(i128, Text)> = vec![];
    while !strip(&remainder).is_empty() {
        let Some(m) = member_re.match_at(&remainder, 0) else { return Some(vec![]) };
        let off = match grp(&remainder, &m, 1) { Some(d) => py_int(d, 10)?, None => 0 };
        members.push((off, group(&remainder, &m, 2).to_vec()));
        remainder = slice_from(&remainder, span(&m, 0).1).to_vec();
    }
    if members.len() != 3 || members.iter().map(|m| m.0).collect::<Vec<_>>() != [0, 4, 8] { return Some(vec![]) }
    let fields: Vec<Text> = members.iter().map(|(_, f)| cs(&format!("m2c_initial_frame.{}.value", f.iter().collect::<String>()))).collect();
    let base = py_int(&members[0].1[7..], 16)?;
    let mut hexes = vec![];
    for (_, f) in &members { hexes.push(py_int(&f[7..], 16)?); }
    if hexes != [base, base + 4, base + 8] { return Some(vec![]) }
    let call_re = re(&format!(r"\s*({IDENT})\(([^;{{}}]+)\)\s*;"));
    let Some(first) = call_re.match_at(body, span(&overlay, 0).1) else { return Some(vec![]) };
    let Some(second) = call_re.match_at(body, span(&first, 0).1) else { return Some(vec![]) };
    if group(body, &first, 1) != group(body, &second, 1) { return Some(vec![]) }
    let args = args_of(group(body, &first, 2));
    let new_args = args_of(group(body, &second, 2));
    let mut amp0 = cs("&");
    amp0.extend_from_slice(&fields[0]);
    if args.len() != new_args.len() || args.len() > 4 || args.iter().filter(|a| **a == amp0).count() != 1 { return Some(vec![]) }
    let arg = args.iter().position(|a| *a == amp0).unwrap();
    let frame = cs("m2c_initial_frame");
    let mentions = args.iter().chain(new_args.iter()).filter(|a| find_text(a, &frame).is_some()).count();
    if new_args[arg] != args[arg] || mentions != 2 { return Some(vec![]) }
    let (fe, se) = (span(&first, 0).1, span(&second, 0).1);
    let mut tail: Text = strip(slice_from(body, se)).to_vec();
    let stores: Vec<&[char]> = tail.split(|&c| c == ';').collect();
    if stores.len() != 4 || !stores[3].is_empty() { return Some(vec![]) }
    if !target(asm, base, arg, group(body, &first, 1))? { return Some(vec![]) }
    let stores: Vec<Text> = stores.iter().map(|s| s.to_vec()).collect();
    let copies: Vec<String> = (0..3).map(|i| format!("__repair_vector_before_{i}")).collect();
    let mut destination: Option<Text> = None;
    for (i, field) in fields.iter().enumerate() {
        let fs: String = field.iter().collect();
        let occurrence = format!("{fs} - {fs}");
        let pat = format!(r"M2C_FIELD\(({IDENT}),\s*f32\s*\*,\s*{}\)\s*=\s*\(f32\)\s*\({}\)", 4 * i, esc(&cs(&occurrence)));
        let Some(st) = full(&pat, strip(&stores[i])) else { return Some(vec![]) };
        let stripped = strip(&stores[i]);
        let dest = group(stripped, &st, 1).to_vec();
        if let Some(d) = &destination { if !d.is_empty() && dest != *d { return Some(vec![]) } }
        destination = Some(dest);
        // `tail.replace(occurrence, new, 1)`
        let occ = cs(&occurrence);
        if let Some(p) = find_text(&tail, &occ) {
            let mut t = tail[..p].to_vec();
            t.extend(cs(&format!("{} - {fs}", copies[i])));
            t.extend_from_slice(&tail[p + occ.len()..]);
            tail = t;
        }
    }
    let start = part.opening + 1;
    let declarations = cs(&format!("\n    f32 {};", copies.join(", ")));
    let mut capture = String::new();
    for (copy, field) in copies.iter().zip(&fields) { capture.push_str(&format!("\n    {copy} = {};", field.iter().collect::<String>())); }
    let mut last = cs("\n    ");
    last.extend_from_slice(&tail);
    last.push('\n');
    let changes: Vec<Edit> = vec![(start, start, declarations), (start + fe, start + fe, cs(&capture)), (start + se, start + body.len(), last)];
    Some(vec![(cs(FAMILY), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_vector_call_reload.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
