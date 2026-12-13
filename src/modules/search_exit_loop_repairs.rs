//! search_exit_loop_repairs.py: search loops m2c turned inside out, with the found case put back inside the loop
//! (`variants`), and the sentinel/byte-guard repair (`sentinel_byte_guard_variants`). Complete.
use super::csource::{blank, find, splitlines};
use super::integer_repair_support::{edit, locals_for, view};
use super::loaded_byte_repairs::declarators;
use super::pattern_repairs::{close, finditer, negate, re, slice, slice_from};
use super::wave13_c_util::*;
use super::wave3_m_util::{lstrip, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::HashMap;

const FOUND: &str = "found_inside_loop";
const SHARED: &str = "shared_step_loop";
const BREAK: &str = "break_search_loop";
const SEARCH_SENTINEL: &str = "search_sentinel_byte_guard";
const IDENT: &str = r"[A-Za-z_]\w*";
const SIMPLE: &str = r"(?:[ \t]*[^\n{}:]*;[ \t]*\n)";

/// `_not(condition)`.
fn not(condition: &[char]) -> Text {
    let condition = strip(condition);
    if let Some(f) = negate(condition) { if !f.is_empty() { return f; } }
    if condition.first() == Some(&'!') && lstrip(&condition[1..]).first() == Some(&'(') {
        let at = condition.iter().position(|&c| c == '(').unwrap();
        if super::pattern_repairs::close_paren(condition, at) == Some(condition.len()) { return strip(&condition[at + 1..condition.len() - 1]).to_vec(); }
    }
    let mut t = cs("!(");
    t.extend_from_slice(condition);
    t.push(')');
    t
}

fn balanced(text: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in text {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth < 0 { return false; }
    }
    depth == 0
}

fn lines(text: &[char], indent: &[char]) -> Text {
    let mut out = vec![];
    for l in splitlines(text) {
        if strip(l).is_empty() { continue; }
        out.extend_from_slice(indent);
        out.extend_from_slice(strip(l));
        out.push('\n');
    }
    out
}

fn condition_at(clean: &[char], keyword_end: usize) -> Option<(usize, usize)> {
    let opening = keyword_end + clean.get(keyword_end..)?.iter().position(|&c| c == '(')?;
    if !strip(&clean[keyword_end..opening]).is_empty() { return None; }
    let end = super::pattern_repairs::close_paren(clean, opening).filter(|&e| e != 0)?;
    Some((opening, end))
}

fn j(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn t(s: &str) -> Text { cs(s) }

fn found_inside(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let mut result = vec![];
    let region = slice(clean, 0, end);
    for lp in re(r"(?m)^([ \t]*)while\b").find_all(region) {
        if lp[0].unwrap() <= opening { continue; }
        let Some(condition) = condition_at(clean, lp[1].unwrap()) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, condition.1), 0) else { continue };
        let body_open = condition.1 + brace[1].unwrap() - 1;
        let Some(body_close) = close(clean, body_open, '{', '}').filter(|&b| b != 0) else { continue };
        let body = slice(clean, body_open + 1, body_close - 1);
        let Some(ex) = rx(&[&t(r"\n([ \t]*)if\s*\((.*)\)\s*\{\s*return([^;]*);\s*\}\s*$")], DOTALL).search(body, 0) else { continue };
        if !balanced(g(body, &ex, 2)) { continue; }
        let steps = &body[..ex[0].unwrap()];
        let lead = steps.iter().position(|&c| c != '\n').unwrap_or(steps.len());
        let mut chk = steps[lead..].to_vec();
        if !(steps.last() == Some(&'\n') || strip(steps).is_empty()) { chk.push('\n'); }
        if super::wave3_m_util::fullmatch(&[&cs(&format!(r"{SIMPLE}*"))], 0, &chk).is_none() { continue; }
        let tail = slice(clean, body_close, end - 1);
        if strip(tail).is_empty() || re(r"[{}]|\b(?:goto|case|default|break|continue)\b|(?m:^\s*\w+\s*:)").search(tail, 0).is_some() { continue; }
        let seg = slice(clean, body_open, body_close);
        if re(r"\breturn\b").search(slice(seg, 0, ex[0].unwrap()), 0).is_some() { continue; }
        let indent = g(clean, &lp, 1).to_vec();
        let inner = j(&[&indent, &t("    ")]);
        let cond = slice(source, condition.0 + 1, condition.1 - 1);
        let (eb, ee) = (body_open + 1 + ex[4].unwrap(), body_open + 1 + ex[5].unwrap());
        let exit_cond = slice(source, eb, ee);
        let returned = strip(slice(source, body_open + 1 + ex[6].unwrap(), body_open + 1 + ex[7].unwrap())).to_vec();
        let tail_text = slice(source, body_close, end - 1);
        let ends_returning = re(r"\breturn\b[^;]*;\s*$").search(tail_text, 0).is_some();
        let mut found = lines(tail_text, &j(&[&inner, &t("    ")]));
        if !ends_returning { found.extend(j(&[&inner, &t("    return;\n")])); }
        let mut text: Text = source[..lp[0].unwrap()].to_vec();
        text.extend(j(&[&indent, &t("do {\n"), &inner, &t("if ("), &not(cond), &t(") {\n")]));
        text.extend(found);
        text.extend(j(&[&inner, &t("}\n")]));
        text.extend(lines(slice(source, body_open + 1, body_open + 1 + ex[0].unwrap()), &inner));
        text.extend(j(&[&indent, &t("} while ("), &not(exit_cond), &t(");\n")]));
        if !returned.is_empty() { text.extend(j(&[&indent, &t("return "), &returned, &t(";\n")])); }
        text.extend_from_slice(slice_from(source, end - 1));
        if text != source { result.push((cs(FOUND), text)); }
    }
    result
}

