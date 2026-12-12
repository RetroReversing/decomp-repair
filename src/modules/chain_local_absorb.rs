//! A short chain of locals, each set once from the one before (`a = e; t = a - x; u = t >> 5;`), written on fewer
//! locals: a one-use step folded into its user (`u = (a - x) >> 5;`), a result written back into the local it was
//! computed from when that local dies there (`a = (a - x) >> 5;`, later reads of `u` read `a`), or the producer's value
//! computed straight into the consumer's local (`u = e; ...; u = (u - x) >> 5;`).
//!
//! Which local a value lives in decides its pseudo, and with it which pseudos cross a call and how global.c ranks them
//! (`floor_log2 (refs) * refs / live`). An N64 camera routine (SN64 gcc 2.7.2 `-O2`, 774 instructions) computed a look
//! direction as `s0 = X; s1 = Z; dz = s1 - cam->z; lx = (s0 - cam->x) >> 5; lz = dz >> 5;` and got `$s0`/`$s1` the wrong
//! way round (1605). The target's registers came back (1540, and the base for every later step to 200) with `dz` folded,
//! `lz` written back into `s1` and `s0`'s value computed in `lx` itself: `lx = X; s1 = Z; lx = (lx - cam->x) >> 5;
//! s1 = (s1 - cam->z) >> 5;`. Either local alone was worse (1975 and 2620), so each run of straight-line statements gets
//! one child per mix of the three moves, most moves first, besides the children that make one move.
//!
//! The rewrites are exact C: only locals of one declared type are merged, a local is only reused where its own value is
//! dead (its next mention is a fresh assignment on every path, `local_line_scan::Body::next_def`), a folded step's
//! inputs are not written between the step and its use, and nothing moves across a call, a store or a branch. Bodies
//! with loops, labels, `goto` or `switch` are not read.
use super::local_line_scan::{
    finish, indent, is_ident, mentions, mentions_any, names, operand, regions, rename, simple_assign, undeclare, writes, Body,
    GONE,
};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "chain_local_absorb";
/// Children in all; regions take turns.
const LIMIT: usize = 32;
/// Mixes explored in one run of statements.
const PER_REGION: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const INTEGER: &[&str] = &["s32", "u32", "int", "unsigned int", "s16", "u16", "s8", "u8", "short", "unsigned short", "long"];

fn integer(t: &str) -> bool {
    INTEGER.contains(&t)
}

fn assign(ind: &str, lhs: &str, rhs: &str) -> String {
    format!("{ind}{lhs} = {rhs};")
}

/// A local the move may rename: declared once in the body (not a parameter), an integer.
fn movable<'a>(b: &'a Body, name: &str) -> Option<&'a super::local_line_scan::Local> {
    let l = b.local(name)?;
    (!b.is_param(name) && integer(&l.ty)).then_some(l)
}

/// Whether `name`'s declaration is in a block that holds line `at`: declared above it, no deeper than it, and with no
/// line between them closing below the declaration's depth.
fn in_scope(b: &Body, name: &str, at: usize) -> bool {
    let Some(l) = b.local(name) else { return false };
    if l.line >= at {
        return false;
    }
    let d = b.depth[l.line];
    (l.line + 1..at).all(|k| b.depth[k] >= d && b.low[k] >= d) && b.depth[at] >= d
}

/// The lines after `from` that mention `name` (not declarations).
fn later_uses(b: &Body, name: &str, from: usize) -> Vec<usize> {
    b.uses(name).into_iter().filter(|&l| l > from).collect()
}

/// The source of `lines` with `name` taken out of its declaration when nothing mentions it any more.
fn drop_unused(b: &Body, lines: &mut [String], name: &str) {
    let Some(l) = b.local(name) else { return };
    let used = (b.first..b.last).any(|k| k != l.line && mentions_any(&lines[k], name));
    if !used {
        let out = undeclare(&lines[l.line], name);
        lines[l.line] = if out.is_empty() { GONE.to_string() } else { out };
    }
}

/// Fold the one-use step on line `p` into its user. `None` when that is not exact.
fn fold(b: &Body, (_, e): (usize, usize), p: usize) -> Option<Vec<String>> {
    let (t, value) = simple_assign(&b.lines[p])?;
    movable(b, &t)?;
    // a chain's own step reads a local; a head computed from memory stays (`into_consumer` moves it instead)
    if mentions_any(&value, &t) || !names(&value).iter().any(|n| b.local(n).is_some()) {
        return None;
    }
    let c = (p + 1..e).find(|&l| mentions_any(&b.lines[l], &t))?;
    let inputs = names(&value);
    for l in p + 1..c {
        if b.lines[l].trim().is_empty() || b.lines[l] == GONE {
            continue;
        }
        let (lhs, _) = simple_assign(&b.lines[l])?;
        if inputs.contains(&lhs) || lhs == t {
            return None;
        }
    }
    let (u, f) = simple_assign(&b.lines[c])?;
    if u == t || mentions(&f, &t).len() != 1 || !b.dead_after(&t, c) {
        return None;
    }
    let mut lines = b.lines.clone();
    lines[p] = GONE.to_string();
    lines[c] = assign(&indent(&b.lines[c]), &u, &rename(&f, &t, &operand(&value)));
    drop_unused(b, &mut lines, &t);
    Some(lines)
}

