//! layout_frontiers.py: reapply a structural edit using saved source layouts. `integer_repair_support.edit` (a small
//! self-contained splice) and `repair_tokens.TOKEN` are inlined. The `state` dict of `offer`/`followups` travels as its
//! `layout_frontiers` pool (a list of strings): the generator's WRAPPERS build the dict.
use super::difflib::Matcher;
use super::expression_recipes::token_re;
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

const LIMIT: usize = 3;
const STRUCTURAL: &[&str] = &[
    "loop_test_snapshot", "staged_scalar_arithmetic", "unscaled_address_snapshot", "loop_constant_snapshot",
    "effectful_dispatch_specialization", "aggregate_pointer_dispatch", "aggregate_call_preparation",
];

type Text = Vec<char>;

/// The non-whitespace tokens as (start, end).
fn spans(source: &[char]) -> Vec<(usize, usize)> {
    token_re()
        .find_all(source)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(a, b)| !source[a..b].iter().all(|&c| py_isspace(c)))
        .collect()
}

fn texts<'a>(source: &'a [char], sp: &[(usize, usize)]) -> Vec<&'a [char]> {
    sp.iter().map(|&(a, b)| &source[a..b]).collect()
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// Python `s[a:b]` for non-negative a, b.
fn slice(s: &[char], a: usize, b: usize) -> &[char] {
    let a = a.min(s.len());
    let b = b.min(s.len());
    if b < a { &[] } else { &s[a..b] }
}

fn edit(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let (mut position, mut out) = (0usize, vec![]);
    let mut ok = true;
    for (start, end, rep) in &ordered {
        if *start < position || end < start || *end > source.len() {
            ok = false;
            break;
        }
        out.extend_from_slice(&source[position..*start]);
        out.extend_from_slice(rep);
        position = *end;
    }
    if ok {
        out.extend_from_slice(&source[position..]);
        return out;
    }
    let mut src = source.to_vec();
    for (start, end, rep) in ordered.iter().rev() {
        src = join(&[slice(&src, 0, *start), rep, slice(&src, *end, usize::MAX)]);
    }
    src
}

pub fn safe(source: &[char], header: &[char]) -> bool {
    let all = join(&[source, &cs("\n"), header]);
    rx(&[&cs(r"\b(?:__LINE__|__FILE__|__COUNTER__)\b|\\\n|(?m:^[ \t]*#\s*(?:line\b|[0-9]))")], 0).search(&all, 0).is_none()
}

pub fn equivalent(left: &[char], right: &[char], header: &[char]) -> bool {
    safe(left, header) && safe(right, header) && texts(left, &spans(left)) == texts(right, &spans(right))
}

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

