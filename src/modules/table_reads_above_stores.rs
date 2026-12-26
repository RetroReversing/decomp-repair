//! table_reads_above_stores: a statement that reads a table through a varying address, above the stores through one.
//!
//! ```text
//! R[k].a = x;                         used = (end - T[k]) >> 3;
//! R[k].b = y;                 ->      R[k].a = x;
//! used = (end - T[k]) >> 3;           R[k].b = y;
//! ```
//!
//! GCC's scheduler moves a store to a fixed symbol down past anything, but never a load above a store through an address it
//! can't tell apart. So when the target reads `T[k]` before the first `R[k].a` is stored, the statement stood above that
//! store, though its own store lies far below; a draft has the statement where it ended. One child moves every such
//! statement of a run up, in their order, and with several one child moves each.
//!
//! No JSON rule: the run has any length, and whether a statement may move is what every one in between sets and reads.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "table_reads_above_stores";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The array or pointer a place is reached from, and whether its address varies with a value.
fn root(e: &E) -> (Option<&str>, bool) {
    match e {
        E::Id(n) => (Some(n), false),
        E::Index(a, k) => {
            let (r, v) = root(a);
            (r, v || !matches!(**k, E::Num(..)))
        }
        E::Mem(a, _, _) | E::Cast(_, a) | E::Un("&", a) => root(a),
        E::Un("*", a) => (root(a).0, !matches!(**a, E::Un("&", _))),
        E::Bin("+" | "-", a, b) => {
            let (r, v) = root(a);
            (r, v || !matches!(**b, E::Num(..)))
        }
        _ => (None, true),
    }
}

fn plain(e: &E) -> bool {
    let mut good = true;
    walk(e, &mut |x| good &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) | E::Comma(..) | E::Init(_)));
    good
}

/// The assignment a statement is, with nothing else in it that writes or calls.
fn assignment(s: &S) -> Option<(&'static str, &E, &E)> {
    let S::Expr(E::Asg(op, a, v)) = s else { return None };
    (plain(a) && plain(v)).then_some((*op, &**a, &**v))
}

fn names(e: &E) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    walk(e, &mut |x| if let E::Id(n) = x { out.insert(n.as_str()); });
    out
}

/// Whether a value reads an element at a varying index.
fn table(e: &E) -> bool {
    let mut any = false;
    walk(e, &mut |x| any |= matches!(x, E::Index(_, k) if !matches!(**k, E::Num(..))));
    any
}

/// Whether statement `s` (`G = value;`, `G` a variable) means the same above `t`.
fn passes(s: &S, t: &S) -> bool {
    let (Some(("=", E::Id(g), value)), Some((_, to, with))) = (assignment(s), assignment(t)) else { return false };
    let read = names(value);
    let known = match (to, root(to).0) {
        (_, Some(r)) => !read.contains(r) && r != g,
        _ => false,
    };
    known && !names(to).contains(g.as_str()) && !names(with).contains(g.as_str())
}

/// Each statement of `b` that can stand above an earlier store through a varying address, and that store.
fn moves(b: &[S]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut start = 0;
    for (k, s) in b.iter().enumerate() {
        let Some((op, to, value)) = assignment(s) else {
            start = k + 1;
            continue;
        };
        if op != "=" || !matches!(to, E::Id(_)) || !table(value) {
            continue;
        }
        let first = (start..k).find(|&j| assignment(&b[j]).is_some_and(|(_, to, _)| !matches!(to, E::Id(_)) && root(to).1));
        let Some(first) = first else { continue };
        // the statements that go up themselves keep their order: only the others are passed
        if (first..k).all(|j| passes(s, &b[j])) {
            out.push((k, first));
        }
    }
    out
}

fn moved(b: &mut Vec<S>, which: &[(usize, usize)]) {
    let mut done = 0;
    let mut last = usize::MAX;
    for &(from, to) in which {
        if to != last {
            (last, done) = (to, 0);
        }
        let s = b.remove(from);
        b.insert(to + done, s);
        done += 1;
    }
}

/// Applies the `want`th move of the function, or all.
fn apply(b: &mut Vec<S>, want: Option<usize>, seen: &mut usize) {
    let all = moves(b);
    let mine: Vec<_> = all.iter().enumerate().filter(|(k, _)| want.map_or(true, |w| w == *seen + k)).map(|(_, m)| *m).collect();
    *seen += all.len();
    moved(b, &mine);
    for s in b.iter_mut() {
        bodies_mut(s).into_iter().for_each(|x| apply(x, want, seen));
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut raw = false;
    let mut volatile = BTreeSet::new();
    each(&func.body, &mut |s| match s {
        S::Raw(_) => raw = true,
        S::Decl(v) => volatile.extend(v.iter().filter(|v| v.ty.quals.contains("volatile")).map(|v| v.name.clone())),
        _ => {}
    });
    if raw || !volatile.is_empty() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut count = 0;
    let mut body = func.body.clone();
    apply(&mut body, None, &mut count);
    if count == 0 {
        return out;
    }
    out.push((cs(FAMILY), rewritten(source, &unit, &func, &body)));
    for k in 0..if count > 1 { count.min(LIMIT - 1) } else { 0 } {
        let mut body = func.body.clone();
        apply(&mut body, Some(k), &mut 0);
        out.push((cs(FAMILY), rewritten(source, &unit, &func, &body)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_reads_above_stores.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(body: &str) -> Vec<String> {
        let source = format!("typedef struct {{ s32 a; s32 b; }} Row;\nextern Row R[];\nextern s32 T[], U[];\nextern s32 used, left, end;\nvoid f(s32 k, s32 x) {{\n{body}}}\n");
        variants(&cs(&source), &cs("f"), &[]).into_iter().map(|c| c.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_reads_go_above_the_first_store_in_their_order() {
        let out = run("    end = x;\n    R[k].a = x;\n    R[k].b = end;\n    used = (end - T[k]) >> 3;\n    left = U[k] - 1;\n");
        assert_eq!(out.len(), 3, "{}", out.join("\n---\n"));
        assert!(out[0].contains("    end = x;\n    used = end - T[k] >> 3;\n    left = U[k] - 1;\n    R[k].a = x;\n    R[k].b = end;\n") || out[0].contains("    end = x;\n    used = (end - T[k]) >> 3;\n    left = U[k] - 1;\n    R[k].a = x;\n"), "{}", out[0]);
        assert!(out[2].contains("    end = x;\n    left = U[k] - 1;\n    R[k].a = x;\n"), "{}", out[2]);
    }

    #[test]
    fn not_past_what_it_reads_sets_or_a_call() {
        assert!(run("    R[k].a = x;\n    end = x;\n    used = end - T[k];\n").is_empty());
        assert!(run("    R[k].a = x;\n    R[k].b = used;\n    used = T[k];\n").is_empty());
        assert!(run("    T[k] = x;\n    used = T[k] - 1;\n").is_empty());
        assert!(run("    R[k].a = x;\n    g();\n    used = T[k];\n").is_empty());
        assert!(run("    R[k].a = x;\n    used = T[0];\n").is_empty());
    }
}
