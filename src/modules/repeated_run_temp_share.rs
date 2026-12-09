//! Two back-to-back runs of assignments with the same shape (one vector rotated, then another, written out twice), the
//! second with temporaries of its own, written with the first run's temporaries instead: `mx = dx * c + dz * s; ..
//! dx = mx * ..; nx = vx * c + vz * s; .. vx = nx * ..;` as `.. mx = vx * c + vz * s; .. vx = mx * ..;`. One child
//! renames every temporary, and one child per temporary keeps that one apart.
//!
//! Why (an N64 SN GCC 2.8.1 `-O2 -mfp64` 559-instruction collision sweep, 2665 -> 1145, which statement order then took
//! to 495 and a match): the game rotated a motion vector and then a direction vector through one set of locals. A local
//! assigned in both runs is one pseudo live across both, so its priority (refs over live length) falls and local-alloc
//! gives it a late, high register (`$f14`, `$f15` in the target), which also left `$f16` as reload's spill register for the
//! whole function. Each rename alone scored worse or no better than the separate names (2190 .. 6020); the target's
//! shape was four of the five temporaries shared, the fifth kept apart, so the children are the whole rename and each
//! leave-one-out.
//!
//! A temporary is a name the run assigns before it reads it; the second run's must not appear outside it, and the first
//! run's must not be read after the first run (so the rename keeps every value). Statements are one simple assignment
//! per line (`NAME = EXPR;`, `NAME op= EXPR;`), runs at least three lines long.
use super::csource::{blank, find};
use super::RustRepairMeta;
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_run_temp_share",
    families: &["repeated_run_temp_share"],
    needs: &["source", "name"],
    order: 1004,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_run_temp_share";
const MIN_RUN: usize = 3;
const LIMIT: usize = 12;
type S = Vec<char>;

fn ident_start(c: char) -> bool { c.is_ascii_alphabetic() || c == '_' }
fn ident_char(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }

#[derive(Clone, PartialEq, Debug)]
enum Tok { Id(String), Other(String) }

fn tokens(line: &str) -> Vec<Tok> {
    let c: Vec<char> = line.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < c.len() {
        if c[i].is_whitespace() { i += 1; continue; }
        if ident_start(c[i]) {
            let s = i;
            while i < c.len() && ident_char(c[i]) { i += 1; }
            out.push(Tok::Id(c[s..i].iter().collect()));
        } else if c[i].is_ascii_digit() || (c[i] == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let s = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.') { i += 1; }
            out.push(Tok::Other(c[s..i].iter().collect()));
        } else {
            out.push(Tok::Other(c[i].to_string()));
            i += 1;
        }
    }
    out
}

const KEYWORDS: &[&str] = &["if", "else", "for", "while", "do", "return", "switch", "case", "goto", "break", "continue", "sizeof"];

/// A simple assignment line: `NAME = ...;` or `NAME op= ...;` (no declaration, no call-free check needed).
fn assignment(t: &[Tok]) -> Option<String> {
    let Tok::Id(name) = t.first()? else { return None };
    if KEYWORDS.contains(&name.as_str()) { return None; }
    if t.last() != Some(&Tok::Other(";".into())) { return None; }
    let semis = t.iter().filter(|x| **x == Tok::Other(";".into())).count();
    if semis != 1 || t.iter().any(|x| *x == Tok::Other("{".into()) || *x == Tok::Other("}".into())) { return None; }
    match (t.get(1), t.get(2)) {
        (Some(Tok::Other(a)), Some(Tok::Other(b))) if a == "=" && b == "=" => None,
        (Some(Tok::Other(a)), _) if a == "=" => Some(name.clone()),
        (Some(Tok::Other(a)), Some(Tok::Other(b))) if "+-*/|&^".contains(a.as_str()) && b == "=" => Some(name.clone()),
        _ => None,
    }
}

