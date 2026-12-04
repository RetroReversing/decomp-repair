//! round_up_steps.py: a round-up to a power of two written back into its own variable, as three statements.
//! Domain: a shift or multiplier that is not a plain `int(s, 0)` literal fitting 128 bits answers `None` (keep the Python).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::wave3_m_util::int0;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "round_up_in_steps";
const LIMIT: usize = 6;
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const CAST: &str = r"(?:\(\s*u32\s*\)\s*)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`: `[(family, source)]`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let statement = re(&format!(
        r"(?<![\w.>])(?P<x>{IDENT})\s*=\s*(?P<outer>{CAST})?\(\s*(?P<cast>{CAST})?\(\s*(?:{CAST})?(?:\(\s*)?(?:{CAST})?(?:\(\s*(?P=x)\s*\)|(?P=x))\s*\+\s*(?P<k>{NUMBER})\s*\)(?:\s*\))?\s*>>\s*(?P<n>{NUMBER})\s*\)\s*(?P<op><<|\*)\s*(?P<back>{NUMBER})\s*;"
    ));
    let n = |k: &str| statement.names[k];
    let mut edits = vec![];
    for hit in finditer(&statement, &clean, part.opening, part.end) {
        let shift = int0(group(&clean, &hit, n("n"))).ok()??;
        let back = int0(group(&clean, &hit, n("back"))).ok()??;
        let times = group(&clean, &hit, n("op")) == ['*'];
        let want = if !times {
            shift
        } else if shift < 128 {
            1u128 << shift
        } else if shift > 4096 {
            return None;
        } else {
            u128::MAX // no 128-bit literal equals 1 << shift here; Python's value is larger than any `back`
        };
        if back != want || (times && shift >= 128) {
            continue;
        }
        let (hs, he) = span(&hit, 0);
        let matched = &clean[hs..he];
        if matched.iter().filter(|&&c| c == '(').count() != matched.iter().filter(|&&c| c == ')').count() {
            continue;
        }
        let x = group(&clean, &hit, n("x"));
        let ex = st(&escape(x));
        let declared = re(&format!(r"\bu32\s+{ex}\b")).search(slice(&clean, 0, he), 0).is_some();
        if !matched.windows(3).any(|w| w == ['u', '3', '2']) && !declared {
            continue;
        }
        if re(r"(?:\A|[;{}:])\s*\Z").search(slice(&clean, 0, hs), 0).is_none() {
            continue;
        }
        let line = source[..hs.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent = &source[line..hs];
        let blank_indent = indent.iter().all(|&c| crate::scan::py_isspace(c));
        let joint = if blank_indent { format!("\n{}", st(indent)) } else { " ".to_string() };
        let (xs, k) = (st(x), st(group(&clean, &hit, n("k"))));
        let shift_s = shift.to_string();
        let steps = if declared {
            [format!("{xs} += {k};"), format!("{xs} >>= {shift_s};"), format!("{xs} <<= {shift_s};")]
        } else {
            [format!("{xs} += {k};"), format!("{xs} = (u32) {xs} >> {shift_s};"), format!("{xs} <<= {shift_s};")]
        };
        edits.push((hs, he, cs(&steps.join(&joint))));
    }
    let mut out: Vec<(Text, Text)> = edits.iter().take(LIMIT).map(|e| (cs(FAMILY), edit(source, std::slice::from_ref(e)))).collect();
    if edits.len() > 1 {
        out.insert(0, (cs(FAMILY), edit(source, &edits)));
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "round_up_steps.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
