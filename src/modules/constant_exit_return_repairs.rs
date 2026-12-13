//! constant_exit_return_repairs.py: a constant m2c returned through the variable that holds the result, returned directly instead.
use super::csource::{blank, find, rfind_char, strip};
use super::pattern_repairs::{close, slice, slice_from};
use super::wave3_m_util::find_ch;
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "constant_exit_return";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

type Text = Vec<char>;

fn pat(p: &str, flags: u32) -> Regex { rx(&[&cs(&p.replace("@I", IDENT).replace("@N", NUMBER))], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }
fn cap<'a>(text: &'a [char], m: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (m.get(2 * n).copied().flatten(), m.get(2 * n + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&text[a..b]), _ => None }
}
fn rstrip(x: &[char]) -> &[char] { &x[..x.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)] }
fn count(x: &[char], c: char) -> usize { x.iter().filter(|&&d| d == c).count() }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
/// `re.fullmatch` as a match anchored at both ends.
fn full(p: &str, text: &[char]) -> bool { pat(&format!("(?:{p})\\Z"), 0).match_at(text, 0).is_some() }

fn guarded_binary_return(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let region = slice(clean, opening, end);
    let entry = pat(r"^(?P<indent>[ \t]*)(?P<var>@I)\s*=\s*0\s*;\s*if\s*\(\s*(?P<ptr>@I)\s*!=\s*NULL\s*\)\s*\{", MULTILINE).search(region, 0)?;
    let (e_start, e_end) = (entry[0].unwrap(), entry[1].unwrap());
    let prefix = rstrip(slice(clean, opening + 1, opening + e_start));
    if count(prefix, '{') != count(prefix, '}') || (!prefix.is_empty() && !matches!(prefix[prefix.len() - 1], ';' | '}')) { return None; }
    let block_start = opening + e_end - 1;
    let block_end = close(clean, block_start, '{', '}')?;
    let result = st(cap(region, &entry, 2).unwrap());
    let pointer = st(cap(region, &entry, 3).unwrap());
    if !full(&format!(r"\s*return\s+{result}\s*;\s*\}}\s*"), slice(clean, block_end, end)) { return None; }
    let body = slice(clean, opening + 1, end - 1);
    if pat(&format!(r"\b{result}\b"), 0).find_all(body).len() != 5
        || pat(&format!(r"^\s*s32\s+{result}\s*;"), MULTILINE).search(body, 0).is_none()
        || pat(r"\b(?:goto|asm|__asm__|volatile)\b", 0).search(body, 0).is_some() { return None; }
    let inner_region = slice(clean, block_start + 1, block_end - 1);
    let tail = pat(&format!(
        r"^(?P<indent>[ \t]*){result}\s*=\s*1\s*;\s*if\s*\(\s*(?P<flag>M2C_FIELD\(\s*{pointer}\s*,\s*u8\s*\*\s*,\s*@N\s*\))\s*!=\s*0\s*\)\s*\{{\s*(?P<call>@I\(\s*{pointer}\s*\));\s*{result}\s*=\s*0\s*;\s*\}}\s*$"), MULTILINE)
        .search(inner_region, 0)?;
    let middle = slice(clean, block_start + 1, block_start + 1 + tail[0].unwrap());
    if count(middle, '{') != count(middle, '}') { return None; }
    let off = block_start + 1;
    let flag = &source[off + tail[4].unwrap()..off + tail[5].unwrap()];
    let call = &source[off + tail[6].unwrap()..off + tail[7].unwrap()];
    let indent = cap(region, &entry, 1).unwrap();
    let inner = cap(inner_region, &tail, 1).unwrap();
    let head = t(&format!("{}if ({pointer} == NULL) return 0;\n{}{{", st(indent), st(indent)));
    let ending = t(&format!("{}if ({} == 0) return 1;\n{}{};\n{}}}\n{}return 0;\n}}", st(inner), st(flag), st(inner), st(call), st(indent), st(indent)));
    Some(cat(&[&source[..opening + e_start], &head, slice(source, block_start + 1, off + tail[0].unwrap()), &ending, slice_from(source, end)]))
}

