//! int_global_array_read.py: an integer (or pointer) global whose address the target builds early, declared as an array
//! and read through a cast; the global the target loads again, read as `G[0]`. Complete for every argument.
use super::csource::{blank, splitlines, strip, sub};
use super::float_literal_global::reads;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, slice_from, Edit};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "int_global_array_read";
const RELOAD_FAMILY: &str = "reloaded_global_array";
const MAX_GLOBALS: usize = 4;
const MAX_CHILDREN: usize = 24;
const BASE: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|unsigned|signed|[su](?:8|16|32)|char|short|int|long)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}
fn identifiers(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}

pub fn code_lines(asm: &[char]) -> Vec<Text> {
    let comment = re(r"/\*.*?\*/");
    let label = re(&format!(r"{IDENT}:"));
    let mut out = vec![];
    for line in splitlines(asm) {
        let code = strip(&sub(&comment, line, &cs(" "))).to_vec();
        if code.is_empty() {
            continue;
        }
        if ['.'].iter().any(|&c| code[0] == c) || ["glabel", "endlabel", "nonmatching"].iter().any(|p| code.starts_with(&cs(p))) || label.match_at(&code, 0).is_some() {
            continue;
        }
        out.push(code);
    }
    out
}

fn mention_re(symbol: &[char]) -> crate::pyre::Regex {
    re(&format!(r"%(?:hi|lo|gp_rel)\(\s*{}\s*(?:[+-][^)]*)?\)", esc(symbol)))
}

/// `early_address(symbol, asm)`.
pub fn early_address(symbol: &[char], asm: &[char]) -> bool {
    let lines = code_lines(asm);
    let mention = mention_re(symbol);
    let (hi, at_gp, lo) = (re(r"lui\s+\$(\w+)\s*,\s*%hi\("), re(r"\$(?:at|gp)\s*\)"), re(r"%lo\("));
    let (mut first_lui, mut first_lo): (Option<usize>, Option<usize>) = (None, None);
    for (index, code) in lines.iter().enumerate() {
        if mention.search(code, 0).is_none() {
            continue;
        }
        if let Some(h) = hi.match_at(code, 0) {
            if group(code, &h, 1) == cs("at").as_slice() {
                return false;
            }
            if first_lui.is_none() {
                first_lui = Some(index);
            }
            continue;
        }
        if at_gp.search(code, 0).is_some() {
            return false;
        }
        if first_lo.is_none() && lo.search(code, 0).is_some() {
            first_lo = Some(index);
        }
    }
    matches!((first_lui, first_lo), (Some(a), Some(b)) if b as isize - a as isize >= 2)
}

/// `address_taken(symbol, asm)`.
pub fn asm_address_taken(symbol: &[char], asm: &[char]) -> bool {
    let mention = mention_re(symbol);
    let (hi, add) = (re(r"lui\s+\$(\w+)\s*,\s*%hi\("), re(r"addiu\s+\$\w+\s*,\s*\$\w+\s*,\s*%lo\("));
    let mut taken = false;
    for code in code_lines(asm) {
        if mention.search(&code, 0).is_none() {
            continue;
        }
        if let Some(h) = hi.match_at(&code, 0) {
            if group(&code, &h, 1) == cs("at").as_slice() {
                return false;
            }
        } else if add.match_at(&code, 0).is_some() {
            taken = true;
        } else {
            return false;
        }
    }
    taken
}

/// `held_address(symbol, asm)`.
pub fn held_address(symbol: &[char], asm: &[char]) -> bool {
    let whole_re = re(&format!(r"addiu\s+\$(\w+)\s*,\s*\$\w+\s*,\s*%lo\(\s*{}\s*\)", esc(symbol)));
    let mut built: Option<Text> = None;
    for code in code_lines(asm) {
        let whole = whole_re.match_at(&code, 0);
        match whole {
            Some(w) if group(&code, &w, 1) != cs("at").as_slice() => built = Some(group(&code, &w, 1).to_vec()),
            _ => {
                if let Some(b) = &built {
                    let b = st(b);
                    if re(&format!(r"l[bhw]u?\s+\$\w+\s*,\s*(?:0x0|0)?\(\s*\${b}\s*\)")).match_at(&code, 0).is_some() {
                        return true;
                    }
                    if re(&format!(r"(?!s[bhw]\b|b|j)\w+\s+\${b}\b")).match_at(&code, 0).is_some() {
                        built = None;
                    }
                }
            }
        }
    }
    false
}

