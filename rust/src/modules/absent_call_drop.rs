//! absent_call_drop.py: a call the target never makes, written out of the candidate. Complete.
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{close_paren, re, re_m, rstrip, slice, splice};
use super::renamed_callee_refresh::{defined, pairs};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "absent_call_drop";
const LIMIT: usize = 4;
const BUILTINS: [&str; 12] = ["abs", "labs", "fabs", "fabsf", "sqrt", "sqrtf", "memcpy", "memset", "strlen", "strcpy", "strcmp", "alloca"];
const NOT_CALLS: [&str; 21] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do", "case", "defined", "typeof", "void",
    "char", "short", "int", "long", "float", "double", "signed", "unsigned", "__attribute__"];

fn is_in(list: &[&str], t: &[char]) -> bool {
    list.iter().any(|k| t == &cs(k)[..])
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn words_of(asm: &[char]) -> BTreeSet<Text> {
    re(r"[A-Za-z_]\w*").find_all(asm).iter().map(|m| asm[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn define_of(context: &[char], name: &[char]) -> bool {
    re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{}\b", esc(name))).search(context, 0).is_some()
}

fn declared(context: &[char], name: &[char]) -> bool {
    if define_of(context, name) {
        return false;
    }
    re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t*]+)+{}[ \t]*\([^;{{}}]*\)[ \t]*;", esc(name))).search(context, 0).is_some()
}

fn absent(source: &[char], body: &[char], asm: &[char], name: &[char], header: &[char]) -> Vec<Text> {
    let words = words_of(asm);
    let mut def = defined(source);
    def.insert(name.to_vec());
    let renamed: BTreeSet<Text> = pairs(source, body, asm, name).into_iter().map(|(o, _)| o).collect();
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let address = re(r"func_[0-9A-Fa-f]{8}$");
    let mut found: Vec<Text> = vec![];
    for hit in re(&format!(r"(?<![\w.>])({IDENT})[ \t]*\(")).find_all(body) {
        let callee = body[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let cstr: String = callee.iter().collect();
        if found.contains(&callee) || is_in(&NOT_CALLS, &callee) || is_in(&BUILTINS, &callee) || words.contains(&callee) || def.contains(&callee)
            || renamed.contains(&callee) || cstr.starts_with("__builtin")
        {
            continue;
        }
        if define_of(&context, &callee) {
            continue;
        }
        if address.match_at(&callee, 0).is_some() || declared(&context, &callee) {
            found.push(callee);
        }
    }
    found.truncate(LIMIT);
    found
}

fn sites(part: &View, callee: &[char], words: &BTreeSet<Text>) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut out = vec![];
    let region = slice(clean, part.opening, part.end);
    let effects = re(r"\+\+|--|(?<![=!<>])=(?!=)|<<=|>>=");
    let called = re(&format!(r"({IDENT})[ \t]*\("));
    for hit in re(&format!(r"(?<![\w.>]){}[ \t]*\(", esc(callee))).find_all(region) {
        let start = part.opening + hit[0].unwrap();
        let paren = part.opening + hit[1].unwrap() - 1;
        let Some(mut end) = close_paren(clean, paren) else { return vec![] };
        if end <= paren {
            return vec![];
        }
        if clean.get(end - 1) != Some(&')') {
            end += 1;
        }
        let inside = slice(clean, paren + 1, end.saturating_sub(1));
        if effects.search(inside, 0).is_some() {
            return vec![];
        }
        if called.find_all(inside).iter().any(|m| words.contains(&inside[m[2].unwrap()..m[3].unwrap()].to_vec())) {
            return vec![];
        }
        out.push((start, end));
    }
    out
}

fn loop_or_switch(clean: &[char], brace: usize) -> bool {
    let mut depth = 0i64;
    let mut at = brace as isize;
    while at >= 0 {
        let a = at as usize;
        depth += (clean.get(a) == Some(&'}')) as i64 - (clean.get(a) == Some(&'{')) as i64;
        if depth == 0 {
            let before = rstrip(slice(clean, 0, a));
            if re(r"\bdo$").search(before, 0).is_some() {
                return true;
            }
            if before.last() != Some(&')') {
                return false;
            }
            let mut level = 0i64;
            for back in (0..before.len()).rev() {
                level += (before[back] == ')') as i64 - (before[back] == '(') as i64;
                if level == 0 {
                    return re(r"\b(?:for|while|switch)\s*$").search(&before[..back], 0).is_some();
                }
            }
            return false;
        }
        at -= 1;
    }
    false
}

fn returns_next(part: &View, after: usize, result: &[char]) -> bool {
    let mut at = after;
    loop {
        while at < part.end && at < part.clean.len() && py_isspace(part.clean[at]) {
            at += 1;
        }
        if at >= part.end || part.clean.get(at) != Some(&'}') {
            break;
        }
        if loop_or_switch(&part.clean, at) {
            return false;
        }
        at += 1;
    }
    if at > part.clean.len() {
        return false;
    }
    rx(&[&cs(r"return\s+"), &escape(result), &cs(r"\s*;\s*}")], 0).match_at(&part.clean, at).is_some()
}

fn edit_for(part: &View, start: usize, end: usize, returns: bool) -> (usize, usize, Text) {
    let clean = &part.clean;
    let before = slice(clean, part.opening, start);
    let head = ([';', '{', '}', ':'].iter().filter_map(|c| before.iter().rposition(|x| x == c).map(|p| p as isize)).max()).unwrap_or(-1);
    let lead_all = &before[(head + 1) as usize..];
    let ws = lead_all.iter().take_while(|&&c| py_isspace(c)).count();
    let statement = part.opening + (head + 1) as usize + ws;
    let lead = &lead_all[ws..];
    if let Some(tail) = re(r"\s*;").match_at(slice(clean, end, clean.len()), 0) {
        let stop = end + tail[1].unwrap();
        if lead.is_empty() {
            return (statement, stop, cs(";"));
        }
        if fullmatch(&[&cs(r"return\s*(?:\(\s*[\w\s*]+\)\s*)?")], 0, lead).is_some() {
            return (statement, stop, cs("return 0;"));
        }
        if let Some(a) = fullmatch(&[&cs(&format!(r"({IDENT})\s*=\s*(?:\(\s*[\w\s*]+\)\s*)?"))], 0, lead) {
            if returns && returns_next(part, stop, grp(lead, &a, 1).unwrap()) {
                return (statement, stop, cs("return 0;"));
            }
        }
    }
    (start, end, cs("0"))
}

/// `variants(source, name, asm='', header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() || re(r"\bjal\b").search(asm, 0).is_none() {
        return vec![];
    }
    let words = words_of(asm);
    let found = absent(source, slice(&part.clean, part.opening, part.end), asm, name, header);
    let mut groups: Vec<Vec<(usize, usize)>> = found.iter().map(|c| sites(&part, c, &words)).filter(|s| !s.is_empty()).collect();
    if groups.len() > 1 {
        let mut all: Vec<(usize, usize)> = groups.iter().flatten().copied().collect();
        all.sort();
        groups.push(all);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for group in &groups {
        for returns in [true, false] {
            let edits: Vec<(usize, usize, Text)> = group.iter().map(|&(s, e)| edit_for(&part, s, e, returns)).collect();
            let rev: Vec<(usize, usize, Text)> = edits.into_iter().rev().collect();
            let text = splice(source.to_vec(), &rev);
            if !seen.contains(&text) {
                seen.push(text.clone());
                out.push((FAMILY.to_string(), text));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "absent_call_drop.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
