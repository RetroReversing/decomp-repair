//! float_local_merge.py: two float locals whose lives never overlap, written as one variable.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{close, finditer, slice, slice_from};
use super::wave10_p_util::*;
use super::wave3_m_util::strip;
use super::escape;
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "float_local_merge";
const SINGLES: usize = 16;
const CONSUMING: usize = 8;
const CHAINS: usize = 12;
const LIMIT: usize = 40;

struct DeclHit {
    start: usize,
    end: usize,
    names_span: (usize, usize),
    ty: Text,
    names: Vec<Text>,
}

fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<usize> {
    let r = rxf(&format!(r"(?<![\w.>]){}\b", st(&escape(name))), 0);
    r.find_all(slice(clean, start, end)).iter().map(|m| start + m[0].unwrap()).collect()
}

/// `_plain_assignment(clean, at, name, lo)`.
fn plain_assignment(clean: &[char], at: usize, name: &[char], lo: usize) -> bool {
    let before = super::pattern_repairs::rstrip(slice(clean, lo, at));
    if let Some(&last) = before.last() {
        if !";{}:".contains(last) {
            return false;
        }
    }
    let en = st(&escape(name));
    let rx_ = rxf(&format!(r"{en}\s*=(?!=)([^;]*);"), 0);
    let Some(c) = rx_.match_at(clean, at) else { return false };
    let rest = &clean[c[2].unwrap()..c[3].unwrap()];
    rxf(&format!(r"(?<![\w.>]){en}\b"), 0).search(rest, 0).is_none()
}

/// `_consumed_by(clean, at, last)`.
fn consumed_by(clean: &[char], at: usize, last: usize) -> bool {
    match clean[at.min(clean.len())..].iter().position(|&c| c == ';') {
        Some(p) => at < last && last < at + p,
        None => false,
    }
}

fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let loop_rx = rxf(r"\b(?:for|while)\s*\(|\bdo\s*\{", 0);
    let block_rx = rxf(r"\s*\{", 0);
    let mut spans = vec![];
    for hit in finditer(&loop_rx, clean, lo, hi) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let end = if clean[hs] == 'd' && clean[hs + 1] == 'o' {
            close(clean, he - 1, '{', '}')
        } else {
            let paren = close(clean, he - 1, '(', ')');
            match paren {
                Some(p) => block_rx.match_at(slice(clean, p, hi), 0).and_then(|b| close(clean, p + b[1].unwrap() - 1, '{', '}')),
                None => None,
            }
        };
        if let Some(e) = end {
            spans.push((hs, e));
        }
    }
    spans
}

fn declarations(clean: &[char], lo: usize, hi: usize) -> Vec<(Text, DeclHit)> {
    let decl_rx = rxf(
        r"^(?P<indent>[ \t]*)(?P<type>(?:f32|f64|float|double))[ \t]+(?P<names>[A-Za-z_]\w*(?:[ \t]*,[ \t]*[A-Za-z_]\w*)*)[ \t]*;[ \t]*$",
        MULTILINE,
    );
    let mut found: Vec<(Text, DeclHit)> = vec![];
    for d in finditer(&decl_rx, clean, lo, hi) {
        let ds = d[0].unwrap();
        let before = &clean[lo..ds];
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let (ns, ne) = gspan(&d, &decl_rx, "names").unwrap();
        let names: Vec<Text> = clean[ns..ne].split(|&c| c == ',').map(|n| strip(n).to_vec()).collect();
        let ty = gn(clean, &d, &decl_rx, "type");
        for n in &names {
            let h = DeclHit { start: ds, end: d[1].unwrap(), names_span: (ns, ne), ty: ty.clone(), names: names.clone() };
            match found.iter_mut().find(|(k, _)| k == n) {
                Some(e) => e.1 = h,
                None => found.push((n.clone(), h)),
            }
        }
    }
    found
}

/// Whether `x` is in the `then` block and `y` in the `else` block of one `if`: never both run.
fn exclusive(clean: &[char], x: usize, y: usize) -> bool {
    finditer(&rxf(r"\}\s*else\s*\{", 0), clean, 0, clean.len()).iter().any(|m| {
        let (then_end, open) = (m[0].unwrap(), m[1].unwrap() - 1);
        let mut depth = 0i64;
        let then_start = (0..=then_end).rev().find(|&i| {
            depth += (clean[i] == '}') as i64 - (clean[i] == '{') as i64;
            depth == 0
        });
        then_start.is_some_and(|s| s < x && x < then_end) && close(clean, open, '{', '}').is_some_and(|e| open < y && y < e)
    })
}

