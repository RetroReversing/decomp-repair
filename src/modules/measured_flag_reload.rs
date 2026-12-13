//! measured_flag_reload.py: restore a measured post-store reload in a two-bit flag update. `None` (Python raises or keeps its
//! own reading): a numeric literal beyond 128 bits, or a hexadecimal digit that is not ASCII in an assembly row.
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "measured_flag_reload";

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn fm(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(pattern)], 0, t) }

/// `variants(source, name, header, rows)`; `rows` are `(_, target, candidate)` triples (the first item is unused).
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text)]) -> Option<Vec<(Text, Text)>> {
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(clean, 0).is_some()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s32|u32)\s*;").search(header, 0).is_some()
        || context.windows(14).any(|w| w.iter().copied().eq("__repair_flag_".chars()))
    {
        return Some(vec![]);
    }
    let Some(end) = close(clean, part.opening, '{', '}') else { return Some(vec![]) };
    let body = slice(clean, part.opening + 1, end - 1);
    let f = |obj: &str, off: &str| format!(r"M2C_FIELD\(\s*{obj}\s*,\s*s32\s*\*\s*,\s*{off}\s*\)");
    let pattern = format!(
        concat!(
            r"\s*if\s*\(\s*\(\s*u32\s*\)\s*\(\s*(?P<call>{i})\s*\(\s*\)\s*-\s*(?P<start>{n})\s*\)\s*<\s*(?P<limit>{n})\s*\)\s*\{{\s*",
            r"(?P<value>{i})\s*=\s*{f1}\s*\|\s*(?P<mask>{n})\s*;\s*",
            r"\}}\s*else\s*\{{\s*(?P=value)\s*=\s*{f2}\s*&\s*~\s*(?P=mask)\s*;\s*\}}\s*",
            r"(?P<old>{i})\s*=\s*{f2}\s*;\s*",
            r"{f2}\s*=\s*(?P=value)\s*;\s*",
            r"if\s*\(\s*(?P=old)\s*&\s*(?P<test>{n})\s*\)\s*\{{\s*",
            r"{f2}\s*=\s*\(\s*s32\s*\)\s*\(\s*(?P=old)\s*&\s*~\s*(?P=mask)\s*\)\s*;\s*\}}\s*"
        ),
        i = IDENT,
        n = NUMBER,
        f1 = f(&format!("(?P<base>{IDENT})"), "(?P<off>{NUMBER})").replace("{NUMBER}", NUMBER),
        f2 = f("(?P=base)", "(?P=off)"),
    );
    let source_re = rx(&[&cs(&pattern)], 0);
    let Some(hit) = source_re.search(body, 0) else { return Some(vec![]) };
    let g = |k: &str| grp(body, &hit, source_re.names[k]).unwrap().to_vec();
    let (hs, he) = span(&hit, 0);
    if !strip(slice(body, he, body.len())).is_empty() { return Some(vec![]); }
    let prefix = slice(body, 0, hs);
    let leftover = super::csource::sub(&re(&format!(r"\bs32\s+{IDENT}\s*;")), prefix, &[]);
    if !strip(&leftover).is_empty() { return Some(vec![]); }
    let (value, old, base, call) = (g("value"), g("old"), g("base"), g("call"));
    let four: BTreeSet<&Text> = [&value, &old, &base, &call].into_iter().collect();
    if four.len() != 4 { return Some(vec![]); }
    let mask = integer(&g("mask"))?;
    let test = integer(&g("test"))?;
    let offset = integer(&g("off"))?;
    if !(0 < mask && mask < 0x8000 && 0 < test && test < 0x10000 && (mask & test) == 0) { return Some(vec![]); }
    let mut decls: Vec<(Text, Text)> = vec![];
    for d in locals_for(&part) {
        let (n, t) = (d.name(&part).to_vec(), d.type_(&part).to_vec());
        match decls.iter_mut().find(|e| e.0 == n) { Some(e) => e.1 = t, None => decls.push((n, t)) }
    }
    let get = |n: &Text| decls.iter().find(|e| &e.0 == n).map(|e| e.1.clone());
    // `part.clean[part.clean.rfind(name, 0, part.opening):part.opening]`: -1 slices from the last character, empty here
    let signature: &[char] = {
        let m = name.len();
        let mut found: Option<usize> = None;
        if m <= part.opening {
            for st in (0..=part.opening - m).rev() {
                if clean[st..st + m] == *name { found = Some(st); break; }
            }
        }
        match found { Some(st) => &clean[st..part.opening], None => slice(clean, clean.len().saturating_sub(1), part.opening) }
    };
    let s32 = cs("s32");
    if get(&value).as_ref() != Some(&s32) || get(&old).as_ref() != Some(&s32)
        || re(&format!(r"\bvoid\s*\*\s*{}\s*(?:,|\))", esc(&base))).search(signature, 0).is_none()
        || re(&format!(r"\bs32\s+{}\s*\(\s*\)\s*;", esc(&call))).search(&context, 0).is_none()
        || re(&format!(r"\bs32\s+{}\s*\([^;{{}}]*\)\s*\{{", esc(&call))).search(clean, 0).is_some()
        || [&value, &old, &base].iter().any(|n| re(&format!(r"(?&)\s*{}\b", esc(n))).search(body, 0).is_some())
    {
        return Some(vec![]);
    }
    let macros: Vec<Text> = finditer(&re_m(r"^\s*#\s*define[^\n]*"), &context, 0, context.len()).iter().map(|m| grp(&context, m, 0).unwrap().to_vec()).collect();
    for n in [&value, &old, &base, &call] {
        let w = re(&format!(r"\b{}\b", esc(n)));
        if macros.iter().any(|l| w.search(l, 0).is_some()) { return Some(vec![]); }
    }
    let definitions: Vec<Text> = finditer(&re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b[^\n]*"), &context, 0, context.len()).iter().map(|m| grp(&context, m, 0).unwrap().to_vec()).collect();
    if definitions.len() != 1
        || fm(r"\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)\s*", &definitions[0]).is_none()
        || re(r"/[*/]|#").search(slice(source, part.opening + 1 + hs, part.opening + 1 + he), 0).is_some()
    {
        return Some(vec![]);
    }
    let mut target: Vec<Text> = vec![];
    let mut candidate: Vec<Text> = vec![];
    for (a, b) in rows {
        let lines = normalized_integer_lines(&[a.clone(), b.clone()])?;
        if !lines[0].is_empty() { target.push(lines[0].clone()); }
        if !lines[1].is_empty() { candidate.push(lines[1].clone()); }
    }
    let mut found = false;
    let beqz = re(r"beqz \$\w+, \d+\Z");
    if target.len() >= 3 {
        for i in 0..target.len() - 2 {
            let Some(store) = fm(&format!(r"sw (\$\w+), {offset}\((\$s[0-7])\)"), &target[i]) else { continue };
            let reg = grp(&target[i], &store, 2).unwrap().to_vec();
            let Some(reload) = fm(&format!(r"lw (\$\w+), {offset}\({}\)", esc(&reg)), &target[i + 1]) else { continue };
            let r1 = grp(&target[i + 1], &reload, 1).unwrap().to_vec();
            if fm(&format!(r"andi \$\w+, {}, {test}", esc(&r1)), &target[i + 2]).is_none() { continue; }
            let pos = |t: &Text| candidate.iter().position(|c| c == t);
            let clear: Text = cs(&format!("addiu $v1, $zero, {}", -mask - 1));
            if let (Some(pi), Some(pj)) = (pos(&target[i]), pos(&target[i + 1])) {
                if pj < pi && (0..target.len() - 1).any(|j| beqz.match_at(&target[j], 0).is_some() && target[j + 1] == clear) {
                    found = true;
                    break;
                }
            }
        }
    }
    if !found { return Some(vec![]); }
    let hv = |k: &str| g(k).iter().collect::<String>();
    let field = format!("M2C_FIELD({}, volatile s32 *, {})", base.iter().collect::<String>(), hv("off"));
    let (vs, os) = (value.iter().collect::<String>(), old.iter().collect::<String>());
    let replacement = format!(
        "\n    __repair_flag_call = {}();\n    __repair_flag_mask = ~{};\n    if ((u32) (__repair_flag_call - {}) < {}) {{\n        {vs} = {field} | {};\n    }} else {{\n        {vs} = {field} & __repair_flag_mask;\n    }}\n    {field} = {vs};\n    {os} = {field};\n    if ({os} & {}) {{\n        {field} = (s32) ({os} & ~{});\n    }}\n",
        call.iter().collect::<String>(), hv("mask"), hv("start"), hv("limit"), hv("mask"), hv("test"), hv("mask")
    );
    let edits: Vec<Edit> = vec![
        (part.opening + 1, part.opening + 1, cs("\n    s32 __repair_flag_call;\n    s32 __repair_flag_mask;")),
        (part.opening + 1 + hs, part.opening + 1 + he, cs(&replacement)),
    ];
    Some(vec![(cs(FAMILY), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_flag_reload.variants" => {
            let rows: Vec<(Text, Text)> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[1]), text(p[2])) }).collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
