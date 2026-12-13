//! block_temp_role_merge.py: a block's own temporary (`u32 ix = e;`) written as a function-level local the block does not
//! otherwise use. `variants(source, name)` is complete.
use super::csource::sub;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, slice_from};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "block_temp_role_merge";
const LIMIT: usize = 48;
const TYPE: &str = r"(?:unsigned\s+(?:int|short|char)|signed\s+(?:int|short|char)|[us](?:8|16|32)|int|short|char)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}

/// `_close(clean, at, left, right)`: scanning from `at`, the first index where the depth is back to zero.
fn close_at(clean: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..clean.len() {
        depth += (clean[i] == left) as i64 - (clean[i] == right) as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

/// `_open_of(clean, at, lo)`: the unmatched `{` before `at`.
fn open_of(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = at as isize - 1;
    while i >= lo as isize {
        let c = clean[i as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                return Some(i as usize);
            }
            depth -= 1;
        }
        i -= 1;
    }
    None
}

/// The variable `name`, never a member of that name (`tex->clut`, `p.clut`): a member read is not a use of the local,
/// and renaming it would rename the member.
fn word(name: &[char]) -> Regex {
    re(&format!(r"(?<!->)(?<!\.)\b{}\b", esc(name)))
}

/// The width of an integer type spelling, for a survivor of the other signedness (`u16 tpage` into `s16 ta`).
fn width(t: &[char]) -> Option<u8> {
    let t = st(t);
    let last = t.split_whitespace().last()?;
    Some(match last {
        "u8" | "s8" | "char" => 1,
        "u16" | "s16" | "short" => 2,
        "u32" | "s32" | "int" => 4,
        _ => return None,
    })
}

/// Pass 0 takes a survivor of the temporary's own type; pass 1 one of the same width and the other signedness, whose
/// children follow (a 643-instruction N64 renderer's `u16 tpage` had to become its function-level `s16 ta`).
fn fits(pass: usize, stype: &[char], ttype: &[char]) -> bool {
    if pass == 0 {
        return stype == ttype;
    }
    stype != ttype && width(stype).is_some() && width(stype) == width(ttype)
}

fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for m in finditer(&re(r"\b(?:for|while)\s*\(|\bdo\s*\{"), clean, lo, hi) {
        let mut at = m[1].unwrap() - 1;
        if clean[at] == '(' {
            let Some(shut) = close_at(clean, at, '(', ')') else { continue };
            let Some(b) = re(r"\s*\{").match_at(clean, shut + 1) else { continue };
            at = b[1].unwrap() - 1;
        }
        if let Some(end) = close_at(clean, at, '{', '}') {
            out.push((at, end));
        }
    }
    out
}

fn first_is_assignment(text: &[char], var: &[char]) -> bool {
    let Some(m) = word(var).search(text, 0) else { return true };
    re(&format!(r"{}\s*=[^=]", esc(var))).match_at(slice_from(text, m[0].unwrap()), 0).is_some()
}

fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