/// `reloaded(symbol, asm)`.
pub fn reloaded(symbol: &[char], asm: &[char]) -> bool {
    let load = re(&format!(r"l[bhwd]u?\s+\$\w+\s*,\s*%lo\(\s*{}\s*\)\(\$(?!at\b|gp\b)\w+\)", esc(symbol)));
    code_lines(asm).iter().filter(|c| load.match_at(c, 0).is_some()).count() >= 2
}

fn any_reads(part: &View, symbol: &[char]) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    let after_re = re(r"(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))");
    for m in re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(region) {
        let (start, end) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        let before = rstrip(slice(&part.clean, 0, start));
        let after = super::pattern_repairs::lstrip(slice_from(&part.clean, end));
        let ends = |s: &str| before.ends_with(&cs(s));
        if ends("->") || ends(".") || ends("++") || ends("--") || (ends("&") && !ends("&&")) {
            return None;
        }
        if after.starts_with(&['.']) || after.starts_with(&['(']) || after_re.match_at(after, 0).is_some() {
            return None;
        }
        out.push((start, end));
    }
    Some(out)
}

struct Hit {
    start: usize,
    end: usize,
    indent: Text,
    ty: Text,
    name: Text,
}

fn declarations(outside: &[char]) -> Vec<Hit> {
    let r = re_m(&format!(r"^(?P<indent>[ \t]*)extern[ \t]+(?P<type>{BASE}|{IDENT}[ \t]*\*)[ \t]*(?P<name>{IDENT})[ \t]*;"));
    let g = |m: &[Option<usize>], n: &str| {
        let i = r.names[n];
        outside[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    r.find_all(outside)
        .iter()
        .map(|m| Hit { start: m[0].unwrap(), end: m[1].unwrap(), indent: g(m, "indent"), ty: g(m, "type"), name: g(m, "name") })
        .collect()
}

pub fn kind_of(ty: &[char]) -> Text {
    let squashed = squash(ty);
    let t = strip(&squashed);
    sub(&re(r"\s*\*$"), t, &cs(" *"))
}

fn reload_children(source: &[char], part: &View, name: &[char], header: &[char], asm: &[char], outside: &[char]) -> Vec<(&'static str, Text)> {
    let used = identifiers(slice(source, part.opening, part.end));
    let mut plans: Vec<Vec<Edit>> = vec![];
    for hit in declarations(outside) {
        if plans.len() >= MAX_GLOBALS {
            break;
        }
        let symbol = &hit.name;
        let kind = kind_of(&hit.ty);
        if hit.start >= part.opening
            || !used.contains(symbol)
            || symbol.as_slice() == name
            || re(&format!(r"\b{}\b", esc(symbol))).search(header, 0).is_some()
            || !reloaded(symbol, asm)
        {
            continue;
        }
        let Some(spans) = any_reads(part, symbol) else { continue };
        if spans.len() < 2 {
            continue;
        }
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(outside).len();
        if uses > re(&format!(r"\b{}\b[ \t]*;", esc(symbol))).find_all(outside).len() {
            continue;
        }
        let space = if kind.last() == Some(&'*') { "" } else { " " };
        let mut plan: Vec<Edit> = vec![(hit.start, hit.end, cs(&format!("{}extern {}{space}{}[];", st(&hit.indent), st(&kind), st(symbol))))];
        for (a, b) in spans {
            plan.push((a, b, cs(&format!("{}[0]", st(symbol)))));
        }
        plans.push(plan);
    }
    let mut out: Vec<Text> = plans.iter().map(|p| edit(source, p)).collect();
    if plans.len() > 1 {
        let all: Vec<Edit> = plans.iter().flatten().cloned().collect();
        out.push(edit(source, &all));
    }
    out.into_iter().map(|c| (RELOAD_FAMILY, c)).collect()
}

fn offset_form(source: &[char], part: &View, symbol: &[char], hit: &Hit, spans: &[(usize, usize)]) -> Option<Text> {
    let local = format!("base_{}", st(symbol));
    if identifiers(source).contains(&cs(&local)) {
        return None;
    }
    let cast = re(r"\(\s*(?:(?:unsigned|signed)\s+char|[su]8|char|void)\s*\*\s*\)\s*$");
    let mut edits: Vec<Edit> = vec![
        (hit.start, hit.end, cs(&format!("{}extern u8 {}[];", st(&hit.indent), st(symbol)))),
        (part.opening + 1, part.opening + 1, cs(&format!("\n    u8 *{local} = {};", st(symbol)))),
    ];
    for &(a, b) in spans {
        let start = cast.search(slice(&part.clean, 0, a), 0).map_or(a, |c| c[0].unwrap());
        edits.push((start, b, cs(&local)));
    }
    Some(edit(source, &edits))
}

fn read(kind: &[char], symbol: &[char]) -> String {
    let k = st(kind);
    let pointer = if k.ends_with('*') { format!("{k}*") } else { format!("{k} *") };
    format!("*({pointer}) {}", st(symbol))
}

struct Entry {
    symbol: Text,
    kind: Text,
    hit: Hit,
    spans: Vec<(usize, usize)>,
    taken: bool,
}

fn is_bytes(kind: &[char]) -> bool {
    fullmatch(&[&cs(r"(?:[su]8|(?:unsigned|signed)\s+char|char)")], 0, kind).is_some() || {
        // `_BYTES.match(kind)` is anchored at the end by `$` but not at the start's end: `kind` may carry a trailing newline
        false
    }
}

fn plan(entry: &Entry, form: &str) -> Vec<Edit> {
    let indent = st(&entry.hit.indent);
    let symbol = st(&entry.symbol);
    let (decl, reads): (String, Vec<String>) = if form == "bytes" {
        (format!("{indent}extern u8 {symbol}[];"), entry.spans.iter().map(|_| read(&entry.kind, &entry.symbol)).collect())
    } else {
        (format!("{indent}extern {} {symbol}[];", st(&entry.kind)), entry.spans.iter().map(|_| format!("{symbol}[0]")).collect())
    };
    let mut out: Vec<Edit> = vec![(entry.hit.start, entry.hit.end, cs(&decl))];
    for ((a, b), r) in entry.spans.iter().zip(reads) {
        out.push((*a, *b, cs(&r)));
    }
    out
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(String, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let used = identifiers(slice(source, part.opening, part.end));
    let mut found: Vec<Entry> = vec![];
    for hit in declarations(&outside) {
        if found.len() >= MAX_GLOBALS {
            break;
        }
        let (symbol, kind) = (hit.name.clone(), kind_of(&hit.ty));
        if hit.start >= part.opening || !used.contains(&symbol) || symbol.as_slice() == name {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&symbol))).search(header, 0).is_some()
            || !(early_address(&symbol, asm) || asm_address_taken(&symbol, asm) || held_address(&symbol, asm))
        {
            continue;
        }
        let Some(spans) = reads(&part, &symbol) else { continue };
        if spans.is_empty() {
            continue;
        }
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(&symbol))).find_all(&outside).len();
        if uses > re(&format!(r"\b{}\b[ \t]*;", esc(&symbol))).find_all(&outside).len() {
            continue;
        }
        let taken = asm_address_taken(&symbol, asm);
        found.push(Entry { symbol, kind, hit, spans, taken });
    }
    let again = reload_children(source, &part, name, header, asm, &outside);
    if found.is_empty() {
        return again.into_iter().map(|(f, t)| (f.to_string(), t)).collect();
    }
    let one = |entry: &Entry, form: &str| plan(entry, if is_bytes(&entry.kind) { "bytes" } else { form });
    let mut out: Vec<(String, Text)> = vec![];
    for entry in &found {
        if entry.taken && entry.spans.len() >= 2 {
            if let Some(child) = offset_form(source, &part, &entry.symbol, &entry.hit, &entry.spans) {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    let found: Vec<Entry> = found.into_iter().filter(|e| !e.taken).collect();
    for form in ["bytes", "array"] {
        for entry in &found {
            if form == "array" && is_bytes(&entry.kind) {
                continue;
            }
            out.push((FAMILY.to_string(), edit(source, &plan(entry, form))));
        }
    }
    if found.len() > 1 {
        for form in ["bytes", "array"] {
            let edits: Vec<Edit> = found.iter().flat_map(|e| one(e, form)).collect();
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    let texts: Vec<Text> = out.iter().map(|c| c.1.clone()).collect();
    let mut uniq: Vec<(String, Text)> = vec![];
    for p in out {
        if !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    uniq.truncate(MAX_CHILDREN);
    for (f, t) in again {
        if !texts.contains(&t) {
            uniq.push((f.to_string(), t));
        }
    }
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "int_global_array_read.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let asm = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, &asm), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "int_global_array_read.early_address" => Some(b(early_address(&text(a[0]), &text(a[1])))),
        "int_global_array_read.address_taken" => Some(b(asm_address_taken(&text(a[0]), &text(a[1])))),
        "int_global_array_read.held_address" => Some(b(held_address(&text(a[0]), &text(a[1])))),
        "int_global_array_read.reloaded" => Some(b(reloaded(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
