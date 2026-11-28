//! return_type_widen.py: a narrow return type the target never narrows to, written as the word it returns.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use crate::unicode::isalnum;

type Text = Vec<char>;

const NARROW: [&str; 10] = ["u8", "s8", "u16", "s16", "char", "short", "unsigned char", "unsigned short", "signed char", "signed short"];
const BASE: [&str; 18] = ["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "char", "short", "int", "long", "unsigned", "signed", "float", "double", "f32", "f64"];

/// `narrowed(asm)`: whether the target writes `$v0` through a byte or halfword mask or a 16/24-bit shift.
pub fn narrowed(asm: &[char]) -> bool {
    let row = re_m(r"^\s*(?:/\*.*?\*/)?\s*([a-z][\w.]*)\s+([^\n]*)$");
    let mask = re(r"0[xX](?:[fF]{2}|[fF]{4})(?![0-9a-fA-F])|^(?:255|65535)$");
    for r in finditer(&row, asm, 0, asm.len()) {
        let op: String = group(asm, &r, 1).iter().collect();
        let args: Vec<Text> = group(asm, &r, 2).split(|&c| c == ',').map(|a| super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(a)).to_vec()).collect();
        if args.len() != 3 || args[0] != cs("$v0") { continue; }
        if op == "andi" && mask.search(&args[2], 0).is_some() { return true; }
        let a2: String = args[2].iter().collect();
        if op == "sll" && ["16", "24", "0x10", "0x18"].contains(&a2.as_str()) { return true; }
    }
    false
}

fn narrow_type(t: &[char]) -> String {
    let mut words: Vec<String> = vec![];
    let mut cur = String::new();
    for &c in t {
        if py_isspace(c) { if !cur.is_empty() { words.push(std::mem::take(&mut cur)); } } else { cur.push(c); }
    }
    if !cur.is_empty() { words.push(cur); }
    words.join(" ")
}

/// `_cast_covers(clean, at, end)`.
fn cast_covers(clean: &[char], at: usize, end: usize) -> bool {
    let mut sorted: Vec<&str> = BASE.to_vec();
    sorted.sort();
    let cast = re(&format!(r"\s*(?:(?:const|unsigned|signed|struct)\s+)*(?:{})(?:\s+\w+)?\s*\**\s*\Z", sorted.join("|")));
    let (mut i, mut operand) = (at, true);
    while i < end {
        let c = clean[i];
        if py_isspace(c) {
            i += 1;
        } else if c == '(' || c == '[' {
            let shut = if c == '(' { ')' } else { ']' };
            let (mut depth, mut j) = (0i32, i);
            while j < end {
                depth += (clean[j] == c) as i32 - (clean[j] == shut) as i32;
                j += 1;
                if depth == 0 { break; }
            }
            if depth != 0 { return false; }
            let group = &clean[i + 1..j - 1];
            if c == '(' && operand && cast.match_at(group, 0).is_some() {
                i = j;
                continue;
            }
            operand = false;
            i = j;
        } else if isalnum(c) || c == '_' {
            if !operand { return false; }
            let mut j = i;
            while j < end && (isalnum(clean[j]) || clean[j] == '_' || clean[j] == '.') { j += 1; }
            operand = false;
            i = j;
        } else if operand && "-+*&~!".contains(c) {
            i += 1;
        } else if !operand && clean[i..].starts_with(&['-', '>']) {
            i += 2;
            operand = true;
            continue;
        } else {
            return false;
        }
    }
    !operand
}

/// `variants(source, name, asm='', header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() || narrowed(asm) { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    let esc: String = escape(name).iter().collect();
    let head_re = re_m(&format!(r"^[ \t]*(?:(?:static|inline|extern)[ \t]+)*((?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+{esc}\s*\("));
    let before = slice(&part.clean, 0, part.opening + 1);
    let heads = finditer(&head_re, before, 0, before.len());
    let Some(last) = heads.last() else { return vec![] };
    let kind = narrow_type(group(before, last, 1));
    if !NARROW.contains(&kind.as_str()) { return vec![]; }
    if re_m(&format!(r"^[ \t]*(?:extern[ \t]+)?{}[ \t]+{esc}\s*\(", escape(&cs(&kind)).iter().collect::<String>())).search(header, 0).is_some() { return vec![]; }
    let type_edits: Vec<Edit> = heads.iter().filter(|m| narrow_type(group(before, m, 1)) == kind).map(|m| { let (a, b) = span(m, 1); (a, b, cs("s32")) }).collect();
    let body = slice(&part.clean, part.opening, part.end);
    let mut cast_edits: Vec<Edit> = vec![];
    for m in finditer(&re(r"\breturn\s*\(\s*([A-Za-z_][\w ]*?)\s*\)\s*"), body, 0, body.len()) {
        if narrow_type(group(body, &m, 1)) != kind { continue; }
        let (ms, me) = span(&m, 0);
        let Some(stop) = body[me..].iter().position(|&c| c == ';').map(|p| p + me) else { continue };
        if !cast_covers(body, me, stop) { continue; }
        cast_edits.push((part.opening + ms + 6, part.opening + me, cs(" ")));
    }
    let mut out: Vec<(bool, Text)> = vec![];
    let mut push = |fam_type: bool, t: Text| { if !out.iter().any(|(f, x)| *f == fam_type && *x == t) { out.push((fam_type, t)); } };
    if !cast_edits.is_empty() {
        let mut all = type_edits.clone();
        all.extend(cast_edits.iter().cloned());
        push(false, edit(source, &all));
    }
    push(!cast_edits.is_empty(), edit(source, &type_edits));
    out.into_iter().filter(|(_, t)| t != source).map(|(f, t)| (cs(if f { "return_type_widen_type" } else { "return_type_widen" }), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_type_widen.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        "return_type_widen.narrowed" => Some(b(narrowed(&text(a[0])))),
        _ => None,
    }
}
