//! entry_guard_sink.py: an entry guard that reads a pointer parameter, its loop set-up copies and its loop-head load, written the way
//! the target's prologue and first block show them. `variants(source, name)` answers `None` (ni) where Python raises (`rindex` finds
//! no parenthesis in the signature).
use super::csource::{rfind_str, strip};
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{re, slice};
use super::wave3_m_util::find_ch;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

const FAMILY: &str = "entry_guard_sink";
const CONST_FAMILY: &str = "entry_guard_const_read";
const COPY_FAMILY: &str = "entry_guard_copy_sink";
const LOAD_FAMILY: &str = "loop_head_load_sink";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;
type Edits = Vec<(usize, usize, Text)>;

fn pat(p: &str, flags: u32) -> Regex { rx(&[&cs(&p.replace("@I", IDENT))], flags) }
fn st(x: &[char]) -> String { x.iter().collect() }
fn t(s: &str) -> Text { cs(s) }

const TAIL: &str = r"(?=\s*\)?\s*(?:>=|<=|==|!=|>|<)\s*-?\s*(?:0[xX][0-9a-fA-F]+|\d+|@I)\s*\)\s*{)";

/// `_close(clean, opening)`: the index of the `}` that closes the block at `opening`, or -1.
fn close_brace(clean: &[char], opening: usize) -> isize {
    let mut depth = 0i64;
    for i in opening..clean.len() {
        if clean[i] == '{' { depth += 1 } else if clean[i] == '}' { depth -= 1; if depth == 0 { return i as isize; } }
    }
    -1
}

/// `_pointer_params`: {name: pointee type}, `None` where Python's `rindex` raises.
fn pointer_params(clean: &[char], part: &View) -> Option<Vec<(String, String)>> {
    let head = &clean[..part.opening];
    let shut = head.iter().rposition(|&c| c == ')')?;
    let open = head[..shut].iter().rposition(|&c| c == '(')?;
    let signature = &head[open + 1..shut];
    let full = pat(&format!(r"(?:\s*(?P<type>(?:@I\s+)*@I)\s*\*\s*(?P<name>@I)\s*)\Z"), 0);
    let mut found: Vec<(String, String)> = vec![];
    for parameter in signature.split(|&c| c == ',') {
        if let Some(m) = full.match_at(parameter, 0) {
            let typ = &parameter[m[2].unwrap()..m[3].unwrap()];
            let name = st(&parameter[m[4].unwrap()..m[5].unwrap()]);
            let words: Vec<&[char]> = typ.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
            if *words.last().unwrap() != t("void").as_slice() && !words.iter().any(|w| **w == *t("const")) {
                match found.iter_mut().find(|(a, _)| *a == name) { Some(e) => e.1 = st(typ), None => found.push((name, st(typ))) }
            }
        }
    }
    Some(found)
}

struct Guard { start: usize, end: usize, name: String, then_open: usize, then_close: usize, field: bool }

fn guard(clean: &[char], part: &View, params: &[(String, String)]) -> Option<Guard> {
    let body_start = part.opening + 1;
    let region = slice(clean, body_start, part.end);
    let found = re(r"\bif\s*\(").search(region, 0)?;
    let at = body_start + found[0].unwrap();
    let flow = re(r"\b(?:do|while|for|goto|switch|return)\b|\b\w+\s*\(|(?<![?\w]):(?!:)");
    if flow.search(slice(clean, body_start, at), 0).is_some() { return None; }
    let paren = find_ch(clean, '(', at, clean.len())?;
    let mut level = 0i64;
    let mut k = paren;
    for kk in paren..part.end {
        k = kk;
        level += (clean[kk] == '(') as i64 - (clean[kk] == ')') as i64;
        if level == 0 { break; }
    }
    let then_open = find_ch(clean, '{', k, clean.len())?;
    if !strip(slice(clean, k + 1, then_open)).is_empty() { return None; }
    let condition = &clean[paren..then_open + 1];
    let derefs = [pat(&format!(r"(?P<read>\*\s*(?P<p>@I)){TAIL}"), 0), pat(&format!(r"(?P<read>(?P<p>@I)\s*->\s*@I){TAIL}"), 0)];
    for (n, p) in derefs.iter().enumerate() {
        if let Some(m) = p.search(condition, 0) {
            // groups: 1 read, 2 p
            let name = st(&condition[m[4].unwrap()..m[5].unwrap()]);
            if params.iter().any(|(a, _)| *a == name) {
                let then_close = close_brace(clean, then_open);
                if then_close < 0 || re(r"\s*else\b").match_at(&clean[(then_close + 1) as usize..], 0).is_some() { return None; }
                return Some(Guard { start: paren + m[2].unwrap(), end: paren + m[3].unwrap(), name, then_open, then_close: then_close as usize, field: n == 1 });
            }
        }
    }
    None
}

fn const_read(source: &[char], params: &[(String, String)], g: &Guard) -> Edits {
    let pointee = &params.iter().find(|(a, _)| *a == g.name).unwrap().1;
    if g.field {
        let rest = st(slice(source, g.start + g.name.chars().count(), g.end));
        vec![(g.start, g.end, t(&format!("((const {pointee} *) {}){rest}", g.name)))]
    } else {
        vec![(g.start, g.end, t(&format!("*(const {pointee} *) {}", g.name)))]
    }
}