fn decl_re() -> Regex {
    re(&format!(r"\s*({TYPE}(?:\s*\*+)?|[A-Za-z_]\w*\s*\*+)\s*([A-Za-z_]\w*)\s*(=\s*([^;]+))?;"))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    if word(&cs("volatile")).search(slice(clean, lo, hi), 0).is_some() {
        return vec![];
    }
    let decl = decl_re();
    let mut macro_names: BTreeSet<Text> = BTreeSet::new();
    for m in re(r"(?m)^\s*#\s*define\s+\w+\(([^\n]*(?:\\\n[^\n]*)*)").find_all(source) {
        let body = group(source, &m, 1);
        for w in re(r"[A-Za-z_]\w*").find_all(body) {
            macro_names.insert(group(body, &w, 0).to_vec());
        }
    }
    // _function_locals
    let mut locals: Vec<(Text, Text)> = vec![];
    let mut at = part.opening + 1;
    while let Some(d) = decl.match_at(clean, at) {
        if d[6].is_some() {
            break;
        }
        locals.push((strip(&squash(group(clean, &d, 1))).to_vec(), group(clean, &d, 2).to_vec()));
        at = d[1].unwrap();
    }
    let region = slice(clean, lo, hi);
    let mut survivors: Vec<(Text, Text)> = locals
        .into_iter()
        .filter(|(_, n)| !macro_names.contains(n) && re(&format!(r"(?&)\s*{}\b", esc(n))).search(region, 0).is_none())
        .collect();
    let lps = loops(clean, lo, hi);
    let uses = |n: &Text| word(n).find_all(region).len();
    let mut counts: Vec<(Text, usize)> = vec![];
    for (_, n) in &survivors {
        if !counts.iter().any(|c| &c.0 == n) {
            counts.push((n.clone(), uses(n)));
        }
    }
    let count_of = |n: &Text| counts.iter().find(|c| &c.0 == n).unwrap().1;
    survivors.sort_by_key(|(_, n)| std::cmp::Reverse(count_of(n)));
    let mut temps: Vec<(Vec<Option<usize>>, bool)> = vec![];
    for m in finditer(&re(&format!(r"(?m)^([ \t]*)({TYPE})\s+([A-Za-z_]\w*)\s*=\s*([^;]+);")), clean, lo, hi) {
        temps.push((m, true));
    }
    for m in finditer(&re(&format!(r"(?m)^([ \t]*)({TYPE})\s+([A-Za-z_]\w*)\s*;[ \t]*\n?")), clean, lo, hi) {
        temps.push((m, false));
    }
    temps.sort_by_key(|t| t.0[0].unwrap());
    let mut per_temp: Vec<Vec<(String, Text)>> = vec![];
    for (temp, initialised) in &temps {
        let mut children: Vec<(String, Text)> = vec![];
        let (t_start, t_end) = (temp[0].unwrap(), temp[1].unwrap());
        let var = group(clean, temp, 3).to_vec();
        let ok = (|| {
            let Some(opening) = open_of(clean, t_start, lo) else { return };
            if opening <= part.opening {
                return;
            }
            let head = slice(clean, opening + 1, t_start);
            if !strip(&sub(&re(r"(?m)^[ \t]*[^;]*;"), head, &[])).is_empty() {
                return;
            }
            let Some(closing) = close_at(clean, opening, '{', '}') else { return };
            if macro_names.contains(&var) || re(&format!(r"(?&)\s*{}\b", esc(&var))).search(slice(clean, opening, closing), 0).is_some() {
                return;
            }
            let ttype = squash(group(clean, temp, 2));
            let vw = word(&var);
            let around_ok = |survivor: &Text| {
                if !first_is_assignment(slice(clean, closing, hi), survivor) {
                    return false;
                }
                !lps.iter().any(|b| b.0 < opening && closing < b.1 && !first_is_assignment(slice(clean, b.0, b.1), survivor))
            };
            if !*initialised {
                let rest = slice(clean, t_end, closing);
                if !first_is_assignment(rest, &var) || vw.search(rest, 0).is_none() {
                    return;
                }
                for (_, survivor) in [0, 1].iter().flat_map(|&p| { let ttype = &ttype; survivors.iter().filter(move |(t, _)| fits(p, t, ttype)) }) {
                    if *survivor == var || word(survivor).search(slice(clean, opening, closing), 0).is_some() {
                        continue;
                    }
                    if !around_ok(survivor) {
                        continue;
                    }
                    let renamed = sub(&vw, slice(source, t_end, closing), survivor);
                    children.push((FAMILY.to_string(), edit(source, &[(t_start, closing, renamed)])));
                }
                return;
            }
            let mut later: Vec<Vec<Option<usize>>> = vec![];
            let mut at = t_end;
            while let Some(d) = decl.match_at(clean, at) {
                at = d[1].unwrap();
                later.push(d);
            }
            for (_, survivor) in [0, 1].iter().flat_map(|&p| { let ttype = &ttype; survivors.iter().filter(move |(t, _)| fits(p, t, ttype)) }) {
                if *survivor == var {
                    continue;
                }
                if word(survivor).search(slice(clean, opening, closing), 0).is_some() || !around_ok(survivor) {
                    continue;
                }
                let indent = group(clean, temp, 1);
                let mut moved: Text = vec![];
                let mut assigns: Text = vec![];
                let mut plain: Text = vec![];
                for d in &later {
                    if d[6].is_some() {
                        let g0 = strip(group(clean, d, 0));
                        let before = g0.split(|&c| c == '=').next().unwrap();
                        moved.extend_from_slice(indent);
                        moved.extend_from_slice(super::pattern_repairs::rstrip(before));
                        moved.extend_from_slice(&cs(";\n"));
                        assigns.extend_from_slice(indent);
                        assigns.extend_from_slice(group(clean, d, 2));
                        assigns.extend_from_slice(&cs(" = "));
                        assigns.extend_from_slice(strip(slice(source, d[8].unwrap(), d[9].unwrap())));
                        assigns.extend_from_slice(&cs(";\n"));
                    } else {
                        plain.extend_from_slice(indent);
                        plain.extend_from_slice(strip(group(clean, d, 0)));
                        plain.push('\n');
                    }
                }
                let assigns = sub(&vw, &assigns, survivor);
                let mut replacement = plain;
                replacement.extend_from_slice(&moved);
                replacement.extend_from_slice(indent);
                replacement.extend_from_slice(survivor);
                replacement.extend_from_slice(&cs(" = "));
                replacement.extend_from_slice(strip(slice(source, temp[8].unwrap(), temp[9].unwrap())));
                replacement.extend_from_slice(&cs(";\n"));
                replacement.extend_from_slice(&assigns);
                let mut end = later.last().map_or(t_end, |d| d[1].unwrap());
                if source.get(end) == Some(&'\n') {
                    end += 1;
                }
                let renamed = sub(&vw, slice(source, end, closing), survivor);
                replacement.extend_from_slice(&renamed);
                children.push((FAMILY.to_string(), edit(source, &[(t_start, closing, replacement)])));
            }
        })();
        let _ = ok;
        per_temp.push(children);
    }
    let (mut out, mut rank): (Vec<(String, Text)>, usize) = (vec![], 0);
    while out.len() < LIMIT && per_temp.iter().any(|c| rank < c.len()) {
        for c in &per_temp {
            if rank < c.len() {
                out.push(c[rank].clone());
            }
        }
        rank += 1;
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_temp_role_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    const HEAD: &str = "typedef struct { s16 id; s16 clut; } Tex;\n";

    #[test]
    fn a_member_of_the_same_name_is_not_a_use() {
        let source = format!(
            "{HEAD}void f(Tex *tex, s16 *out) {{\n    s16 tb;\n    if (out) {{\n        s16 clut;\n        if (tex->clut != 0) clut = tex->clut; else clut = 4;\n        out[0] = clut;\n    }}\n    tb = out[1];\n    out[2] = tb;\n}}\n"
        );
        let out = children(&source);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (tex->clut != 0) tb = tex->clut; else tb = 4;\n        out[0] = tb;"));
    }

    #[test]
    fn the_other_signedness_of_one_width_comes_after_the_own_type() {
        let source = "void f(s16 *out) {\n    s16 ta;\n    u16 tu;\n    if (out) {\n        u16 tpage;\n        tpage = out[3] / 16;\n        out[0] = tpage;\n    }\n    ta = out[1];\n    tu = out[2];\n    out[4] = ta + tu;\n}\n";
        let out = children(source);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("tu = out[3] / 16;"));
        assert!(out[1].contains("ta = out[3] / 16;"));
        // A wider survivor is never offered.
        let source = "void f(s16 *out) {\n    s32 w;\n    if (out) {\n        u16 tpage;\n        tpage = out[3];\n        out[0] = tpage;\n    }\n    w = out[1];\n    out[4] = w;\n}\n";
        assert!(children(source).is_empty());
    }
}
