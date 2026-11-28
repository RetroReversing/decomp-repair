//! call_operand_load_inline.py: a load held in a temporary that only the next call statement reads, written inline.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "call_operand_load_inline";
const COMBINED: &str = "call_operand_load_inline_all";
const I: &str = r"[A-Za-z_]\w*";

type Site = (usize, Vec<char>, Vec<char>);

fn word(t: &[char]) -> String { t.iter().collect() }

fn count(pat: &str, t: &[char], flags: u32) -> usize { rx(&[&cs(pat)], flags).find_all(t).len() }

fn sites(lines: &[Vec<char>], clean_body: &[char]) -> Vec<Site> {
    let mut out = vec![];
    let head = rx(&[&cs(&format!(r"([ \t]*)({I}) = ([^;]+);\s*$"))], 0);
    let casts = rx(&[&cs(r"\(\s*\w+\s*\*\s*\)")], 0);
    let call = rx(&[&cs(&format!(r"{I}\s*\("))], 0);
    let assign = rx(&[&cs(r"(?<![=!<>])=(?!=)|\+\+|--")], 0);
    for i in 0..lines.len().saturating_sub(1) {
        let Some(m) = head.match_at(&lines[i], 0) else { continue };
        let (t, expr) = (grp(&lines[i], &m, 2).unwrap().to_vec(), grp(&lines[i], &m, 3).unwrap().to_vec());
        if call.search(&sub(&casts, &[], &expr, 0), 0).is_some() || assign.search(&expr, 0).is_some() { continue; }
        let ts = word(&t);
        let used = format!(r"(?<![\w.>]){ts}\b");
        if count(&used, &expr, 0) > 0 { continue; }
        let nxt = &lines[i + 1];
        let shape = rx(&[&cs(&format!(r"\s*(?:if \(|{I}\s*=\s*)?\(?{I}\s*\("))], 0);
        if shape.match_at(nxt, 0).is_none() { continue; }
        let uses = count(&used, nxt, 0);
        let total = count(&used, clean_body, 0);
        let decl = count(&format!(r"^[ \t]*(?:register\s+)?[\w ]+?\b{ts}\s*;"), clean_body, MULTILINE);
        if uses > 0 && total == uses + 1 + decl {
            out.push((i, t, expr));
        }
    }
    out
}

/// `_apply(lines, sites)`. `None`: Python raises or reads a backslash in the expression as a template escape.
fn apply(lines: &[Vec<char>], sites: &[Site]) -> Option<Vec<char>> {
    if sites.iter().any(|s| s.2.contains(&'\\')) { return None; }
    let mut lines: Vec<Vec<char>> = lines.to_vec();
    let mut order: Vec<&Site> = sites.iter().collect();
    order.sort_by(|a, b| b.cmp(a));
    for (i, t, expr) in order {
        let ts = word(t);
        let spelled = join(&[&cs("("), expr, &cs(")")]);
        let cast = rx(&[&cs(&format!(r"\(\s*(?:int|s32|u32|long)\s*\)\s*{ts}\b"))], 0);
        lines[i + 1] = sub(&cast, &spelled, &lines[i + 1], 0);
        let plain = rx(&[&cs(&format!(r"(?<![\w.>]){ts}\b"))], 0);
        lines[i + 1] = sub(&plain, &spelled, &lines[i + 1], 0);
        lines.remove(*i);
    }
    let mut text: Vec<char> = lines.join(&'\n');
    for (_, t, _) in sites {
        let ts = word(t);
        let decl = rx(&[&cs(&format!(r"^[ \t]*(?:register\s+)?[\w ]+?\b{ts}\s*;\n"))], MULTILINE);
        text = sub(&decl, &[], &text, 1);
    }
    Some(text)
}

/// `variants(source, name)`. `None`: an inlined expression holds a backslash (Python's `re.sub` reads it as a template).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let lines: Vec<Vec<char>> = source[opening..sp.1].split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let st = sites(&lines, &clean[opening..sp.1]);
    if st.is_empty() { return Some(vec![]); }
    let wrap = |text: &[char]| join(&[&source[..opening], text, &source[sp.1..]]);
    let mut out = vec![];
    if st.len() > 1 { out.push((cs(COMBINED), wrap(&apply(&lines, &st)?))); }
    for s in st.iter().take(8) {
        out.push((cs(FAMILY), wrap(&apply(&lines, std::slice::from_ref(s))?)));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_operand_load_inline.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
