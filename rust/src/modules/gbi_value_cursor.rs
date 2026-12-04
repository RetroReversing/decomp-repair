//! gbi_value_cursor.py: a display-list builder whose cursor is a parameter it returns, written as Gbi macros on `Gfx *`.
//! Complete; `Err` (answered `ni`) where gbi_macro_commands' own helpers raise in the Python.
use super::gbi_macro_commands::{arm_stores, explicit_reads, variants_inner, Rec};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, rstrip, slice, slice_from};
use super::wave3_m_util::grp;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "gbi_value_cursor";
const SHADOW: &str = "__repair_cursor";
const LIMIT: usize = 2;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn replace_str(t: &[char], from: &str, to: &[char]) -> Text {
    let from = cs(from);
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if t[i..].starts_with(&from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn contains(t: &[char], needle: &str) -> bool {
    let n = cs(needle);
    t.windows(n.len()).any(|w| w == &n[..])
}

/// `re.sub(pattern, '', text)`.
fn remove(r: &crate::pyre::Regex, t: &[char]) -> Text {
    let (mut out, mut last) = (vec![], 0);
    for m in r.find_all(t) {
        out.extend_from_slice(&t[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&t[last..]);
    out
}

/// Where the innermost `switch` block holding `position` opens, or `None`.
fn switch_of(clean: &[char], position: usize) -> Option<usize> {
    let mut depth = 0;
    let sw = re(r"\bswitch\s*\([^{};]*\)\s*(?:/\*[^{}]*\*/\s*)?$");
    for i in (0..position).rev() {
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth > 0 {
                depth -= 1;
            } else if sw.search(&clean[..i], 0).is_some() {
                return Some(i);
            }
        }
    }
    None
}

fn tail_copies(source: &[char], name: &[char]) -> Text {
    let mut source = source.to_vec();
    let loops = re(r"\b(?:for|while|do)\b");
    let label_re = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:[ \t]*\n([^{{}}]*?\bbreak\s*;)"));
    let leaves = re(r"\b(?:goto|case|default|return|if|else|switch)\b");
    loop {
        let Some(part) = view(&source, name) else { return source };
        if loops.search(slice(&part.clean, part.opening, part.end), 0).is_some() {
            return source;
        }
        let region = slice(&part.clean, part.opening, part.end).to_vec();
        let mut changed = false;
        for label in label_re.find_all(&region) {
            let l = grp(&region, &label, 1).unwrap().to_vec();
            let run = grp(&region, &label, 2).unwrap();
            if l == cs("default") || leaves.search(run, 0).is_some() {
                continue;
            }
            let (start, stop) = (part.opening + label[0].unwrap(), part.opening + label[1].unwrap());
            let home = switch_of(&part.clean, start);
            let jump_re = re(&format!(r"\bgoto\s+{}\s*;", esc(&l)));
            let jumps = jump_re.find_all(&part.clean);
            let Some(home) = home else { continue };
            if jumps.is_empty() {
                continue;
            }
            let mut bad = false;
            for j in &jumps {
                let js = j[0].unwrap();
                if switch_of(&part.clean, js) != Some(home) {
                    bad = true;
                    break;
                }
                let before = rstrip(&part.clean[..js]);
                match before.last() {
                    Some(c) if "{};:".contains(*c) => {}
                    Some(_) => {
                        bad = true;
                        break;
                    }
                    None => return source, // IndexError in the Python: unreachable here (a goto at offset 0 has no switch)
                }
            }
            if bad {
                continue;
            }
            let begin = part.opening + label[4].unwrap();
            let run_text = slice(&source, begin, stop).to_vec();
            let trimmed = super::wave3_m_util::strip(&run_text).to_vec();
            let mut edits = vec![(start, begin, vec![])];
            for j in &jumps {
                edits.push((j[0].unwrap(), j[1].unwrap(), trimmed.clone()));
            }
            source = edit(&source, &edits);
            changed = true;
            break;
        }
        if !changed {
            return source;
        }
    }
}

fn chain(body: &[char], cursor: &[char]) -> BTreeSet<Text> {
    let mut names: BTreeSet<Text> = [cursor.to_vec()].into_iter().collect();
    let r = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*(?:\+\s*\w+\s*)?;"));
    loop {
        let mut more = BTreeSet::new();
        for m in r.find_all(body) {
            let (y, x) = (grp(body, &m, 1).unwrap(), grp(body, &m, 2).unwrap());
            if names.contains(x) && !names.contains(y) {
                more.insert(y.to_vec());
            }
        }
        if more.is_empty() {
            return names;
        }
        names.extend(more);
    }
}

fn stale(body: &[char], param: &[char], result: &[char]) -> bool {
    let (p, r) = (esc(param), esc(result));
    let writes = re(&format!(r"(?<![\w.>]){r}\s*=(?!=)(?!\s*{p}\s*;)[^;]*;"));
    let leaves = re(r"\b(?:break|goto|case|default)\b|\breturn\b");
    let used = re(&format!(r"(?<![\w.>]){p}\b"));
    let ret = re(&format!(r"return\s+{p}\b"));
    for w in writes.find_all(body) {
        let rest = slice_from(body, w[1].unwrap());
        let lv = leaves.search(rest, 0);
        let path = match &lv {
            None => rest,
            Some(l) => &rest[..l[0].unwrap()],
        };
        if used.search(path, 0).is_some() {
            return true;
        }
        if let Some(l) = &lv {
            if ret.match_at(&rest[l[0].unwrap()..], 0).is_some() {
                return true;
            }
        }
    }
    false
}

/// (source with the cursor parameter shadowed by a pointer global, the parameter's name), or `None`.
fn shadowed(source: &[char], name: &[char]) -> Option<(Text, Text)> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let nm = {
        let n = name;
        let end = part.opening.min(clean.len());
        (0..end).rev().find(|&i| i + n.len() <= end && &clean[i..i + n.len()] == n).map_or(-1, |p| p as isize)
    };
    let nl_end = if nm < 0 { clean.len() as isize - 1 } else { nm };
    let nl = (0..nl_end.max(0) as usize).rev().find(|&i| clean[i] == '\n').map_or(-1, |p| p as isize);
    let head = (nl + 1) as usize;
    let body = slice(clean, part.opening, part.end).to_vec();
    let ret = re(&format!(r"\breturn\s+({IDENT})\s*;"));
    let mut returned: BTreeSet<Text> = BTreeSet::new();
    for m in ret.find_all(&body) {
        returned.insert(grp(&body, &m, 1).unwrap().to_vec());
    }
    let sig = slice(clean, head, part.opening).to_vec();
    let params = re(&format!(r"\b(?:void|Gfx)\s*\*\s*({IDENT})\s*(?=[,)])"));
    for found in params.find_all(&sig) {
        let param = grp(&sig, &found, 1).unwrap().to_vec();
        let p = esc(&param);
        let mut results: BTreeSet<Text> = returned.clone();
        results.remove(&param);
        if returned.is_empty()
            || results.len() > 1
            || re(&format!(r"=\s*{p}\s*\+\s*(?:8|0x8)\s*;")).search(&body, 0).is_none()
            || re(&format!(r"(?<![\w.>]){p}\s*(?:[-+]?=(?!=)|\+\+|--)")).search(&body, 0).is_some()
        {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut words: Vec<Text> = vec![param.clone()];
        let mut declared: Option<(usize, usize)> = None;
        if let Some(result) = results.iter().next().cloned() {
            let d = re_m(&format!(r"^[ \t]*(?:void|Gfx|s32)\s*\*\s*{}\s*;[ \t]*\n", esc(&result))).search(&body, 0);
            let Some(d) = d else { continue };
            if stale(&body, &param, &result) {
                continue;
            }
            declared = Some((d[0].unwrap(), d[1].unwrap()));
            edits.push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]));
            words.push(result);
        } else if !returned.contains(&param) {
            continue;
        }
        let alt: Vec<String> = words.iter().map(|w| esc(w)).collect();
        let wr = re(&format!(r"(?<![\w.>])(?:{})\b", alt.join("|")));
        for m in wr.find_all(&body) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            if let Some((ds, de)) = declared {
                if ds <= s && s < de {
                    continue;
                }
            }
            edits.push((part.opening + s, part.opening + e, cs(SHADOW)));
        }
        edits.push((head, head, cs(&format!("extern void *{SHADOW};\n"))));
        let out = edit(source, &edits);
        let out = remove(&re_m(&format!(r"^[ \t]*{SHADOW}\s*=\s*{SHADOW}\s*;[ \t]*\n")), &out);
        let Some(sh) = view(&out, name) else { continue };
        let inside = slice(&sh.clean, sh.opening, sh.end).to_vec();
        let mut ch = chain(&inside, &cs(SHADOW));
        ch.remove(&cs(SHADOW));
        let mut copies = vec![];
        for m in re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})(?=\s*;)")).find_all(&inside) {
            let (y, x) = (grp(&inside, &m, 1).unwrap(), grp(&inside, &m, 2).unwrap());
            if ch.contains(x) && y != &cs(SHADOW)[..] {
                let at = sh.opening + m[5].unwrap();
                copies.push((at, at, cs(" + 0")));
            }
        }
        return Some((if copies.is_empty() { out } else { edit(&out, &copies) }, param));
    }
    None
}