fn named(pat: &str) -> (Regex, HashMap<String, usize>) {
    let r = rx(&[&cs(pat)], MULTILINE);
    let n = r.names.clone();
    (r, n)
}

fn shared_shape() -> String {
    format!(concat!(
        r"(?m)^(?P<indent>[ \t]*)for\s*\(\s*;\s*;\s*\)\s*\{{[ \t]*\n",
        r"(?P<pre>{s}*?)",
        r"[ \t]*if \((?P<a>.*)\) \{{[ \t]*\n(?P<s1>{s}*?)[ \t]*goto (?P<label>\w+);[ \t]*\n[ \t]*\}}[ \t]*\n",
        r"[ \t]*if \((?P<b>.*)\) \{{[ \t]*\n[ \t]*break;[ \t]*\n[ \t]*\}}[ \t]*\n",
        r"(?P<s2>{s}*?)(?P=label):[ \t]*\n",
        r"(?P<step>{s}*?)",
        r"[ \t]*if \((?P<e>.*)\) \{{[ \t]*\n[ \t]*return (?P<left>[^;\n]+);[ \t]*\n[ \t]*\}}[ \t]*\n",
        r"[ \t]*\}}[ \t]*\n",
        r"[ \t]*return (?P<found>[^;\n]+);[ \t]*\n"), s = SIMPLE)
}

fn break_shape() -> String {
    format!(concat!(
        r"(?m)^(?P<indent>[ \t]*)for\s*\(\s*;\s*;\s*\)\s*\{{[ \t]*\n",
        r"(?P<pre>{s}*?)",
        r"[ \t]*if \((?P<b>.*)\) \{{[ \t]*\n[ \t]*break;[ \t]*\n[ \t]*\}}[ \t]*\n",
        r"(?P<post>{s}*?)",
        r"[ \t]*if \((?P<e>.*)\) \{{[ \t]*\n[ \t]*return (?P<left>[^;\n]+);[ \t]*\n[ \t]*\}}[ \t]*\n",
        r"[ \t]*\}}[ \t]*\n",
        r"[ \t]*return (?P<found>[^;\n]+);[ \t]*\n"), s = SIMPLE)
}

fn squash_eq(a: &[char], b: &[char]) -> bool { squash(a) == squash(b) }

fn shared_step(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let (rx_, n) = named(&shared_shape());
    let mut result = vec![];
    for hit in finditer(&rx_, clean, opening, end) {
        let grp = |k: &str| g(clean, &hit, n[k]);
        if !squash_eq(grp("s1"), grp("s2")) { continue; }
        let label = txt(grp("label"));
        if re(&format!(r"\bgoto\s+{label}\b")).find_all(slice(clean, opening, end)).len() != 1 { continue; }
        if !["a", "b", "e"].iter().all(|k| balanced(grp(k))) { continue; }
        let raw = |k: &str| { let (a, b) = (hit[2 * n[k]].unwrap(), hit[2 * n[k] + 1].unwrap()); slice(source, a, b) };
        let indent = grp("indent").to_vec();
        let inner = j(&[&indent, &t("    ")]);
        let mut lp: Text = j(&[&indent, &t("do {\n")]);
        lp.extend(lines(raw("pre"), &inner));
        lp.extend(j(&[&inner, &t("if (("), &not(raw("a")), &t(") && ("), strip(raw("b")), &t(")) {\n")]));
        lp.extend(j(&[&inner, &t("    return "), strip(raw("found")), &t(";\n"), &inner, &t("}\n")]));
        lp.extend(lines(raw("s1"), &inner));
        lp.extend(lines(raw("step"), &inner));
        lp.extend(j(&[&indent, &t("} while ("), &not(raw("e")), &t(");\n"), &indent, &t("return "), strip(raw("left")), &t(";\n")]));
        let mut text = source[..hit[0].unwrap()].to_vec();
        text.extend(lp);
        text.extend_from_slice(slice_from(source, hit[1].unwrap()));
        result.push((cs(SHARED), text));
    }
    result
}