/// Write the result on line `c` back into `s`, the local it reads that dies there; later reads of the result read `s`.
fn into_source(b: &Body, c: usize, s: &str) -> Option<Vec<String>> {
    let (u, f) = simple_assign(&b.lines[c])?;
    let ul = movable(b, &u)?;
    let sl = movable(b, s)?;
    if ul.ty != sl.ty || u == s || !mentions_any(&f, s) || mentions_any(&f, &u) {
        return None;
    }
    // `u` is set here and only read afterwards, and nothing mentions it before
    if b.uses(&u).iter().any(|&l| l < c) {
        return None;
    }
    let after = later_uses(b, &u, c);
    if after.iter().any(|&l| writes(&b.lines[l], &u)) {
        return None;
    }
    // `s` dies on line `c` and is not set again until the last read of `u`
    match b.next_def(s, c)? {
        Some(d) if after.last().is_some_and(|&last| d <= last) => return None,
        _ => {}
    }
    if !after.iter().all(|&l| in_scope(b, s, l)) || !in_scope(b, s, c) {
        return None;
    }
    let mut lines = b.lines.clone();
    lines[c] = assign(&indent(&b.lines[c]), s, &f);
    for &l in &after {
        lines[l] = rename(&lines[l], &u, s);
    }
    let out = undeclare(&lines[ul.line], &u);
    lines[ul.line] = if out.is_empty() { GONE.to_string() } else { out };
    Some(lines)
}

/// Compute `s`'s value (set on the closest line before `c` in the run) straight into `u`, the local line `c` sets.
fn into_consumer(b: &Body, (a, _): (usize, usize), c: usize, s: &str) -> Option<Vec<String>> {
    let (u, f) = simple_assign(&b.lines[c])?;
    let ul = movable(b, &u)?;
    let sl = movable(b, s)?;
    if ul.ty != sl.ty || u == s || !mentions_any(&f, s) || mentions_any(&f, &u) {
        return None;
    }
    let p = (a..c).rev().find(|&l| mentions_any(&b.lines[l], s))?;
    let (lhs, value) = simple_assign(&b.lines[p])?;
    if lhs != s || mentions_any(&value, s) || mentions_any(&value, &u) {
        return None;
    }
    if (p..c).any(|l| mentions_any(&b.lines[l], &u)) || !b.dead_after(s, c) || !in_scope(b, &u, p) {
        return None;
    }
    let mut lines = b.lines.clone();
    lines[p] = assign(&indent(&b.lines[p]), &u, &value);
    lines[c] = assign(&indent(&b.lines[c]), &u, &rename(&f, s, &u));
    drop_unused(b, &mut lines, s);
    Some(lines)
}

/// The moves on line `c`: each local the line reads, written back into or computed into.
fn moves(b: &Body, region: (usize, usize), c: usize) -> Vec<(String, Vec<String>)> {
    let Some((u, f)) = simple_assign(&b.lines[c]) else { return vec![] };
    let mut out = vec![];
    for s in names(&f) {
        if s == u || !is_ident(&s) {
            continue;
        }
        if let Some(lines) = into_source(b, c, &s) {
            out.push((format!("{u}->{s}"), lines));
        }
        if let Some(lines) = into_consumer(b, region, c, &s) {
            out.push((format!("{s}->{u}"), lines));
        }
    }
    out
}

fn parse(lines: &[String], name: &str) -> Option<Body> {
    // removed lines stay as markers so the line numbers hold; the parse sees them as blank lines
    let text: Vec<String> = lines.iter().map(|l| if l == GONE { String::new() } else { l.clone() }).collect();
    let mut b = Body::new(&text.join("\n"), name)?;
    b.lines = lines.to_vec();
    Some(b)
}

