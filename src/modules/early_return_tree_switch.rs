//! early_return_tree_switch.py: a three-value switch recovered from an early-return compare tree. Complete.
use super::arm_block_support::statements;
use super::compare_tree_default_switch::statement_if;
use super::csource::{blank, find, strip};
use super::pattern_repairs::{lstrip, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, int0};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "early_return_tree_switch";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|0|[1-9][0-9]*)";
const CAST: &str = r"(?:\(\s*(?:s32|int|signed\s+int)\s*\)\s*)?";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn st(t: &[char]) -> String { t.iter().collect() }

/// `_condition(text, op)`: `(name, number)`; a number beyond 128 bits is `u128::MAX` (no comparison here can tell it apart).
fn cond(text: &[char], op: &str) -> Option<(Text, u128)> {
    let pat = cs(&format!(r"\s*{CAST}({IDENT})\s*{op}\s*({NUMBER})\s*"));
    let m = fullmatch(&[&pat], 0, text)?;
    let n = grp(text, &m, 2).unwrap();
    Some((grp(text, &m, 1).unwrap().to_vec(), int0(n).ok().flatten().unwrap_or(u128::MAX)))
}

fn guard(clean: &[char], at: usize, end: usize, name: &[char], value: u128) -> Option<usize> {
    let p = statement_if(clean, at)?;
    if p.other.is_some() || p.end > end { return None; }
    if cond(slice(clean, p.cond.0, p.cond.1), "!=") != Some((name.to_vec(), value)) { return None; }
    fullmatch(&[&cs(r"\s*return\s*;\s*")], 0, slice(clean, p.then.0, p.then.1))?;
    Some(p.end)
}

fn body(source: &[char], clean: &[char], start: usize, end: usize) -> Result<Option<Text>, ()> {
    let text = slice(clean, start, end);
    let parts = statements(clean, start as isize, end as isize).ok_or(())?;
    let Some(&(la, lb)) = parts.last() else { return Ok(None) };
    if fullmatch(&[&cs(r"return\s*;")], 0, strip(slice(clean, la, lb))).is_none() { return Ok(None); }
    if !strip(slice(clean, lb, end)).is_empty() { return Ok(None); }
    if re(&format!(r"\b(?:break|continue|goto|case|default|asm|__asm__|typedef|struct|union|enum)\b|(?<![\w?:]){IDENT}\s*:(?!:)")).search(text, 0).is_some() { return Ok(None); }
    if re(&format!(r"(?:^|[;{{}}])\s*(?:(?:const|volatile|static|struct)\s+)*{IDENT}\s*(?:\*\s*|\s+){IDENT}\s*(?:[;=,\[])")).search(text, 0).is_some() { return Ok(None); }
    Ok(Some(strip(slice(source, start, end)).to_vec()))
}

