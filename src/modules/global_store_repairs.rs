//! global_store_repairs.py: scalar-address lifetimes and split bitmask stores, proposed to the exact judge.
use super::csource::{blank, find, splitlines, strip, sub};
use super::integer_repair_support::{edit, refs, view, Decl, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close_paren, finditer, group, py_int, re, re_m, rstrip, span};
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn last_in(t: &[char], allowed: &str) -> bool {
    match t.last() {
        None => allowed.contains('\0'),
        Some(c) => allowed.contains(*c),
    }
}

/// `' '.join(text.split())`.
fn collapse(text: &[char]) -> Text {
    let words: Vec<&[char]> = text.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    let mut out: Text = vec![];
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    let add = |family: &str, edits: Vec<(usize, usize, Text)>, out: &mut Vec<(String, Text)>| {
        let text = edit(source, &edits);
        let entry = (family.to_string(), text);
        if !out.contains(&entry) && out.len() < 6 {
            out.push(entry);
        }
    };
    let clean = &part.clean;
    let declarations = re(&format!(r"\b(?P<type>{INTEGER})\s+(?P<name>{IDENT})\s*;")).find_all(clean);
    for d in &declarations {
        let (start, dend) = (d[0].unwrap(), d[1].unwrap());
        if !(part.opening < start && start < part.end) {
            continue;
        }
        let decl = Decl { start, end: dend, type_span: span(d, 1), name_span: span(d, 2) };
        let variable = decl.name(&part).to_vec();
        let vs = esc(&variable);
        if re(&format!(r"(?&)\s*{vs}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let pair = re(&format!(r"\b{vs}\s*=\s*(?P<global>{IDENT})\s*;\s*(?P=global)\s*=\s*(?P<callee>{IDENT})\s*\("));
        for hit in finditer(&pair, clean, dend, part.end) {
            if !last_in(rstrip(&clean[part.opening + 1..hit[0].unwrap()]), "\0;{}") {
                continue;
            }
            let Some(end) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
            let Some(tail) = re(r"\s*;").match_at(&clean[end..], 0) else { continue };
            let tail_end = tail[1].unwrap();
            let global_ = group(clean, &hit, 1).to_vec();
            let callee = group(clean, &hit, 2).to_vec();
            let mut haystack = header.to_vec();
            haystack.push('\n');
            haystack.extend_from_slice(&source[..part.opening]);
            let haystack = blank(&haystack);
            let gd = re(&format!(r"\bextern\s+{}\s+{}\s*;", esc(decl.type_(&part)), global_.iter().collect::<String>()));
            if gd.search(&haystack, 0).is_none() {
                continue;
            }
            let uses = refs(&part, &decl);
            if uses.len() != 2 || !uses.iter().all(|u| hit[0].unwrap() <= u.0 && u.0 < end) {
                continue;
            }
            let args = &clean[hit[1].unwrap()..end - 1];
            let fm = re(&format!(r"(?:{IDENT}|-?{NUMBER})\Z"));
            if !args.split(|&c| c == ',').all(|arg| fm.match_at(strip(arg), 0).is_some()) {
                continue;
            }
            let var_re = re(&format!(r"\b{vs}\b"));
            if var_re.find_all(args).len() != 1 {
                continue;
            }
            let pointer = "__repair_scalar_address";
            if re(&format!(r"\b{pointer}\b")).search(clean, 0).is_some() {
                continue;
            }
            let actual = &source[hit[1].unwrap()..end - 1];
            let au = var_re.search(args, 0).unwrap();
            let mut new_args: Text = actual[..au[0].unwrap()].to_vec();
            new_args.push('*');
            new_args.extend(pointer.chars());
            new_args.extend_from_slice(&actual[au[1].unwrap()..]);
            let mut text: Text = variable.clone();
            text.extend(" = ".chars());
            text.extend_from_slice(&callee);
            text.push('(');
            text.extend_from_slice(&new_args);
            text.extend(format!("); *{pointer} = ").chars());
            text.extend_from_slice(&variable);
            text.push(';');
            let mut prefix: Text = vec!['\n'];
            prefix.extend_from_slice(decl.type_(&part));
            prefix.extend(format!(" *{pointer} = &").chars());
            prefix.extend_from_slice(&global_);
            prefix.extend(";\n".chars());
            add("scalar_global_address", vec![(part.opening + 1, part.opening + 1, prefix), (hit[0].unwrap(), end + tail_end, text)], &mut out);
        }
    }
    let member = format!(r"{IDENT}(?:\s*->\s*{IDENT})+");
    let memory = format!(
        r"\*\(\s*(?:s32|u32|int|unsigned\s+int)\s*\*\s*\)\s*\(\s*(?:\(\s*(?:u8|char)\s*\*\s*\)\s*)?{IDENT}\s*\+\s*{NUMBER}\s*\)"
    );
    let mask = re(&format!(
        r"(?P<lhs>{memory}|{member})\s*=(?!=)\s*\(\s*(?P<again>[^;{{}}]+?)\s*&\s*(?P<a>0x[0-9a-fA-F]+[uU]?)\s*\)\s*&\s*(?P<b>0x[0-9a-fA-F]+[uU]?)\s*;"
    ));
    let types = re(r"\b(?:s32|int)\b");
    for hit in finditer(&mask, clean, part.opening + 1, part.end) {
        if !last_in(rstrip(&clean[part.opening + 1..hit[0].unwrap()]), "\0;{}") {
            continue;
        }
        let norm = |t: &[char]| -> Text { t.iter().filter(|&&c| !py_isspace(c)).copied().collect() };
        if norm(group(clean, &hit, 1)) != norm(group(clean, &hit, 2)) {
            continue;
        }
        let lhs = source[span(&hit, 1).0..span(&hit, 1).1].to_vec();
        let (a, b) = (group(clean, &hit, 3).to_vec(), group(clean, &hit, 4).to_vec());
        let build = |l: &[char]| -> Text {
            let mut t: Text = l.to_vec();
            t.extend(" &= ".chars());
            t.extend_from_slice(&a);
            t.extend("; ".chars());
            t.extend_from_slice(l);
            t.extend(" &= ".chars());
            t.extend_from_slice(&b);
            t.push(';');
            t
        };
        add("split_mask_stores", vec![(hit[0].unwrap(), hit[1].unwrap(), build(&lhs))], &mut out);
        let mut unsigned = lhs.clone();
        if let Some(m) = types.search(&lhs, 0) {
            let (s0, s1) = (m[0].unwrap(), m[1].unwrap());
            let rep = if lhs[s0..s1] == cs("s32")[..] { "u32" } else { "unsigned int" };
            unsigned = lhs[..s0].iter().chain(rep.chars().collect::<Vec<_>>().iter()).chain(lhs[s1..].iter()).copied().collect();
        }
        let has_unsigned = lhs.windows(8).any(|w| *w == cs("unsigned")[..]);
        if unsigned != lhs && !has_unsigned {
            add("split_mask_stores", vec![(hit[0].unwrap(), hit[1].unwrap(), build(&unsigned))], &mut out);
        }
    }
    out
}

const BYTE_STEP: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*|0)";

/// `int(text, 0)` for an optionally signed `0x..` or decimal literal with no leading zeros; `None` when the value is too wide.
fn int0(text: &[char]) -> Option<i128> {
    let digits = text.iter().position(|c| c.is_ascii_alphanumeric()).unwrap_or(0);
    if text.len() >= digits + 2 && text[digits] == '0' && (text[digits + 1] == 'x' || text[digits + 1] == 'X') {
        py_int(text, 16)
    } else {
        py_int(text, 10)
    }
}

/// `scoped_byte_updates(source, name, asm, header='')`; `None` where Python raises.
pub fn scoped_byte_updates(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !super::pattern_repairs::contains(asm, "%hi(") || !super::pattern_repairs::contains(asm, "lbu") {
        return Some(vec![]);
    }
    let comment = re(r"/\*[^\n]*?\*/");
    let stripped = sub(&comment, asm, &[]);
    let mut lines: Text = vec![];
    for (i, line) in splitlines(&stripped).iter().enumerate() {
        if i > 0 {
            lines.push('\n');
        }
        lines.extend(collapse(line));
    }
    let definition = find(source, name)?.0;
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean[..definition]);
    let function = &part.clean[definition..part.end.min(part.clean.len())];
    let mut both = context.clone();
    both.push('\n');
    both.extend_from_slice(part.body());
    let used: BTreeSet<Text> = re(IDENT).find_all(&both).iter().map(|m| group(&both, m, 0).to_vec()).collect();
    let mut pointer: Text = cs("__repair_byte_address");
    while used.contains(&pointer) {
        pointer.push('_');
    }
    let byte_update = re_m(&format!(
        r"(?m)^lui (?P<base>\$\w+), %hi\((?P<symbol>{IDENT})\)\naddiu (?P=base), (?P=base), %lo\((?P=symbol)\)\nlbu (?P<value>\$\w+), (?:0|0x0)?\((?P=base)\)\naddiu (?P=value), (?P=value), (?P<amount>-?{BYTE_STEP})\nsb (?P=value), (?:0|0x0)?\((?P=base)\)$"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    let clean = &part.clean;
    for target in byte_update.find_all(&lines) {
        let symbol = group(&lines, &target, 2).to_vec();
        if group(&lines, &target, 1) == group(&lines, &target, 3) {
            continue;
        }
        let ss: String = symbol.iter().collect();
        let decl = re(&format!(r"\bextern\s+(?P<type>u8|unsigned\s+char)\s+{ss}\s*;")).search(&context, 0);
        let shadow = re(&format!(r"\b(?:{INTEGER}|volatile|const)\s+\**\s*{ss}\b")).search(function, 0);
        let is_macro = re_m(&format!(r"(?m)^\s*#\s*define\s+{ss}\b")).search(&context, 0);
        let Some(decl) = decl else { continue };
        if shadow.is_some() || is_macro.is_some() {
            continue;
        }
        let dtype = group(&context, &decl, 1).to_vec();
        let update = re(&format!(r"\b{ss}\s*(?P<op>[+-])=\s*(?P<step>{BYTE_STEP})\s*;"));
        for hit in finditer(&update, clean, part.opening + 1, part.end) {
            if !last_in(rstrip(&clean[part.opening..hit[0].unwrap()]), ";{}") {
                continue;
            }
            let mut signed: Text = group(clean, &hit, 1).to_vec();
            signed.extend_from_slice(group(clean, &hit, 2));
            if int0(&signed)? != int0(group(&lines, &target, 4))? {
                continue;
            }
            let mut usable: Text = "{ ".chars().collect();
            usable.extend_from_slice(&dtype);
            usable.extend(" *".chars());
            usable.extend_from_slice(&pointer);
            usable.extend(" = &".chars());
            usable.extend_from_slice(&symbol);
            usable.extend("; *".chars());
            usable.extend_from_slice(&pointer);
            usable.push(' ');
            usable.extend_from_slice(group(clean, &hit, 1));
            usable.extend("= ".chars());
            usable.extend_from_slice(group(clean, &hit, 2));
            usable.extend("; }".chars());
            let proposal = ("scoped_byte_global_update".to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), usable)]));
            if !out.contains(&proposal) {
                out.push(proposal);
                if out.len() == 4 {
                    return Some(out);
                }
            }
        }
    }
    let _ = rx;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let enc = |r: &[(String, Text)]| list(r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]));
    match name {
        "global_store_repairs.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(enc(&variants(&text(a[0]), &text(a[1]), &header)))
        }
        "global_store_repairs.scoped_byte_updates" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(match scoped_byte_updates(&text(a[0]), &text(a[1]), &text(a[2]), &header) {
                Some(r) => enc(&r),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
