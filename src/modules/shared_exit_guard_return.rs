//! shared_exit_guard_return.py: `if (C) { BODY goto L; } goto L;` with `L:` followed by `return V;` becomes
//! `if (!C) { return V; } BODY goto L;`. Complete for every argument; a view whose closing brace cannot be found
//! (Python then slices with `-1`) is handed back with `None`.
use super::c_scan::close;
use super::early_return_guard_block::negate;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rfind_ch, strip};
use super::{cs, escape};

const FAMILY: &str = "shared_exit_guard_return";
const LIMIT: usize = 6;

fn exit_value(clean: &[char], lo: usize, hi: usize, label: &[char]) -> Option<Vec<char>> {
    let l: String = escape(label).iter().collect();
    let pat = format!(
        r"(?<![\w.>]){l}\s*:(?!:)(?:\s*;|\s*(?!default\b){IDENT}\s*:(?!:))*\s*return\s+(-?\w+)\s*;"
    );
    let m = re(&pat).search(slice(clean, lo, hi), 0)?;
    let r = slice(clean, lo, hi);
    Some(grp(r, &m, 1).unwrap().to_vec())
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let lo = part.opening + 1;
    let hi = close(clean, part.opening as isize, &['{'], &['}'])?;
    if hi < 0 {
        return None;
    }
    let hi = hi as usize;
    let if_re = re(r"(?<![\w.>])if\s*\(");
    let open = re(r"\s*\{");
    let goto = re(&format!(r"\s*goto\s+({IDENT})\s*;"));
    let last_goto = re(&format!(r"(?<![\w.>])goto\s+({IDENT})\s*;\s*$"));
    let decl = re(&format!(
        r"(?:^|[;{{}}])\s*(?!(?:return|goto|else|case)\b)(?:{IDENT}\s+)+(?:\*\s*)*{IDENT}\s*(?:[=;\[])"
    ));
    let mut out = vec![];
    for found in finditer(&if_re, clean, lo, hi) {
        let paren = found[1].unwrap() - 1;
        let paren_end = match close(clean, paren as isize, &['('], &[')']) {
            Some(v) => v,
            None => return None,
        };
        if paren_end < 0 {
            continue;
        }
        let paren_end = paren_end as usize;
        let Some(block) = open.match_at(clean, paren_end + 1) else { continue };
        let opening = block[1].unwrap() - 1;
        let closing = close(clean, opening as isize, &['{'], &['}'])?;
        if closing < 0 {
            continue;
        }
        let closing = closing as usize;
        let Some(after) = goto.match_at(clean, closing + 1) else { continue };
        let body = slice(clean, opening + 1, closing);
        let label = grp(clean, &after, 1).unwrap();
        let Some(last) = last_goto.search(body, 0) else { continue };
        let value = exit_value(clean, lo, hi, label);
        let Some(value) = value else { continue };
        if grp(body, &last, 1).unwrap() != label || decl.search(body, 0).is_some() {
            continue;
        }
        let fs = found[0].unwrap();
        let ls = rfind_ch(source, '\n', 0, fs).map_or(0, |p| p + 1);
        let mut indent = source[ls..fs].to_vec();
        if !strip(&indent).is_empty() {
            indent = vec![];
        }
        let condition = negate(&source[paren + 1..paren_end]);
        let mut text = cs("if (");
        text.extend(condition);
        text.extend(cs(") {\n"));
        text.extend(&indent);
        text.extend(cs("    return "));
        text.extend(value);
        text.extend(cs(";\n"));
        text.extend(&indent);
        text.push('}');
        let b = &source[opening + 1..closing];
        text.extend_from_slice(super::wave3_m_util::rstrip(b));
        let e: Edit = (fs, after[1].unwrap(), text);
        out.push((FAMILY.to_string(), edit(source, &[e])));
        if out.len() == LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_exit_guard_return.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
