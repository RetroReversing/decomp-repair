//! row_table_from_offsets: a flat table read at one counter in stretches a fixed distance apart, as the rows it has.
//!
//! ```text
//! extern Edge edges[60];                          extern Edge edges[2][30];
//! cur = &edges[i];
//! a = cur->p;                                     a = edges[0][i].p;
//! b = cur[0x1E].p;                         ->     b = edges[1][i].p;
//! c = edges[i + 0x1F].p;                          c = edges[1][i + 1].p;
//! d = edges[i + 1].p;                             d = edges[0][i + 1].p;
//! ```
//!
//! m2c, and the passes that give its offsets a record, see one array and an index with a constant in it. GCC 2.x folds `i + 0x1E` into
//! the index's own sum; with rows the constant belongs to the address, and every row shares the pointer that walks with the counter. The
//! constants say how long a row is: they fall into groups that repeat at one distance, much further apart than the numbers of a group,
//! and a known length is a multiple of it. A pointer set once to an element of the table is written as that element.
//!
//! Why no rule: the row length comes from all the table's reads together, a pointer's among them, and the declaration, every read and the
//! pointer's own set change at once.
use super::c_tree::{bin, bodies_mut, each_expr, id, map_body, map_kids, num, Ty, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::loop_types::Lin;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "row_table_from_offsets";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn bare(e: &E) -> &E {
    if let E::Cast(t, a) = e {
        if t.ptr > 0 { return bare(a) }
    }
    e
}

/// The pointers set once to an element of `table`, with the element's index.
fn pointers(d: &Draft, table: &str, element: &Ty) -> BTreeMap<String, E> {
    let mut sets: BTreeMap<String, Vec<E>> = BTreeMap::new();
    each_expr(&d.body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().extend((*op == "=").then(|| (**v).clone()).into_iter().chain((*op != "=").then(|| num(0))));
            }
        }
        E::Post(_, a) | E::Un("++" | "--" | "&", a) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().extend([num(0), num(0)]);
            }
        }
        _ => {}
    });
    let mut out: BTreeMap<String, E> = BTreeMap::new();
    // a copy of such a pointer is one too
    for _ in 0..3 {
        for (n, v) in &sets {
            let typed = d.locals.iter().any(|l| l.name == *n && l.ty == element.pointer() && l.init.is_none());
            let [v] = &v[..] else { continue };
            let index = match bare(v) {
                E::Un("&", a) => match &**a {
                    E::Index(t, k) if **t == id(table) => Some((**k).clone()),
                    _ => None,
                },
                E::Id(p) => out.get(p).cloned(),
                _ => None,
            };
            if let (true, Some(k)) = (typed, index) {
                out.insert(n.clone(), k);
            }
        }
    }
    out
}

/// The index of the table's element an expression names, through the table or one of its pointers.
fn element_index(e: &E, table: &str, held: &BTreeMap<String, E>) -> Option<E> {
    match e {
        E::Index(t, k) => match &**t {
            E::Id(n) if n == table => Some((**k).clone()),
            E::Id(n) => held.get(n).map(|i| bin("+", i.clone(), (**k).clone())),
            _ => None,
        },
        E::Un("*", p) => match bare(p) {
            E::Id(n) => held.get(n).cloned(),
            _ => None,
        },
        _ => None,
    }
}

/// `table[k]` for each place an expression reads through a pointer of the table's.
fn direct(e: E, table: &str, held: &BTreeMap<String, E>) -> E {
    let e = match e {
        E::Mem(p, m, true) => match &*p {
            E::Id(n) if held.contains_key(n) => E::Mem(Box::new(E::Index(Box::new(id(table)), Box::new(held[n].clone()))), m, false),
            _ => E::Mem(p, m, true),
        },
        e => match element_index(&e, table, held) {
            Some(k) => E::Index(Box::new(id(table)), Box::new(k)),
            None => e,
        },
    };
    map_kids(e, &mut |x| direct(x, table, held))
}

fn drop_sets(list: &mut Vec<S>, held: &BTreeMap<String, E>) {
    list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if held.contains_key(n))));
    for s in list.iter_mut() {
        bodies_mut(s).into_iter().for_each(|b| drop_sets(b, held));
    }
}

/// How long a row is, from the constants the table is read at.
fn length(at: &BTreeSet<i64>, whole: i64) -> Option<i64> {
    let (first, last) = (*at.first()?, *at.last()?);
    // the numbers of the first group are close together: the row is the widest step to the next group's first
    let list: Vec<i64> = at.iter().copied().collect();
    let gap = list.windows(2).map(|w| w[1] - w[0]).max()?;
    let next = list.windows(2).find(|w| w[1] - w[0] == gap)?[1];
    (first == 0).then_some(())?;
    // the second group may start later than the first does
    (0..=3).map(|k| next - k).find(|&n| {
        let within = |c: &i64| c % n * 4 <= n;
        n >= 4 && at.iter().all(within) && last / n >= 1 && (whole <= 0 || whole % n == 0 && last < whole)
    })
}