/// A consistent one-to-one map of the identifiers of run `a` onto run `b` (same tokens otherwise).
fn mapping(a: &[Vec<Tok>], b: &[Vec<Tok>]) -> Option<BTreeMap<String, String>> {
    let (mut fwd, mut back): (BTreeMap<String, String>, BTreeMap<String, String>) = (BTreeMap::new(), BTreeMap::new());
    for (x, y) in a.iter().zip(b) {
        if x.len() != y.len() { return None; }
        for (p, q) in x.iter().zip(y) {
            match (p, q) {
                (Tok::Id(p), Tok::Id(q)) => {
                    if fwd.get(p).is_some_and(|v| v != q) || back.get(q).is_some_and(|v| v != p) { return None; }
                    fwd.insert(p.clone(), q.clone());
                    back.insert(q.clone(), p.clone());
                }
                (p, q) if p == q => {}
                _ => return None,
            }
        }
    }
    Some(fwd)
}

/// Names a run writes before it reads them.
fn temporaries(run: &[Vec<Tok>]) -> Vec<String> {
    let (mut seen, mut out): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for t in run {
        let lhs = assignment(t).unwrap();
        let compound = !matches!(t.get(1), Some(Tok::Other(a)) if a == "=");
        for x in &t[1..] {
            if let Tok::Id(n) = x { if !seen.contains(n) { seen.push(n.clone()); } }
        }
        if !compound && !seen.contains(&lhs) { out.push(lhs.clone()); }
        if !seen.contains(&lhs) { seen.push(lhs); }
    }
    out
}

fn uses(lines: &[Vec<Tok>], name: &str) -> bool {
    lines.iter().any(|t| t.iter().any(|x| matches!(x, Tok::Id(n) if n == name)))
}

/// A declaration line (`T a, b;`, `T *p = ..;`): its names are not uses.
fn declaration(t: &[Tok]) -> bool {
    let Some(Tok::Id(first)) = t.first() else { return false };
    if KEYWORDS.contains(&first.as_str()) { return false; }
    let mut i = 1;
    while matches!(t.get(i), Some(Tok::Other(s)) if s == "*") { i += 1; }
    matches!(t.get(i), Some(Tok::Id(_)))
        && matches!(t.get(i + 1), Some(Tok::Other(s)) if [",", ";", "=", "["].contains(&s.as_str()))
        && (i > 1 || matches!(t.get(1), Some(Tok::Id(_))))
}

