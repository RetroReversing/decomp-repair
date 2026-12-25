//! Rust-only repair: one assignment of a temporary that the function assigns in several places given a local of its
//! own, from that assignment to the end of its run (the next assignment at the same depth, or the end of the block).
//!
//! m2c names one register's values by the register (`temp_v1 = p->kind; if (temp_v1 == 0xC8 || ...)` and, far away,
//! `temp_v1 = p->kind; ...` again); the original had a variable per use. Sharing one local ties the two webs' copy
//! preferences and widens the local's life, so the allocator gives it another register. Splitting one run off as
//! `kindA = p->kind; if (kindA == 0xC8 || ...)` gave the target's `$v1` in a 2,500-instruction N64 particle and
//! display-list builder (SN GCC 2.8.1 `-O2 -mfp32`; two such splits, -1400 together with a block reshaped beside one).
//! The child is offered only when the old name is not read after the run before it is assigned again, along the
//! function's paths and not only down the page: `i = 0; loop: ... i = t; ... goto loop;` reads the last assignment at
//! the label, and splitting `i = 0` to the end of the body dropped the counter's step (an N64 racing game's
//! free-slot search, saved at 47 with a loop that never moved on).
use super::body_line_support::{assigns, body, declared, delta, find_ident, fresh, has_ident, indent, plain_assignment, replace_ident, Body};
use super::csource::{blank, unbraced_body};
use super::integer_repair_support::{view, Decl};
use super::local_flow::Flow;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "reused_temp_own_local",
    families: &["reused_temp_own_local"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "reused_temp_own_local";
const LIMIT: usize = 48;
type Text = Vec<char>;

/// Locals declared one per line at the top of the body (`T name;`), with their line and type.
fn locals(b: &Body) -> Vec<(usize, String, String)> {
    let mut out = vec![];
    for k in b.first..b.last {
        let t = b.lines[k].trim();
        if t.is_empty() {
            continue;
        }
        let Some(decl) = t.strip_suffix(';') else { break };
        if decl.contains('=') || decl.contains('(') {
            break;
        }
        if decl.contains('[') || decl.contains(',') || decl.contains('{') {
            continue;
        }
        let name = decl.rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("").to_string();
        if let Some((ty, false)) = declared(&b.lines[k..k + 1], &name) {
            out.push((k, ty, name));
        }
    }
    out
}

/// Line `k` is the unbraced body of a head above it: its assignment may not run, so it neither starts nor ends a run.
fn conditional(b: &Body, k: usize) -> bool {
    let above: Text = b.lines[..k].iter().flat_map(|l| l.chars().chain(std::iter::once('\n'))).collect();
    unbraced_body(&blank(&above), above.len())
}

/// The flow of `v` alone (declared on line `k`, any type), or `None` where it can't be followed: its address is taken,
/// a block declares the same name again, `asm` or `setjmp`, or a label the function doesn't have.
fn flow_of(source: &[char], name: &[char], b: &Body, k: usize, v: &str) -> Option<Flow> {
    let mut inside = b.first..b.last;
    if inside.any(|n| ["asm", "__asm__", "setjmp", "_setjmp", "sigsetjmp", "longjmp"].iter().any(|w| has_ident(&b.lines[n], w))
        || n != k && declared(&b.lines[n..n + 1], v).is_some())
    {
        return None;
    }
    let line = &b.lines[k];
    let (from, at) = (indent(line).chars().count(), line[..*find_ident(line, v).last()?].chars().count());
    let base = start_of(b, k);
    let (type_span, name_span) = ((base + from, base + at), (base + at, base + at + v.chars().count()));
    let decl = Decl { start: base + from, end: name_span.1, type_span, name_span };
    Flow::build(view(source, name)?, &[decl]).ok()?.filter(|f| f.names.contains(&cs(v)))
}

/// The source offset of line `n`.
fn start_of(b: &Body, n: usize) -> usize {
    b.lines[..n].iter().map(|l| l.chars().count() + 1).sum()
}

/// On every path, the reads inside `run` (source offsets) see only the assignment that starts it, and no read outside
/// sees that assignment.
fn separate(flow: &Flow, v: &str, run: std::ops::Range<usize>) -> bool {
    let v = cs(v);
    let inside = |i: usize| run.contains(&flow.nodes[i].start);
    let mut own = 0;
    for (def, node) in flow.nodes.iter().enumerate() {
        if !node.defines.contains(&v) {
            continue;
        }
        own += usize::from(inside(def));
        let mut seen = vec![false; flow.nodes.len()];
        let mut pending: Vec<usize> = node.successors.iter().copied().collect();
        while let Some(i) = pending.pop() {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            if flow.nodes[i].uses.contains(&v) && inside(i) != inside(def) {
                return false;
            }
            if !flow.nodes[i].defines.contains(&v) {
                pending.extend(flow.nodes[i].successors.iter().copied());
            }
        }
    }
    own == 1
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for (decl_line, ty, v) in locals(&b) {
        let sets: Vec<usize> = (b.first..b.last).filter(|&k| plain_assignment(&b.lines[k], &v).is_some()).collect();
        if sets.len() < 2 {
            continue;
        }
        let mut flow = None;
        for &k in &sets {
            let Some(value) = plain_assignment(&b.lines[k], &v) else { continue };
            if has_ident(value, &v) || conditional(&b, k) {
                continue;
            }
            // The run: to the next assignment at the same depth, or until the enclosing block closes.
            let mut depth = 0;
            let mut end = b.last;
            let mut ok = true;
            for m in k + 1..b.last {
                let line = &b.lines[m];
                if depth == 0 && plain_assignment(line, &v).is_some() && !conditional(&b, m) {
                    end = m;
                    break;
                }
                if assigns(line, &v) {
                    ok = false;
                    break;
                }
                depth += delta(line);
                if depth < 0 {
                    end = m;
                    break;
                }
            }
            if !ok || end == k + 1 {
                continue;
            }
            // Read in the run, and not read after it before the next assignment.
            if !(k + 1..end).any(|m| has_ident(&b.lines[m], &v)) {
                continue;
            }
            if end < b.last && plain_assignment(&b.lines[end], &v).is_none() {
                let after = (end..b.last).find(|&m| has_ident(&b.lines[m], &v));
                if let Some(m) = after {
                    match plain_assignment(&b.lines[m], &v) {
                        Some(val) if !has_ident(val, &v) && !conditional(&b, m) => {}
                        _ => continue,
                    }
                }
            }
            let Some(flow) = flow.get_or_insert_with(|| flow_of(source, name, &b, decl_line, &v)) else { break };
            if !separate(flow, &v, start_of(&b, k)..start_of(&b, end)) {
                continue;
            }
            let own = fresh(&b.lines, &format!("{v}_own"));
            let mut lines = b.lines.clone();
            for line in lines.iter_mut().take(end).skip(k) {
                *line = replace_ident(line, &v, &own);
            }
            lines.insert(decl_line + 1, format!("{}{ty} {own};", indent(&b.lines[decl_line])));
            out.push((cs(FAMILY), Body::join(&lines)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reused_temp_own_local.variants" => {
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

    #[test]
    fn splits_one_run_into_its_own_local() {
        let src = "void f(s32 *p) {\n    s32 t;\n    t = p[1];\n    if (t == 3) {\n        g(t);\n    }\n    t = p[2];\n    g(t);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert_eq!(
            res,
            vec![
                "void f(s32 *p) {\n    s32 t;\n    s32 t_own;\n    t_own = p[1];\n    if (t_own == 3) {\n        g(t_own);\n    }\n    t = p[2];\n    g(t);\n}\n".to_string(),
                "void f(s32 *p) {\n    s32 t;\n    s32 t_own;\n    t = p[1];\n    if (t == 3) {\n        g(t);\n    }\n    t_own = p[2];\n    g(t_own);\n}\n".to_string(),
            ]
        );
    }

    #[test]
    fn keeps_a_value_read_after_its_block() {
        let src = "void f(s32 *p) {\n    s32 t;\n    t = p[0];\n    if (p) {\n        t = p[1];\n        g(t);\n    }\n    g(t);\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert!(res.is_empty(), "{res:?}");
    }

    fn run_all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 q) {\n    s32 a;\n    a = p;\n    g(a);\n    if (p)\n        a = q;\n    h(a);\n    a = 3;\n    g(a);\n}\n";
        let out = run_all(src);
        // `a = p` may still be what `h(a)` reads, and `a = q` alone is not
        assert!(out.iter().all(|t| t.contains("    a = p;\n    g(a);\n    if (p)\n        a = q;\n    h(a);\n")), "{out:?}");
        assert_eq!(run_all(&src.replace("    if (p)\n", "")).len(), 3);
    }

    /// A value carried by a jump or a loop's back edge is read above the assignment, or past the next one.
    #[test]
    fn a_value_read_along_a_jump_keeps_its_name() {
        // the free-slot search: `i = t` is read at the label, so neither assignment is a variable of its own
        let goto = "s32 f(s32 v) {\n    s32 t;\n    s32 *p;\n    s32 i;\n\n    i = 0;\nloop_1:\n    p = &A[i];\n    if (*p == 0) {\n        *p = v;\n        return 1;\n    }\n    t = i + 1;\n    i = t;\n    if (t >= 8) {\n        return 0;\n    }\n    goto loop_1;\n}\n";
        assert!(run_all(goto).is_empty(), "{:?}", run_all(goto));
        // read at the top of the next pass
        let pass = "void f(s32 *p) {\n    s32 t;\n    t = p[0];\n    while (p[1]) {\n        g(t);\n        t = p[2];\n        h(t);\n    }\n}\n";
        assert!(run_all(pass).is_empty(), "{:?}", run_all(pass));
        let again = "void f(s32 *p) {\n    s32 t;\n    t = p[0];\n    do {\n        g(t);\n        t = p[2];\n        h(t);\n        if (p[3]) {\n            continue;\n        }\n        t = p[4];\n        h(t);\n    } while (p[1]);\n}\n";
        assert!(run_all(again).is_empty(), "{:?}", run_all(again));
        // a jump past the next assignment, to a read
        let out = "void f(s32 *p) {\n    s32 t;\n    t = p[0];\n    if (t == 3) {\n        goto out;\n    }\n    t = p[1];\n    h(t);\nout:\n    g(t);\n}\n";
        assert!(run_all(out).is_empty(), "{:?}", run_all(out));
    }

    /// The other arm assigns next down the page, but this arm's value is the one read after the `if`.
    #[test]
    fn a_value_read_after_the_other_arm_keeps_its_name() {
        let src = "f32 f(f32 x) {\n    f32 r;\n    if (x >= 0.0f) {\n        r = x + A;\n        g(r);\n    } else {\n        r = x - A;\n        g(r);\n    }\n    return r;\n}\n";
        assert!(run_all(src).is_empty(), "{:?}", run_all(src));
        assert_eq!(run_all(&src.replace("return r;", "return x;")).len(), 2);
    }

    #[test]
    fn a_run_inside_a_loop_still_gets_its_own_local() {
        let src = "void f(s32 *p) {\n    s32 t;\n    while (p[0]) {\n        t = p[1];\n        g(t);\n        t = p[2];\n        h(t);\n    }\n}\n";
        let out = run_all(src);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("t_own = p[1];\n        g(t_own);\n        t = p[2];\n        h(t);"), "{out:?}");
    }
}
