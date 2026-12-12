//! A default set before a test and overridden in its one arm (`v = A; w = D; if (k) w = 0; if (w != 0) { v = B; }`)
//! written as the arm's `else` (`if (w != 0) { v = B; } else { v = A; }`), with two web changes offered on top: `v`'s
//! value from here to its last read moved to a fresh local of its own, and the condition's local `w` (set after the
//! default and dead after the test) moved to another local that is dead over that stretch.
//!
//! With the default first, both sets of `v` are one pseudo whose life covers the test's whole computation; as an `else`,
//! reorg.c fills the branch's delay slot from it and local-alloc sees a shorter life. Which pseudo the merged value and
//! the condition get decides the registers global.c hands out. An N64 camera routine (SN64 gcc 2.7.2 `-O2`, 774
//! instructions) went from 240 to 220 with the `else` or with `w` in another dead local, and to 200 with the `else`,
//! `w`'s move and `v`'s own local together; no single change got there, so the mixes are offered beside each change.
//!
//! The rewrite is exact C: the default's inputs are not written, and nothing that could write memory is done, between
//! the default and the test; the test does not read `v`; a local takes over a value only where its own value is dead
//! (its next mention is a fresh assignment on every path, `local_line_scan::Body::next_def`) and its declaration covers
//! the lines; a value's local is only renamed when every read of it is in the stretch.
use super::local_line_scan::{finish, fresh_set, has_effect, indent, is_ident, mentions_any, names, rename, simple_assign, writes, Body, GONE};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "else_arm_web";
const LIMIT: usize = 16;
const DONORS: usize = 3;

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

/// `if (c) {` on one line: `c`.
fn if_open(line: &str) -> Option<String> {
    let t = line.trim();
    let rest = t.strip_prefix("if")?.trim_start();
    let inner = rest.strip_prefix('(')?.strip_suffix('{')?.trim_end().strip_suffix(')')?;
    // the parentheses must be the condition's own
    let mut depth = 0;
    for c in inner.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
    }
    (depth == 0).then(|| inner.trim().to_string())
}

/// A line that can't write memory or call anything: a plain local assignment, an `if (...) {` whose test calls nothing,
/// a lone `}`, or a blank.
fn quiet(b: &Body, line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() || line == GONE || t == "}" {
        return true;
    }
    if let Some(c) = if_open(line) {
        return !has_effect(&c);
    }
    matches!(simple_assign(line), Some((lhs, _)) if b.locals.iter().any(|v| v.name == lhs))
}

/// Whether `name`'s declaration covers lines `from..=to`.
fn covers(b: &Body, name: &str, from: usize, to: usize) -> bool {
    let Some(l) = b.local(name) else { return false };
    let d = b.depth[l.line];
    l.line < from && (l.line + 1..=to).all(|k| b.depth[k] >= d) && (l.line + 1..to).all(|k| b.low[k] >= d)
}

/// The site: default on `p`, test opening on `i`, the arm's set on `i + 1`, its `}` on `i + 2`.
struct Site {
    p: usize,
    i: usize,
    v: String,
    default: String,
}

fn sites(b: &Body) -> Vec<Site> {
    let mut out = vec![];
    for i in b.first..b.last.saturating_sub(3) {
        let Some(c) = if_open(&b.lines[i]) else { continue };
        let Some((v, _)) = simple_assign(&b.lines[i + 1]) else { continue };
        if b.lines[i + 2].trim() != "}" || b.lines.get(i + 3).is_some_and(|n| n.trim_start().starts_with("else")) {
            continue;
        }
        if mentions_any(&c, &v) || b.local(&v).is_none() {
            continue;
        }
        // the default: the closest line before at this depth that mentions `v`
        let Some(p) = (b.first..i).rev().find(|&k| mentions_any(&b.lines[k], &v)) else { continue };
        let Some((lhs, default)) = simple_assign(&b.lines[p]) else { continue };
        if lhs != v || b.depth[p] != b.depth[i] || mentions_any(&default, &v) {
            continue;
        }
        let inputs = names(&default);
        let ok = (p + 1..i).all(|k| b.depth[k] >= b.depth[i] && quiet(b, &b.lines[k]) && !inputs.iter().any(|n| writes(&b.lines[k], n)))
            && (p + 1..i).all(|k| b.low[k] >= b.depth[i]);
        if ok {
            out.push(Site { p, i, v, default });
        }
    }
    out
}

