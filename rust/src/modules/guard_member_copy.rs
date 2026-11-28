//! guard_member_copy.py: a pointer loaded, then tested through its local, written as the test of the member and the copy
//! inside the guard. Complete, except that a member offset `int(x, 0)` rejects (a leading-zero decimal, a name starting
//! with `_`) answers `ni`, as the Python raises.
use super::c_scan::close as c_close;
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, int0, span, strip, Caps};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "guard_member_copy";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn call_re() -> crate::pyre::Regex {
    re(&format!(r"\b(?!M2C_FIELD\b|sizeof\b)({IDENT})\s*\("))
}

/// `_pure(expression)`.
fn pure(e: &[char]) -> bool {
    !(call_re().search(e, 0).is_some() || e.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) || re(r"(?<![=!<>])=(?!=)").search(e, 0).is_some())
}

/// `_member(text)`: the match of `_FIELD` or `_ARROW` (groups 1 base, 2 offset).
fn member(t: &[char]) -> Option<Caps> {
    re(&format!(r"^M2C_FIELD\(\s*(?P<base>{IDENT})\s*,[^,()]+,\s*(?P<offset>-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*\)$"))
        .match_at(t, 0)
        .or_else(|| re(&format!(r"^(?P<base>{IDENT})\s*->\s*(?P<offset>{IDENT})$")).match_at(t, 0))
}

fn alpha(c: Option<&char>) -> bool {
    c.map_or(false, |c| c.is_ascii_alphabetic())
}

/// `int(x, 0)` for an offset.
fn offset(x: &[char]) -> Result<i128, ()> {
    let (neg, rest) = if x.first() == Some(&'-') { (true, &x[1..]) } else { (false, x) };
    let v = int0(rest)?.ok_or(())? as i128;
    Ok(if neg { -v } else { v })
}

/// `_harmless(lhs, load)`; `Err` when the Python raises.
fn harmless(lhs: &[char], load: &[char]) -> Result<bool, ()> {
    if fullmatch(&[&cs(IDENT)], 0, lhs).is_some() {
        return Ok(re(&format!(r"\b{}\b", st(lhs))).search(load, 0).is_none());
    }
    let (Some(store), Some(read)) = (member(lhs), member(load)) else { return Ok(false) };
    if grp(lhs, &store, 1) != grp(load, &read, 1) {
        return Ok(false);
    }
    let (first, second) = (grp(lhs, &store, 2).unwrap(), grp(load, &read, 2).unwrap());
    if alpha(first.first()) || alpha(second.first()) {
        return Ok(alpha(first.first()) && alpha(second.first()) && first != second);
    }
    Ok((offset(first)? - offset(second)?).abs() >= 4)
}

/// `_unused_elsewhere(body, name, kept)`.
fn unused_elsewhere(body: &[char], name: &[char], kept: (usize, usize)) -> bool {
    let after = slice_from(body, kept.1);
    match re(&format!(r"\b{}\b", st(name))).search(after, 0) {
        None => true,
        Some(l) => re(r"\s*=(?!=)").match_at(slice_from(after, l[1].unwrap()), 0).is_some(),
    }
}

type Change = (usize, usize, Text);

fn sites(source: &[char], clean: &[char], lo: usize, hi: usize) -> Result<Vec<Vec<Change>>, ()> {
    let assign = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<name>{IDENT})[ \t]*=(?!=)[ \t]*(?P<load>[^;\n{{}}]+);[ \t]*\n"));
    let line_re = re(r"[ \t]*(?P<lhs>[^;\n{}=]+?)[ \t]*(?:[-+|&^]|<<|>>)?=(?!=)(?P<rhs>[^;\n{}]+);[ \t]*\n");
    let body = &clean[..hi.min(clean.len())];
    let mut out = vec![];
    for found in finditer(&assign, body, lo, body.len()) {
        let name = grp(body, &found, 2).unwrap().to_vec();
        let (start, end) = span(&found, 3);
        let load = strip(slice(clean, start, end)).to_vec();
        let nm = st(&name);
        let wordname = re(&format!(r"\b{nm}\b"));
        if !(member(&load).is_some() || load.first() == Some(&'*') || load.windows(2).any(|w| w == ['-', '>'])) || !pure(&load) || wordname.search(&load, 0).is_some() {
            continue;
        }
        let mut at = found[1].unwrap();
        while let Some(line) = line_re.match_at(body, at) {
            let lhs = strip(grp(body, &line, 1).unwrap()).to_vec();
            let rhs = grp(body, &line, 2).unwrap();
            let whole = slice(body, line[0].unwrap(), line[1].unwrap());
            if wordname.search(whole, 0).is_some() || !pure(rhs) || call_re().search(&lhs, 0).is_some() || !harmless(&lhs, &load)? {
                break;
            }
            at = line[1].unwrap();
        }
        let Some(guard) = re(&format!(r"[ \t]*if[ \t]*\([ \t]*(?P<v>{nm})(?:[ \t]*!=[ \t]*(?:0|NULL))?[ \t]*\)[ \t]*\{{[ \t]*\n")).match_at(body, at) else { continue };
        let (gs, ge) = span(&guard, 0);
        let opening = gs + body[gs..ge].iter().rposition(|&c| c == '{').unwrap();
        let closing = match c_close(clean, opening as isize, &['{'], &['}']) {
            Some(c) => c,
            None => continue,
        };
        if closing < 0 || closing as usize >= hi || re(r"\s*else\b").match_at(slice(clean, closing as usize + 1, hi), 0).is_some() {
            continue;
        }
        let closing = closing as usize;
        if re(&format!(r"(?<!&)&(?!&)\s*{nm}\b")).search(slice(clean, lo, hi), 0).is_some() || !unused_elsewhere(&clean[..hi], &name, (found[0].unwrap(), closing + 1)) {
            continue;
        }
        let text = strip(slice(source, start, end)).to_vec();
        let mut inner: Text = slice_from(source, ge).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        if inner.is_empty() {
            inner = grp(body, &found, 1).unwrap().to_vec();
            inner.extend(cs("    "));
        }
        let (vs, ve) = span(&guard, 1);
        let mut copy = inner;
        copy.extend_from_slice(&name);
        copy.extend(cs(" = "));
        copy.extend_from_slice(&text);
        copy.extend(cs(";\n"));
        out.push(vec![(found[0].unwrap(), found[1].unwrap(), vec![]), (vs, ve, text), (ge, ge, copy)]);
    }
    Ok(out)
}