fn break_search(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<(Text, Text)> {
    let (rx_, n) = named(&break_shape());
    let mut result = vec![];
    for hit in finditer(&rx_, clean, opening, end) {
        let grp = |k: &str| g(clean, &hit, n[k]);
        if !["b", "e"].iter().all(|k| balanced(grp(k))) { continue; }
        let mut pp = grp("pre").to_vec();
        pp.extend_from_slice(grp("post"));
        if re(r"\b(?:break|continue|goto)\b").search(&pp, 0).is_some() { continue; }
        let raw = |k: &str| { let (a, b) = (hit[2 * n[k]].unwrap(), hit[2 * n[k] + 1].unwrap()); slice(source, a, b) };
        let indent = grp("indent").to_vec();
        let inner = j(&[&indent, &t("    ")]);
        let mut lp: Text = j(&[&indent, &t("do {\n")]);
        lp.extend(lines(raw("pre"), &inner));
        lp.extend(j(&[&inner, &t("if ("), strip(raw("b")), &t(") {\n"), &inner, &t("    return "), strip(raw("found")), &t(";\n"), &inner, &t("}\n")]));
        lp.extend(lines(raw("post"), &inner));
        lp.extend(j(&[&indent, &t("} while ("), &not(raw("e")), &t(");\n"), &indent, &t("return "), strip(raw("left")), &t(";\n")]));
        let mut text = source[..hit[0].unwrap()].to_vec();
        text.extend(lp);
        text.extend_from_slice(slice_from(source, hit[1].unwrap()));
        result.push((cs(BREAK), text));
    }
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| span.0 + p) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let mut result = found_inside(source, &clean, opening, end);
    result.extend(shared_step(source, &clean, opening, end));
    result.extend(break_search(source, &clean, opening, end));
    result.truncate(4);
    result
}

fn row_get(row: &[Text], k: usize) -> R<&Text> { row.get(k).ok_or(()) }

fn sentinel_evidence(rows: &[Vec<Text>]) -> R<bool> {
    for w in rows.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let Some(s) = full(r"addiu (\$a[0-3]), \$zero, -1", row_get(first, 1)?) else { continue };
        if row_get(first, 2)?.is_empty() && row_get(second, 1)? == row_get(second, 2)? {
            let pat = format!(r"move \$s[0-7], {}", txt(&escape(g(row_get(first, 1)?, &s, 1))));
            if full(&pat, row_get(second, 1)?).is_some() { return Ok(true); }
        }
    }
    Ok(false)
}

fn byte_test_evidence(rows: &[Vec<Text>]) -> R<bool> {
    for w in rows.windows(4) {
        let (load, comparison, shift, mask) = (&w[0], &w[1], &w[2], &w[3]);
        let Some(read) = re(r"lbu (\$\w+), ").match_at(row_get(load, 1)?, 0) else { continue };
        if row_get(load, 1)? != row_get(load, 2)? { continue; }
        let reg = txt(g(row_get(load, 1)?, &read, 1));
        let Some(constant) = full(r"addiu (\$\w+), \$zero, 2", row_get(comparison, 1)?) else { continue };
        let c = txt(g(row_get(comparison, 1)?, &constant, 1));
        if txt(row_get(comparison, 2)?) == format!("addiu {c}, $zero, 4") && row_get(shift, 1)?.is_empty()
            && txt(row_get(shift, 2)?) == format!("sll {reg}, {reg}, 1")
            && row_get(mask, 1)? == row_get(mask, 2)? && txt(row_get(mask, 1)?) == format!("andi {reg}, {reg}, 0xff") { return Ok(true); }
    }
    Ok(false)
}