/// Every mix of moves through the run `region`, in line order: `(moves made, labels, lines)`.
fn explore(lines: Vec<String>, name: &str, region: (usize, usize), from: usize, made: Vec<String>, out: &mut Vec<(Vec<String>, Vec<String>)>) {
    if out.len() >= PER_REGION * 4 {
        return;
    }
    let Some(b) = parse(&lines, name) else { return };
    for c in from..region.1 {
        let options = moves(&b, region, c);
        if options.is_empty() {
            continue;
        }
        for (label, next) in options {
            let mut m = made.clone();
            m.push(label);
            explore(next, name, region, c + 1, m, out);
        }
        // and leave this line as it is
        explore(lines.clone(), name, region, c + 1, made.clone(), out);
        return;
    }
    if !made.is_empty() {
        out.push((made, lines));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(body) = Body::new(&src, &fname) else { return vec![] };
    let mut per_region: Vec<Vec<String>> = vec![];
    for region in regions(&body) {
        // the one-use steps folded first, all of them
        let mut lines = body.lines.clone();
        let mut folded = vec![];
        loop {
            let Some(b) = parse(&lines, &fname) else { break };
            let next = (region.0..region.1).find_map(|p| fold(&b, region, p).map(|l| (p, l)));
            match next {
                Some((p, l)) => {
                    folded.push(p);
                    lines = l;
                }
                None => break,
            }
        }
        // the fold counts as a move: the folded run alone is a child, and its mixes rank above the unfolded ones
        let mut found = vec![];
        let start = if folded.is_empty() { vec![] } else { vec!["fold".to_string()] };
        explore(lines.clone(), &fname, region, region.0, start, &mut found);
        if !folded.is_empty() {
            let mut plain = vec![];
            explore(body.lines.clone(), &fname, region, region.0, vec![], &mut plain);
            found.extend(plain);
        }
        // most moves first; a stable sort keeps the line order of equal mixes
        found.sort_by_key(|(m, _)| std::cmp::Reverse(m.len()));
        let mut children: Vec<String> = vec![];
        for (_, l) in found {
            let child = finish(&l);
            if child != src && !children.contains(&child) {
                children.push(child);
            }
            if children.len() >= PER_REGION {
                break;
            }
        }
        if !children.is_empty() {
            per_region.push(children);
        }
    }
    // regions take turns, so a late run of statements is not crowded out by early ones
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<String> = vec![];
    for k in 0.. {
        let mut any = false;
        for children in &per_region {
            if let Some(c) = children.get(k) {
                any = true;
                if !seen.contains(c) && out.len() < LIMIT {
                    seen.push(c.clone());
                    out.push((cs(FAMILY), cs(c)));
                }
            }
        }
        if !any || out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chain_local_absorb.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const LOOK: &str = concat!(
        "typedef struct { s32 x, y, z; } C;\n",
        "extern s32 X0, Z0;\n",
        "s32 g(s32, s32);\n",
        "s32 f(C *cam) {\n",
        "    s32 s0;\n",
        "    s32 s1;\n",
        "    s32 r;\n",
        "    {\n",
        "        s32 dz, lx, lz;\n",
        "        s0 = X0 + cam->y;\n",
        "        s1 = Z0 + cam->y;\n",
        "        dz = s1 - cam->z;\n",
        "        lx = (s0 - cam->x) >> 5;\n",
        "        lz = dz >> 5;\n",
        "        r = g(lx, lz);\n",
        "        r += lz * lz + lx * lx;\n",
        "    }\n",
        "    s0 = 3;\n",
        "    s1 = 4;\n",
        "    return r + s0 + s1;\n",
        "}\n",
    );

    #[test]
    fn folds_the_step_and_mixes_the_two_directions() {
        let out = run(LOOK);
        let want = concat!(
            "    {\n",
            "        s32 lx;\n",
            "        lx = X0 + cam->y;\n",
            "        s1 = Z0 + cam->y;\n",
            "        lx = (lx - cam->x) >> 5;\n",
            "        s1 = (s1 - cam->z) >> 5;\n",
            "        r = g(lx, s1);\n",
            "        r += s1 * s1 + lx * lx;\n",
            "    }\n",
        );
        assert!(out.iter().any(|c| c.contains(want)), "{}", out.join("\n-----\n"));
        // the plain fold alone is offered too
        assert!(out.iter().any(|c| c.contains("        lz = (s1 - cam->z) >> 5;\n") && c.contains("s32 dz, lx, lz;") == false));
    }

    #[test]
    fn keeps_a_local_whose_value_is_read_later() {
        // `s1` is read after the block, so `lz` cannot be written back into it, and `s0` neither
        let src = LOOK.replace("    s0 = 3;\n    s1 = 4;\n", "");
        let out = run(&src);
        assert!(out.iter().all(|c| !c.contains("s1 = (s1 - cam->z) >> 5;")), "{}", out.join("\n-----\n"));
        assert!(out.iter().all(|c| !c.contains("s0 = (s0 - cam->x) >> 5;")));
    }

    #[test]
    fn leaves_loops_alone() {
        let src = LOOK.replace("    s0 = 3;\n", "    for (s0 = 0; s0 < 3; s0++) { }\n");
        assert!(run(&src).is_empty());
    }
}
