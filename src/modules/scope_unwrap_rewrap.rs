//! scope_unwrap_rewrap.py: an outer one-shot scope removed and one long statement given a scope of its own. Complete.
use super::integer_repair_support::{edit, view, View};
use super::line_scan::lines;
use super::pattern_repairs::{close, close_paren, finditer, re, slice_from, Edit};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "scope_unwrap_rewrap";
const MAX_CHILDREN: usize = 24;
const LOADS: usize = 6;

fn wrappers(clean: &[char], part: &View) -> Vec<(usize, usize, usize, usize)> {
    let mut found = vec![];
    let tail_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let lp = re(r"\b(?:while|for)\s*\((?!\s*0\s*\))");
    let jumps = re(r"\b(?:break|continue|case|default)\b");
    for hit in finditer(&re(r"\bdo\s*\{"), clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(shut) = close(clean, he - 1, '{', '}').filter(|&s| s != 0) else { continue };
        let Some(tail) = tail_re.match_at(slice_from(clean, shut), 0) else { continue };
        let inner = &clean[he..shut - 1];
        if lp.search(inner, 0).is_none() || jumps.search(inner, 0).is_some() {
            continue;
        }
        found.push((hs, he, shut - 1, shut + tail[1].unwrap()));
    }
    found
}

fn spans(clean: &[char], source: &[char], part: &View, lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let chain = re(r"^[A-Za-z_]\w*\s*=\s*[^;]*;");
    let loads = re(r"\*\(\(");
    let if_re = re(r"\s*if\s*\(");
    let brace = re(r"\s*\{");
    for line in lines(part, source) {
        if line.start < lo || line.end > hi {
            continue;
        }
        let text = line.stripped();
        if chain.match_at(text, 0).is_none() || loads.find_all(text).len() < LOADS {
            continue;
        }
        out.push((line.start, line.end));
        if let Some(after) = if_re.match_at(slice_from(clean, line.end), 0) {
            let paren = close_paren(clean, line.end + after[1].unwrap() - 1).filter(|&p| p != 0);
            let block = paren.and_then(|p| brace.match_at(slice_from(clean, p), 0).map(|b| (p, b)));
            let end = block.and_then(|(p, b)| close(clean, p + b[1].unwrap() - 1, '{', '}')).filter(|&e| e != 0);
            if let Some(end) = end {
                if end <= hi {
                    let nl = source.get(end..).and_then(|s| s.iter().position(|&c| c == '\n')).map(|p| p + end + 1);
                    out.push((line.start, nl.unwrap_or(end)));
                }
            }
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    for (start, body, shut, end) in wrappers(clean, &part) {
        let removal: Vec<Edit> = vec![(start, body, vec![]), (shut, end, vec![])];
        for (lo, hi) in spans(clean, source, &part, body, shut) {
            let indent: Text = source[lo..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut open = indent.clone();
            open.extend(cs("do\n"));
            open.extend_from_slice(&indent);
            open.extend(cs("{\n"));
            let mut shutv = indent.clone();
            shutv.extend(cs("}\n"));
            shutv.extend_from_slice(&indent);
            shutv.extend(cs("while (0);\n"));
            let mut edits = removal.clone();
            edits.push((lo, lo, open));
            edits.push((hi, hi, shutv));
            let text = edit(source, &edits);
            if text != source {
                out.push((FAMILY.to_string(), text));
            }
            if out.len() >= MAX_CHILDREN {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scope_unwrap_rewrap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