/// Rewrites one table; its row length.
fn rows(d: &mut Draft, table: &str) -> Option<i64> {
    let ty = d.cx.unit.globals.get(table)?.clone();
    let [whole] = ty.dims[..] else { return None };
    if ty.func.is_some() || d.cx.vars.contains_key(table) {
        return None;
    }
    let element = ty.inner()?;
    let held = pointers(d, table, &element);
    let mut body = d.body.clone();
    drop_sets(&mut body, &held);
    map_body(&mut body, &mut |e| direct(e, table, &held));
    let (mut all, mut indexed, mut left) = (0, 0, false);
    let mut at: BTreeSet<i64> = BTreeSet::new();
    each_expr(&body, &mut |e| match e {
        E::Id(n) => {
            all += (n == table) as usize;
            left |= held.contains_key(n);
        }
        E::Index(t, k) if **t == id(table) => {
            let l = d.cx.lin(k);
            indexed += 1;
            left |= l.t.is_empty();
            at.insert(l.c);
        }
        _ => {}
    });
    if left || all != indexed || all < 3 {
        return None;
    }
    let n = length(&at, whole)?;
    fn put(e: E, table: &str, n: i64, d: &Draft) -> E {
        match map_kids(e, &mut |x| put(x, table, n, d)) {
            E::Index(t, k) if *t == id(table) => {
                let l = d.cx.lin(&k);
                let rest = Lin { t: l.t, c: l.c % n };
                E::Index(Box::new(E::Index(t, Box::new(num(l.c / n)))), Box::new(rest.show()))
            }
            e => e,
        }
    }
    map_body(&mut body, &mut |e| put(e, table, n, d));
    d.body = body;
    Some(n)
}

/// The source with `table` declared as rows of `n`.
fn declared(source: &[char], d: &Draft, table: &str, n: i64) -> Option<Text> {
    let top = d.cx.unit.tops.iter().find(|t| t.end <= d.func.start && matches!(&t.vars[..], [v] if v.name == table && v.init.is_none()))?;
    let mut ty = top.vars[0].ty.clone();
    let whole = *ty.dims.first()?;
    ty.dims = vec![if whole > 0 { whole / n } else { -1 }, n];
    let mut out = render(source, d);
    if out.get(top.start..top.end)? != source.get(top.start..top.end)? {
        return None;
    }
    let storage = if top.is_extern { "extern " } else { "" };
    out.splice(top.start..top.end, format!("{storage}{};", ty.declare(table)).chars());
    Some(out)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some(first) = load_plain(source, header, &name) else { return vec![] };
    let mut tables = BTreeSet::new();
    each_expr(&first.body, &mut |e| if let E::Id(n) = e {
        if first.cx.unit.globals.get(n).is_some_and(|t| t.dims.len() == 1) {
            tables.insert(n.clone());
        }
    });
    let mut out: Vec<(Text, Text)> = vec![];
    for t in tables {
        let Some(mut d) = load_plain(source, header, &name) else { continue };
        let Some(n) = rows(&mut d, &t) else { continue };
        out.extend(declared(source, &d, &t, n).map(|text| (cs(FAMILY), text)));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "row_table_from_offsets.variants" {
        return None;
    }
    if a.len() < 3 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "typedef struct { f32 x; f32 y; f32 w; } Edge;\nextern Edge edges[60];\nextern s32 gCount;\nvoid f(void) {\n    Edge *cur;\n    s32 i;\n    for (i = 0; i < gCount; i++) {\n        cur = (Edge *) (u8 *) &edges[i];\n        g(cur->x, cur[0x1E].x, edges[i + 0x1F].y, edges[i + 1].y);\n        if (cur->w > 0.0f) {\n            cur->w = 0.0f;\n        }\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn two_stretches_at_one_counter_are_two_rows() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 1);
        let one = &out[0];
        assert!(one.contains("extern Edge edges[2][30];") && one.contains("g(edges[0][i].x, edges[1][i].x, edges[1][i + 1].y, edges[0][i + 1].y);"), "{one}");
        assert!(one.contains("edges[0][i].w = 0.0f;") && !one.contains("cur"), "{one}");
        assert!(all(&DRAFT.replace("edges[60]", "edges[]"))[0].contains("extern Edge edges[][30];"));
    }

    #[test]
    fn neighbours_and_a_length_that_is_no_multiple_stay_one_row() {
        assert!(all(&DRAFT.replace("edges[60]", "edges[50]")).is_empty());
        assert!(all(&DRAFT.replace("0x1E]", "2]").replace("0x1F]", "3]")).is_empty());
        assert!(all(&DRAFT.replace("0x1F]", "0x2C]")).is_empty());
    }

    #[test]
    fn a_pointer_that_moves_stays_one_and_a_table_that_is_passed_on_stays_flat() {
        // only the table's own reads change
        let moved = all(&DRAFT.replace("if (cur->w", "cur++;\n        if (cur->w")).remove(0);
        assert!(moved.contains("&edges[0][i];") && moved.contains("cur[0x1E].x, edges[1][i + 1].y") && moved.contains("cur->w = 0.0f;"), "{moved}");
        assert!(all(&DRAFT.replace("if (cur->w", "g(edges);\n        if (cur->w")).is_empty());
    }
}