fn rename(t: &[Tok], line: &str, map: &BTreeMap<String, String>) -> String {
    let _ = t;
    let c: Vec<char> = line.chars().collect();
    let (mut i, mut out) = (0, String::new());
    while i < c.len() {
        if ident_start(c[i]) && (i == 0 || !ident_char(c[i - 1])) {
            let s = i;
            while i < c.len() && ident_char(c[i]) { i += 1; }
            let w: String = c[s..i].iter().collect();
            out.push_str(map.get(&w).map_or(w.as_str(), |v| v.as_str()));
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = hi.min(clean.len());
    let Some(open) = (lo..hi).find(|&i| clean[i] == '{') else { return vec![] };
    // Lines of the body: (start, end) offsets in the source, their clean text and tokens.
    let mut spans = vec![];
    let mut s = open + 1;
    for i in open + 1..hi {
        if source[i] == '\n' { spans.push((s, i)); s = i + 1; }
    }
    spans.push((s, hi));
    let texts: Vec<String> = spans.iter().map(|&(a, b)| clean[a..b].iter().collect()).collect();
    let toks: Vec<Vec<Tok>> = texts.iter().map(|t| tokens(t)).collect();
    let is_assign: Vec<bool> = toks.iter().map(|t| assignment(t).is_some()).collect();
    let n = toks.len();
    let mut out: Vec<(S, S)> = vec![];
    let mut i = 0;
    while i < n {
        if !is_assign[i] { i += 1; continue; }
        let mut j = i;
        while j < n && is_assign[j] { j += 1; }
        // [i, j) is a run of assignment lines: look for two adjacent equal-shaped halves, longest first.
        let mut found = false;
        'len: for k in (MIN_RUN..=(j - i) / 2).rev() {
            for a in i..=j - 2 * k {
                let (r1, r2) = (&toks[a..a + k], &toks[a + k..a + 2 * k]);
                let Some(map) = mapping(r1, r2) else { continue };
                let t1 = temporaries(r1);
                let t2 = temporaries(r2);
                let mut pairs: Vec<(String, String)> = vec![];
                for x in &t1 {
                    let Some(y) = map.get(x) else { continue };
                    if y == x || !t2.contains(y) { continue; }
                    // y appears nowhere outside the second run; x is not read after the first run.
                    let before: Vec<Vec<Tok>> = toks[..a].iter().filter(|t| !declaration(t)).cloned().collect();
                    if uses(&before, y) || uses(&before, x) || uses(&toks[a + 2 * k..], y) { continue; }
                    if uses(&toks[a + 2 * k..], x) { continue; }
                    // Nor is x read inside the second run before the second run writes it (mapping makes x appear only
                    // where y did once renamed, but x itself could appear in the second run unmapped).
                    if uses(r2, x) { continue; }
                    pairs.push((y.clone(), x.clone()));
                }
                if pairs.is_empty() { continue; }
                let mut subsets: Vec<Vec<usize>> = vec![(0..pairs.len()).collect()];
                if pairs.len() > 1 {
                    for skip in 0..pairs.len() { subsets.push((0..pairs.len()).filter(|&q| q != skip).collect()); }
                }
                for sub in subsets {
                    let m: BTreeMap<String, String> = sub.iter().map(|&q| pairs[q].clone()).collect();
                    let mut t: S = source[..spans[a + k].0].to_vec();
                    for l in a + k..a + 2 * k {
                        let (p, q) = spans[l];
                        let line: String = source[p..q].iter().collect();
                        t.extend(rename(&toks[l], &line, &m).chars());
                        t.push('\n');
                    }
                    t.extend_from_slice(&source[spans[a + 2 * k - 1].1 + 1..]);
                    if t != source && !out.iter().any(|(_, o)| *o == t) { out.push((FAMILY.chars().collect(), t)); }
                    if out.len() >= LIMIT { return out; }
                }
                found = true;
                i = a + 2 * k;
                break 'len;
            }
        }
        if !found { i = j; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_run_temp_share.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::cs;

    const SRC: &str = "void f(f32 *p, f32 c, f32 s) {\n    f32 dx = p[0], dz = p[1], vx = p[2], vz = p[3];\n    f32 mx, mz, nx, nz;\n    mx = dx * c + dz * -s;\n    mz = dx * s + dz * c;\n    dx = mx * c + mz * s;\n    dz = mx * -s + mz * c;\n    nx = vx * c + vz * -s;\n    nz = vx * s + vz * c;\n    vx = nx * c + nz * s;\n    vz = nx * -s + nz * c;\n    p[0] = dx;\n    p[1] = dz;\n    p[2] = vx;\n    p[3] = vz;\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_second_rotation_through_the_first_ones_temporaries() {
        let out = texts(SRC);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("    mx = vx * c + vz * -s;\n    mz = vx * s + vz * c;\n    vx = mx * c + mz * s;\n    vz = mx * -s + mz * c;\n"), "{}", out[0]);
        // leave-one-out children
        assert!(out[1].contains("    nx = vx * c + vz * -s;\n    mz = vx * s + vz * c;\n"), "{}", out[1]);
        assert!(out[2].contains("    mx = vx * c + vz * -s;\n    nz = vx * s + vz * c;\n"), "{}", out[2]);
    }

    #[test]
    fn keeps_a_temporary_read_after_its_run() {
        let src = SRC.replace("    p[3] = vz;\n", "    p[3] = vz + mx;\n");
        let out = texts(&src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    nx = vx * c + vz * -s;\n    mz = vx * s + vz * c;\n"), "{}", out[0]);
    }

    #[test]
    fn needs_two_runs_of_the_same_shape() {
        let src = SRC.replace("    nz = vx * s + vz * c;\n", "    nz = vx * s - vz * c;\n");
        assert!(texts(&src).is_empty());
    }
}