fn variants_inner(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Result<Vec<(String, Text)>, ()> {
    for f in flags {
        let f = st(f);
        if ["-D", "-include", "-imacros", "-Wp,", "-Xpreprocessor", "@"].iter().any(|p| f.starts_with(p)) { return Ok(vec![]); }
    }
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let inner = slice(&clean, opening + 1, span.1);
    if re(&format!(r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{")).search(inner, 0).is_some() { return Ok(vec![]); }
    let both: Text = [source.to_vec(), vec!['\n'], header.to_vec()].concat();
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b").search(&both, 0).is_some()
        || re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(slice(&clean, opening, span.1), 0).is_some() { return Ok(vec![]); }
    let macros: Text = {
        let mut parts: Vec<Text> = vec![];
        for m in re_m(r"^\s*#\s*define\b[^\n]*(?:\\\n[^\n]*)*").find_all(&both) { parts.push(both[m[0].unwrap()..m[1].unwrap()].to_vec()); }
        parts.join(&'\n')
    };
    let macro_names: Vec<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")).find_all(&macros).iter().map(|m| grp(&macros, m, 1).unwrap().to_vec()).collect();
    let banned = ["if", "else", "switch", "case", "default", "break", "return", "s32", "int", "signed"];
    if macro_names.iter().any(|n| banned.iter().any(|b| cs(b) == *n)) { return Ok(vec![]); }
    let mut out = vec![];
    let function_text = slice(&clean, span.0, span.1);
    for hit in re(r"\bif\s*\(").find_all(inner) {
        let at = opening + 1 + hit[0].unwrap();
        let Some(outer) = statement_if(&clean, at) else { continue };
        if outer.other.is_some() { continue; }
        let Some((variable, middle)) = cond(slice(&clean, outer.cond.0, outer.cond.1), "!=") else { continue };
        let v = esc(&variable);
        if middle < 1 || middle >= 0x7fffffff || re(&format!(r"\b{v}\b")).search(&macros, 0).is_some() { continue; }
        let decl_re = re(&format!(r"\b((?:(?:volatile|static|register|const)\s+)*(?:s32|int|signed\s+int))\s+({v})\b"));
        let decls = decl_re.find_all(function_text);
        if decls.len() != 1 || re(r"\b(?:volatile|static)\b").search(grp(function_text, &decls[0], 1).unwrap(), 0).is_some() { continue; }
        let decl_name_start = decls[0][4].unwrap();
        let shadow = re(&format!(r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*{IDENT}\s*(?:\*\s*|\s+)({v})\s*(?:[;=,\[)]|$)"));
        if shadow.find_all(function_text).iter().any(|m| m[2].unwrap() != decl_name_start) { continue; }
        let probe: Text = [grp(function_text, &decls[0], 1).unwrap(), slice(&clean, at, outer.end)].concat();
        if re(r"\bs32\b").search(&probe, 0).is_some() {
            let aliases: Vec<Text> = {
                let b = blank(&both);
                re(r"\btypedef\s+([^;{}]+)\s+s32\s*;").find_all(&b).iter().map(|m| grp(&b, m, 1).unwrap().to_vec()).collect()
            };
            let spelled = |a: &Text| -> String { st(a).split_whitespace().collect::<Vec<_>>().join(" ") };
            if aliases.is_empty() || aliases.iter().any(|a| !["int", "signed", "signed int"].contains(&spelled(a).as_str())) { continue; }
        }
        if re(&format!(r"(?&)\s*\(*\s*{v}\b")).search(function_text, 0).is_some() { continue; }
        let lead = |t: &[char]| t.len() - lstrip(t).len();
        let then_seg = slice(&clean, outer.then.0, outer.then.1);
        let high_at = outer.then.0 + lead(then_seg);
        let Some(high) = statement_if(&clean, high_at) else { continue };
        if high.other.is_some() || high.end >= outer.then.1 { continue; }
        if cond(slice(&clean, high.cond.0, high.cond.1), ">=") != Some((variable.clone(), middle + 1)) { continue; }
        let guard_at = high.then.0 + lead(slice(&clean, high.then.0, high.then.1));
        let high_start = guard(&clean, guard_at, high.then.1, &variable, middle + 1);
        let low_at = high.end + lead(slice(&clean, high.end, outer.then.1));
        let low_start = guard(&clean, low_at, outer.then.1, &variable, middle - 1);
        let (Some(high_start), Some(low_start)) = (high_start, low_start) else { continue };
        let Some(high_body) = body(source, &clean, high_start, high.then.1)? else { continue };
        let Some(low_body) = body(source, &clean, low_start, outer.then.1)? else { continue };
        let bodies: Text = [slice(&clean, high_start, high.then.1), slice(&clean, low_start, outer.then.1)].concat();
        if re(&format!(r"(?<![\w.>]){v}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{v}\b")).search(&bodies, 0).is_some() { continue; }
        if re(IDENT).find_all(&bodies).iter().any(|m| macro_names.contains(&bodies[m[0].unwrap()..m[1].unwrap()].to_vec())) { continue; }
        let indent = re(r"[ \t]*$").search(slice(source, 0, at), 0).map(|m| st(&source[m[0].unwrap()..m[1].unwrap()])).unwrap_or_default();
        let var = st(&variable);
        let (hb, lb) = (st(&high_body), st(&low_body));
        let replacement = format!("switch ({var}) {{\n{indent}case {}:\n{indent}    {lb}\n{indent}case {middle}:\n{indent}    break;\n{indent}case {}:\n{indent}    {hb}\n{indent}default:\n{indent}    return;\n{indent}}}", middle - 1, middle + 1);
        out.push((FAMILY.to_string(), [slice(source, 0, at), &cs(&replacement), slice_from(source, outer.end)].concat()));
        if out.len() == 4 { break; }
    }
    Ok(out)
}

/// `variants(source, name, header='', flags=None)`; `None` where `statements` would index past the text.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(String, Text)>> { variants_inner(source, name, header, flags).ok() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "early_return_tree_switch.variants" => {
            let flags: Vec<Text> = if a[3] == "none" { vec![] } else { items(a[3]).iter().map(|x| text(x)).collect() };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