/// `variants(source, name, header='')`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    if contains(source, SHADOW) || view(source, name).is_none() {
        return Ok(vec![]);
    }
    // a `case` label ends its own statement, so an arm's first command is not read as part of the label
    let mut prepared = vec![];
    let mut last = 0;
    for m in re_m(r"^[ \t]*(?:case[ \t]+[^:;{}?\n]+|default):").find_all(source) {
        prepared.extend_from_slice(&source[last..m[1].unwrap()]);
        prepared.push(';');
        last = m[1].unwrap();
    }
    prepared.extend_from_slice(&source[last..]);
    let Some((shadow, param)) = shadowed(&tail_copies(&prepared, name), name) else { return Ok(vec![]) };
    let records = Rec::new();
    let shadow = explicit_reads(&arm_stores(&shadow, name, &records)?, name, &cs(SHADOW), &cs("void"))?;
    let mut result = vec![];
    let p = esc(&param);
    for (family, text) in variants_inner(&shadow, name, header)? {
        if family != "gbi_macro_commands" && family != "gbi_raw_commands" {
            continue;
        }
        let mut text = replace_str(&text, &format!("extern Gfx *{SHADOW};\n"), &[]);
        text = remove(&re_m(r"^[ \t]*void \*_cur\d+;[ \t]*\n"), &text);
        let locals: BTreeSet<Text> = re(&format!(r"\b(_cur\d+)\s*=\s*{SHADOW}\s*;")).find_all(&text).iter().map(|m| grp(&text, m, 1).unwrap().to_vec()).collect();
        for local in locals {
            let l = esc(&local);
            text = remove(&re_m(&format!(r"^[ \t]*{l}\s*=\s*{SHADOW}\s*;[ \t]*\n")), &text);
            let word = re(&format!(r"\b{l}\b"));
            let (mut out, mut last) = (vec![], 0);
            for m in word.find_all(&text) {
                out.extend_from_slice(&text[last..m[0].unwrap()]);
                out.extend(cs(SHADOW));
                last = m[1].unwrap();
            }
            out.extend_from_slice(&text[last..]);
            text = out;
        }
        let Some(part) = view(&text, name) else { continue };
        let body = slice(&part.clean, part.opening, part.end);
        let left = remove(&re(&format!(r"\b{SHADOW}\+\+|\breturn\s+{SHADOW}\s*;")), body);
        if contains(&left, SHADOW) || re(r"\b_cur\d+\b").search(body, 0).is_some() {
            continue;
        }
        text = replace_str(&text, SHADOW, &param);
        let head = re(&format!(r"\b{}\s*\([^{{;]*\)\s*\{{", esc(name)));
        if let Some(m) = head.search(&text, 0) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            let typed = re(&format!(r"\b(?:void|Gfx)\s*\*\s*{p}\b"));
            let mut inner: Text = vec![];
            let seg = &text[s..e];
            let mut last = 0;
            for t in typed.find_all(seg) {
                inner.extend_from_slice(&seg[last..t[0].unwrap()]);
                inner.extend(cs("Gfx *"));
                inner.extend_from_slice(&param);
                last = t[1].unwrap();
            }
            inner.extend_from_slice(&seg[last..]);
            let mut o = text[..s].to_vec();
            o.extend(inner);
            o.extend_from_slice(&text[e..]);
            text = o;
        }
        result.push((FAMILY.to_string(), text));
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gbi_value_cursor.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))),
        _ => None,
    }
}
