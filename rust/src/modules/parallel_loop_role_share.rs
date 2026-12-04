//! Rust-only repair: two loops that do the same job one after the other (the same strip of statements over two
//! tables), written with the same locals, the way the original declared them once at the top of the function.
//!
//! m2c names a local after the register it found it in and numbers each new live range (`var_t0`, `var_t0_2`,
//! `temp_a0_8`), so two copies of one loop come out with different locals. To GCC a local shared by both loops is one
//! pseudo with the references of both and a live length of both ranges: its allocation priority
//! (`floor_log2(refs) * refs / live_length`, global.c) and its conflicts are not those of either copy, and only the
//! shared one can win the register the target gave it in both. In a 3,000-instruction N64 display-list builder (SN GCC
//! 2.8.1 `-O2 -mfp32`, after `stepped_giv_unreduce`) the two triangle loops' counter and vertex count had to be shared
//! together (175 -> 65; either alone was worse, 205 and 175), then the table-entry pointer read at each loop's head
//! (`e = cur; n = e[0]; k = e[1]; idx = e + 2;`, 65 -> 30: one shared pointer and one shared `idx`, which also stops
//! the first scheduler's single-set "birthing" rule from moving `idx` down to its use), the head's second word given a
//! local of its own instead of the vertex count's (30 -> 10), and the counter's start written as the first loop wrote
//! it, `i = j = 0;` (10 -> 0, matched). Each was the best child of its step.
//! (Priorities read from GCC 2.8's global.c and the `.lreg`/`.greg` dumps; one function, judged by the app.)
//!
//! Families:
//! - `parallel_loop_role_share`: the later loop's locals renamed to the earlier loop's where their statements align
//!   (each alone, every pair, all but one, all); a local qualifies when it lives only in its loop (and the lines just
//!   before it) and has the same declared type.
//! - `parallel_loop_head_capture`: the reads at the two loops' heads through two different pointers made through one
//!   shared pointer local (`e = P; ... e[1] ...`), with the head's derived pointers shared too.
//! - `parallel_loop_head_read_local`: a head read into a local the loop later reuses for another value given a local
//!   of its own, shared by both loops.
//! - `constant_init_chain`: two consecutive starts of locals at one constant (`a = 0; b = 0;`) written as a chained
//!   assignment in both orders.
use super::body_line_support::{assigns, body, declared, find_ident, fresh, has_ident, indent, is_ident, replace_ident, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "parallel_loop_role_share",
    families: &[
        "parallel_loop_role_share",
        "parallel_loop_head_capture",
        "parallel_loop_head_read_local",
        "constant_init_chain",
    ],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const SHARE: &str = "parallel_loop_role_share";
const CAPTURE: &str = "parallel_loop_head_capture";
const HEAD_LOCAL: &str = "parallel_loop_head_read_local";
const CHAIN: &str = "constant_init_chain";
/// Lines before a loop that still belong to it (its locals' starts).
const BEFORE: usize = 8;
const MIN_BODY: usize = 8;
const MAX_LINES: usize = 400;
const MAX_MAP: usize = 12;
const LIMIT: usize = 96;
const CHAIN_SITES: usize = 8;
type Text = Vec<char>;

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn first_word(t: &str) -> &str {
    let end = t.find(|c: char| !word(c)).unwrap_or(t.len());
    &t[..end]
}

fn opens_loop(t: &str) -> bool {
    let w = first_word(t);
    (w == "for" || w == "while" || w == "do") && t.ends_with('{')
}

fn close_of(lines: &[String], open: usize, last: usize) -> Option<usize> {
    let mut depth = 0i64;
    for k in open..last {
        for c in lines[k].chars() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
        }
        if depth <= 0 && k > open {
            return Some(k);
        }
    }
    None
}

/// The function's own locals: names declared alone on a line of the body (`T name;`, `T *name;`).
fn locals(b: &Body) -> Vec<String> {
    let mut out = vec![];
    for k in b.first..b.last {
        let t = b.lines[k].trim();
        let Some(decl) = t.strip_suffix(';') else { continue };
        if decl.contains('=') || decl.contains('(') || decl.contains(',') || decl.contains('[') || decl.contains('{') {
            continue;
        }
        let name = decl.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
        let ty = decl[..decl.len() - name.len()].trim();
        if is_ident(name) && !ty.is_empty() && !["return", "goto", "break", "continue"].contains(&first_word(ty)) {
            out.push(name.to_string());
        }
    }
    out
}

