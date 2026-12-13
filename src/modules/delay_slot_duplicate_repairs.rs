//! delay_slot_duplicate_repairs.py: an assignment m2c wrote twice (once before an `if`, once at the end of its arm) moved
//! after the `if`. Complete for every argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from, span};
use super::wave3_m_util::{fullmatch, grp};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "delay_slot_duplicate";
const VALUE: &str = r"(?:[^;=!<>]|[!<>=]=|[<>]|!(?!=))+";

fn join_ws(t: &[char]) -> Text {
    let mut out = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) { if !out.is_empty() { out.push(' '); } out.extend_from_slice(w); }
    out
}

fn assigned(name: &str, text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn s(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') { Some(e) if e != 0 => e, _ => return vec![] };
    let mut result: Vec<(Text, Text)> = vec![];
    let pattern = re_m(&format!(r"^([ \t]*)({IDENT})\s*=(?!=)\s*({VALUE});[ \t]*\n[ \t]*if\s*\("));
    let region = slice(&clean, opening + 1, end);
    let first_re = re(&format!(r"[*\[]\s*\(|->|\[|\(\s*\*|\b{IDENT}\s*\("));
    let plain_value = cs(r"[\w\s()+\-*/%&|^<>~!=]+");
    let hex = re(r"\b0[xX][0-9a-fA-F]+\b");
    let ident_lb = re(&format!(r"(?<![\w.]){IDENT}"));
    let else_re = re(r"\s*else\b");
    let brace = re(r"\s*\{");
    let cmp = re(r"[!=<>]=|(?<![<>])[<>](?![<>=])");
    for hit in finditer(&pattern, region, 0, region.len()) {
        let start = opening + 1 + span(&hit, 0).0;
        let indent = grp(region, &hit, 1).unwrap();
        let var = grp(region, &hit, 2).unwrap();
        let value = strip(grp(region, &hit, 3).unwrap());
        let spaced: Text = { let mut o = vec![]; let mut i = 0; while i < value.len() { if value[i..].starts_with(&[' ', '*', ' ']) { o.extend(cs(" MUL ")); i += 3; } else { o.push(value[i]); i += 1; } } o };
        if first_re.search(&spaced, 0).is_some()
            || fullmatch(&[&plain_value], 0, value).is_none()
            || value.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) { continue; }
        let cond_open = opening + 1 + span(&hit, 0).1 - 1;
        let Some(cond_close) = close(&clean, cond_open, '(', ')').filter(|&c| c != 0) else { continue };
        let Some(block) = brace.match_at(slice(&clean, cond_close, end), 0) else { continue };
        let block_open = cond_close + block[1].unwrap() - 1;
        let Some(block_close) = close(&clean, block_open, '{', '}').filter(|&c| c != 0) else { continue };
        if else_re.match_at(slice(&clean, block_close, end), 0).is_some() { continue; }
        let arm = slice(&clean, block_open + 1, block_close - 1);
        let vs = s(var);
        let last_re = re(&format!(r"\n([ \t]*){vs}\s*=(?!=)\s*({VALUE});\s*$"));
        let Some(last) = last_re.search(arm, 0) else { continue };
        if join_ws(grp(arm, &last, 2).unwrap()) != join_ws(value) { continue; }
        let last_start = block_open + 1 + last[0].unwrap();
        let before_last = &arm[..last[0].unwrap()];
        let condition = slice(&clean, cond_open, cond_close);
        let mut cb: Text = condition.to_vec();
        cb.extend_from_slice(before_last);
        let value_nohex = super::wave3_m_util::sub(&hex, &[], value, 0);
        let names: BTreeSet<Text> = finditer(&ident_lb, &value_nohex, 0, value_nohex.len()).iter().map(|m| grp(&value_nohex, m, 0).unwrap().to_vec()).collect();
        if re(&format!(r"\b{vs}\b")).search(&cb, 0).is_some() || names.contains(var) { continue; }
        let whole = slice(&clean, opening, end);
        if names.iter().any(|n| { let ns = s(n); assigned(&ns, &cb) || re(&format!(r"(?&)\s*{ns}\b")).search(whole, 0).is_some() }) { continue; }
        let line_end = clean[start.min(clean.len())..].iter().position(|&c| c == '\n').map_or(0, |p| p + start + 1);
        let from = block_open + 1 + last[5].unwrap();
        let last_end = clean[from.min(clean.len())..].iter().position(|&c| c == ';').map_or(0, |p| p + from + 1);
        let mut text: Text = slice(source, 0, start).to_vec();
        text.extend_from_slice(slice(source, line_end, last_start));
        text.extend_from_slice(slice(source, last_end, block_close));
        text.push('\n');
        text.extend_from_slice(indent);
        text.extend_from_slice(slice(source, start + indent.len(), line_end.wrapping_sub(1)));
        text.extend_from_slice(slice_from(source, block_close));
        result.push((cs(FAMILY), text.clone()));
        if cmp.search(value, 0).is_some() {
            let at = (start as isize + (last_start as isize - line_end as isize) + (block_close as isize - last_end as isize)) as usize;
            if let Some(inl) = inlined(&text, var, value, &names, at) { result.push((cs(FAMILY), inl)); }
        }
    }
    result.truncate(4);
    result
}

/// `_inlined(text, var, value, names, at)`.
fn inlined(text: &[char], var: &[char], value: &[char], names: &BTreeSet<Text>, at: usize) -> Option<Text> {
    let clean = blank(text);
    let vs = s(var);
    if at > clean.len() { return None; }
    let line = re(&format!(r"\n[ \t]*{vs}\s*=(?!=)[^;]*;")).match_at(&clean, at)?;
    let (ls, le) = span(&line, 0);
    let rest = slice_from(&clean, le);
    let word = re(&format!(r"(?<![\w.>]){vs}\b"));
    let uses = finditer(&word, rest, 0, rest.len());
    if uses.len() != 1 || assigned(&vs, rest) { return None; }
    let use_ = le + uses[0][0].unwrap();
    let mid = slice(&clean, le, use_);
    if names.iter().any(|n| assigned(&s(n), mid)) || re(r"\b(?:for|while|do|goto)\b|\bcase\b|\}").search(mid, 0).is_some() { return None; }
    let mut out: Text = slice(text, 0, use_).to_vec();
    out.push('(');
    out.extend_from_slice(value);
    out.push(')');
    out.extend_from_slice(slice_from(text, use_ + var.len()));
    let mut o2: Text = slice(&out, 0, ls).to_vec();
    o2.extend_from_slice(slice_from(&out, le));
    let out = o2;
    let cb = blank(&out);
    if let Some(d) = re_m(&format!(r"^[ \t]*[\w ]+?\s+{vs}\s*;[ \t]*\n")).search(&cb, 0) {
        if finditer(&word, &cb, 0, cb.len()).len() == 1 {
            let mut o3: Text = slice(&out, 0, d[0].unwrap()).to_vec();
            o3.extend_from_slice(slice_from(&out, d[1].unwrap()));
            return Some(o3);
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "delay_slot_duplicate_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
        _ => None,
    }
}
