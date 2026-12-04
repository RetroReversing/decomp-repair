//! measured_field_base_lifetimes.py: keep the measured global-pointer snapshots across a field store and call.
//! `None` (keep the Python): a hexadecimal digit that is not ASCII in the assembly rows, or a literal `integer` cannot read.
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "measured_field_base_lifetimes";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn full(pattern: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(t, 0).is_some()
}

fn typedef_aliases(context: &[char], typ: &str) -> Vec<Text> {
    re(&format!(r"\btypedef\s+([^;{{}}]+?)\s+{typ}\s*;")).find_all(context).iter().map(|m| group(context, m, 1).to_vec()).collect()
}

/// The last character of `text.rstrip()` is one of `; { }` (the tuple test in the Python: an empty text is not).
fn after_statement(text: &[char]) -> bool {
    matches!(rstrip(text).last(), Some(';' | '{' | '}'))
}

fn assigns(t: &[char]) -> bool {
    re(r"\+\+|--|(?<![=!<>])=(?!=)").search(t, 0).is_some()
}

fn word_in(t: &[char], w: &[char]) -> bool {
    re(&format!(r"\b{}\b", esc(w))).search(t, 0).is_some()
}

/// `variants(source, name, header, rows)`; `rows` are `(tag, target_asm, candidate_asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Vec<Text>]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let end = match close(&part.clean, part.opening, '{', '}') { Some(e) if e != 0 => e, _ => return Some(vec![]) };
    let body = slice(&part.clean, part.opening + 1, end - 1);
    if re(r"/\*|//").search(slice(source, part.opening + 1, end - 1), 0).is_some()
        || re_m(r"^\s*#").search(slice(source, part.opening + 1, end - 1), 0).is_some()
    {
        return Some(vec![]);
    }
    let mut sides: [Text; 2] = [vec![], vec![]];
    for (k, side) in [1usize, 2].iter().enumerate() {
        let lines: Vec<Text> = rows.iter().map(|r| r[*side].clone()).filter(|l| !l.is_empty()).collect();
        let norm = normalized_integer_lines(&lines)?;
        for (i, l) in norm.iter().enumerate() {
            if i > 0 { sides[k].push('\n'); }
            sides[k].extend_from_slice(l);
        }
    }
    let [target, candidate] = sides;
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(source);
    let context = blank(&joined);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})")).find_all(&context).iter().map(|m| group(&context, m, 1).to_vec()).collect();
    let wanted: BTreeSet<Text> = [cs("u8"), cs("u16"), cs("M2C_FIELD")].into_iter().collect();
    let hit: BTreeSet<Text> = macros.intersection(&wanted).cloned().collect();
    let only: BTreeSet<Text> = [cs("M2C_FIELD")].into_iter().collect();
    if hit != only || re_m(r"^\s*#\s*undef\s+M2C_FIELD\b").search(&context, 0).is_some() { return Some(vec![]); }
    for (typ, expected) in [("s8", r"(?:signed\s+)?char"), ("u8", r"unsigned\s+char"), ("u16", r"unsigned\s+short(?:\s+int)?")] {
        let aliases = typedef_aliases(&context, typ);
        if aliases.len() != 1 || !full(expected, strip(&aliases[0])) { return Some(vec![]); }
    }
    let macro_ = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s+([^\n]+)").find_all(&context);
    let squeezed: Text = macro_.first().map(|m| group(&context, m, 1).iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()).unwrap_or_default();
    if macro_.len() != 1 || squeezed != cs("(*(type_ptr)((s8*)(expr)+(offset)))") { return Some(vec![]); }
    let idents: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| group(body, m, 0).to_vec()).collect();
    if re(r"\b(?:__repair_firstbase|__repair_storebase)\b").search(&context, 0).is_some()
        || re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some()
        || macros.iter().any(|m| *m != cs("M2C_FIELD") && idents.contains(m))
    {
        return Some(vec![]);
    }
    let offset = part.opening + 1;
    let head: &[char] = {
        let pre = slice(&part.clean, 0, part.opening);
        match pre.iter().rposition(|&c| c == '(') { Some(p) => &pre[p + 1..], None => pre }
    };
    let basic = |g: &[char]| -> bool {
        macros.contains(g) || word_in(head, g)
            || re(&format!(r"\b(?:void|char|int|s32|u32)\s*\*\s*{}\b", esc(g))).search(body, 0).is_some()
            || re(&format!(r"\bextern\s+void\s*\*\s*{}\s*;", esc(g))).search(&context, 0).is_none()
    };

    let read_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*M2C_FIELD\(\s*({IDENT})\s*,\s*u8\s*\*\s*,\s*({NUMBER})\s*\)\s*;"));
    let mut changes: Vec<Vec<Edit>> = vec![];
    for read in read_re.find_all(body) {
        let (r_start, r_end) = span(&read, 0);
        let mode = group(body, &read, 1);
        let g = group(body, &read, 2);
        if re(&format!(r"\bu8\s+{}\s*;", esc(mode))).search(body, 0).is_none() || !after_statement(slice(body, 0, r_start)) { continue; }
        if basic(g) { continue; }
        let rest = slice_from(body, r_end);
        let store_re = re(&format!(r"M2C_FIELD\(\s*({})\s*,\s*u8\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*[^;{{}}]+;", esc(g)));
        let Some(store) = store_re.search(rest, 0) else { continue };
        let (s0, s1) = span(&store, 0);
        let (start, stop) = (r_end + s0, r_end + s1);
        let between = slice(body, r_end, start);
        let between_re = format!(r"\s*{IDENT}\s*=\s*[^;{{}}]+;\s*if\s*\(\s*{}\s*==\s*0\s*\)\s*\{{\s*", esc(mode));
        if !full(&between_re, between) { continue; }
        let eq = between.iter().position(|&c| c == '=').map_or(0, |p| p + 1);
        if assigns(slice_from(between, eq)) { continue; }
        let calls = re(&format!(r"\b({IDENT})\s*\(")).find_all(between);
        if calls.iter().any(|m| { let c = group(between, m, 1); c != cs("M2C_FIELD") && c != cs("if") }) { continue; }
        let after = slice_from(body, stop);
        let call_re = re(&format!(r"\s*({IDENT})\s*\(([^;{{}}]+),\s*({})\s*\)\s*;", esc(g)));
        let Some(call) = call_re.match_at(after, 0) else { continue };
        let callee = group(after, &call, 1);
        if macros.contains(callee) { continue; }
        let args = group(after, &call, 2);
        let arg_calls = re(&format!(r"\b({IDENT})\s*\(")).find_all(args);
        if arg_calls.iter().any(|m| group(args, m, 1) != cs("M2C_FIELD")) { continue; }
        let store_text = group(rest, &store, 0);
        let tail = &store_text[store_text.iter().position(|&c| c == '=').unwrap() + 1..];
        let mut probe = args.to_vec();
        probe.extend_from_slice(tail);
        if assigns(&probe) { continue; }
        let dest = integer(group(rest, &store, 2))?;
        let (gpat, cpat) = (esc(g), esc(callee));
        let t_re = rx(&[&cs(&format!(r"lui \$a2, %hi\({gpat}\)\nlw \$a2, %lo\({gpat}\)\(\$a2\).*?sb \$v0, {dest}\(\$a2\).*?jal {cpat}"))], DOTALL);
        if t_re.search(&target, 0).is_none() { continue; }
        if re(&format!(r"sb \$v0, {dest}\(\$a2\)\nlui \$a2, %hi\({gpat}\)")).search(&candidate, 0).is_none() { continue; }
        let (g0, g1) = span(&read, 2);
        let (sg0, sg1) = span(&store, 1);
        let (cg0, cg1) = span(&call, 3);
        changes.push(vec![
            (offset, offset, cs("\n    void *__repair_firstbase;")),
            (offset + r_start, offset + r_start, [cs("__repair_firstbase = "), g.to_vec(), cs(";\n    ")].concat()),
            (offset + g0, offset + g1, cs("__repair_firstbase")),
            (offset + r_end + sg0, offset + r_end + sg1, cs("__repair_firstbase")),
            (offset + stop + cg0, offset + stop + cg1, cs("__repair_firstbase")),
        ]);
        break;
    }
    let mut second: Vec<Edit> = vec![];
    let store_call = re(&format!(
        r"(?<![\w.>])M2C_FIELD\(\s*({IDENT})\s*,\s*u8\s*\*\s*,\s*({NUMBER})\s*\)\s*=\s*\(u8\)\s*M2C_FIELD\(\s*({IDENT})\s*,\s*u16\s*\*\s*,\s*({NUMBER})\s*\)\s*;\s*({IDENT})\s*\(\s*\3\s*,\s*\1\s*\)\s*;"
    ));
    for hit in store_call.find_all(body) {
        let (h0, h1) = span(&hit, 0);
        let g = group(body, &hit, 1);
        let callee = group(body, &hit, 5);
        let arg = group(body, &hit, 3);
        if !after_statement(slice(body, 0, h0)) { continue; }
        if macros.contains(g) || macros.contains(callee) || macros.contains(arg) || basic(g) { continue; }
        let src = integer(group(body, &hit, 4))?;
        let dest = integer(group(body, &hit, 2))?;
        if re(&format!(r"lhu \$v0, {src}\(\$a0\)\njal {}\nsb \$v0, {dest}\(\$a1\)", esc(callee))).search(&target, 0).is_none() { continue; }
        if re(&format!(r"sb \$v0, {dest}\(\$a1\)\nlui \$a1, %hi\({}\)", esc(g))).search(&candidate, 0).is_none() { continue; }
        let whole = slice(body, h0, h1);
        let lasts = re(&format!(r"\b{}\b", esc(g))).find_all(whole);
        let last = span(lasts.last().unwrap(), 0);
        let (g0, g1) = span(&hit, 1);
        second = vec![
            (offset, offset, cs("\n    void *__repair_storebase;")),
            (offset + h0, offset + h0, [cs("__repair_storebase = "), g.to_vec(), cs(";\n        ")].concat()),
            (offset + g0, offset + g1, cs("__repair_storebase")),
            (offset + h0 + last.0, offset + h0 + last.1, cs("__repair_storebase")),
        ];
        break;
    }
    let mut out: Vec<(Text, Text)> = changes.iter().map(|c| (cs(FAMILY), edit(source, c))).collect();
    if !second.is_empty() {
        out.push((cs(FAMILY), edit(source, &second)));
        if let Some(first) = changes.first() {
            let both: Vec<Edit> = first.iter().chain(second.iter()).cloned().collect();
            out.push((cs(FAMILY), edit(source, &both)));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_field_base_lifetimes.variants" => {
            let rows: Vec<Vec<Text>> = items(a[3]).iter().map(|r| items(r).iter().map(|x| text(x)).collect()).collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
