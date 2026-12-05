//! mips_stack.py: a uniform MIPS frame-size difference read from scored instruction pairs.
//! Rows are `[marker, target, candidate]` strings. Where the Python indexes rows without checking their shape
//! (`frame_growth`, `layout`, and so `repair_layout`/`frame_only_gap` past their own checks) a row that is not three
//! strings answers `None` (keep the Python); `int(x, 0)` raising (a decimal with leading zeros) is also left to it.
//! The checked functions (`pointer_swap`, `repair_layout`, `frame_only_gap`) answer their own failure value for it.
use super::{cs, rx};
use crate::pyre::Regex;

type Row = [Vec<char>; 3];

/// A pattern with `fullmatch` semantics.
fn full(p: &str) -> Regex { rx(&[&cs("(?:"), &cs(p), &cs(r")\Z")], 0) }

fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') { Some(r) => (true, r), None => (false, s.as_str()) };
    let v = if body.starts_with("0x") || body.starts_with("0X") {
        i128::from_str_radix(&body[2..], 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') { return None; }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] { &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()] }
fn st(v: &[char]) -> String { v.iter().collect() }
fn is(v: &[char], s: &str) -> bool { st(v) == s }

const FRAME: &str = r"addiu\s+\$sp,\s*\$sp,\s*(-?0x[0-9a-fA-F]+|-?\d+)$";

pub fn frame_growth(rows: &[Row]) -> Option<Option<i128>> {
    if rows.is_empty() { return Some(None); }
    let changed: Vec<&Row> = rows.iter().filter(|r| !is(&r[0], " ")).collect();
    if changed.len() < 4 || changed.iter().any(|r| !is(&r[0], "s")) { return Some(None); }
    let frame = full(FRAME);
    let mut ends: Vec<(i128, i128)> = vec![];
    for r in &changed {
        if let (Some(a), Some(b)) = (frame.match_at(&r[1], 0), frame.match_at(&r[2], 0)) {
            ends.push((int0(grp(&r[1], &a, 1))?, int0(grp(&r[2], &b, 1))?));
        }
    }
    if ends.len() != 2 || ends[0].0 >= 0 || ends[0].1 >= 0 || ends[1] != (-ends[0].0, -ends[0].1) { return Some(None); }
    let delta = ends[0].0.abs() - ends[0].1.abs();
    if ![8, 16, 24, 32].contains(&delta) { return Some(None); }
    let slot = full(r"((?:sw|lw|sdc1|ldc1)\s+\$\w+,\s*)(0x[0-9a-fA-F]+|\d+)\(\$sp\)$");
    for r in &changed {
        if frame.match_at(&r[1], 0).is_some() && frame.match_at(&r[2], 0).is_some() { continue; }
        let (a, b) = (slot.match_at(&r[1], 0), slot.match_at(&r[2], 0));
        let (Some(a), Some(b)) = (a, b) else { return Some(None) };
        if grp(&r[1], &a, 1) != grp(&r[2], &b, 1) { return Some(None); }
        if int0(grp(&r[1], &a, 2))? - int0(grp(&r[2], &b, 2))? != delta { return Some(None); }
    }
    Some(Some(delta))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record { pub register: String, pub target: i128, pub candidate: i128, pub delta: i128 }

#[derive(Clone, Debug)]
pub struct Layout {
    pub target_frame: Option<i128>,
    pub candidate_frame: Option<i128>,
    pub frame_delta: Option<i128>,
    pub saved_slots: Vec<Record>,
    pub local_operands: Vec<Record>,
    pub saved_deltas: Vec<i128>,
    pub local_deltas: Vec<i128>,
}

pub fn layout(rows: &[Row]) -> Option<Layout> {
    let frame = full(FRAME);
    let slot = full(r"(\w+)\s+(\$\w+),\s*(-?0x[0-9a-fA-F]+|-?\d+)\(\$sp\)$");
    let (mut tf, mut cf): (Option<i128>, Option<i128>) = (None, None);
    let (mut saves, mut locals_) = (vec![], vec![]);
    let target_count = rows.iter().filter(|r| !r[1].is_empty()).count() as i128;
    let mut index = 0i128;
    let saved_set: Vec<String> = ["$ra", "$fp", "$s8", "$gp"].iter().map(|s| s.to_string()).chain((0..8).map(|n| format!("$s{n}"))).collect();
    for r in rows {
        if let (Some(a), Some(b)) = (frame.match_at(&r[1], 0), frame.match_at(&r[2], 0)) {
            let av = int0(grp(&r[1], &a, 1))?;
            if av < 0 {
                let bv = int0(grp(&r[2], &b, 1))?;
                if bv < 0 { tf = Some(-av); cf = Some(-bv); }
            }
        }
        if let (Some(a), Some(b)) = (slot.match_at(&r[1], 0), slot.match_at(&r[2], 0)) {
            if grp(&r[1], &a, 1) == grp(&r[2], &b, 1) && grp(&r[1], &a, 2) == grp(&r[2], &b, 2) {
                let (ta, ca) = (int0(grp(&r[1], &a, 3))?, int0(grp(&r[2], &b, 3))?);
                let reg = st(grp(&r[1], &a, 2));
                let saved = saved_set.contains(&reg);
                let rec = Record { register: reg, target: ta, candidate: ca, delta: ta - ca };
                if saved && (index < 32 || index >= target_count - 32) { saves.push(rec); } else { locals_.push(rec); }
            }
        }
        index += !r[1].is_empty() as i128;
    }
    let deltas = |v: &[Record]| { let mut d: Vec<i128> = v.iter().map(|r| r.delta).collect(); d.sort(); d.dedup(); d };
    Some(Layout {
        target_frame: tf, candidate_frame: cf,
        frame_delta: match (tf, cf) { (Some(a), Some(b)) => Some(a - b), _ => None },
        saved_deltas: deltas(&saves), local_deltas: deltas(&locals_),
        saved_slots: saves, local_operands: locals_,
    })
}

pub fn pointer_swap(rows: &[Row]) -> bool {
    if rows.is_empty() { return false; }
    let changed: Vec<&Row> = rows.iter().filter(|r| !is(&r[0], " ")).collect();
    if changed.is_empty() || changed.iter().any(|r| !is(&r[0], "r")) { return false; }
    let register = rx(&[&cs(r"\$\w+")], 0);
    let basesrx = rx(&[&cs(r"\((\$\w+)\)")], 0);
    let mut mapping: Vec<(String, String)> = vec![];
    let mut reverse: Vec<(String, String)> = vec![];
    let mut bases: Vec<String> = vec![];
    let subbed = |t: &[char]| -> Vec<char> {
        let mut out = vec![];
        let mut last = 0;
        for c in register.find_all(t) { out.extend_from_slice(&t[last..c[0].unwrap()]); out.extend("$reg".chars()); last = c[1].unwrap(); }
        out.extend_from_slice(&t[last..]);
        out
    };
    let found = |t: &[char]| -> Vec<String> { register.find_all(t).iter().map(|c| st(&t[c[0].unwrap()..c[1].unwrap()])).collect() };
    for r in changed {
        let (left, right) = (&r[1], &r[2]);
        let both: Vec<char> = left.iter().chain(right.iter()).copied().collect();
        if both.windows(3).any(|w| w == ['$', 's', 'p']) || subbed(left) != subbed(right) { return false; }
        for (a, b) in found(left).into_iter().zip(found(right)) {
            let m = mapping.iter().find(|p| p.0 == a).map_or(&b, |p| &p.1);
            if *m != b { return false; }
            let rv = reverse.iter().find(|p| p.0 == b).map_or(&a, |p| &p.1);
            if *rv != a { return false; }
            match mapping.iter_mut().find(|p| p.0 == a) { Some(p) => p.1 = b.clone(), None => mapping.push((a.clone(), b.clone())) }
            match reverse.iter_mut().find(|p| p.0 == b) { Some(p) => p.1 = a.clone(), None => reverse.push((b.clone(), a.clone())) }
        }
        let mut joined = left.clone();
        joined.push(' ');
        joined.extend(right);
        for c in basesrx.find_all(&joined) { bases.push(st(grp(&joined, &c, 1))); }
    }
    let swap: Vec<&(String, String)> = mapping.iter().filter(|p| p.0 != p.1).collect();
    swap.len() == 2
        && swap.iter().all(|(a, b)| swap.iter().any(|p| p.0 == *b && p.1 == *a))
        && swap.iter().all(|p| bases.contains(&p.0))
}

pub fn frame_only_gap(rows: &[Row], well_formed: bool) -> Option<Option<i128>> {
    if rows.is_empty() || rows.len() > 16384 || !well_formed { return Some(None); }
    let info = layout(rows)?;
    let gap = match info.frame_delta { Some(g) => g, None => return Some(None) };
    if !(0 < gap && gap <= 64) || gap % 8 != 0 || info.local_deltas != vec![0] { return Some(None); }
    let tcount = rows.iter().filter(|r| !r[1].is_empty()).count();
    if tcount != rows.iter().filter(|r| !r[2].is_empty()).count() { return Some(None); }
    let frame = full(FRAME);
    let slot = full(r"(sw|lw)\s+(\$(?:ra|fp|s[0-8])),\s*(0x[\da-fA-F]+|\d+)\(\$sp\)$");
    let (mut frames, mut stores, mut loads): (Vec<i32>, Vec<(String, i128, i128)>, Vec<(String, i128, i128)>) = (vec![], vec![], vec![]);
    let mut index = 0usize;
    let count = tcount as i128;
    let (tf, cf) = (info.target_frame.unwrap(), info.candidate_frame.unwrap());
    for r in rows {
        let position = index as i128;
        index += !r[1].is_empty() as usize;
        if is(&r[0], " ") { continue; }
        if !is(&r[0], "s") { return Some(None); }
        if let (Some(a), Some(b)) = (frame.match_at(&r[1], 0), frame.match_at(&r[2], 0)) {
            let av = int0(grp(&r[1], &a, 1))?;
            if av.abs() == tf {
                let bv = int0(grp(&r[2], &b, 1))?;
                if bv.abs() == cf && av * bv > 0 {
                    frames.push(if av < 0 { -1 } else { 1 });
                    continue;
                }
            }
        }
        let (a, b) = (slot.match_at(&r[1], 0), slot.match_at(&r[2], 0));
        let (Some(a), Some(b)) = (a, b) else { return Some(None) };
        if grp(&r[1], &a, 1) != grp(&r[2], &b, 1) || grp(&r[1], &a, 2) != grp(&r[2], &b, 2) { return Some(None); }
        let (ao, bo) = (int0(grp(&r[1], &a, 3))?, int0(grp(&r[2], &b, 3))?);
        if ao - bo != gap { return Some(None); }
        let is_sw = is(grp(&r[1], &a, 1), "sw");
        if !(if is_sw { position < 32 } else { position >= count - 32 }) { return Some(None); }
        if !(tf - 64 <= ao && ao < tf) { return Some(None); }
        let rec = (st(grp(&r[1], &a, 2)), ao, bo);
        if is_sw { stores.push(rec); } else { loads.push(rec); }
    }
    frames.sort();
    stores.sort();
    loads.sort();
    Some(if frames == [-1, 1] && !stores.is_empty() && stores == loads { Some(gap) } else { None })
}

pub struct Repair { pub layout: Layout, pub inferred_growth: Option<i128>, pub pointer_swap: bool, pub frame_only_gap: Option<i128> }

/// `Some(None)`: Python returns `{}` (rows of the wrong shape).
pub fn repair_layout(rows: &[Row], well_formed: bool) -> Option<Option<Repair>> {
    if rows.is_empty() || !well_formed { return Some(None); }
    let lay = layout(rows)?;
    let has_r = rows.iter().any(|r| is(&r[0], "r"));
    let sw: Vec<Row> = rows.iter().filter(|r| !is(&r[0], "s")).cloned().collect();
    let swap = pointer_swap(&sw);
    let delta = if !has_r || swap {
        let nr: Vec<Row> = rows.iter().filter(|r| !is(&r[0], "r")).cloned().collect();
        frame_growth(&nr)?
    } else { None };
    let gap = frame_only_gap(rows, well_formed)?;
    Some(Some(Repair { layout: lay, inferred_growth: delta, pointer_swap: swap, frame_only_gap: gap }))
}

// ---- wire

/// Rows decoded; the flag is false when some row is not three strings.
fn rows_of(a: &str) -> (Vec<Row>, bool) {
    use super::fmt::*;
    let mut ok = true;
    let mut out = vec![];
    for r in items(a) {
        if !r.starts_with('[') { ok = false; continue; }
        let p = items(r);
        if p.len() != 3 || p.iter().any(|x| x.starts_with('[') || *x == "none") { ok = false; continue; }
        out.push([text(p[0]), text(p[1]), text(p[2])]);
    }
    (out, ok)
}

fn rec_s(r: &Record) -> String {
    use super::fmt::s;
    format!("{{{}={},{}={},{}={},{}={}}}", s(&cs("register")), s(&cs(&r.register)), s(&cs("target")), r.target, s(&cs("candidate")), r.candidate, s(&cs("delta")), r.delta)
}

fn dict(pairs: Vec<(&str, String)>) -> String {
    use super::fmt::s;
    format!("{{{}}}", pairs.iter().map(|(k, v)| format!("{}={}", s(&cs(k)), v)).collect::<Vec<_>>().join(","))
}

fn layout_pairs(l: &Layout) -> Vec<(&'static str, String)> {
    use super::fmt::*;
    let o = |v: Option<i128>| opt(v, |x| x.to_string());
    vec![
        ("target_frame", o(l.target_frame)), ("candidate_frame", o(l.candidate_frame)), ("frame_delta", o(l.frame_delta)),
        ("saved_slots", list(&l.saved_slots, rec_s)), ("local_operands", list(&l.local_operands, rec_s)),
        ("saved_deltas", list(&l.saved_deltas, |x| x.to_string())), ("local_deltas", list(&l.local_deltas, |x| x.to_string())),
    ]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let o = |v: Option<i128>| opt(v, |x| i(x));
    match name {
        "mips_stack.frame_growth" => {
            let (rows, ok) = rows_of(a[0]);
            if !ok && !rows.is_empty() { return Some("ni".into()); }
            if !ok { return Some("ni".into()); }
            Some(frame_growth(&rows).map_or("ni".into(), |v| o(v)))
        }
        "mips_stack.layout" => {
            let (rows, ok) = rows_of(a[0]);
            if !ok { return Some("ni".into()); }
            Some(layout(&rows).map_or("ni".into(), |l| dict(layout_pairs(&l))))
        }
        "mips_stack.pointer_swap" => {
            let (rows, ok) = rows_of(a[0]);
            Some(b(ok && pointer_swap(&rows)))
        }
        "mips_stack.repair_layout" => {
            let (rows, ok) = rows_of(a[0]);
            Some(match repair_layout(&rows, ok) {
                None => "ni".into(),
                Some(None) => "{}".to_string(),
                Some(Some(r)) => {
                    let mut p = layout_pairs(&r.layout);
                    p.push(("inferred_growth", opt(r.inferred_growth, |x| x.to_string())));
                    p.push(("pointer_swap", b(r.pointer_swap)));
                    p.push(("frame_only_gap", opt(r.frame_only_gap, |x| x.to_string())));
                    dict(p)
                }
            })
        }
        "mips_stack.frame_only_gap" => {
            let (rows, ok) = rows_of(a[0]);
            Some(frame_only_gap(&rows, ok).map_or("ni".into(), |v| o(v)))
        }
        _ => None,
    }
}
