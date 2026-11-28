//! shared_return_tail.py: `if (C) { A return V; } B return V;` becomes `if (C) { A } else { B } return V;`.
//! Complete for every argument (the one Python quirk kept: a failed `close` of the enclosing block slices to `-1`).
use super::c_scan::{close, enclosing_block, normal};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{grp, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "shared_return_tail";
const LIMIT: usize = 6;

const BLOCKED: &str = r"\breturn\b|\bgoto\b|\bcase\b|\bdefault\b|^\s*[A-Za-z_]\w*\s*:(?!:)|^\s*(?:unsigned|signed|const|static|register|volatile|char|short|int|long|float|double|void|[su](?:8|16|32|64)|f(?:32|64))\b[^;=()]*[;=]";

/// `_ends_with_return(text)`: (start, V) of the `return V;` closing `text`.
fn ends_with_return(text: &[char]) -> Option<(usize, Text)> {
    let ret = re(r"\breturn\s+(-?\s*[A-Za-z_0-9]\w*)\s*;");
    for hit in finditer(&ret, text, 0, text.len()) {
        let (hs, he) = span(&hit, 0);
        if text[he..].iter().any(|&c| !py_isspace(c)) { continue; }
        let before = rstrip(&text[..hs]);
        let ok = match before.last() {
            None => true,
            Some(&l) => ";{}:".contains(l) && !before.ends_with(&['e', 'l', 's', 'e']),
        };
        if ok { return Some((hs, normal(grp(text, &hit, 1).unwrap()))); }
    }
    None
}

fn lstrip_nl(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && t[a] == '\n' { a += 1; }
    while b > a && t[b - 1] == '\n' { b -= 1; }
    &t[a..b]
}

fn children(source: &[char], clean: &[char], low: usize, high: usize) -> Vec<Edit> {
    let mut out = vec![];
    let if_ = re(r"\bif\s*\(");
    let else_end = re(r"\belse\s*$");
    let blk = re(r"\s*\{");
    let else_start = re(r"\s*else\b");
    let blocked = re_m(BLOCKED);
    for hit in finditer(&if_, clean, low, high) {
        let (hs, he) = span(&hit, 0);
        let opening = he - 1;
        let closing = close(clean, opening as isize, &['('], &[')']).unwrap();
        if closing < 0 || else_end.search(&clean[..hs], 0).is_some() { continue; }
        let closing = closing as usize;
        let Some(block) = blk.match_at(&clean[closing + 1..], 0) else { continue };
        let body_open = closing + 1 + block[1].unwrap() - 1;
        let bc = close(clean, body_open as isize, &['{'], &['}']).unwrap();
        if bc < 0 { continue; }
        let body_close = bc as usize;
        if else_start.match_at(&clean[body_close + 1..], 0).is_some() { continue; }
        let Some((ret_start, value)) = ends_with_return(&clean[body_open + 1..body_close]) else { continue };
        let owner = enclosing_block(clean, hs as isize, low as isize).unwrap();
        let owner_close: isize = if owner >= 0 { close(clean, owner, &['{'], &['}']).unwrap() } else { high as isize - 1 };
        let oc = if owner_close < 0 { (clean.len() as isize + owner_close).max(0) as usize } else { owner_close as usize };
        let rest: &[char] = if body_close + 1 < oc { &clean[body_close + 1..oc] } else { &[] };
        let Some(last) = ends_with_return(rest) else { continue };
        if last.1 != value || rest[..last.0].iter().all(|&c| py_isspace(c)) { continue; }
        let then_text = &clean[body_open + 1..body_open + 1 + ret_start];
        let else_text = &rest[..last.0];
        if blocked.search(then_text, 0).is_some() || blocked.search(else_text, 0).is_some() { continue; }
        let line = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let pre = &source[line..hs];
        let indent: Text = if pre.iter().all(|&c| py_isspace(c)) { pre.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect() } else { vec![] };
        let then_source = rstrip(&source[body_open + 1..body_open + 1 + ret_start]);
        let raw = lstrip_nl(&source[body_close + 1..body_close + 1 + last.0]);
        let raw = rstrip(raw);
        let else_lines: Vec<Text> = raw.split(|&c| c == '\n').map(|l| {
            if l.iter().any(|&c| !py_isspace(c)) { let mut v = cs("  "); v.extend_from_slice(l); v } else { l.to_vec() }
        }).collect();
        let else_source: Text = else_lines.join(&'\n');
        let fend = (body_close + 1 + rest.len()).min(source.len());
        let final_ = &source[(body_close + 1 + last.0).min(fend)..fend];
        let fr = rstrip(final_);
        let fs = { let mut a = 0; while a < fr.len() && py_isspace(fr[a]) { a += 1; } &fr[a..] };
        let mut new: Text = source[hs..body_open + 1].to_vec();
        new.extend_from_slice(then_source);
        new.push('\n'); new.extend_from_slice(&indent); new.extend(cs("}\n")); new.extend_from_slice(&indent);
        new.extend(cs("else\n")); new.extend_from_slice(&indent); new.extend(cs("{\n"));
        new.extend_from_slice(&else_source);
        new.push('\n'); new.extend_from_slice(&indent); new.extend(cs("}\n")); new.extend_from_slice(&indent);
        new.extend_from_slice(fs);
        new.extend_from_slice(&final_[fr.len()..]);
        out.push((hs, body_close + 1 + rest.len(), new));
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    children(source, &part.clean, part.opening + 1, part.end).into_iter().take(LIMIT)
        .map(|e| (cs(FAMILY), edit(source, &[e]))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_return_tail.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
