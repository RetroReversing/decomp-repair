//! Two values that are never wanted together written in one local, or one local's separate values given a local each,
//! whatever their types: a dead pointer holds a sibling arm's integer, two arms' own `right` become one, a flag local
//! takes a later byte.
//!
//! GCC 2.x and 3.0 allocate a C local as one pseudo. A value set and read in one block goes to local-alloc, which hands out r0
//! first; the same value in a local that another block also sets goes to global.c after every block-local one, and conflicts
//! with everything both values met. So a near miss whose rows are registers only often names the same values another way.
//! The families that merge locals (`disjoint_scalar_merge`, `sibling_block_locals`, `dead_scratch_reuse` and others) each
//! take one spelling, integers of one type mostly; this one asks `value_webs` which values clash and writes any of them.
//!
//! One move a child: a value into another local, every value of a local into another, a value given a local of its own, two
//! values that trade their locals, and, for a name declared in several blocks, all of those as one. A caller that composes children reaches the rest.
use super::never_true_arm::owners;
use super::value_webs::{explode, fits, Home, Webs};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "shared_value_local";
/// Children one pass offers; `moves` lists every one, for a search that has the time.
const LIMIT: usize = 40;

/// How many statements apart two values may be set that trade their locals.
const NEAR: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_value_local",
    families: &["shared_value_local"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// Every move, the likeliest first: values of the same type and near each other, then a pointer and a word, then splits.
/// The function's first, then those in its own static helpers.
pub fn moves(source: &[char], name: &[char]) -> Vec<Text> {
    owners(source, name).iter().flat_map(|owner| owned(source, owner)).collect()
}

fn owned(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(webs) = explode(source, name) else { return vec![] };
    let vars = &webs.written.vars;
    let of = |v: usize| -> Vec<usize> { (0..webs.home.len()).filter(|&w| webs.home[w] == v).collect() };
    let mut plans: Vec<(usize, BTreeMap<usize, Home>)> = vec![];
    // one name declared in several blocks: one local above them all
    for v in 0..vars.len() {
        let same: Vec<usize> = (0..vars.len()).filter(|&o| vars[o].name == vars[v].name && !vars[o].param).collect();
        if same.len() > 1 && same[0] == v {
            let all: Vec<usize> = same.iter().flat_map(|&o| of(o)).collect();
            plans.push((0, all.into_iter().map(|w| (w, Home::New(0))).collect()));
        }
    }
    for keep in 0..vars.len() {
        for gone in 0..vars.len() {
            if keep == gone || !fits(&vars[keep], &vars[gone]) {
                continue;
            }
            let values = of(gone);
            let kind = if vars[keep].spelled() == vars[gone].spelled() { 0 } else { 40 };
            let rank = |webs_: &[usize]| kind + distance(&webs, keep, webs_).min(39);
            if !vars[gone].param {
                plans.push((rank(&values), values.iter().map(|&w| (w, Home::Local(keep))).collect()));
            }
            if values.len() > 1 {
                for &w in &values {
                    plans.push((rank(&[w]) + 10, BTreeMap::from([(w, Home::Local(keep))])));
                }
            }
        }
    }
    for v in 0..vars.len() {
        let values = of(v);
        if values.len() > 1 && !vars[v].pinned {
            for &w in &values[1..] {
                plans.push((30, BTreeMap::from([(w, Home::New(0))])));
            }
        }
    }
    // two interchangeable locals that trade a value: which result of a run of calls goes into which
    let middle = |w: usize| webs.apart.of(w).filter_map(|m| webs.apart.step_at(m.0)).min().unwrap_or(0);
    for a in 0..webs.home.len() {
        for b in a + 1..webs.home.len() {
            let (x, y) = (webs.home[a], webs.home[b]);
            let near = middle(a).abs_diff(middle(b));
            if x == y || vars[x].spelled() != vars[y].spelled() || vars[x].pinned || vars[y].pinned || near > NEAR || of(x).len() + of(y).len() < 3 {
                continue;
            }
            plans.push((20 + near, BTreeMap::from([(a, Home::Local(y)), (b, Home::Local(x))])));
        }
    }
    plans.sort_by_key(|p| p.0);
    let mut out: Vec<Text> = vec![];
    for (_, plan) in plans {
        if let Some(text) = webs.rewrite(&plan) {
            if !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

/// How many statements lie between the nearest mentions of a local and of these values.
fn distance(webs: &Webs, keep: usize, values: &[usize]) -> usize {
    let steps = |at: usize| webs.written.step_at(at);
    let mine: Vec<usize> = webs.written.of(keep).filter_map(|m| steps(m.0)).collect();
    let theirs = values.iter().flat_map(|&w| webs.apart.of(w)).filter_map(|m| steps(m.0));
    theirs.flat_map(|a| mine.iter().map(move |&b| a.abs_diff(b))).min().unwrap_or(39)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    moves(source, name).into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_value_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        "shared_value_local.moves" => Some(list(&moves(&text(a[0]), &text(a[1])), |t| s(t))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        moves(&cs(source), &cs("f")).into_iter().map(|t| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_dead_pointer_takes_a_sibling_arms_word() {
        let out = all("void f(T *o) {\n    T *c;\n    s32 h;\n    c = o->next;\n    if (o->x) {\n        h = o->y << 8;\n        g(1);\n        g(h);\n    } else {\n        g(c->z);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("c = (T *) (o->y << 8);") && !t.contains("s32 h")), "{out:#?}");
    }

    #[test]
    fn arms_with_the_same_name_come_first_and_nothing_live_is_lost() {
        let out = all("s32 f(u8 *p, s32 n) {\n    s32 a = p[0];\n    if (n) {\n        s32 r = p[1];\n        return r + a;\n    } else {\n        s32 r = p[2];\n        return r - a;\n    }\n}\n");
        assert!(out[0].contains("s32 r_2;") && out[0].contains("r_2 = p[1];") && out[0].contains("r_2 = p[2];"), "{}", out[0]);
        assert!(out.iter().all(|t| t.contains("s32 a = p[0];")), "{out:#?}");
    }

    #[test]
    fn two_results_trade_their_locals() {
        let out = all("s32 f(void) {\n    s32 a, b;\n    a = one();\n    b = two();\n    if (a && b) return 1;\n    a = three();\n    b = four();\n    return a - b;\n}\n");
        assert!(out.iter().any(|t| t.contains("a = one();\n    b = two();") && t.contains("b = three();\n    a = four();\n    return b - a;")), "{out:#?}");
    }

    #[test]
    fn one_pass_is_bounded() {
        let many: String = (0..12).map(|k| format!("    s32 v{k};\n")).collect();
        let used: String = (0..12).map(|k| format!("    v{k} = g({k});\n    h(v{k});\n")).collect();
        let source = cs(&format!("void f(void) {{\n{many}{used}}}\n"));
        assert_eq!(variants(&source, &cs("f")).len(), LIMIT);
        assert_eq!(moves(&source, &cs("f")).len(), 132);
    }
}
