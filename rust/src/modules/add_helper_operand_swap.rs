//! add_helper_operand_swap.py: the two arguments of an inline add helper passed the other way round, one call at a time.
//! Complete for every argument (the typed `split_args_paren` kernel answers as the pure-Python loop ported here).
use super::csource::blank;
use super::integer_repair_support::edit;
use super::pattern_repairs::{close_paren, finditer, re, slice, Edit};
use super::wave3_m_util::{grp, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "add_helper_operand_swap";
const LIMIT: usize = 8;

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

/// `_arguments(clean, open_paren)`: the top-level argument spans of the call whose `(` is at `open_paren`.
fn arguments(clean: &[char], open_paren: usize) -> Option<Vec<(usize, usize)>> {
    let end = close_paren(clean, open_paren)?;
    let (mut spans, mut depth, mut begin) = (vec![], 0i64, open_paren + 1);
    for at in open_paren + 1..end.saturating_sub(1) {
        match clean[at] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => { spans.push((begin, at)); begin = at + 1; }
            _ => {}
        }
    }
    spans.push((begin, end - 1));
    Some(spans)
}

/// `_helpers(clean)`: `(name, type of arg 0, type of arg 1, start, end)` of each inline add helper, in the order the names
/// first appear (a later definition of one name replaces its entry in place).
pub fn helpers(clean: &[char]) -> Vec<(Text, Text, Text, usize, usize)> {
    let helper_re = re(r"(?:inline\s+static|static\s+inline|inline)\s+[\w\s*]+?\b([A-Za-z_]\w*)\s*\(\s*([\w\s*]+?)\s*([A-Za-z_]\w*)\s*,\s*([\w\s*]+?)\s*([A-Za-z_]\w*)\s*\)\s*\{\s*return\s+([A-Za-z_]\w*)\s*\+\s*([A-Za-z_]\w*)\s*;\s*\}");
    let mut helpers: Vec<(Text, Text, Text, usize, usize)> = vec![];
    for m in finditer(&helper_re, clean, 0, clean.len()) {
        let g = |n: usize| grp(clean, &m, n).unwrap().to_vec();
        let (l, r, a0, a1) = (g(6), g(7), g(3), g(5));
        let same = (l == a0 || l == a1) && (r == a0 || r == a1) && (a0 == l || a0 == r) && (a1 == l || a1 == r);
        if same {
            let entry = (g(1), strip(&g(2)).to_vec(), strip(&g(4)).to_vec(), m[0].unwrap(), m[1].unwrap());
            match helpers.iter_mut().find(|h| h.0 == entry.0) {
                Some(h) => *h = entry,
                None => helpers.push(entry),
            }
        }
    }
    helpers
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], _name: &[char], _header: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let helpers = helpers(&clean);
    if helpers.is_empty() { return vec![]; }
    let mut out: Vec<Text> = vec![];
    for (helper, t0, t1, hstart, hend) in &helpers {
        let h: String = escape(helper).iter().collect();
        for m in finditer(&re(&format!(r"(?<![\w.>]){h}\s*\(")), &clean, 0, clean.len()) {
            let (ms, me) = span(&m, 0);
            if *hstart <= ms && ms < *hend { continue; }
            let Some(spans) = arguments(&clean, me - 1) else { continue };
            if spans.len() != 2 { continue; }
            let ((a_start, a_end), (b_start, b_end)) = (spans[0], spans[1]);
            let first = strip(slice(source, a_start, a_end));
            let second = strip(slice(source, b_start, b_end));
            let wrap = |t: &Text, x: &[char]| -> Text {
                let mut o = cs("(");
                o.extend_from_slice(t);
                o.extend(cs(") ("));
                o.extend_from_slice(x);
                o.push(')');
                o
            };
            let (nf, ns) = if t0 == t1 { (second.to_vec(), first.to_vec()) } else { (wrap(t0, second), wrap(t1, first)) };
            let mut rep = nf;
            rep.extend(cs(", "));
            rep.extend(ns);
            let edits: Vec<Edit> = vec![(a_start, b_end, rep)];
            out.push(edit(source, &edits));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in out { if !uniq.contains(&c) { uniq.push(c); } }
    uniq.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "add_helper_operand_swap.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