fn all_space(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

pub fn project(source: &[char], layout: &[char], header: &[char]) -> Option<Text> {
    if !safe(source, header) || !safe(layout, header) || source.len() + layout.len() > 150000 {
        return None;
    }
    let (left, right) = (spans(source), spans(layout));
    if left.len().max(right.len()) > 12000 {
        return None;
    }
    let (lt, rt) = (texts(source, &left), texts(layout, &right));
    let blocks = Matcher::new(&lt, &rt).matching_blocks();
    let total: usize = blocks.iter().map(|b| b.2).sum();
    if left.is_empty() || (total as f64) < (left.len() as f64) * 0.75 {
        return None;
    }
    let mut changes = vec![];
    for &(ba, bb, size) in &blocks {
        if size < 4 {
            continue;
        }
        for offset in 0..size - 1 {
            let (a, b) = (left[ba + offset], left[ba + offset + 1]);
            let (c, d) = (right[bb + offset], right[bb + offset + 1]);
            let old = slice(source, a.1, b.0);
            let new = slice(layout, c.1, d.0);
            let ls = source[..a.0].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
            let line = &source[ls..a.0];
            if old == new || (!old.is_empty() && !all_space(old)) || (!new.is_empty() && !all_space(new)) {
                continue;
            }
            let trimmed: &[char] = {
                let k = line.iter().position(|&ch| !py_isspace(ch)).unwrap_or(line.len());
                &line[k..]
            };
            let (at, bt) = (&source[a.0..a.1], &source[b.0..b.1]);
            if starts(trimmed, "#") || starts(at, "//") || starts(at, "/*") || starts(bt, "//") || starts(bt, "/*") {
                continue;
            }
            changes.push((a.1, b.0, new.to_vec()));
        }
    }
    let candidate = edit(source, &changes);
    if candidate != source && equivalent(source, &candidate, header) { Some(candidate) } else { None }
}

pub fn transplant(before: &[char], after: &[char], layout: &[char], header: &[char]) -> Option<Text> {
    if !equivalent(before, layout, header) || !safe(after, header) || before.len() + after.len() > 150000 {
        return None;
    }
    let (old, new, donor) = (spans(before), spans(after), spans(layout));
    if old.len().max(new.len()) > 12000 {
        return None;
    }
    let (ot, nt) = (texts(before, &old), texts(after, &new));
    let mut changes = vec![];
    for (kind, a, b, c, d) in Matcher::new(&ot, &nt).opcodes() {
        if kind == "equal" {
            continue;
        }
        let start = if a < donor.len() { donor[a].0 } else { layout.len() };
        let stop = if b > a { donor[b - 1].1 } else { start };
        let mut rep: Text = if d > c { after[new[c].0..new[d - 1].1].to_vec() } else { vec![] };
        if kind == "insert" {
            let last = nt[d - 1];
            rep.push(if start == 0 || (d > 0 && (last == ['}'] || last == [';'])) { '\n' } else { ' ' });
        }
        changes.push((start, stop, rep));
    }
    let candidate = edit(layout, &changes);
    let cs_ = spans(&candidate);
    if texts(&candidate, &cs_) != nt {
        return None;
    }
    if candidate != after { Some(candidate) } else { None }
}

/// The pool after `offer(state, source, header)`.
pub fn offer(pool: &[Text], source: &[char], header: &[char]) -> Vec<Text> {
    let mut pool = pool.to_vec();
    if !safe(source, header) {
        return pool;
    }
    if !pool.iter().any(|p| p == source) {
        pool.push(source.to_vec());
    }
    if pool.len() > 8 {
        let n = pool.len();
        pool.drain(4..n - 4);
    }
    pool
}

pub fn followups(pool: &[Text], before: &[char], after: &[char], family: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let fam: String = family.iter().collect();
    if !STRUCTURAL.contains(&fam.as_str()) {
        return vec![];
    }
    let mut result: Vec<(Text, Text)> = vec![];
    for donor in pool.iter().rev() {
        if donor == before {
            continue;
        }
        let candidate = match transplant(before, after, donor, header) {
            Some(c) if !c.is_empty() => Some(c),
            _ => project(after, donor, header),
        };
        if let Some(c) = candidate {
            if !c.is_empty() && !result.iter().any(|(_, t)| *t == c) {
                result.push((cs("saved_layout_followup"), c));
            }
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let pool = |x: &str| items(x).into_iter().map(text).collect::<Vec<_>>();
    match name {
        "layout_frontiers.safe" => Some(b(safe(&text(a[0]), &text(a[1])))),
        "layout_frontiers.equivalent" => Some(b(equivalent(&text(a[0]), &text(a[1]), &text(a[2])))),
        "layout_frontiers.project" => Some(opt(project(&text(a[0]), &text(a[1]), &text(a[2])), |v| s(&v))),
        "layout_frontiers.transplant" => Some(opt(transplant(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |v| s(&v))),
        "layout_frontiers.offer" => Some(list(&offer(&pool(a[0]), &text(a[1]), &text(a[2])), |v| s(v))),
        "layout_frontiers.followups" => {
            Some(list(&followups(&pool(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &text(a[4])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
