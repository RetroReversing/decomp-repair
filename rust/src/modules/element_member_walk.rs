//! element_member_walk.py: a counted loop indexing `base->member[i].field` rewritten as a pointer walked beside the counter.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "element_member_walk";
const POINTER: &str = "repair_walk";

/// `_element_type(source, base)`.
fn element_type(source: &[char], base: &[char]) -> Option<Text> {
    let has_sep = base.contains(&'.') || base.windows(2).any(|w| w == ['-', '>']);
    let mut found: Vec<Text> = vec![];
    let pattern = if has_sep {
        let cut = base.iter().rposition(|c| *c == '.' || *c == '>').unwrap() + 1;
        let member = &base[cut..];
        re(&format!(r"\b([A-Za-z_]\w*)[ \t]+{}[ \t]*\[[ \t]*\w*[ \t]*\][ \t]*;", esc(member)))
    } else {
        re(&format!(r"\b([A-Za-z_]\w*)[ \t]*\*[ \t]*{}\b", esc(base)))
    };
    for m in pattern.find_all(source) {
        let g = group(source, &m, 1).to_vec();
        if !found.contains(&g) {
            found.push(g);
        }
    }
    if found.len() == 1 { found.pop() } else { None }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if re(&format!(r"\b{POINTER}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let brace: isize = source.iter().skip(sp.0).position(|c| *c == '{').map_or(-1, |p| (sp.0 + p) as isize);
    let clean = blank(source);
    let for_re = re_m(
        r"^([ \t]*)for[ \t]*\(([ \t]*([A-Za-z_]\w*)[ \t]*=[ \t]*0[ \t]*);([^;()]*);[ \t]*(\3\+\+|\+\+\3)[ \t]*\)[ \t]*\{",
    );
    let mut out = vec![];
    for lp in finditer(&for_re, source, brace.max(0) as usize, source.len()) {
        let open_at = lp[1].unwrap() - 1;
        let Some(end) = close(&clean, open_at, '{', '}') else { continue };
        let i = group(source, &lp, 3);
        let body = slice(source, open_at, end);
        let subscript = re(&format!(
            r"(?<![\w.>])([A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)?)\[[ \t]*{}[ \t]*\]\.", esc(i)));
        let mut bases: Vec<Text> = vec![];
        for m in subscript.find_all(body) {
            let b = group(body, &m, 1).to_vec();
            if !bases.contains(&b) {
                bases.push(b);
            }
        }
        if bases.len() != 1 {
            continue;
        }
        let base = bases.pop().unwrap();
        if re(&format!(r"(?<![\w.>]){}\b", esc(i))).search(&super::csource::sub(&subscript, body, &[]), 0).is_some() {
            continue;
        }
        let Some(kind) = element_type(source, &base) else { continue };
        let pointer = cs(POINTER);
        let mut repl = pointer.clone();
        repl.extend(cs("->"));
        let walked = super::csource::sub(&subscript, body, &repl);
        let ind = group(source, &lp, 1);
        let mut header: Text = vec![];
        header.extend_from_slice(ind);
        header.extend(cs(POINTER));
        header.extend(cs(" = &"));
        header.extend_from_slice(&base);
        header.extend(cs("[0];\n"));
        header.extend_from_slice(ind);
        header.extend(cs("for ("));
        header.extend_from_slice(group(source, &lp, 2));
        header.push(';');
        header.extend_from_slice(group(source, &lp, 4));
        header.extend(cs("; "));
        header.extend_from_slice(group(source, &lp, 5));
        header.extend(cs(", "));
        header.extend(cs(POINTER));
        header.extend(cs("++) "));
        let mut child: Text = source[..lp[0].unwrap()].to_vec();
        child.extend(header);
        child.extend(walked);
        child.extend_from_slice(&source[end..]);
        let cut = ((brace + 1).max(0) as usize).min(child.len());
        let mut full: Text = child[..cut].to_vec();
        full.extend(cs("\n    "));
        full.extend(kind);
        full.extend(cs(" *"));
        full.extend(cs(POINTER));
        full.push(';');
        full.extend_from_slice(&child[cut..]);
        out.push((FAMILY.to_string(), full));
    }
    let _ = span;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_member_walk.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