/// `v`'s reads after the site, up to its next fresh set at the site's depth or shallower; `None` when one of them
/// writes it, or its value lives on.
fn stretch(b: &Body, s: &Site) -> Option<Vec<usize>> {
    let mut reads = vec![];
    for l in s.i + 3..b.last {
        if b.decl_lines[l] || !mentions_any(&b.lines[l], &s.v) {
            continue;
        }
        // the next set that every path from here reaches ends the stretch
        if fresh_set(&b.lines[l], &s.v) && b.next_def(&s.v, l - 1) == Some(Some(l)) {
            break;
        }
        if writes(&b.lines[l], &s.v) {
            return None;
        }
        reads.push(l);
    }
    let last = *reads.last().unwrap_or(&(s.i + 2));
    b.dead_after(&s.v, last).then_some(reads)
}

/// The test's local: set first between the default and the test, read by the test, dead after it. `(name, lines)`.
fn condition_local(b: &Body, s: &Site) -> Vec<(String, Vec<usize>)> {
    let Some(c) = if_open(&b.lines[s.i]) else { return vec![] };
    let mut out = vec![];
    for w in names(&c) {
        if w == s.v || b.local(&w).is_none() || b.is_param(&w) {
            continue;
        }
        let lines: Vec<usize> = (s.p + 1..=s.i).filter(|&k| mentions_any(&b.lines[k], &w)).collect();
        let Some(&q) = lines.first() else { continue };
        match simple_assign(&b.lines[q]) {
            Some((lhs, rhs)) if lhs == w && !mentions_any(&rhs, &w) && b.depth[q] == b.depth[s.i] => {}
            _ => continue,
        }
        if mentions_any(&b.lines[s.i + 1], &w) || !b.dead_after(&w, s.i + 2) {
            continue;
        }
        out.push((w, lines));
    }
    out
}