type Pair = (usize, Text, Text);

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let decls = declarations(clean, lo, hi);
    if decls.len() < 2 {
        return vec![];
    }
    let dec = |n: &Text| &decls.iter().find(|(k, _)| k == n).unwrap().1;
    let last_decl = decls.iter().map(|(_, d)| d.end).max().unwrap();
    let loops_ = loops(clean, last_decl, hi);
    let mut use_: Vec<(Text, Vec<usize>)> = vec![];
    for (local, _) in &decls {
        let hits = mentions(clean, local, last_decl, hi);
        if !hits.is_empty() && !address_taken(slice(clean, last_decl, hi), local) {
            use_.push((local.clone(), hits));
        }
    }
    let uses = |n: &Text| &use_.iter().find(|(k, _)| k == n).unwrap().1;
    let mut order: Vec<Text> = use_.iter().map(|(k, _)| k.clone()).collect();
    order.sort_by_key(|n| uses(n)[0]);
    let (mut pairs, mut consuming): (Vec<Pair>, Vec<Pair>) = (vec![], vec![]);
    for a in &order {
        for b in &order {
            if a == b {
                continue;
            }
            let (ua, ub) = (uses(a), uses(b));
            if dec(a).ty != dec(b).ty || !(ua[0] < ub[0]) {
                continue;
            }
            // the statement that consumes `a` into `b` may be the other arm's: `b = K; } else { b = a / len; }`
            // (a normalize whose fallback arm comes first once the branch is flipped)
            let consumes = consumed_by(clean, ub[0], *ua.last().unwrap())
                || ub.iter().any(|&m| m > ub[0] && exclusive(clean, ub[0], m) && ua.iter().filter(|&&u| u > ub[0]).all(|&u| consumed_by(clean, m, u)));
            if !consumes && !(*ua.last().unwrap() < ub[0]) {
                continue;
            }
            if !plain_assignment(clean, ub[0], b, lo) {
                continue;
            }
            let shared: Vec<(usize, usize)> = loops_.iter().copied().filter(|&(s, e)| s < *ua.last().unwrap() && ub[0] < e).collect();
            if !shared.is_empty() {
                let mut best = shared[0];
                for &sp in &shared {
                    if sp.1 - sp.0 < best.1 - best.0 {
                        best = sp;
                    }
                }
                let (s, e) = best;
                let inside: Vec<usize> = ua.iter().copied().filter(|&m| m > s).collect();
                if inside.is_empty() || !plain_assignment(clean, inside[0], a, lo) || *ub.last().unwrap() > e {
                    continue;
                }
            }
            let d = if ub[0] >= *ua.last().unwrap() { ub[0] - *ua.last().unwrap() } else { *ua.last().unwrap() - ub[0] };
            (if consumes { &mut consuming } else { &mut pairs }).push((d, a.clone(), b.clone()));
        }
    }
    pairs.sort();
    consuming.sort();
    let chosen: Vec<Pair> = pairs.iter().take(SINGLES).chain(consuming.iter().take(CONSUMING)).cloned().collect();

    let child = |merges: &[(Text, Text)]| -> Text {
        let mut edits = vec![];
        let mut removed: Vec<(usize, Vec<Text>, (usize, usize), (usize, usize))> = vec![];
        for (a, b) in merges {
            let d = dec(b);
            let at = match removed.iter().position(|r| r.0 == d.start) {
                Some(p) => p,
                None => {
                    removed.push((d.start, d.names.clone(), d.names_span, (d.start, d.end)));
                    removed.len() - 1
                }
            };
            let p = removed[at].1.iter().position(|x| x == b).unwrap();
            removed[at].1.remove(p);
            for &m in uses(b) {
                edits.push((m, m + b.len(), a.clone()));
            }
        }
        for (_, rest, ns, de) in &removed {
            if !rest.is_empty() {
                edits.push((ns.0, ns.1, tx(&rest.iter().map(|r| st(r)).collect::<Vec<_>>().join(", "))));
            } else {
                let end = de.1 + (source.get(de.1) == Some(&'\n')) as usize;
                edits.push((de.0, end, vec![]));
            }
        }
        edit(source, &edits)
    };

    let mut out: Vec<(String, Text)> = chosen.iter().map(|(_, a, b)| (FAMILY.to_string(), child(&[(a.clone(), b.clone())]))).collect();
    let allowed: Vec<(&Text, &Text)> = pairs.iter().chain(consuming.iter()).map(|(_, a, b)| (a, b)).collect();
    let mut chains: Vec<(usize, Text, Text, Text)> = vec![];
    for (i, (d1, a, b)) in chosen.iter().enumerate() {
        for (j, (d2, middle, c)) in chosen.iter().enumerate() {
            if i != j && b == middle && allowed.iter().any(|&(x, y)| x == a && y == c) {
                chains.push((d1 + d2, a.clone(), b.clone(), c.clone()));
            }
        }
    }
    chains.sort();
    for (_, a, b, c) in chains.iter().take(CHAINS) {
        out.push((FAMILY.to_string(), child(&[(a.clone(), b.clone()), (a.clone(), c.clone())])));
    }
    let mut combos: Vec<(usize, (Text, Text), (Text, Text))> = vec![];
    for i in 0..chosen.len() {
        for j in i + 1..chosen.len() {
            let ((d1, a1, b1), (d2, a2, b2)) = (&chosen[i], &chosen[j]);
            let mut set = vec![a1, b1, a2, b2];
            set.sort();
            set.dedup();
            if set.len() == 4 {
                combos.push((d1 + d2, (a1.clone(), b1.clone()), (a2.clone(), b2.clone())));
            }
        }
    }
    combos.sort_by_key(|c| c.0);
    for (_, first, second) in &combos {
        out.push((FAMILY.to_string(), child(&[first.clone(), second.clone()])));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    uniq.truncate(LIMIT);
    uniq
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_local_merge.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod arm_tests {
    use super::*;
    use crate::modules::cs;

    #[test]
    fn merges_into_the_value_the_other_arm_divides() {
        let src = "void f(f32 *o, f32 len) {\n    f32 x;\n    f32 x2;\n\n    x = g();\n    if (len < 0.001f) {\n        x2 = 0.0f;\n    } else {\n        x2 = x / len;\n    }\n    o[0] = x2;\n}\n";
        let all: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect();
        assert!(all.iter().any(|t| t.contains("x = x / len;") && t.contains("x = 0.0f;") && !t.contains("x2")), "{all:?}");
        let later = src.replace("o[0] = x2;", "o[0] = x2 + x;");
        assert!(variants(&cs(&later), &cs("f")).is_empty());
    }
}
