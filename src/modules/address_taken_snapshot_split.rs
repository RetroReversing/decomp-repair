//! address_taken_snapshot_split.py: a snapshot of an address-taken frame local given back to the local, and copied
//! again at the top of the block that uses it.
use super::csource::{blank, find, find_char, strip, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span, splice, Edit};
use super::{cs, escape};

const FAMILY: &str = "address_taken_snapshot_split";
const LIMIT: usize = 2;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out: Vec<(String, Text)> = vec![];
    let Some(sp) = find(source, name) else { return out };
    let clean = blank(source);
    let Some(opening) = clean[..sp.1.min(clean.len())].iter().skip(sp.0).position(|&c| c == '{').map(|p| p + sp.0) else { return out };
    let snapshot = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({IDENT}\.{IDENT})\s*;[ \t]*\n([ \t]*\n)*"));
    let branch_re = re(r"[ \t]*if\s*\(");
    let brace_re = re(r"\s*\{");
    let nested_re = re(r"\bif\s*\(");
    for shot in finditer(&snapshot, &clean, opening, sp.1) {
        let (var, src) = (group(&clean, &shot, 2), group(&clean, &shot, 3));
        let whole = slice(&clean, opening, sp.1);
        if re(&format!(r"(?&)\s*{}\b", esc(src))).search(whole, 0).is_none() {
            continue;
        }
        let mention = re(&format!(r"(?<![\w.>]){}\b", esc(var)));
        let before = slice(&clean, opening, shot[0].unwrap());
        let Some(declared) = re_m(&format!(r"^[ \t]*([A-Za-z_][\w \t]*?\*?)[ \t]*{}[ \t]*;", esc(var))).search(before, 0) else {
            continue;
        };
        if finditer(&mention, &clean, opening, sp.1).len() < 3 {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(var))).find_all(whole).len() != 1 {
            continue;
        }
        let Some(branch) = branch_re.match_at(&clean, shot[1].unwrap()) else { continue };
        let bend = branch[1].unwrap();
        let cond_stop = close(&clean, bend - 1, '(', ')');
        let brace = brace_re.match_at(&clean, cond_stop.unwrap_or(0));
        let (Some(cond_stop), Some(brace)) = (cond_stop, brace) else { continue };
        let in_range = |a: usize, b: usize| mention.search(&clean[..b.min(clean.len())], a).is_some();
        if !in_range(bend, cond_stop) {
            continue;
        }
        let body_open = brace[1].unwrap() - 1;
        let Some(body_stop) = close(&clean, body_open, '{', '}') else { continue };
        if in_range(body_stop, sp.1) {
            continue;
        }
        let mut inner = None;
        for nested in nested_re.find_all(slice(&clean, body_open + 1, body_stop)) {
            let at = body_open + 1 + nested[0].unwrap();
            let Some(stop) = close(&clean, at + nested[1].unwrap() - nested[0].unwrap() - 1, '(', ')') else { continue };
            let Some(block) = brace_re.match_at(&clean, stop) else { continue };
            let block_open = block[1].unwrap() - 1;
            if let Some(block_stop) = close(&clean, block_open, '{', '}') {
                if in_range(block_open, block_stop) {
                    inner = Some((block_open, block_stop));
                    break;
                }
            }
        }
        let Some((block_open, block_stop)) = inner else { continue };
        let mut copy = var.to_vec();
        copy.extend(s("_body"));
        if re(&format!(r"\b{}\b", esc(&copy))).search(&clean, 0).is_some() {
            continue;
        }
        let indent = group(&clean, &shot, 1);
        let mut edits: Vec<Edit> = vec![];
        for u in finditer(&mention, &clean, shot[1].unwrap(), block_open) {
            edits.push((u[0].unwrap(), u[1].unwrap(), src.to_vec()));
        }
        for u in finditer(&mention, &clean, block_open + 1, block_stop) {
            edits.push((u[0].unwrap(), u[1].unwrap(), copy.clone()));
        }
        let mut ins = s("\n");
        ins.extend_from_slice(indent);
        ins.extend(s("    "));
        ins.extend_from_slice(&copy);
        ins.extend(s(" = "));
        ins.extend_from_slice(src);
        ins.push(';');
        edits.push((block_open + 1, block_open + 1, ins));
        edits.push((shot[0].unwrap(), shot[1].unwrap(), vec![]));
        edits.sort();
        edits.reverse();
        let text = splice(source.to_vec(), &edits);
        let open = find_char(&text, '{', sp.0);
        let body = if open < 0 { 0 } else { (find_char(&text, '\n', open as usize) + 1) as usize };
        let lead = re(r"[ \t]*").match_at(slice_from(&text, body), 0).unwrap();
        let lead: Text = slice_from(&text, body)[..lead[1].unwrap()].to_vec();
        let indent = if lead.is_empty() { s("  ") } else { lead };
        let kind = sub(&re(r"\s+"), strip(group(before, &declared, 1)), &s(" "));
        let mut t = text[..body.min(text.len())].to_vec();
        t.extend_from_slice(&indent);
        t.extend_from_slice(&kind);
        if kind.last() != Some(&'*') {
            t.push(' ');
        }
        t.extend_from_slice(&copy);
        t.extend(s(";\n"));
        t.extend_from_slice(slice_from(&text, body));
        out.push((FAMILY.into(), t));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_taken_snapshot_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])))
        }
        n if n.starts_with("address_taken_snapshot_split.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