/// `sentinel_byte_guard_variants(source, name, rows)`; `rows` are the `(marker, left, right)` text rows.
pub fn sentinel_byte_guard_variants(source: &[char], name: &[char], rows: &[Vec<Text>]) -> R<Vec<(Text, Text)>> {
    if !sentinel_evidence(rows)? || !byte_test_evidence(rows)? { return Ok(vec![]); }
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let p0 = match clean[..part.opening].iter().rposition(|&c| c == '(') { Some(p) => p, None => clean.len().saturating_sub(1) };
    let parameters = slice(clean, p0, part.opening).to_vec();
    let tail = rx(&[&cs(&format!(concat!(
        r"\s*while\s*\(\s*(?P<index>{i})\s*<\s*\d+[uU]\s*\)\s*;",
        r"(?P<copy>\s*(?P<key>{i})\s*=\s*(?P=index)\s*;)",
        r"\s*(?P=index)\s*=\s*-1[uU]\s*;\s*(?P<label>{i})\s*:",
        r"(?P<indent>\n[ \t]*)if\s*\(\s*(?P=key)\s*!=\s*-1\s*\)\s*\{{"), i = IDENT))], 0);
    let tn = tail.names.clone();
    let test = rx(&[&cs(&format!(concat!(
        r"\(u8\)\s*\(\s*(?P<read>\*\(u8\s*\*\)\s*\(\(u8\s*\*\)\s*&{i}\s*\+",
        r"\s*\(\s*(?P<key>{i})\s*\*\s*(?:0x[0-9a-fA-F]+|\d+)\s*\)\s*\))",
        r"\s*<<\s*1\s*\)\s*==\s*4\b"), i = IDENT))], 0);
    let sn = test.names.clone();
    let unsigned: Vec<Text> = locals_for(&part).iter().filter(|d| d.type_(&part) == cs("u32").as_slice()).map(|d| d.name(&part).to_vec()).collect();
    let mut result = vec![];
    let body = part.body();
    for lp in re(r"\bdo\s*\{").find_all(body) {
        let start = part.opening + 1 + lp[1].unwrap();
        let Some(end) = close(clean, start - 1, '{', '}') else { continue };
        let Some(ex) = tail.match_at(&clean[..part.end], end) else { continue };
        let (key, index, label) = (g(clean, &ex, tn["key"]).to_vec(), g(clean, &ex, tn["index"]).to_vec(), g(clean, &ex, tn["label"]).to_vec());
        if !unsigned.contains(&index) || re(&format!(r"\bs32\s+{}\b", txt(&key))).search(&parameters, 0).is_none()
            || declarators(clean, &key).len() != 1
            || re(&format!(r"(?&)\s*\(*\s*(?:{}|{})\b", txt(&key), txt(&index))).search(body, 0).is_some() { continue; }
        if re(&format!(r"\bgoto\s+{}\s*;", txt(&label))).find_all(body).len() != 1 { continue; }
        let seg = slice(clean, start, end);
        let Some(copy) = re(&format!(r"(?<=\{{)(\s*{}\s*=\s*{}\s*;)\s*goto\s+{}\s*;", txt(&key), txt(&index), txt(&label))).search(seg, 0) else { continue };
        let Some(body_end) = close(clean, ex[1].unwrap() - 1, '{', '}') else { continue };
        let guards: Vec<Caps> = finditer(&test, clean, ex[1].unwrap(), body_end).into_iter().filter(|h| g(clean, h, sn["key"]) == key.as_slice()).collect();
        if guards.len() != 1 { continue; }
        let guard = &guards[0];
        let (rs, re_) = (guard[2 * sn["read"]].unwrap(), guard[2 * sn["read"] + 1].unwrap());
        let mut new_test = cs("(");
        new_test.extend_from_slice(&source[rs..re_]);
        new_test.extend(cs(" & 0x7f) == 2"));
        let (cps, cpe) = (ex[2 * tn["copy"]].unwrap(), ex[2 * tn["copy"] + 1].unwrap());
        let ind = ex[2 * tn["indent"]].unwrap();
        let mut ins = g(clean, &ex, tn["indent"]).to_vec();
        ins.extend_from_slice(&key);
        ins.extend(cs(" = "));
        ins.extend_from_slice(&index);
        ins.push(';');
        let edits = vec![(start + copy[2].unwrap(), start + copy[3].unwrap(), vec![]), (cps, cpe, vec![]), (ind, ind, ins), (guard[0].unwrap(), guard[1].unwrap(), new_test)];
        if !edits.iter().any(|(a, b, _)| re(r"/[*/]").search(slice(source, *a, *b), 0).is_some()) {
            result.push((cs(SEARCH_SENTINEL), edit(source, &edits)));
        }
    }
    result.truncate(2);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "search_exit_loop_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "search_exit_loop_repairs.sentinel_byte_guard_variants" => {
            let rows: Vec<Vec<Text>> = items(a[2]).iter().map(|r| items(r).iter().map(|x| text(x)).collect()).collect();
            Some(match sentinel_byte_guard_variants(&text(a[0]), &text(a[1]), &rows) {
                Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                Err(()) => "ni".into(),
            })
        }
        _ => None,
    }
}