/// `_one_local(source, name)`: `None` when the Python would raise (the function is gone).
fn one_local(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let (s0, s1) = find(source, name)?;
    let clean = blank(source);
    let body = slice(&clean, s0, s1);
    let loc = re_m(&format!(r"^[ \t]*if[ \t]*\(.*\)[ \t]*\{{[ \t]*\n[ \t]*(?P<name>{IDENT})[ \t]*="));
    let locals: Vec<Text> = loc.find_all(body).iter().map(|m| grp(body, m, 1).unwrap().to_vec()).collect();
    let mut out = vec![];
    for k in 0..locals.len().saturating_sub(1) {
        let (first, second) = (&locals[k], &locals[k + 1]);
        let mut declared: Vec<(Text, Caps)> = vec![];
        for local in [first, second] {
            if let Some(f) = re_m(&format!(r"^[ \t]*(?P<type>{IDENT}[ \t]*\*)[ \t]*{}[ \t]*;[ \t]*\n", st(local))).search(body, 0) {
                match declared.iter_mut().find(|(n, _)| n == local) {
                    Some((_, v)) => *v = f,
                    None => declared.push((local.clone(), f)),
                }
            }
        }
        if first == second || declared.len() != 2 {
            continue;
        }
        let get = |n: &Text| declared.iter().find(|(k, _)| k == n).unwrap().1.clone();
        let nospace = |c: &Caps| -> Text { grp(body, c, 1).unwrap().iter().copied().filter(|&x| !crate::scan::py_isspace(x)).collect() };
        if nospace(&get(first)) != nospace(&get(second)) {
            continue;
        }
        let uses: Vec<Vec<usize>> = [first, second]
            .iter()
            .map(|local| {
                let d = get(local);
                re(&format!(r"(?<![\w.>]){}\b", st(local))).find_all(body).iter().map(|u| u[0].unwrap()).filter(|&u| !(d[0].unwrap() <= u && u < d[1].unwrap())).collect()
            })
            .collect();
        if uses[0].is_empty() || uses[1].is_empty() || uses[0].iter().max() > uses[1].iter().min() {
            continue;
        }
        let gone = get(second);
        let mut edits: Vec<Change> = vec![(s0 + gone[0].unwrap(), s0 + gone[1].unwrap(), vec![])];
        for at in &uses[1] {
            edits.push((s0 + at, s0 + at + second.len(), first.clone()));
        }
        out.push(edit(source, &edits));
    }
    Some(out)
}

/// `variants(source, name)`. `None`: the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    if !source.windows(2).any(|w| w == ['i', 'f']) {
        return Some(vec![]);
    }
    let clean = blank(source);
    let site_list = sites(source, &clean, s0, s1).ok()?;
    let mut picks: Vec<Vec<&Change>> = vec![];
    if site_list.len() > 1 {
        picks.push(site_list.iter().flatten().collect());
    }
    for s in &site_list {
        picks.push(s.iter().collect());
    }
    picks.truncate(LIMIT);
    let mut children: Vec<Text> = picks.iter().map(|p| edit(source, &p.iter().map(|c| (*c).clone()).collect::<Vec<_>>())).collect();
    if site_list.len() > 1 {
        let mut extra = one_local(&children[0], name)?;
        extra.truncate(2);
        for (i, e) in extra.into_iter().enumerate() {
            children.insert(1 + i, e);
        }
    }
    Some(children.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_member_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