fn copy_sink(clean: &[char], part: &View, g: &Guard) -> Option<Edits> {
    let (then_open, then_close) = (g.then_open, g.then_close);
    let guard_at = rfind_str(clean, &t("if"), then_open);
    let first = part.opening + 1;
    let copy = pat(r"(?:^|(?<=[;{}]))(?P<indent>[ \t]*)(?P<decl>(?:@I[ \t]+)+\*[ \t]*)?(?P<x>@I)[ \t]*=(?!=)[ \t]*(?P<e>(?&)?[ \t]*@I(?:\.@I)*)[ \t]*;[ \t]*\n?", MULTILINE);
    let rootre = pat(r"(?&)?\s*(@I)", 0);
    let mut edits: Edits = vec![];
    let (mut assigned, mut declared): (Vec<String>, Vec<bool>) = (vec![], vec![]);
    // Python slices `clean[first:guard_at]` (an empty slice when guard_at < first)
    let region: &[char] = if guard_at < 0 { &[] } else { slice(clean, first, guard_at as usize) };
    for m in copy.find_all(region) {
        let g_of = |n: usize| m.get(2 * n).copied().flatten().zip(m.get(2 * n + 1).copied().flatten()).map(|(a, b)| &region[a..b]);
        let (indent, decl, x, e) = (g_of(1).unwrap(), g_of(2), g_of(3).unwrap(), g_of(4).unwrap());
        let (start, end) = (first + m[0].unwrap(), first + m[1].unwrap());
        let rm = rootre.match_at(e, 0).unwrap();
        let root = &e[rm[2].unwrap()..rm[3].unwrap()];
        let between = slice(clean, end, then_open);
        let inside = slice(clean, then_open, then_close);
        let xs = st(&escape(x));
        let uses = re(&format!(r"(?<![\w.>]){xs}\b"));
        let writes = re(&format!(r"(?<![\w.>&]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", st(&escape(root))));
        if uses.search(between, 0).is_some() || writes.search(between, 0).is_some() || uses.search(inside, 0).is_none()
            || uses.search(slice(clean, then_close, part.end), 0).is_some() { continue; }
        let replacement = match decl {
            Some(d) => {
                let trimmed = &d[..d.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)];
                t(&format!("{}{} {};\n", st(indent), st(trimmed), st(x)))
            }
            None => vec![],
        };
        edits.push((start, end, replacement));
        let flat: Text = e.iter().map(|&c| if c == '\n' { ' ' } else { c }).collect();
        assigned.push(format!("{} = {};", st(x), st(strip(&flat))));
        declared.push(decl.is_some());
    }
    if edits.is_empty() { return None; }
    let heads = assigned.iter().zip(&declared).filter(|(_, d)| **d).map(|(a, _)| a.clone()).collect::<Vec<_>>().join(" ");
    let tails = assigned.iter().zip(&declared).filter(|(_, d)| !**d).map(|(a, _)| a.clone()).collect::<Vec<_>>().join(" ");
    let run = pat(r"\s*@I\s*=(?!=)\s*&?\s*@I(?:\.@I)*\s*;", 0);
    let mut at = then_open + 1;
    while let Some(f) = run.match_at(clean, at) {
        if f[1].unwrap() < then_close { at = f[1].unwrap(); } else { break; }
    }
    let mut extra: Edits = vec![];
    if !heads.is_empty() { extra.push((then_open + 1, then_open + 1, t(&format!(" {heads}")))); }
    if !tails.is_empty() { extra.push((at, at, t(&format!(" {tails}")))); }
    edits.extend(extra);
    Some(edits)
}

fn load_sink(clean: &[char], g: &Guard) -> Option<Edits> {
    let load = pat(r"^(?P<indent>[ \t]*)(?P<type>(?:@I[ \t]+)*@I)[ \t]+(?P<x>@I)[ \t]*=(?!=)[ \t]*(?P<e>[^;{}\n]*(?:\*|\[|->)[^;{}\n]*);[ \t]*\n(?P<gap>\s*)do[ \t]*{", MULTILINE);
    let m = load.search(&clean[..g.then_close.min(clean.len())], g.then_open)?;
    let gr = |n: usize| &clean[m[2 * n].unwrap()..m[2 * n + 1].unwrap()];
    let line_end = find_ch(clean, ';', m[8].unwrap(), clean.len())? + 1;
    let (indent, typ, x, e) = (st(gr(1)), st(gr(2)), st(gr(3)), gr(4));
    Some(vec![(m[0].unwrap(), line_end, t(&format!("{indent}{typ} {x};"))),
              (m[1].unwrap(), m[1].unwrap(), t(&format!(" {x} = {};", st(strip(e)))))])
}

/// `variants(source, name)`; `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let params = pointer_params(clean, &part)?;
    let g = if params.is_empty() { None } else { guard(clean, &part, &params) };
    let Some(g) = g else { return Some(vec![]) };
    let groups: Vec<(&str, Edits)> = [(CONST_FAMILY, Some(const_read(source, &params, &g))), (COPY_FAMILY, copy_sink(clean, &part, &g)), (LOAD_FAMILY, load_sink(clean, &g))]
        .into_iter().filter_map(|(l, e)| e.filter(|e| !e.is_empty()).map(|e| (l, e))).collect();
    let mut result = vec![];
    let n = groups.len();
    for size in 1..=n {
        let mut idx: Vec<usize> = (0..size).collect();
        loop {
            let edits: Edits = idx.iter().flat_map(|&i| groups[i].1.clone()).collect();
            let fam = if size == 1 { groups[idx[0]].0 } else { FAMILY };
            result.push((t(fam), edit(source, &edits)));
            // next combination in lexicographic order
            let Some(i) = (0..size).rev().find(|&i| idx[i] != i + n - size) else { break };
            idx[i] += 1;
            for j in i + 1..size { idx[j] = idx[j - 1] + 1; }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "entry_guard_sink.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, x)| tuple(&[s(f), s(x)])))),
        _ => None,
    }
}
