//! pointer_walk_index.py: a do-while that walks a pointer and counts with a second variable, written as the counter indexing.
use super::c_scan::{close, own_loop_statements};
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "pointer_walk_index";
const ID: &str = r"[A-Za-z_]\w*";

fn re(s: &str) -> Regex { rx(&[&cs(s)], 0) }
fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_step(text, name)`: [(start, end)] of the statements stepping `name` by one.
fn step(text: &[char], name: &[char]) -> Vec<(usize, usize)> {
    let n = esc(name);
    let p = format!(r"(?<![\w.>])(?:{n}\s*\+=\s*1|{n}\s*=\s*{n}\s*\+\s*1|{n}\s*\+\+|\+\+\s*{n})\s*;[ \t]*\n?");
    re(&p).find_all(text).iter().filter(|m| !super::pointer_walk_to_index::follows_pointer_cast(text, m[0].unwrap())).map(|m| span(m, 0)).collect()
}

/// `variants(source, name)`. `None`: `own_loop_statements` would raise in Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let path = format!(r"{ID}(?:\.{ID})*");
    let do_re = re(r"\bdo\s*\{");
    let while_re = re(&format!(r"\s*while\s*\(\s*({path})\s*(?:<|!=)\s*([^;{{}}]+?)\s*\)\s*;"));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for hit in finditer(&do_re, &clean, opening, sp.1) {
        let body_open = span(&hit, 0).1 - 1;
        let hit_start = span(&hit, 0).0;
        let body_close = close(&clean, body_open as isize, &cs("{"), &cs("}")).unwrap();
        let tail = if body_close > 0 { while_re.match_at(&clean, body_close as usize + 1) } else { None };
        let Some(tail) = tail else { continue };
        let body_close = body_close as usize;
        if !own_loop_statements(&clean, body_open as isize + 1, body_close as isize, &cs("continue"))?.is_empty() { continue; }
        let counter = grp(&clean, &tail, 1).unwrap().to_vec();
        let body = &clean[body_open + 1..body_close];
        let steps = step(body, &counter);
        let cn = esc(&counter);
        if steps.len() != 1 || re(&format!(r"(?<![\w.>]){cn}(?![\w.])")).find_all(body).len() != 1 { continue; }
        let before = &clean[opening..hit_start];
        let setup_re = re(&format!(r"(?<![\w.>])({ID})\s*=\s*([^;{{}}=]+?)\s*;\s*$"));
        let Some(setup) = setup_re.search(before, 0) else { continue };
        let (pointer, base) = (grp(before, &setup, 1).unwrap().to_vec(), grp(before, &setup, 2).unwrap().to_vec());
        let ps = esc(&pointer);
        let pointer_steps = step(body, &pointer);
        if pointer_steps.len() != 1 || re(&format!(r"(?<![\w.>]){ps}\b")).search(&base, 0).is_some() { continue; }
        let (setup_s, setup_e) = span(&setup, 0);
        let last = finditer(&re(&format!(r"(?<![\w.>]){cn}(?![\w.])[^;]*;")), &before[..setup_s], 0, setup_s);
        let Some(lastm) = last.last() else { continue };
        let (ls, le) = span(lastm, 0);
        if fullmatch(&[&cs(&format!(r"{cn}\s*=\s*0\s*;"))], 0, &before[ls..le]).is_none() { continue; }
        let rest = join(&[&body[..pointer_steps[0].0], &body[pointer_steps[0].1..]]);
        let bare_ptr = re(&format!(r"(?<![\w.>]){ps}\b"));
        let star = re(r"\*\s*\(?\s*$");
        if bare_ptr.find_all(&rest).iter().any(|m| star.search(&rest[..span(m, 0).0], 0).is_none()) { continue; }
        if bare_ptr.search(&clean[span(&tail, 0).1..sp.1], 0).is_some() || re(&format!(r"{ps}\b")).search(grp(&clean, &tail, 2).unwrap(), 0).is_some() { continue; }
        let decl = re(&format!(r"\b((?:{ID}\s+)*{ID}\s*\*+)\s*{ps}\s*[;,]"));
        let Some(declared) = decl.search(&clean[opening..hit_start], 0) else { continue };
        let ws = re(r"\s+");
        let kind = strip(&sub(&ws, &cs(" "), grp(&clean[opening..hit_start], &declared, 1).unwrap(), 0)).to_vec();
        let element = join(&[&cs("(("), &kind, &cs(") "), &base, &cs(")["), &counter, &cs("]")]);
        let text = &source[body_open + 1..body_close];
        let mut pieces = pointer_steps.clone();
        pieces.extend(steps.iter().copied());
        pieces.sort();
        let mut replaced = text.to_vec();
        for &(s, e) in pieces.iter().rev() {
            replaced = join(&[&replaced[..s], &replaced[e..]]);
        }
        let deref = re(&format!(r"\*\s*\(?\s*(?<![\w.>]){ps}\b\s*\)?"));
        let replaced = sub(&deref, &element, &replaced, 0);
        let indent = re(r"([ \t]*)\}$").search(&source[..body_close + 1], 0);
        let ind: Vec<char> = indent.as_ref().map_or(vec![], |m| grp(&source[..body_close + 1], m, 1).unwrap().to_vec());
        let step_text = strip(&text[steps[0].0..steps[0].1]).to_vec();
        let tail_indent = join(&[&ind, &cs("  ")]);
        let new_body = join(&[rstrip(&replaced), &cs("\n"), &tail_indent, &step_text, &cs("\n"), &ind]);
        let start = setup_s + opening;
        let after = (start + (setup_e - setup_s)).min(hit_start);
        let tail_src = if start + (setup_e - setup_s) > hit_start { vec![] } else { source[after..hit_start].to_vec() };
        out.push((cs(FAMILY), join(&[&source[..start], &tail_src, &source[hit_start..body_open + 1], &new_body, &source[body_close..]])));
    }
    Some(out.into_iter().filter(|x| x.1 != source).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_walk_index.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
