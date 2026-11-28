//! statement_weight_scope.py: one statement inside a loop wrapped in a one-shot scope (`do { STMT } while (0);`).
//! Complete for every argument. `header` is the extra definitions text of the Python signature.
use super::cs;
use super::csource::{splitlines_keep, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, re, re_m, rstrip, slice, Edit};
use std::collections::BTreeSet;

type Text = Vec<char>;
const MACRO_FAMILY: &str = "macro_statement_scope";
const STORE_FAMILY: &str = "store_value_scope";
const LIMIT: usize = 24;
const KEYWORDS: [&str; 12] = ["if", "else", "for", "while", "do", "return", "switch", "case", "sizeof", "goto", "break", "continue"];

fn is_keyword(x: &[char]) -> bool { KEYWORDS.iter().any(|k| x == cs(k).as_slice()) }
fn g<'a>(x: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] { &x[m[2 * n].unwrap()..m[2 * n + 1].unwrap()] }

/// `_loop_bodies(clean, lo, hi)`: `(opening, end)` of every braced loop body between `lo` and `hi`.
fn loop_bodies(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let hi = hi.min(clean.len());
    let head = &clean[..hi];
    let mut out = vec![];
    for hit in re(r"\b(?:for|while)\s*\(|\bdo\s*\{").find_all(head) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if hs < lo { continue }
        let opening;
        if head[hs] == 'd' && head[hs + 1] == 'o' {
            opening = he - 1;
        } else {
            let Some(after) = close_paren(clean, he - 1).filter(|&a| a != 0) else { continue };
            let Some(brace) = re(r"\s*\{").match_at(&clean[after.min(hi)..hi], 0) else { continue };
            opening = after + brace[1].unwrap() - 1;
        }
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        if re(r"\s*while\s*\(\s*0\s*\)").match_at(&clean[end.min(hi)..hi], 0).is_none() { out.push((opening, end)) }
    }
    out
}

/// `_locals(clean, part)`.
fn locals(clean: &[char], part: &View) -> BTreeSet<Text> {
    let head = &clean[..part.opening];
    let from = head.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    let mut text = head[from..].to_vec();
    text.extend_from_slice(slice(clean, part.opening, part.end));
    let p = format!(r"(?:^|[;{{}},(])\s*(?:register\s+)?(?:(?:unsigned|signed|const)\s+)*{IDENT}[\s*]+({IDENT})\s*(?=[;=,)\[])");
    re(&p).find_all(&text).iter().map(|m| g(&text, m, 1).to_vec()).collect()
}

struct Site(usize, usize, Text);

/// `_sites(source, header, part)`: `[(MACRO sites), (STORE sites)]`.
fn sites(source: &[char], header: &[char], part: &View) -> [Vec<Site>; 2] {
    let clean = &part.clean;
    let def = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\("));
    let mut macros: BTreeSet<Text> = BTreeSet::new();
    for text in [header, slice(source, 0, part.opening)] {
        for m in def.find_all(text) { macros.insert(g(text, &m, 1).to_vec()); }
    }
    let locals_: BTreeSet<Text> = locals(clean, part).into_iter().filter(|l| !is_keyword(l)).collect();
    let bodies = loop_bodies(clean, part.opening, part.end);
    let (mut macro_sites, mut store_sites) = (vec![], vec![]);
    let macro_use = re(&format!(r"^([ \t]*)({IDENT})\s*\([^;{{}}]*\)\s*;[ \t]*$"));
    let store = re(&format!(r"^([ \t]*)([^=;{{}}]*(?:->|\[|\.)[^=;{{}}]*?)\s*(?:[-+*&|^]|<<|>>)?=(?!=)\s*({IDENT})\s*;[ \t]*$"));
    let mut at = part.opening + 1;
    for line in splitlines_keep(slice(source, part.opening + 1, part.end)) {
        let start = at;
        at += line.len();
        if !bodies.iter().any(|&(lo, hi)| lo < start && start < hi) { continue }
        let before = rstrip(&clean[..start]);
        match before.last() { Some(c) if ";{}".contains(*c) => {} _ => continue }
        if re(r"\b(?:else|do)\s*$").search(before, 0).is_some() { continue }
        if re(r"\bdo\s*\{\s*$").search(before, 0).is_some()
            && re(r"\s*\}\s*while\s*\(\s*0\s*\)").match_at(slice(clean, at, part.end), 0).is_some()
        { continue }
        let mut text = slice(clean, start, at).to_vec();
        while text.last() == Some(&'\n') { text.pop(); }
        if let Some(m) = macro_use.match_at(&text, 0) {
            if macros.contains(g(&text, &m, 2)) {
                macro_sites.push(Site(start, start + text.len(), g(&text, &m, 1).to_vec()));
                continue;
            }
        }
        if let Some(m) = store.match_at(&text, 0) {
            let value = g(&text, &m, 3);
            let lhs = g(&text, &m, 2);
            let idents = re(IDENT).find_all(lhs);
            if locals_.contains(value) && !idents.iter().any(|i| is_keyword(g(lhs, i, 0))) {
                store_sites.push(Site(start, start + text.len(), g(&text, &m, 1).to_vec()));
            }
        }
    }
    [macro_sites, store_sites]
}

fn child(source: &[char], site: &Site) -> Text {
    let text = strip(slice(source, site.0, site.1));
    let ind = &site.2;
    let mut rep = ind.clone();
    rep.extend(cs("do {\n"));
    rep.extend_from_slice(ind);
    rep.extend(cs("    "));
    rep.extend_from_slice(text);
    rep.push('\n');
    rep.extend_from_slice(ind);
    rep.extend(cs("} while (0);"));
    let edits: Vec<Edit> = vec![(site.0, site.1, rep)];
    edit(source, &edits)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = sites(source, header, &part);
    let mut out = vec![];
    for (family, list) in [MACRO_FAMILY, STORE_FAMILY].iter().zip(found.iter()) {
        for site in list.iter().take(LIMIT) { out.push((cs(family), child(source, site))) }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_weight_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