/// Identifier tokens of a line, in order.
fn idents(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in line.chars().chain(std::iter::once(' ')) {
        if word(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            if !cur.chars().next().unwrap().is_ascii_digit() {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    out
}

fn normal(line: &str, locals: &[String]) -> String {
    let mut t = line.trim().to_string();
    for v in idents(line) {
        if locals.contains(&v) {
            t = replace_ident(&t, &v, "\u{a7}");
        }
    }
    t
}

/// Longest common subsequence of two line lists: the aligned index pairs.
fn lcs(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            d[i][j] = if a[i] == b[j] && !a[i].is_empty() { d[i + 1][j + 1] + 1 } else { d[i + 1][j].max(d[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < n && j < m {
        if a[i] == b[j] && !a[i].is_empty() {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if d[i + 1][j] >= d[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

struct Pair {
    /// lines of the earlier loop (with its lead-in), and of the later one
    a: (usize, usize),
    b: (usize, usize),
    aligned: Vec<(usize, usize)>,
    /// later loop's local -> earlier loop's local
    map: Vec<(String, String)>,
}

fn only_within(lines: &[String], v: &str, span: (usize, usize), first: usize, last: usize) -> bool {
    (first..last).all(|k| {
        let l = &lines[k];
        if !has_ident(l, v) {
            return true;
        }
        let t = l.trim();
        let declaration = t.ends_with(';') && !t.contains('=') && !t.contains('(');
        declaration || (span.0..=span.1).contains(&k)
    })
}

fn pairs(b: &Body) -> Vec<Pair> {
    let locs = locals(b);
    let loops: Vec<(usize, usize)> = (b.first..b.last)
        .filter(|&k| opens_loop(b.lines[k].trim()))
        .filter_map(|k| close_of(&b.lines, k, b.last).map(|c| (k, c)))
        .filter(|(o, c)| c - o > MIN_BODY && c - o < MAX_LINES)
        .collect();
    let mut out = vec![];
    for (i, &(ao, ac)) in loops.iter().enumerate() {
        for &(bo, bc) in &loops[i + 1..] {
            if bo <= ac {
                continue; // nested or overlapping
            }
            let a = (ao.saturating_sub(BEFORE).max(b.first), ac);
            let bb = (bo.saturating_sub(BEFORE).max(ac + 1), bc);
            let na: Vec<String> = (a.0..=a.1).map(|k| normal(&b.lines[k], &locs)).collect();
            let nb: Vec<String> = (bb.0..=bb.1).map(|k| normal(&b.lines[k], &locs)).collect();
            let al: Vec<(usize, usize)> = lcs(&na, &nb).into_iter().map(|(x, y)| (x + a.0, y + bb.0)).collect();
            if al.len() < MIN_BODY {
                continue;
            }
            let mut map: Vec<(String, String)> = vec![];
            let mut bad: Vec<String> = vec![];
            for &(x, y) in &al {
                let lx: Vec<String> = idents(&b.lines[x]).into_iter().filter(|v| locs.contains(v)).collect();
                let ly: Vec<String> = idents(&b.lines[y]).into_iter().filter(|v| locs.contains(v)).collect();
                if lx.len() != ly.len() {
                    continue;
                }
                for (vx, vy) in lx.iter().zip(&ly) {
                    if vx == vy {
                        continue;
                    }
                    match map.iter().find(|(y2, _)| y2 == vy) {
                        Some((_, x2)) if x2 != vx => bad.push(vy.clone()),
                        Some(_) => {}
                        None => map.push((vy.clone(), vx.clone())),
                    }
                }
            }
            let targets: Vec<String> = map.iter().map(|(_, x)| x.clone()).collect();
            map.retain(|(y, x)| {
                !bad.contains(y)
                    && targets.iter().filter(|x2| *x2 == x).count() == 1
                    && declared(&b.lines, y).is_some()
                    && declared(&b.lines, y) == declared(&b.lines, x)
                    && only_within(&b.lines, y, bb, b.first, b.last)
                    && only_within(&b.lines, x, a, b.first, b.last)
            });
            map.truncate(MAX_MAP);
            if !map.is_empty() {
                out.push(Pair { a, b: bb, aligned: al, map });
            }
        }
    }
    // the pairs that share most first
    out.sort_by(|p, q| q.map.len().cmp(&p.map.len()).then(p.a.0.cmp(&q.a.0)));
    out.truncate(3);
    out
}

/// Rename `from` to `to` in the lines of `span` and drop `from`'s declaration.
fn rename(lines: &[String], span: (usize, usize), renames: &[&(String, String)], first: usize, last: usize) -> Vec<String> {
    let mut out = lines.to_vec();
    let mut drop = vec![];
    for (y, x) in renames.iter().map(|p| (&p.0, &p.1)) {
        for k in first..last {
            let t = out[k].trim().to_string();
            if t.ends_with(';') && !t.contains('=') && !t.contains('(') && has_ident(&t, y) {
                if find_ident(&t, y).len() == 1 && idents(&t).len() == 2 {
                    drop.push(k);
                }
                continue;
            }
            if (span.0..=span.1).contains(&k) {
                out[k] = replace_ident(&out[k], y, x);
            }
        }
    }
    drop.sort_unstable();
    drop.dedup();
    for k in drop.into_iter().rev() {
        out.remove(k);
    }
    out
}

fn share_children(b: &Body, p: &Pair) -> Vec<Vec<String>> {
    let n = p.map.len();
    let mut picks: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();
    for i in 0..n {
        for j in i + 1..n {
            picks.push(vec![i, j]);
        }
    }
    if n > 2 {
        picks.push((0..n).collect());
        for skip in 0..n {
            picks.push((0..n).filter(|&k| k != skip).collect());
        }
    }
    picks
        .into_iter()
        .map(|pick| {
            let r: Vec<&(String, String)> = pick.iter().map(|&i| &p.map[i]).collect();
            rename(&b.lines, p.b, &r, b.first, b.last)
        })
        .collect()
}

/// A read through `base` on a line: `M2C_FIELD(base, ...)`, `base[k]`, `*base`, `(char *)base + k`.
fn reads_through(line: &str, base: &str) -> bool {
    let t = line.trim();
    find_ident(t, base).into_iter().any(|at| {
        let before = t[..at].trim_end();
        let after = t[at + base.len()..].trim_start();
        before.ends_with("M2C_FIELD(") || after.starts_with('[') || before.ends_with('*') || before.ends_with("(char *)")
    })
}

/// The local a head line reads through: the first local of the right-hand side that it reads through.
fn read_base(line: &str, locs: &[String]) -> Option<String> {
    let t = line.trim();
    let eq = t.find('=')?;
    if t[eq..].starts_with("==") {
        return None;
    }
    idents(&t[eq + 1..]).into_iter().find(|v| locs.contains(v) && reads_through(&t[eq + 1..], v))
}

/// The head of a loop: its first run of aligned lines that read through one base, up to an assignment of the base.
fn head(b: &Body, p: &Pair, locs: &[String]) -> Option<(Vec<(usize, usize)>, String, String)> {
    for (n, &(x, y)) in p.aligned.iter().enumerate() {
        let (Some(bx), Some(by)) = (read_base(&b.lines[x], locs), read_base(&b.lines[y], locs)) else { continue };
        if bx == by {
            continue;
        }
        let mut run = vec![(x, y)];
        for &(x2, y2) in &p.aligned[n + 1..] {
            if read_base(&b.lines[x2], locs).as_deref() == Some(bx.as_str()) && read_base(&b.lines[y2], locs).as_deref() == Some(by.as_str()) {
                run.push((x2, y2));
            } else {
                break;
            }
        }
        if run.len() >= 2 {
            return Some((run, bx, by));
        }
    }
    None
}

fn capture_children(b: &Body, p: &Pair) -> Vec<Vec<String>> {
    let locs = locals(b);
    let Some((run, bx, by)) = head(b, p, &locs) else { return vec![] };
    let Some((ty, false)) = declared(&b.lines, &bx) else { return vec![] };
    if declared(&b.lines, &by) != Some((ty.clone(), false)) {
        return vec![];
    }
    let e = fresh(&b.lines, "entry");
    let mut out = b.lines.clone();
    for &(x, y) in &run {
        for (k, base) in [(x, &bx), (y, &by)] {
            let t = out[k].clone();
            let eq = t.find('=').unwrap();
            out[k] = format!("{}={}", &t[..eq], replace_ident(&t[eq + 1..], base, &e));
        }
    }
    // pointers derived at the head (`idx = (T *)((char *)e + 8)`): the pairs that rename them
    let derived: Vec<&(String, String)> = p
        .map
        .iter()
        .filter(|(yv, xv)| run.iter().any(|&(x, y)| first_word(b.lines[y].trim()) == yv && first_word(b.lines[x].trim()) == xv))
        .filter(|(yv, _)| declared(&b.lines, yv).is_some_and(|(t, arr)| !arr && t.ends_with('*')))
        .collect();
    let (x0, y0) = run[0];
    let star = if ty.ends_with('*') { "" } else { " " };
    let mut with = out.clone();
    with.insert(y0, format!("{}{e} = {by};", indent(&with[y0])));
    with.insert(x0, format!("{}{e} = {bx};", indent(&with[x0])));
    let decl_at = (b.first..b.last).find(|&k| has_ident(&b.lines[k], &bx) && b.lines[k].trim().ends_with(&format!("{bx};"))).unwrap_or(b.first);
    with.insert(decl_at + 1, format!("{}{ty}{star}{e};", indent(&b.lines[decl_at])));
    let shift = |k: usize| k + (k > decl_at) as usize + (k >= x0) as usize + (k >= y0) as usize;
    let span = (shift(p.b.0), shift(p.b.1));
    let last = b.last + 3;
    let mut kids = vec![rename(&with, span, &derived, b.first, last)];
    if !derived.is_empty() {
        kids.push(with.clone());
    }
    let all: Vec<&(String, String)> = p.map.iter().collect();
    kids.push(rename(&with, span, &all, b.first, last));
    kids
}

/// `X = <read>;` at both heads, X reassigned later in each loop: the read given a local of its own in both.
fn head_local_children(b: &Body, p: &Pair) -> Vec<Vec<String>> {
    let locs = locals(b);
    let mut kids = vec![];
    for &(x, y) in p.aligned.iter().take(24) {
        let (tx, ty) = (b.lines[x].trim(), b.lines[y].trim());
        let (vx, vy) = (first_word(tx), first_word(ty));
        if vx != vy || !locs.iter().any(|l| l == vx) {
            continue;
        }
        let rx = &tx[vx.len()..].trim_start();
        if !rx.starts_with('=') || rx.starts_with("==") {
            continue;
        }
        let rhs = rx[1..].trim();
        if has_ident(rhs, vx) || has_ident(ty.split_once('=').map_or("", |(_, r)| r), vy) {
            continue;
        }
        if !(rhs.contains('[') || rhs.contains("M2C_FIELD(") || rhs.starts_with('*')) {
            continue;
        }
        let v = vx.to_string();
        // the next assignment of v after each head line, inside each loop
        let next = |from: usize, to: usize| (from + 1..=to).find(|&k| assigns(&b.lines[k], &v));
        let (Some(nx), Some(ny)) = (next(x, p.a.1), next(y, p.b.1)) else { continue };
        // the reassignment must not read the head value
        if [nx, ny].iter().any(|&k| find_ident(&b.lines[k], &v).len() != 1 || first_word(b.lines[k].trim()) != v) {
            continue;
        }
        let ty_read = rhs
            .strip_prefix("M2C_FIELD(")
            .and_then(|r| r.split(',').nth(1))
            .map(|t| t.trim().trim_end_matches('*').trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "s32".to_string());
        let k = fresh(&b.lines, "head_word");
        let mut out = b.lines.clone();
        for (from, to) in [(x, nx), (y, ny)] {
            out[from] = replace_ident(&out[from], &v, &k);
            for line in out.iter_mut().take(to).skip(from + 1) {
                *line = replace_ident(line, &v, &k);
            }
        }
        let decl_at = (b.first..b.last).find(|&j| b.lines[j].trim().ends_with(&format!("{v};")) && has_ident(&b.lines[j], &v)).unwrap_or(b.first);
        out.insert(decl_at + 1, format!("{}{ty_read} {k};", indent(&b.lines[decl_at])));
        kids.push(out);
        break;
    }
    kids
}

/// `a = K; b = K;` on consecutive lines: `a = b = K;` and `b = a = K;`.
fn chain_children(b: &Body, spans: &[(usize, usize)]) -> Vec<Vec<String>> {
    let mut kids = vec![];
    let inside = |k: usize| spans.iter().any(|&(lo, hi)| (lo..=hi).contains(&k));
    let mut sites: Vec<usize> = (b.first..b.last.saturating_sub(1)).collect();
    sites.sort_by_key(|&k| !inside(k));
    for k in sites {
        let one = |t: &str| -> Option<(String, String)> {
            let t = t.trim().strip_suffix(';')?;
            let (l, r) = t.split_once('=')?;
            let (l, r) = (l.trim(), r.trim());
            (is_ident(l) && !r.contains('=') && (r.chars().all(|c| c.is_ascii_alphanumeric()) && r.chars().next()?.is_ascii_digit()))
                .then(|| (l.to_string(), r.to_string()))
        };
        let (Some((a, ka)), Some((c, kc))) = (one(&b.lines[k]), one(&b.lines[k + 1])) else { continue };
        if ka != kc || a == c {
            continue;
        }
        for (p, q) in [(&a, &c), (&c, &a)] {
            let mut out = b.lines.clone();
            out[k] = format!("{}{p} = {q} = {ka};", indent(&b.lines[k]));
            out.remove(k + 1);
            kids.push(out);
        }
        if kids.len() >= 2 * CHAIN_SITES {
            break;
        }
    }
    kids
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out: Vec<(&str, Vec<String>)> = vec![];
    let found = pairs(&b);
    let spans: Vec<(usize, usize)> = found.iter().flat_map(|p| [p.a, p.b]).collect();
    for p in found {
        out.extend(capture_children(&b, &p).into_iter().map(|l| (CAPTURE, l)));
        out.extend(head_local_children(&b, &p).into_iter().map(|l| (HEAD_LOCAL, l)));
        out.extend(share_children(&b, &p).into_iter().map(|l| (SHARE, l)));
    }
    out.extend(chain_children(&b, &spans).into_iter().map(|l| (CHAIN, l)));
    let mut seen = std::collections::HashSet::new();
    out.into_iter()
        .map(|(f, l)| (f, Body::join(&l)))
        .filter(|(_, t)| *t != source && seen.insert(t.clone()))
        .take(LIMIT)
        .map(|(f, t)| (cs(f), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parallel_loop_role_share.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    const SRC: &str = "void f(s32 *p, s32 *q, s32 *out) {\n    s32 *pa;\n    s32 *pb;\n    s32 *ia;\n    s32 *ib;\n    s32 i;\n    s32 i2;\n    s32 n;\n    s32 n2;\n    pa = p;\n    pb = q;\n    i = 0;\n    for (;;) {\n        if (i < 4) {\n            n = M2C_FIELD(pa, s32 *, 4);\n            ia = (s32 *)((char *)pa + 8);\n            out[i] = ia[n];\n            n = i * 3;\n            out[n] = 0;\n            i += 1;\n            continue;\n        }\n        break;\n    }\n    i2 = 0;\n    for (;;) {\n        if (i2 < 4) {\n            n2 = M2C_FIELD(pb, s32 *, 4);\n            ib = (s32 *)((char *)pb + 8);\n            out[i2] = ib[n2];\n            n2 = i2 * 3;\n            out[n2] = 0;\n            i2 += 1;\n            continue;\n        }\n        break;\n    }\n}\n";

    fn kids(f: &str) -> Vec<String> {
        variants(&cs(SRC), &cs("f")).into_iter().filter(|(g, _)| s(g) == f).map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn shares_the_later_loops_locals() {
        let all = kids(SHARE);
        let every = all.iter().find(|t| !t.contains("i2") && !t.contains("n2") && !t.contains("ib")).expect("all renamed");
        assert!(every.contains("        if (i < 4) {\n            n = M2C_FIELD(pb, s32 *, 4);\n            ia = (s32 *)((char *)pb + 8);"), "{every}");
        assert!(!every.contains("s32 i2;"), "{every}");
        // one alone
        assert!(all.iter().any(|t| t.contains("i2") && !t.contains("n2 =")), "{all:?}");
        // pa and pb are read outside their loops: never renamed
        assert!(all.iter().all(|t| t.contains("pb = q;")));
    }

    #[test]
    fn captures_the_head_pointer_in_one_local() {
        let all = kids(CAPTURE);
        let first = &all[0];
        assert!(first.contains("            entry = pa;\n            n = M2C_FIELD(entry, s32 *, 4);\n            ia = (s32 *)((char *)entry + 8);"), "{first}");
        assert!(first.contains("            entry = pb;\n            n2 = M2C_FIELD(entry, s32 *, 4);\n            ia = (s32 *)((char *)entry + 8);"), "{first}");
        assert!(first.contains("    s32 *entry;\n"), "{first}");
    }

    #[test]
    fn gives_a_reused_head_read_its_own_local() {
        let src = SRC.replace("n2", "n");
        let res: Vec<String> = variants(&cs(&src), &cs("f")).into_iter().filter(|(g, _)| s(g) == HEAD_LOCAL).map(|(_, t)| s(&t)).collect();
        let t = &res[0];
        assert!(t.contains("head_word = M2C_FIELD(pa, s32 *, 4);\n            ia = (s32 *)((char *)pa + 8);\n            out[i] = ia[head_word];\n            n = i * 3;"), "{t}");
        assert!(t.contains("head_word = M2C_FIELD(pb, s32 *, 4);"), "{t}");
        assert!(t.contains("    s32 head_word;\n"), "{t}");
    }

    #[test]
    fn chains_two_constant_starts() {
        let src = "void f(void) {\n    s32 a;\n    s32 b;\n    a = 0;\n    b = 0;\n    g(a, b);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect();
        assert!(res.iter().any(|t| t.contains("    a = b = 0;\n    g(a, b);")));
        assert!(res.iter().any(|t| t.contains("    b = a = 0;\n    g(a, b);")));
    }
}
