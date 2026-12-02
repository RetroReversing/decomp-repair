//! late_pointer_load_in_store.py: a global pointer loaded inside the right-hand side of a literal store before the call
//! that dereferences it. Complete. When one statement names several qualifying pointers Python iterates a `set` (hash
//! order), so only statements naming one are comparable; the Rust takes them in order of first mention.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "late_pointer_load_in_store";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d*)?[fFuUlL]*|\.\d+[fF]?)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_pointer_type(text, name)`: the declared type of global pointer `name`, or `None`.
fn pointer_type(text: &[char], name: &[char]) -> Option<Text> {
    let clean = blank(text);
    let pat = re_m(&format!(r"^[ \t]*extern\s+([^;{{}}()\[\]]*?\*)\s*{}\s*;", esc(name)));
    let m = pat.search(&clean, 0)?;
    let g = group(&clean, &m, 1);
    let mut out: Text = vec![];
    let mut in_space = false;
    for &c in g {
        if py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    Some(super::csource::strip(&out).to_vec())
}

/// `variants(source, name, header='')`: one child per such store and call pair.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let mut types = header.to_vec();
    types.push('\n');
    types.extend_from_slice(slice(source, 0, span.0));
    let taken: std::collections::BTreeSet<Text> = re(ID).find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let store = re(&format!(r"(?P<indent>[ \t]*)(?P<lhs>\*\s*\([^;{{}}=]+\))\s*=(?!=)\s*(?P<rhs>{NUMBER})\s*;"));
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&store, &clean, opening, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let mut after = he;
        while after < clean.len() && py_isspace(clean[after]) {
            after += 1;
        }
        let stop = (after..clean.len()).find(|&i| clean[i] == ';');
        let Some(stop) = stop else { continue };
        let lead2 = slice(&clean, after, after + 2);
        if slice(&clean, after, stop).contains(&'{') || ["if", "do", "wh", "fo", "re", "sw"].iter().any(|k| lead2 == &cs(k)[..]) {
            continue;
        }
        let (mut depth, mut k) = (0i64, after);
        while k < end {
            if clean[k] == '(' {
                depth += 1;
            } else if clean[k] == ')' {
                depth -= 1;
            } else if clean[k] == ';' && depth == 0 {
                break;
            }
            k += 1;
        }
        let statement = slice(&clean, after, k + 1);
        let mut ptrs: Vec<Text> = vec![];
        for m in re(&format!(r"(?<![\w.>*])\*\s*({ID})\b(?!\s*[(\[])")).find_all(statement) {
            let p = group(statement, &m, 1).to_vec();
            if !ptrs.contains(&p) {
                ptrs.push(p);
            }
        }
        let lhs = group(&clean, &hit, 2);
        for ptr in ptrs {
            let p = esc(&ptr);
            if re(&format!(r"(?<![\w.>])\b{p}\b")).find_all(statement).len() != 1 || re(&format!(r"\b{p}\b")).search(lhs, 0).is_some() {
                continue;
            }
            let Some(kind) = pointer_type(&types, &ptr) else { continue };
            if kind.is_empty() || re(&format!(r"\b{p}\s*(?:\[|\()")).search(statement, 0).is_some() {
                continue;
            }
            let mut fresh = cs("__repair_probe");
            while taken.contains(&fresh) {
                fresh.push('_');
            }
            let mut decl = cs("\n  ");
            decl.extend_from_slice(&kind);
            if kind.last() != Some(&'*') {
                decl.push(' ');
            }
            decl.extend(fresh.iter());
            decl.push(';');
            let mut new_store: Text = group(&clean, &hit, 1).to_vec();
            new_store.extend_from_slice(lhs);
            new_store.extend(cs(" = ("));
            new_store.extend(fresh.iter());
            new_store.extend(cs(" = "));
            new_store.extend(ptr.iter());
            new_store.extend(cs(", "));
            new_store.extend_from_slice(super::csource::strip(group(&clean, &hit, 3)));
            new_store.extend(cs(");"));
            // re.sub(count=1) on source[after:k+1]
            let src_stmt = slice(source, after, k + 1);
            let sub = re(&format!(r"(?<![\w.>*])\*\s*{p}\b"));
            let new_statement: Text = match sub.search(src_stmt, 0) {
                Some(m) => {
                    let mut t = src_stmt[..m[0].unwrap()].to_vec();
                    t.push('*');
                    t.extend(fresh.iter());
                    t.extend_from_slice(&src_stmt[m[1].unwrap()..]);
                    t
                }
                None => src_stmt.to_vec(),
            };
            let mut text = slice(source, 0, hs).to_vec();
            text.extend(new_store);
            text.extend_from_slice(slice(source, he, after));
            text.extend(new_statement);
            text.extend_from_slice(slice_from(source, k + 1));
            let mut with_decl = text[..opening + 1].to_vec();
            with_decl.extend(decl);
            with_decl.extend_from_slice(&text[opening + 1..]);
            if with_decl != source && out.iter().all(|(_, t)| *t != with_decl) {
                out.push((FAMILY.to_string(), with_decl));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_pointer_load_in_store.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let r = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
