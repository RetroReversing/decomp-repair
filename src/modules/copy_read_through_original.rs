//! Uses of a copy made through what it was copied from: `o = self; ... o->m` as `self->m`, and `v = &self->m; ... *v` as `self->m`.
//!
//! A copy both names of which are used is two pseudos, and which uses go through which decides how much each weighs in GCC's global
//! allocation. cse writes the older name for the newer one only inside an extended block, so past a join the source's own choice
//! stays. Offered for every use of a copy together, then statement by statement. A store to the original that nobody reads any
//! more (a parameter set again for another value, then never used) is dropped when it stands between.
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{re, slice, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "copy_read_through_original";
const LIMIT: usize = 24;
/// Statements of one copy offered one at a time.
const SINGLE: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "copy_read_through_original",
    families: &["copy_read_through_original"],
    needs: &["source", "name"],
    order: 189,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// The steps that can run after step `from`, itself included when a loop leads back to it.
fn after(l: &Locals, from: usize) -> BTreeSet<usize> {
    let mut seen = BTreeSet::new();
    let mut todo = l.steps[from].next.clone();
    while let Some(k) = todo.pop() {
        if seen.insert(k) {
            todo.extend(&l.steps[k].next);
        }
    }
    seen
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let whole = re(&format!(r"\s*(?:({IDENT})|&\s*({IDENT})\s*->\s*({IDENT}))\s*\Z"));
    let store = re(&format!(r"{IDENT}\s*=\s*([^;=(]|\([\w\s]+\**\s*\))*;\Z"));
    let mut out: Vec<(usize, Text)> = vec![];
    for (x, v) in l.vars.iter().enumerate() {
        let sets: Vec<usize> = (0..l.steps.len()).filter(|&k| l.steps[k].writes.contains(&x)).collect();
        // set once, by its initialiser or by a statement
        let (at, step) = match (v.init, &sets[..]) {
            (Some(i), []) => (i, l.step_at(i.0)),
            (Some(i), [one]) if l.steps[*one].span.0 <= i.0 && i.1 <= l.steps[*one].span.1 => (i, Some(*one)),
            (None, [one]) => {
                let span = l.steps[*one].span;
                let Some(m) = re(&format!(r"({IDENT})\s*=(?!=)")).match_at(clean, span.0) else { continue };
                if l.known(&clean[m[2].unwrap()..m[3].unwrap()], span.0) != Some(x) || clean[span.1 - 1] != ';' {
                    continue;
                }
                ((m[1].unwrap(), span.1 - 1), Some(*one))
            }
            _ => continue,
        };
        let Some(step) = step.filter(|_| !v.pinned && !v.param) else { continue };
        let Some(m) = whole.match_at(slice(clean, 0, at.1), at.0) else { continue };
        let (s, e) = m[2].zip(m[3]).or(m[4].zip(m[5])).unwrap();
        let Some(y) = l.known(&clean[s..e], s) else { continue };
        let member = m[6].zip(m[7]).map(|(s, e)| clean[s..e].iter().collect::<String>());
        if y == x || l.vars[y].pinned || member.is_none() && l.vars[y].spelled() != v.spelled() {
            continue;
        }
        let reached = after(&l, step);
        let mut dead: Vec<Edit> = vec![];
        let mut kept = true;
        for &k in reached.iter().filter(|&&k| l.steps[k].writes.contains(&y)) {
            let span = l.steps[k].span;
            kept &= !l.steps[k].live_out.contains(&y) && l.steps[k].writes.len() == 1 && store.match_at(slice(clean, 0, span.1), span.0).is_some();
            dead.push((span.0, span.1, cs(";")));
        }
        if !kept {
            continue;
        }
        let me: String = l.vars[y].name.iter().collect();
        // (statement, edit) of each use
        let mut uses: Vec<(usize, Edit)> = vec![];
        for (s, e) in l.of(x).filter(|u| u.0 > at.1) {
            let Some(k) = l.step_at(s).filter(|k| reached.contains(k)) else { continue };
            // the name must mean the original there, and no dropped store may hold the use
            if l.known(&l.vars[y].name, s) != Some(y) || dead.iter().any(|d| d.0 <= s && s < d.1) {
                continue;
            }
            let before = (0..s).rev().find(|&n| !py_isspace(clean[n])).unwrap_or(0);
            let next = (e..clean.len()).find(|&n| !py_isspace(clean[n])).unwrap_or(e);
            let whole = match &member {
                None => (s, e, cs(&me)),
                // `*v` as a load, not `a * v`
                Some(m) if clean[before] == '*' && (0..before).rev().find(|&n| !py_isspace(clean[n])).is_some_and(|n| !(clean[n].is_alphanumeric() || matches!(clean[n], '_' | ')' | ']'))) && !matches!(clean[next], '[' | '-' | '.') => (before, e, cs(&format!("{me}->{m}"))),
                Some(m) if matches!(clean[before], '(' | ',' | '=') && matches!(clean[next], ')' | ',' | ';') => (s, e, cs(&format!("&{me}->{m}"))),
                _ => continue,
            };
            uses.push((k, whole));
        }
        if uses.is_empty() {
            continue;
        }
        let write = |some: Vec<Edit>| edit(source, &[some, dead.clone()].concat());
        out.push((0, write(uses.iter().map(|u| u.1.clone()).collect())));
        let mut steps: Vec<usize> = uses.iter().map(|u| u.0).collect();
        steps.dedup();
        if steps.len() > 1 {
            for (n, k) in steps.iter().take(SINGLE).enumerate() {
                out.push((1 + n, write(uses.iter().filter(|u| u.0 == *k).map(|u| u.1.clone()).collect())));
            }
        }
    }
    out.sort_by_key(|o| o.0);
    out.into_iter().take(LIMIT).map(|o| (cs(FAMILY), o.1)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_read_through_original.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn a_copys_uses_go_through_the_original_past_a_dead_store() {
        let out = all("void f(T *p, u8 *q) {\n    T *o;\n    o = p;\n    g(o->a);\n    p = (T *) q;\n    o->b = 1;\n}\n");
        assert!(out[0].contains("o = p;\n    g(p->a);\n    ;\n    p->b = 1;"), "{}", out[0]);
        assert!(out.iter().any(|t| t.contains("g(p->a);\n    ;\n    o->b = 1;")), "{out:#?}");
    }

    #[test]
    fn an_address_copys_loads_are_the_member() {
        let out = all("void f(T *p, s32 n) {\n    u8 *v = &p->m;\n    n = n * *v;\n    h(v);\n}\n");
        assert!(out[0].contains("n = n * p->m;\n    h(&p->m);"), "{}", out[0]);
    }

    #[test]
    fn an_original_that_gets_another_value_keeps_the_copy() {
        assert!(all("void f(T *p) {\n    T *o;\n    o = p;\n    p = p->next;\n    g(o->a, p);\n}\n").is_empty());
        assert!(all("void f(T *p) {\n    T *o;\n    while (p) {\n        o = p;\n        p = p->next;\n        g(o->a);\n    }\n}\n").is_empty());
    }
}