fn float_identity_returns(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Text> {
    let region = slice(clean, opening + 1, end);
    let prefix = pat(r"^(?P<indent>[ \t]*)(?P<result>@I)\s*=\s*(?P<value>@I)\s*;\s*if\s*\(\s*\(\s*(?P<left>@I)\s*\|\s*(?P<right>@I)\s*\)\s*==\s*0\s*\)\s*\{\s*(?P<inner>[ \t]*)(?P=result)\s*=\s*0\.0\s*;\s*if\s*\(\s*(?P=value)\s*!=\s*0\.0\s*\)\s*\{", MULTILINE)
        .search(region, 0)?;
    let start = opening + 1 + prefix[0].unwrap();
    let before = rstrip(slice(clean, opening + 1, start));
    if count(before, '{') != count(before, '}') || (!before.is_empty() && !matches!(before[before.len() - 1], ';' | '}')) { return None; }
    let nested = opening + prefix[1].unwrap();
    let nested_end = close(clean, nested, '{', '}')?;
    let result = st(cap(region, &prefix, 2).unwrap());
    let value = st(cap(region, &prefix, 3).unwrap());
    if !full(&format!(r"\s*\}}\s*return\s+{result}\s*;\s*\}}"), slice(clean, nested_end, end)) { return None; }
    let body = slice(clean, opening + 1, end - 1);
    if value == result || pat(&format!(r"\b{result}\b"), 0).find_all(body).len() != 6
        || pat(&format!(r"^[ \t]*(?:f64|double)\s+{result}\s*;"), MULTILINE).search(before, 0).is_none()
        || pat(r"\b(?:asm|__asm__|volatile)\b", 0).search(body, 0).is_some() { return None; }
    let negative = pat(&format!(r"\s*if\s*\(\s*{value}\s*<\s*0\.0\s*\)\s*\{{\s*@I\s*=\s*\(\s*s32\s*\)\s*@I\s*;\s*{result}\s*=\s*0\.0\s*;"), 0)
        .match_at(slice(clean, nested + 1, nested_end - 1), 0)?;
    let arm_start = find_ch(clean, '{', nested + 1, nested + 1 + negative[1].unwrap())?;
    let arm_end = close(clean, arm_start, '{', '}')?;
    if !full(&format!(r"\s*else\s*\{{\s*(?:@I\s*:\s*)?{result}\s*=\s*[^;{{}}]+;\s*\}}\s*"), slice(clean, arm_end, nested_end - 1)) { return None; }
    let indent = st(cap(region, &prefix, 1).unwrap());
    let inner = format!("{indent}    ");
    let head = format!("{indent}if (({} | {}) != 0) return {value};\n{indent}{{\n{inner}if ({value} == 0.0) return 0.0;\n{inner}{{",
        st(cap(region, &prefix, 4).unwrap()), st(cap(region, &prefix, 5).unwrap()));
    Some(cat(&[&source[..start], &t(&head), slice_from(source, nested + 1)]))
}

/// `_python_opening(text, closing)`.
fn opening_of(text: &[char], closing: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in (0..=closing).rev() {
        depth += (text[pos] == ')') as i64 - (text[pos] == '(') as i64;
        if depth == 0 { return Some(pos); }
    }
    None
}

fn indent_of(source: &[char], at: usize) -> Text {
    let line = (rfind_char(source, '\n', at) + 1) as usize;
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `_assigned_after(text, name)`.
fn assigned_after(text: &[char], name: &str) -> bool {
    pat(&format!(r"(?<![\w.>]){name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)"), 0).search(text, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let body = slice(&clean, opening, end);
    let fam = || t(FAMILY);
    let Some(tail) = pat(r"\{\s*(?P<var>@I)\s*=\s*(?P<value>@N)\s*;\s*\}\s*return\s+(?P=var)\s*;\s*\}\s*$", 0).search(body, 0) else {
        let transformed = guarded_binary_return(source, &clean, opening, end).or_else(|| float_identity_returns(source, &clean, opening, end));
        return match transformed { Some(x) if !x.is_empty() => vec![(fam(), x)], _ => vec![] };
    };
    let var = st(cap(body, &tail, 1).unwrap());
    let arm_open = opening + tail[0].unwrap();
    let Some(arm_close) = close(&clean, arm_open, '{', '}') else { return vec![] };
    let cond_close = rstrip(&clean[..arm_open]).len();
    if cond_close == 0 || clean[cond_close - 1] != ')' { return vec![]; }
    let Some(cond_open) = opening_of(&clean, cond_close - 1) else { return vec![] };
    let Some(keyword) = pat(r"\bif\s*$", 0).search(&clean[..cond_open], 0) else { return vec![] };
    let before = rstrip(slice(&clean, opening + 1, keyword[0].unwrap()));
    if (!before.is_empty() && !matches!(before[before.len() - 1], ';' | '{' | '}')) || pat(r"\belse\s*$", 0).search(before, 0).is_some() { return vec![]; }
    let returned_at = {
        let w = t("return");
        (arm_close..clean.len()).find(|&i| clean[i..].starts_with(&w)).map_or(-1, |i| i as isize)
    };
    let value_src = slice(source, opening + tail[4].unwrap(), opening + tail[5].unwrap());
    let value = st(value_src).split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let mut result: Vec<Text> = vec![];
    let mut emit = |text: Text| { if text != source && !result.contains(&text) { result.push(text); } };
    let ind = st(&indent_of(source, arm_open));
    let arm = t(&format!(" {{\n{ind}    return {value};\n{ind}}}"));
    emit(cat(&[&source[..cond_close], &arm, slice_from(source, arm_close)]));
    let condition = slice(&clean, cond_open, cond_close);
    let copies = pat(&format!(r"(?<![\w.>]){var}\s*=\s*(?P<from>@I)\s*,\s*"), 0).find_all(condition);
    let region = slice(&clean, opening, end);
    let others = pat(&format!(r"(?<![\w.>]){var}\b"), 0).find_all(region).iter()
        .filter(|m| { let p = opening + m[0].unwrap(); !(cond_open <= p && p < cond_close) }).count();
    if copies.len() == 1 && others == 3 && pat(&format!(r"(?&)\s*{var}\b"), 0).search(region, 0).is_none() {
        let copy = &copies[0];
        let origin = st(cap(condition, copy, 1).unwrap());
        let before_cond = slice(&clean, opening, cond_open);
        let declared = pat(&format!(r"^[ \t]*(?:[\w ]+?)\s+\**{var}\s*;[ \t]*\n"), MULTILINE).search(before_cond, 0);
        if let Some(d) = declared {
            if !assigned_after(slice(&clean, cond_open + copy[1].unwrap(), cond_close), &origin) && returned_at >= 0 {
                let ra = returned_at as usize;
                let semi = find_ch(&clean, ';', ra, clean.len()).map_or(-1, |i| i as isize);
                let text = cat(&[&source[..cond_open + copy[0].unwrap()], slice(source, cond_open + copy[1].unwrap(), cond_close), &arm,
                    slice(source, arm_close, ra), &t(&format!("return {origin};")), slice_from(source, (semi + 1) as usize)]);
                let (ds, de) = (opening + d[0].unwrap(), opening + d[1].unwrap());
                emit(cat(&[slice(&text, 0, ds), slice_from(&text, de)]));
            }
        }
    }
    let _ = strip(&[]);
    result.into_iter().map(|x| (fam(), x)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_exit_return_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
