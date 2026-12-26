//! loop_sum_added_at_use: a sum a draft computes once in front of a loop, `right = x + (w << 10) / dx; do { .. right * 4 .. } while (..);`,
//! with one of its terms added where the loop reads it: `width = (w << 10) / dx; do { .. (x + width) * 4 .. } while (..);`.
//!
//! GCC moves an invariant sum out of a loop, so the target adds in front of it either way. But the source's sum is a pseudo of
//! the loop pass and the draft's a local of the user's: the pass counts it against the registers the other invariants
//! want, and the local is live from another point. KMC GCC 2.7.2 `-O2`, an image drawn in strips: 8056 -> 4890.
//!
//! Only an integer local set once, by a sum with a parameter or local that nothing sets behind it, and read in the loops behind it.
//! `code_motion` families move whole statements; none takes a sum apart. A rule can't: it needs every read of the local
//! and every set of the term.
use super::c_tree::{bin, bodies, bodies_mut, each, each_expr, map_body, read, rewritten, subst, uses, Func, Ty, E, S};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 121,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_sum_added_at_use";
const LIMIT: usize = 8;

type Text = Vec<char>;

/// How often the function sets `name`, steps it or takes its address.
fn sets(body: &[S], name: &str) -> usize {
    let it = |e: &E| matches!(e, E::Id(n) if n == name);
    let mut n = 0;
    each_expr(body, &mut |e| {
        n += usize::from(match e {
            E::Asg(_, x, _) | E::Post(_, x) | E::Un("++" | "--" | "&", x) => it(x),
            _ => false,
        })
    });
    n
}

fn integer(func: &Func, name: &str) -> bool {
    let plain = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && t.func.is_none() && matches!(t.base.as_str(), "s32" | "u32" | "int" | "s16" | "u16" | "s8" | "u8" | "long" | "short" | "unsigned" | "unsigned int");
    let mut found = func.params.iter().any(|v| v.name == name && plain(&v.ty));
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            found |= v.iter().any(|v| v.name == name && v.init.is_none() && plain(&v.ty));
        }
    });
    found
}

/// The sum a statement keeps, in a `do { } while (0)` of the search or not: the local, and the two terms.
fn sum(s: &S) -> Option<(&str, &E, &E)> {
    let s = match s {
        S::Do(one, E::Num(0, _)) if one.len() == 1 => &one[0],
        s => s,
    };
    let S::Expr(E::Asg("=", t, value)) = s else { return None };
    match (&**t, &**value) {
        (E::Id(t), E::Bin("+", a, b)) => Some((t, a, b)),
        _ => None,
    }
}

fn is_loop(s: &S) -> bool {
    match s {
        S::Do(_, E::Num(0, _)) => false,
        S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) => true,
        _ => false,
    }
}

fn reads(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| n += usize::from(matches!(e, E::Id(x) if x == name)));
    n
}

fn children(body: &[S], func: &Func, out: &mut Vec<Vec<S>>) {
    for (at, s) in body.iter().enumerate() {
        if let Some((t, a, b)) = sum(s) {
            let looped: usize = body[at + 1..].iter().filter(|s| is_loop(s)).map(|s| reads(std::slice::from_ref(s), t)).sum();
            // its set, and the loops' reads
            if looped > 0 && looped + 1 == reads(&func.body, t) && sets(&func.body, t) == 1 && integer(func, t) {
                for (term, rest, left) in [(a, b, true), (b, a, false)] {
                    let E::Id(name) = term else { continue };
                    let settled = integer(func, name) && sets(&body[at..], name) == 0 && (sets(&func.body, name) == 0 || sets(&func.body, name) == 1 && !func.params.iter().any(|p| p.name == *name));
                    if !settled || matches!(rest, E::Num(..)) || uses(rest, name) {
                        continue;
                    }
                    let by = if left { bin("+", term.clone(), E::Id(t.to_string())) } else { bin("+", E::Id(t.to_string()), term.clone()) };
                    let mut new = body.to_vec();
                    let mut behind = new.split_off(at + 1);
                    map_body(&mut behind, &mut |e| subst(e, t, &by));
                    let set = S::Expr(E::Asg("=", Box::new(E::Id(t.to_string())), Box::new(rest.clone())));
                    match &mut new[at] {
                        S::Do(one, _) => one[0] = set,
                        s => *s = set,
                    }
                    new.extend(behind);
                    out.push(new);
                }
            }
        }
        for (k, b) in bodies(s).into_iter().enumerate() {
            let mut inner = vec![];
            children(b, func, &mut inner);
            for i in inner {
                let mut new = body.to_vec();
                *bodies_mut(&mut new[at])[k] = i;
                out.push(new);
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((unit, func)) = read(source, &[], &name.iter().collect::<String>()) else { return vec![] };
    let mut out = vec![];
    children(&func.body, &func, &mut out);
    out.into_iter().take(LIMIT).map(|body| (cs(FAMILY), rewritten(source, &unit, &func, &body))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_sum_added_at_use.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(s32 x, s32 w, s32 n) {\n    s32 right;\n    s32 i;\n    right = x + (w << 10) / 3;\n    for (i = 0; i < n; i++) {\n        g(x * 4, right * 4);\n    }\n}\n";

    fn made(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|v| v.1.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn the_corner_is_added_in_the_loop() {
        let out = made(DRAFT);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("right = (w << 10) / 3; for (i = 0; i < n; i++) { g(x * 4, (x + right) * 4); }"), "{}", out[0]);
        // in a search's fence, the term on the right
        let out = made(&DRAFT.replace("right = x + (w << 10) / 3;", "do { right = (w << 10) / 3 + x; } while (0);"));
        assert!(out[0].contains("do { right = (w << 10) / 3; } while (0); for (i = 0; i < n; i++) { g(x * 4, (right + x) * 4); }"), "{}", out[0]);
    }

    #[test]
    fn a_term_that_changes_or_another_read_keeps_the_sum() {
        assert!(made(&DRAFT.replace("g(x * 4", "x++; g(x * 4")).is_empty());
        assert!(made(&DRAFT.replace("    }\n}\n", "    }\n    g(right, 0);\n}\n")).is_empty());
        assert!(made(&DRAFT.replace("g(x * 4, right * 4)", "right += 1")).is_empty());
        assert!(made(&DRAFT.replace("x + (w << 10) / 3", "x + 3")).is_empty());
        assert!(made(&DRAFT.replace("s32 right;", "u8 *right;")).is_empty());
    }
}