/// Locals of `w`'s type that are dead from `q` to the test and not mentioned there.
fn donors(b: &Body, s: &Site, w: &str, q: usize) -> Vec<String> {
    let Some(ty) = b.type_of(w) else { return vec![] };
    let mut out = vec![];
    for l in &b.locals {
        if l.name == w || l.name == s.v || l.ty != ty || b.local(&l.name).is_none() {
            continue;
        }
        let mentioned = (q..=s.i + 2).any(|k| mentions_any(&b.lines[k], &l.name));
        if mentioned || !b.dead_after(&l.name, q - 1) || !covers(b, &l.name, q, s.i + 2) {
            continue;
        }
        out.push(l.name.clone());
        if out.len() >= DONORS {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(b) = Body::new(&src, &fname) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<String> = vec![];
    let mut emit = |lines: &[String], out: &mut Vec<(Text, Text)>| {
        let child = finish(lines);
        if child != src && !seen.contains(&child) && out.len() < LIMIT {
            seen.push(child.clone());
            out.push((cs(FAMILY), cs(&child)));
        }
    };
    for s in sites(&b) {
        let arm = indent(&b.lines[s.i + 1]);
        let close = indent(&b.lines[s.i + 2]);
        let as_else = |lines: &mut Vec<String>, v: &str| {
            lines[s.p] = GONE.to_string();
            lines[s.i + 2] = format!("{close}}} else {{\n{arm}{v} = {};\n{close}}}", s.default);
        };
        // `v`'s value in a local of its own: the two sets and the reads up to its next set
        let split = stretch(&b, &s).map(|reads| (b.fresh(&format!("{}2", s.v)), reads));
        let tests = condition_local(&b, &s);
        let mut moves: Vec<Option<(String, String, Vec<usize>)>> = vec![None];
        for (w, lines) in &tests {
            for d in donors(&b, &s, w, lines[0]) {
                moves.push(Some((w.clone(), d, lines.clone())));
            }
        }
        // most changes first
        let mut plans = vec![];
        for with_split in [true, false] {
            for m in &moves {
                if with_split && split.is_none() {
                    continue;
                }
                plans.push((true, with_split, m.clone()));
            }
        }
        for m in moves.iter().skip(1) {
            plans.push((false, false, m.clone()));
        }
        plans.sort_by_key(|(e, sp, m)| std::cmp::Reverse(*e as u8 + *sp as u8 + m.is_some() as u8));
        for (else_, with_split, m) in plans {
            let mut lines = b.lines.clone();
            if let Some((w, d, at)) = &m {
                for &k in at {
                    lines[k] = rename(&lines[k], w, d);
                }
                lines[s.i + 1] = rename(&lines[s.i + 1], w, d);
            }
            let v = match (&split, with_split) {
                (Some((fresh, _)), true) => fresh.clone(),
                _ => s.v.clone(),
            };
            if else_ {
                as_else(&mut lines, &v);
            }
            if with_split {
                let Some((fresh, reads)) = &split else { continue };
                lines[s.i + 1] = rename(&lines[s.i + 1], &s.v, fresh);
                if !else_ {
                    lines[s.p] = rename(&lines[s.p], &s.v, fresh);
                }
                for &k in reads {
                    lines[k] = rename(&lines[k], &s.v, fresh);
                }
                let decl = b.local(&s.v).unwrap();
                let ty = &decl.ty;
                let star = if ty.ends_with('*') { "" } else { " " };
                lines[decl.line] = format!("{}\n{}{ty}{star}{fresh};", lines[decl.line], indent(&b.lines[decl.line]));
            }
            if !is_ident(&v) {
                continue;
            }
            emit(&lines, &mut out);
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_arm_web.variants" if args.len() == 2 => {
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

    const MODE: &str = concat!(
        "extern u16 F;\n",
        "extern s32 A, B, K, Q;\n",
        "s32 f(s32 n) {\n",
        "    s32 diff;\n",
        "    s32 v;\n",
        "    s32 len;\n",
        "    diff = n * 3;\n",
        "    n = diff + 1;\n",
        "    v = F & 0xF0;\n",
        "    len = A;\n",
        "    if (K != 0) {\n",
        "        len = 0;\n",
        "    }\n",
        "    if (len != 0) {\n",
        "        v = B;\n",
        "    }\n",
        "    if (v == 0 || Q != 0) {\n",
        "        n = 2;\n",
        "        diff = 5;\n",
        "        n += diff;\n",
        "    }\n",
        "    len = n << 2;\n",
        "    return len;\n",
        "}\n",
    );

    #[test]
    fn moves_the_default_into_an_else_with_its_own_local_and_a_dead_donor() {
        let out = run(MODE);
        let want = concat!(
            "    diff = A;\n",
            "    if (K != 0) {\n",
            "        diff = 0;\n",
            "    }\n",
            "    if (diff != 0) {\n",
            "        v2 = B;\n",
            "    } else {\n",
            "        v2 = F & 0xF0;\n",
            "    }\n",
            "    if (v2 == 0 || Q != 0) {\n",
        );
        assert!(out.iter().any(|c| c.contains(want) && c.contains("    s32 v;\n    s32 v2;\n")), "{}", out.join("\n-----\n"));
        // the default of the test's own local is moved the same way
        assert!(out.iter().any(|c| c.contains("        len = 0;\n    } else {\n        len = A;\n")));
        // the `else` alone, and the donor alone, are there too
        assert!(out.iter().any(|c| c.contains("        v = B;\n    } else {\n        v = F & 0xF0;\n") && c.contains("    len = A;\n")));
        assert!(out.iter().any(|c| c.contains("    v = F & 0xF0;\n    diff = A;\n")));
    }

    #[test]
    fn splits_the_value_when_it_is_set_again_after_the_enclosing_block() {
        let src = concat!(
            "extern s32 A, B, K;\n",
            "s32 f(s32 n) {\n",
            "    s32 v;\n",
            "    if (n) {\n",
            "        n = 1;\n",
            "    } else {\n",
            "        v = A;\n",
            "        if (K != 0) {\n",
            "            v = B;\n",
            "        }\n",
            "        n = v;\n",
            "    }\n",
            "    v = n + 1;\n",
            "    return v;\n",
            "}\n",
        );
        let out = run(src);
        assert!(out.iter().any(|c| c.contains("            v2 = B;\n        } else {\n            v2 = A;\n        }\n        n = v2;\n    }\n    v = n + 1;\n")), "{}", out.join("\n-----\n"));
    }

    #[test]
    fn keeps_the_default_when_the_test_reads_it_or_something_is_called() {
        assert!(run(&MODE.replace("if (len != 0) {", "if (len != v) {")).iter().all(|c| !c.contains("} else {\n        v = F & 0xF0;")));
        assert!(run(&MODE.replace("        len = 0;\n", "        len = g();\n")).is_empty());
    }
}
