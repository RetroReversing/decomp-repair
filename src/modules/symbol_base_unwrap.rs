//! symbol_base_unwrap.py: a local pointer set once to a global's address and only ever dereferenced, written as the global.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

const IDENT: &str = r"[A-Za-z_]\w*";

fn rstrip(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[..b]
}

fn lstrip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    &t[a..]
}

/// Where the setting statement ends once every wrapper it opened is closed around it alone, or None.
fn setting_end(body: &[char], setting: &[Option<usize>]) -> Option<usize> {
    let mut end = setting[1].unwrap();
    let open = grp(body, setting, 1);
    let opener = rx(&[&cs(r"(?:do\b\s*)?\{")], 0);
    let openers: Vec<Text> = opener.find_all(open).iter().map(|m| open[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    for o in openers.iter().rev() {
        let closer: Regex = if o.starts_with(&['d', 'o']) { rx(&[&cs(r"\s*\}\s*while\s*\(\s*0\s*\)\s*;")], 0) } else { rx(&[&cs(r"\s*\}")], 0) };
        end = closer.match_at(body, end)?[1].unwrap();
    }
    rx(&[&cs(r"[ \t]*\n?")], 0).match_at(body, end).map(|m| m[1].unwrap())
}

/// `variants(source, name)`: `[(family, source)]`, at most 4.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[s0..s1.min(clean.len())].iter().position(|&c| c == '{').map(|i| s0 + i) else { return vec![] };
    let body = &clean[opening..s1.min(clean.len())];
    let setting_re = rx(
        &[&cs(r"^[ \t]*((?:(?:do\b\s*)?\{\s*)*)("), &cs(IDENT), &cs(r")\s*=\s*&\s*("), &cs(IDENT), &cs(r")\s*;")],
        MULTILINE,
    );
    let mut out = vec![];
    for setting in setting_re.find_all(body) {
        let (p, sym) = (grp(body, &setting, 2), grp(body, &setting, 3));
        let (st0, _st1) = (setting[0].unwrap(), setting[1].unwrap());
        let Some(end) = setting_end(body, &setting) else { continue };
        let decl_re = rx(
            &[&cs(r"^[ \t]*(?:const\s+|volatile\s+)*"), &cs(IDENT), &cs(r"\s*\*+\s*(?:const\s+)?"), p, &cs(r"\s*;[ \t]*\n?")],
            MULTILINE,
        );
        let Some(decl) = decl_re.search(body, 0) else { continue };
        if p == sym {
            continue;
        }
        let (d0, d1) = (decl[0].unwrap(), decl[1].unwrap());
        let mention = rx(&[&cs(r"(?<![\w.>])"), p, &cs(r"\b")], 0);
        let others: Vec<(usize, usize)> = mention
            .find_all(body)
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(a, _)| !(d0 <= a && a < d1 || st0 <= a && a < end))
            .collect();
        if others.is_empty() {
            continue;
        }
        let mut derefs: Option<Vec<(usize, usize)>> = Some(vec![]);
        for &(ms, me) in &others {
            let before = rstrip(&body[..ms]);
            let after = lstrip(&body[me..]);
            let bad_after = ["[", "->", "++", "--"].iter().any(|p| after.starts_with(&cs(p)[..]));
            if before.last() != Some(&'*') || bad_after {
                derefs = None;
                break;
            }
            let star = before.len() - 1;
            if let Some(&pc) = rstrip(&body[..star]).last() {
                if pc.is_alphanumeric() || "_)]".contains(pc) {
                    derefs = None;
                    break;
                }
            }
            derefs.as_mut().unwrap().push((star, me));
        }
        let Some(derefs) = derefs.filter(|d| !d.is_empty()) else { continue };
        let mut edits: Vec<(usize, usize, Text)> = derefs.iter().map(|&(a, b)| (opening + a, opening + b, sym.to_vec())).collect();
        edits.push((opening + st0, opening + end, vec![]));
        edits.push((opening + d0, opening + d1, vec![]));
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, new) in edits.iter().rev() {
            let (a, b) = ((*a).min(text.len()), (*b).min(text.len()));
            let mut t2 = text[..a].to_vec();
            t2.extend_from_slice(new);
            t2.extend_from_slice(&text[b..]);
            text = t2;
        }
        let paren = rx(&[&cs(r"\(\s*"), &escape(sym), &cs(r"\s*\)(?=\s*(?:!=|==|\)|;|,))")], 0);
        let mut res: Text = vec![];
        let mut at = 0;
        for m in paren.find_all(&text) {
            res.extend_from_slice(&text[at..m[0].unwrap()]);
            res.extend_from_slice(sym);
            at = m[1].unwrap();
        }
        res.extend_from_slice(&text[at..]);
        out.push((cs("symbol_base_unwrap"), res));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_base_unwrap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
