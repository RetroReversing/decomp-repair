//! branch_float_call_inline.py: branch-local float arguments inlined after splitting a shared call
//! (`tail_call_arm_repairs.variants` first). Complete for every argument.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::m2cfix::split_top_level;
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::tail_call_arm_repairs;
use super::wave3_m_util::{fullmatch, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "branch_float_call_inline";
const LIMIT: usize = 8;

fn txt(t: &[char]) -> String { t.iter().collect() }
fn g<'a>(t: &'a [char], c: &Caps, k: usize) -> &'a [char] { &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()] }
fn full(pat: &str, t: &[char]) -> Option<Caps> { fullmatch(&[&cs(pat)], 0, t) }

fn field_re() -> crate::pyre::Regex {
    re(&format!(r"M2C_FIELD\(\s*{IDENT}\s*,\s*f32\s*\*\s*,\s*{NUMBER}\s*\)"))
}

fn macro_defined(macros: &[char], name: &[char], undef: bool) -> bool {
    let kind = if undef { "(?:define|undef)" } else { "define" };
    re_m(&format!(r"^\s*#\s*{kind}\s+{}\b", txt(&escape(name)))).search(macros, 0).is_some()
}

fn idents(t: &[char]) -> Vec<Text> {
    re(r"\b[A-Za-z_]\w*\b").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_safe_value(value, floats, macros)`.
fn safe_value(value: &[char], floats: &[Text], macros: &[char]) -> bool {
    let (m2c, f32n) = (cs("M2C_FIELD"), cs("f32"));
    if idents(value).iter().any(|n| *n != m2c && *n != f32n && macro_defined(macros, n, true)) { return false; }
    let text = sub(&field_re(), &cs("0.0f"), value, 0);
    if full(r"[\w\s.+*/()\-]+", &text).is_none() || re(r"\+\+|--|/\*|//").search(&text, 0).is_some() { return false; }
    idents(&text).iter().all(|n| floats.contains(n) && !macro_defined(macros, n, true))
}

struct Use { args: (usize, usize), index: usize, a: usize, b: usize, value: Text }

fn inline(source: &[char], name: &[char], header: &[char]) -> Option<Text> {
    let (part, span) = (view(source, name)?, find(source, name)?);
    let clean = &part.clean;
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(clean, span.0, part.end), 0).is_some() { return None; }
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let macro_re = re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$");
    if re_m(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b").find_all(&macros).len() != 1 || macro_re.search(&macros, 0).is_none()
        || re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;").search(&macros, 0).is_some()
        || re_m(r"^\s*#\s*(?:define|undef)\s+f32\b").search(&macros, 0).is_some() { return None; }
    // declarations: name -> spans, in order of first appearance
    let mut declarations: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    let region = slice(clean, part.opening, part.end);
    for d in re_m(&format!(r"^[ \t]*f32\s+({IDENT})\s*;[ \t]*\n")).find_all(region) {
        let n = g(region, &d, 1).to_vec();
        let span = (part.opening + d[0].unwrap(), part.opening + d[1].unwrap());
        match declarations.iter_mut().find(|(k, _)| *k == n) {
            Some((_, v)) => v.push(span),
            None => declarations.push((n, vec![span])),
        }
    }
    let floats: Vec<Text> = declarations.iter().filter(|(_, v)| v.len() == 1).map(|(k, _)| k.clone()).collect();
    let mut sites: Vec<(Text, Vec<Use>)> = vec![];
    let call_re = re_m(&format!(r"^([ \t]*)({IDENT})\(([^;\n]*)\);[ \t]*(?:\n|$)"));
    let assign_re = format!(r"^([ \t]*)({IDENT})\s*=\s*([^;\n]+);[ \t]*(?:\n|$)");
    let simple_arg = format!(r"(?:&\s*)?{IDENT}|-?(?:0[xX][0-9A-Fa-f]+|\d+(?:\.\d*)?[fF]?)");
    let m2c = cs("M2C_FIELD");
    let f32n = cs("f32");
    for call in finditer(&call_re, clean, part.opening + 1, part.end) {
        let (cs0, ce0) = (call[0].unwrap(), call[1].unwrap());
        if re(r"/[*/]|#").search(slice(source, cs0, ce0), 0).is_some() { continue; }
        let callee = g(clean, &call, 2);
        let Some(proto) = re_m(&format!(r"^[^\n;{{}}]*\b{}\s*\(([^()]*)\)\s*;", txt(&escape(callee)))).search(slice(clean, 0, span.0), 0) else { continue };
        let plist = &slice(clean, 0, span.0)[proto[2].unwrap()..proto[3].unwrap()];
        let params: Vec<Text> = plist.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        let call_args = g(clean, &call, 3);
        let args = split_top_level(call_args);
        let arg_text = sub(&field_re(), &cs("0.0f"), call_args, 0);
        if args.len() != params.len()
            || args.iter().any(|a| full(&simple_arg, strip(a)).is_none())
            || re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\(")).search(&arg_text, 0).is_some()
            || idents(call_args).iter().any(|t| *t != m2c && *t != f32n && macro_defined(&macros, t, false))
            || macro_defined(&macros, callee, false) { continue; }
        let indent = g(clean, &call, 1);
        let mut preceding: Vec<(usize, usize, Text, Text)> = vec![];
        let mut pos = cs0;
        while pos > part.opening {
            let lo = part.opening;
            let start = clean[lo..(pos - 1).max(lo)].iter().rposition(|&c| c == '\n').map_or(0, |p| lo + p + 1);
            let Some(line) = full(&assign_re, slice(clean, start, pos)) else { break };
            let name = clean[start + line[4].unwrap()..start + line[5].unwrap()].to_vec();
            let value = clean[start + line[6].unwrap()..start + line[7].unwrap()].to_vec();
            if clean[start + line[2].unwrap()..start + line[3].unwrap()] != *indent || !floats.contains(&name)
                || re(r"/[*/]|#").search(slice(source, start, pos), 0).is_some() || !safe_value(&value, &floats, &macros) { break; }
            preceding.insert(0, (start, pos, name, value));
            pos = start;
        }
        for (index, arg) in args.iter().enumerate() {
            let var = strip(arg);
            if !floats.iter().any(|f| f == var) || full(r"f32(?:\s+\w+)?", &params[index]).is_none() { continue; }
            let matches: Vec<(usize, usize, &Text, usize)> =
                preceding.iter().enumerate().filter(|(_, e)| e.2 == var).map(|(k, e)| (e.0, e.1, &e.3, k)).collect();
            if matches.len() != 1 { continue; }
            let (a, b, value, k) = matches[0];
            let later: Vec<&Text> = preceding[k + 1..].iter().map(|e| &e.2).collect();
            if !safe_value(value, &floats, &macros)
                || later.iter().any(|o| re(&format!(r"\b{}\b", txt(&escape(o)))).search(value, 0).is_some()) { continue; }
            let u = Use { args: (call[6].unwrap(), call[7].unwrap()), index, a, b, value: value.clone() };
            match sites.iter_mut().find(|(k, _)| k.as_slice() == var) {
                Some((_, v)) => v.push(u),
                None => sites.push((var.to_vec(), vec![u])),
            }
        }
    }
    let mut eligible: Vec<(&Text, &Vec<Use>)> = vec![];
    for (var, uses) in &sites {
        let v = txt(&escape(var));
        if uses.len() < 2 || re(&format!(r"\b{v}\b")).find_all(part.body()).len() != 1 + 2 * uses.len()
            || re_m(&format!(r"^\s*#\s*define[^\n]*\b{v}\b")).search(&macros, 0).is_some() { continue; }
        eligible.push((var, uses));
    }
    if eligible.is_empty() { return None; }
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    let mut calls: Vec<((usize, usize), Vec<(usize, Text)>)> = vec![];
    for (var, uses) in eligible {
        let (a, b) = declarations.iter().find(|(k, _)| k == var).unwrap().1[0];
        changes.push((a, b, vec![]));
        for u in uses {
            changes.push((u.a, u.b, vec![]));
            let pos = match calls.iter().position(|(k, _)| *k == u.args) { Some(p) => p, None => { calls.push((u.args, vec![])); calls.len() - 1 } };
            match calls[pos].1.iter_mut().find(|(i, _)| *i == u.index) {
                Some(e) => e.1 = u.value.clone(),
                None => calls[pos].1.push((u.index, u.value.clone())),
            }
        }
    }
    for ((start, end), replacements) in calls {
        let mut args = split_top_level(slice(source, start, end));
        for (index, value) in replacements {
            let mut t = cs("(");
            t.extend_from_slice(strip(&value));
            t.push(')');
            args[index] = t;
        }
        let mut joined: Text = vec![];
        for (i, a) in args.iter().enumerate() {
            if i > 0 { joined.extend(cs(", ")); }
            joined.extend_from_slice(strip(a));
        }
        changes.push((start, end, joined));
    }
    Some(edit(source, &changes))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for (_, split) in tail_call_arm_repairs::variants(source, name) {
        if let Some(rewritten) = inline(&split, name, header) {
            out.push((cs(FAMILY), rewritten));
            if out.len() >= LIMIT { break; }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_float_call_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
