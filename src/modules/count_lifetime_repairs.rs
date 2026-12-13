//! count_lifetime_repairs.py: bounded count-phase and modular-guard hypotheses for an old MIPS compiler
//! (`count_phase_lifetime`, `count_load_qualification`, `count_lifetime_bundle`, `normalization_scope`,
//! `modular_guard_width`). `variants(source, name, arch, header)` and `guards(source, name, arch, header)` return
//! `[(family, new_source)]`; complete for every argument (`arch` `None` is Python's `None`: never `mips`).
use super::call_lifetime_repairs::block_path;
use super::csource::sub;
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const KEY: &str = "0x13579bdfu";

/// `guard_gate()`.
pub fn guard_gate() -> &'static str {
    "typedef char __repair_narrow_contract[(sizeof(unsigned int)==4 && sizeof(short)==2 && (short)0xffffu == -1 && (short)0x8000u == -32768)?1:-1];"
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.concat()
}
fn has(hay: &[char], needle: &str) -> bool {
    let n: Text = needle.chars().collect();
    hay.windows(n.len()).any(|w| w == n.as_slice())
}
fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
fn macros_of(text: &[char]) -> Vec<Text> {
    re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(text).iter().map(|m| group(text, m, 1).to_vec()).collect()
}
fn declared<'a>(part: &View, decls: &'a [Decl], name: &[char]) -> Option<&'a Decl> {
    decls.iter().rev().find(|d| d.name(part) == name)
}
fn same_path(part: &View, a: usize, b: usize) -> bool {
    block_path(part, a) == block_path(part, b)
}

pub fn guards(source: &[char], name: &[char], arch: Option<&[char]>, header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if arch != Some(&cs("mips")[..]) || has(source, "__repair_narrow_contract") {
        return vec![];
    }
    let decls = locals_for(&part);
    let body = part.body();
    let pattern = format!(
        r"\{{\s*u32\s+({IDENT})\s*=\s*({IDENT})\s*;\s*u32\s+({IDENT})\s*=\s*\1\s*;\s*\3\s*\+=\s*{KEY}\s*;\s*\3\s*-=\s*{KEY}\s*;\s*if\s*\(\s*\3\s*!=\s*\1\s*\)\s*\{{[^{{}}]*\}}\s*\}}"
    );
    let mut result = vec![];
    for hit in finditer(&re(&pattern), body, 0, body.len()) {
        let (hs, he) = span(&hit, 0);
        let (v1, v2, v3) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3));
        let Some(origin) = declared(&part, &decls, v2) else { continue };
        let ty = st(origin.type_(&part));
        if ty != "u16" && ty != "unsigned short" {
            continue;
        }
        if ty == "u16" {
            let mut ctx = header.to_vec();
            ctx.push('\n');
            ctx.extend_from_slice(slice(source, 0, part.opening));
            if re(r"typedef\s+unsigned\s+short\s+u16\s*;").search(&ctx, 0).is_none() {
                continue;
            }
        }
        let before = &body[..hs];
        let v2s = st(v2);
        let halves = finditer(&re(&format!(r"\b{v2s}\s*=\s*\(\s*u32\s*\)\s*{v2s}\s*>>\s*1\s*;")), before, 0, before.len());
        let Some(halve) = halves.last() else { continue };
        if !same_path(&part, part.opening + 1 + halve[0].unwrap(), part.opening + 1 + hs) {
            continue;
        }
        let prefix = rstrip(&before[..halve[0].unwrap()]);
        if let Some(l) = prefix.last() {
            if !";{}:".contains(*l) {
                continue;
            }
        }
        let between = &before[halve[1].unwrap()..];
        let calls = re(&format!(r"\b({IDENT})\s*\(")).find_all(between);
        if calls.iter().any(|m| st(group(between, m, 1)) != "if") {
            continue;
        }
        if re(r"(?<!:):(?!:)|\b(?:return|switch)\b").search(between, 0).is_some() {
            continue;
        }
        if re(&format!(r"\b{v2s}\s*(?:[+*/&|^-]?=|\+\+|--)|(?&)\s*{v2s}\b")).search(between, 0).is_some() {
            continue;
        }
        let outside = cat(&[&body[..hs], &body[he..]]);
        if [v1, v3].iter().any(|x| re(&format!(r"\b{}\b", st(x))).search(&outside, 0).is_some()) {
            continue;
        }
        let mut all = header.to_vec();
        all.push('\n');
        all.extend_from_slice(source);
        let macros = macros_of(&all);
        let words = idents(&cat(&[group(body, &hit, 0), between]));
        if words.iter().any(|w| macros.contains(w)) {
            continue;
        }
        let block = slice(source, part.opening + 1 + hs, part.opening + 1 + he);
        let needle = cs(&format!("u32 {}", st(v3)));
        let mut block = block.to_vec();
        if let Some(p) = block.windows(needle.len()).position(|w| w == needle.as_slice()) {
            let mut t = block[..p].to_vec();
            t.extend(format!("short {}", st(v3)).chars());
            t.extend_from_slice(&block[p + needle.len()..]);
            block = t;
        }
        let mut text = cs("{");
        text.extend(guard_gate().chars());
        text.extend_from_slice(&block[1..]);
        result.push(("modular_guard_width".to_string(), edit(source, &[(part.opening + 1 + hs, part.opening + 1 + he, text)])));
    }
    result.truncate(2);
    result
}

pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if arch != Some(&cs("mips")[..]) || re(r"\b(?:asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut result = guards(source, name, arch, header);
    let decls = locals_for(&part);
    let (body, opening) = (part.body(), part.opening);
    let clean = &part.clean;
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*=\s*\(\s*s16\s*\)\s*\1\s*;")), body, 0, body.len()).into_iter().take(2) {
        if declared(&part, &decls, group(body, &hit, 1)).is_none() || has(source, "__repair_once") {
            continue;
        }
        let start = opening + 1 + hit[0].unwrap();
        let prefix = rstrip(slice(clean, 0, start));
        if let Some(l) = prefix.last() {
            if !";{}".contains(*l) {
                continue;
            }
        }
        let stop = opening + 1 + hit[1].unwrap();
        let mut text = cs("{int __repair_once;for(__repair_once=1;__repair_once;__repair_once=0){");
        text.extend_from_slice(slice(source, start, stop));
        text.extend(cs("}}"));
        result.push(("normalization_scope".to_string(), edit(source, &[(start, stop, text)])));
    }
    let halve_re = re(&format!(r"\b({IDENT})\s*=\s*\(\s*u32\s*\)\s*\1\s*>>\s*(1|{IDENT})\s*;"));
    for halve in finditer(&halve_re, body, 0, body.len()) {
        let (hs, he) = span(&halve, 0);
        let var = group(body, &halve, 1).to_vec();
        let shift = group(body, &halve, 2).to_vec();
        let (vs, shs) = (st(&var), st(&shift));
        let decl = declared(&part, &decls, &var);
        if shs != "1" {
            let shift_decl = declared(&part, &decls, &shift);
            let writes = finditer(&re(&format!(r"\b{shs}\s*=(?!=)\s*([^;{{}}]+);")), body, 0, body.len());
            if shift_decl.is_none()
                || writes.len() != 1
                || st(lstrip(rstrip(group(body, &writes[0], 1)))) != "1"
                || writes[0][0].unwrap() >= hs
                || re(&format!(r"(?&)\s*{shs}\b|\b{shs}\s*(?:[+*/&|^-]=|\+\+|--)|(?:\+\+|--)\s*{shs}\b")).search(body, 0).is_some()
            {
                continue;
            }
        }
        let Some(decl) = decl else { continue };
        if !["s32", "int", "signed int"].contains(&st(decl.type_(&part)).as_str()) || re(r"\btypedef\b").search(body, 0).is_some() {
            continue;
        }
        let tail = slice_from(body, he);
        let Some(arm) = re(&format!(r"\s*if\s*\(\s*{IDENT}\s*<\s*{vs}\s*\)\s*\{{\s*goto\s+{IDENT}\s*;\s*\}}")).match_at(tail, 0) else { continue };
        let stop = he + arm[1].unwrap();
        let head = &body[..hs];
        let assignments = finditer(&re(&format!(r"\b{vs}\s*=\s*({IDENT})->({IDENT})\s*;")), head, 0, head.len());
        let Some(first) = assignments.first() else { continue };
        let start = first[0].unwrap();
        let segment = slice(body, start, stop);
        let prefix = rstrip(&body[..start]);
        if let Some(l) = prefix.last() {
            if !";{}".contains(*l) {
                continue;
            }
        }
        let (pointer, field) = (group(head, first, 1).to_vec(), group(head, first, 2).to_vec());
        let (ps, fs) = (st(&pointer), st(&field));
        let mut context = header.to_vec();
        context.push('\n');
        context.extend_from_slice(slice(source, 0, opening));
        let mut all = header.to_vec();
        all.push('\n');
        all.extend_from_slice(source);
        let macros = macros_of(&all);
        if idents(segment).iter().any(|w| macros.contains(w)) {
            continue;
        }
        let pre_body = cat(&[slice(source, 0, opening), body]);
        let mut types: BTreeSet<Text> = BTreeSet::new();
        for m in re(&format!(r"\b({IDENT})\s*\*\s*{ps}\s*[;,)]")).find_all(&pre_body) {
            types.insert(group(&pre_body, &m, 1).to_vec());
        }
        if types.len() != 1 {
            continue;
        }
        let typ = st(types.iter().next().unwrap());
        if re(&format!(r"\bstruct\s+{typ}\s*\*\s*{ps}\b")).search(&pre_body, 0).is_some() {
            continue;
        }
        let records = finditer(&re(&format!(r"typedef\s+struct(?:\s+{IDENT})?\s*\{{([^{{}}]*)\}}\s*{typ}\s*;")), &context, 0, context.len());
        if records.len() != 1 {
            continue;
        }
        let record = group(&context, &records[0], 1);
        if re(&format!(r"\b(?:u16|unsigned\s+short)\s+{fs}\s*;")).search(record, 0).is_none() {
            continue;
        }
        if re(r"\b(?:return|break|continue|sizeof|typeof|__typeof__|_Alignof|_Generic)\b").search(segment, 0).is_some() {
            continue;
        }
        let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
        let set_of = |r: &crate::pyre::Regex, t: &[char]| -> BTreeSet<Text> { r.find_all(t).iter().map(|m| group(t, m, 1).to_vec()).collect() };
        let targets = set_of(&goto, segment);
        let labels = set_of(&re(&format!(r"(?<![\w?:])({IDENT})\s*:(?!:)")), segment);
        let external = cat(&[&body[..start], &body[stop..]]);
        let incoming = set_of(&goto, &external);
        if !targets.is_subset(&labels)
            || incoming.intersection(&labels).next().is_some()
            || !same_path(&part, opening + 1 + start, opening + 1 + hs)
            || re(r"\b(?:case|default)\b").search(segment, 0).is_some()
        {
            continue;
        }
        if has(record, "u16") && re(r"typedef\s+unsigned\s+short\s+u16\s*;").search(&context, 0).is_none() {
            continue;
        }
        let load = re(&format!(r"\b{vs}\s*=\s*{ps}->{fs}\s*;"));
        let loads = finditer(&load, segment, 0, segment.len());
        let stripped = sub(&load, segment, &[]);
        let stripped = sub(&re(&format!(r"\b{vs}\s*=\s*\(\s*u32\s*\)\s*{vs}\s*>>\s*{shs}\s*;")), &stripped, &[]);
        if loads.is_empty()
            || re(&format!(r"(?&)\s*{vs}\b|\b{vs}\s*(?:[+*/&|^-]?=|\+\+|--)|(?:\+\+|--)\s*{vs}\b")).search(&stripped, 0).is_some()
            || has(source, "__repair_phase_count")
        {
            continue;
        }
        let fresh = "__repair_phase_count";
        let mut text = slice(source, opening + 1 + start, opening + 1 + stop).to_vec();
        let tokens = finditer(&re(&format!(r"\b{vs}\b")), segment, 0, segment.len());
        for token in tokens.iter().rev() {
            let (ts, te) = span(token, 0);
            let before = rstrip(&segment[..ts]);
            if before.last() == Some(&'.') || (before.len() >= 2 && before[before.len() - 2..] == ['-', '>']) {
                continue;
            }
            let mut t = text[..ts].to_vec();
            t.extend(fresh.chars());
            t.extend_from_slice(&text[te..]);
            text = t;
        }
        if shs != "1" {
            let r = re(&format!(r"(\b{fresh}\s*=\s*\(\s*u32\s*\)\s*{fresh}\s*>>\s*){shs}\b"));
            let mut out = vec![];
            let mut at = 0;
            for m in r.find_all(&text) {
                out.extend_from_slice(&text[at..m[0].unwrap()]);
                out.extend_from_slice(group(&text, &m, 1));
                out.push('1');
                at = m[1].unwrap();
            }
            out.extend_from_slice(&text[at..]);
            text = out;
        }
        let qualified = {
            let r = re(&format!(r"\b{fresh}\s*=\s*{ps}->{fs}\s*;"));
            match r.search(&text, 0) {
                Some(m) => {
                    let mut t = text[..m[0].unwrap()].to_vec();
                    t.extend(format!("{fresh}=((volatile {typ}*){ps})->{fs};").chars());
                    t.extend_from_slice(&text[m[1].unwrap()..]);
                    t
                }
                None => text.clone(),
            }
        };
        let restore = cs(&format!("{vs}={fresh};"));
        let mut edits: Vec<(usize, usize, Text)> = vec![
            (opening + 1, opening + 1, cs(&format!("\nunsigned short {fresh};"))),
            (opening + 1 + start, opening + 1 + stop, cat(&[&text, &restore])),
        ];
        result.push(("count_phase_lifetime".to_string(), edit(source, &edits)));
        edits[1] = (opening + 1 + start, opening + 1 + stop, cat(&[&qualified, &restore]));
        result.push(("count_load_qualification".to_string(), edit(source, &edits)));
        let pre = slice(source, 0, opening);
        let callees: Vec<Text> = re(&format!(r"\bvoid\s+({IDENT})\s*\(\s*void\s*\)\s*;")).find_all(pre).iter().map(|m| group(pre, m, 1).to_vec()).filter(|x| !macros.contains(x)).collect();
        if !callees.is_empty() {
            for storage in ["u32", "short"] {
                if has(source, "__repair_guard_x") {
                    break;
                }
                let gate = if storage == "short" { guard_gate() } else { "" };
                let guard = format!(
                    "{{{gate}u32 __repair_guard_x={fresh};{storage} __repair_guard_y=__repair_guard_x;__repair_guard_y+={KEY};__repair_guard_y-={KEY};if(__repair_guard_y!=__repair_guard_x){{{}();}}}}",
                    st(&callees[0])
                );
                edits[1] = (opening + 1 + start, opening + 1 + stop, cat(&[&qualified, &cs(&guard), &restore]));
                result.push(("count_lifetime_bundle".to_string(), edit(source, &edits)));
            }
        }
        break;
    }
    result.truncate(8);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
    let header = a.get(3).map_or(vec![], |h| text(h));
    let show = |v: Vec<(String, Text)>| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]));
    match name {
        "count_lifetime_repairs.variants" => Some(show(variants(&text(a[0]), &text(a[1]), arch.as_deref(), &header))),
        "count_lifetime_repairs.guards" => Some(show(guards(&text(a[0]), &text(a[1]), arch.as_deref(), &header))),
        _ => None,
    }
}
