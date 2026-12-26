//! float_roles_share_local: float locals of inner blocks, or a whole later run of them, held in locals whose lives are over.
//!
//! ```text
//! f32 t;                                         f32 t;
//! t = x * x + y * y;                             t = x * x + y * y;
//! if (t > r) return;                             if (t > r) return;
//! if (d < 0.0f) { f32 dd = d * d; .. }     ->    if (d < 0.0f) { t = d * d; .. }
//! while (..) { f32 u = 1.0f - s; .. }            while (..) { t = 1.0f - s; .. }
//! ```
//!
//! and, for vectors, `ox = p.x; oy = p.y; oz = p.z; .. v.x = q.x - ox; .. dx = a; dy = b; dz = c;` with the second run
//! `ox = a; oy = b; oz = c;`. One local is one pseudo: its references and its length over all the roles decide when it
//! is allocated and which register all of them get. One role at a time gains nothing or loses, since the roles left out
//! still take the register: every role a local can hold goes in one child, and a run of two to four goes whole.
//!
//! Lives are compared by `local_flow` on a copy of the function with every local at its head; a local read before it is
//! set, or whose address is taken, is left alone. `disjoint_local_merge_repairs` merges pairs of function-level locals.
//! Cases (SN GCC 2.8.1 -O2): a 253-instruction N64 spot light, a squared distance, a squared projection and a falloff:
//! 430 -> 0, where one of the two alone gives 15 and 330; and three deltas in the locals of the old components, 60 -> 0,
//! where one or two of them give 55 to 80.
use super::c_tree::{bodies_mut, each_expr, id, map_body, print, read, subst, Func, Ty, Var, E, S};
use super::{cs, local_flow, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "float_roles_share_local";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 98,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// A local under a name of its own.
#[derive(Clone)]
struct Local {
    name: String,
    was: String,
    ty: Ty,
    /// The number of the block it is declared in, 0 the function's own.
    block: usize,
    /// It has a plain declaration that could go.
    free: bool,
}

/// Gives every local of an inner block a name nothing else has; `out` gets every local in source order.
fn named(list: &mut Vec<S>, block: &mut usize, taken: &mut BTreeSet<String>, out: &mut Vec<Local>) {
    let here = *block;
    let mut mine: Vec<(String, String)> = vec![];
    for s in list.iter_mut() {
        if let S::Decl(vars) = s {
            for v in vars.iter_mut() {
                let was = v.name.clone();
                if here > 0 {
                    let mut k = 2;
                    while taken.contains(&format!("{was}_{k}")) {
                        k += 1;
                    }
                    v.name = format!("{was}_{k}");
                    taken.insert(v.name.clone());
                    mine.push((was.clone(), v.name.clone()));
                }
                out.push(Local { name: v.name.clone(), was, ty: v.ty.clone(), block: here, free: v.storage.is_empty() });
            }
            continue;
        }
        for b in bodies_mut(s) {
            *block += 1;
            named(b, block, taken, out);
        }
    }
    for (was, now) in mine {
        map_body(list, &mut |e| subst(e, &was, &id(&now)));
    }
}

/// The declarations of the locals `gone` names removed, their first values assigned below the block's declarations.
/// `None` when a later declaration of the same block reads one.
fn without(list: &mut Vec<S>, gone: &dyn Fn(&str) -> bool) -> Option<()> {
    let lead = list.iter().take_while(|s| matches!(s, S::Decl(_))).count();
    let mut sets: Vec<S> = vec![];
    let mut dropped: Vec<String> = vec![];
    for s in list[..lead].iter_mut() {
        let S::Decl(vars) = s else { unreachable!() };
        for v in std::mem::take(vars) {
            let mut late = false;
            if let Some(e) = &v.init {
                super::c_tree::walk(e, &mut |x| late |= matches!(x, E::Id(n) if dropped.contains(n)));
            }
            if gone(&v.name) {
                dropped.push(v.name.clone());
                if let Some(e) = v.init {
                    sets.push(S::Expr(E::Asg("=", Box::new(E::Id(v.name)), Box::new(e))));
                }
            } else if late {
                return None;
            } else {
                vars.push(v);
            }
        }
    }
    list.splice(lead..lead, sets);
    let mut bad = false;
    for s in list[lead..].iter_mut() {
        if let S::Decl(vars) = s {
            bad |= vars.iter().any(|v| gone(&v.name));
        }
        for b in bodies_mut(s) {
            without(b, gone)?;
        }
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    (!bad).then_some(())
}

fn printed(source: &[char], func: &Func, body: &[S]) -> Text {
    let mut text = String::new();
    print(body, 1, &mut text);
    let opening = (func.start..func.end).find(|&k| source[k] == '{').unwrap_or(func.start);
    let mut out = source[..=opening].to_vec();
    out.push('\n');
    out.extend(text.chars());
    out.push('}');
    out.extend_from_slice(&source[func.end..]);
    out
}

/// Runs of two to four assignments in a row to different locals, no value reading one of them.
fn runs(list: &[S], floats: &BTreeSet<String>, out: &mut Vec<Vec<String>>) {
    let mut run: Vec<String> = vec![];
    let mut close = |run: &mut Vec<String>| {
        if (2..=4).contains(&run.len()) {
            out.push(run.clone());
        }
        run.clear();
    };
    let mut inner = vec![];
    for s in list {
        let set = match s {
            S::Expr(E::Asg("=", to, _)) => match &**to {
                E::Id(n) if floats.contains(n) && !run.contains(n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        };
        match set {
            Some(n) => run.push(n),
            None => close(&mut run),
        }
        inner.extend(super::c_tree::bodies(s));
    }
    close(&mut run);
    for b in inner {
        runs(b, floats, out);
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let fname: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &fname) else { return vec![] };
    let mut taken: BTreeSet<String> = func.params.iter().map(|v| v.name.clone()).collect();
    let mut raw = false;
    super::c_tree::each(&func.body, &mut |s| match s {
        S::Raw(_) => raw = true,
        S::Decl(v) => taken.extend(v.iter().map(|v| v.name.clone())),
        _ => {}
    });
    each_expr(&func.body, &mut |e| {
        if let E::Id(n) = e {
            taken.insert(n.clone());
        }
    });
    if raw {
        return vec![];
    }
    let mut body = func.body.clone();
    let mut locals = vec![];
    named(&mut body, &mut 0, &mut taken, &mut locals);
    let names: BTreeMap<String, String> = locals.iter().filter(|l| l.block > 0).map(|l| (l.name.clone(), l.was.clone())).collect();
    let float = |t: &Ty| {
        let t = unit.plain(t);
        t.ptr == 0 && t.dims.is_empty() && t.is_float()
    };
    locals.retain(|l| l.free && float(&l.ty) && !l.ty.quals.contains("volatile"));
    if locals.len() < 2 {
        return vec![];
    }
    let floats: BTreeSet<String> = locals.iter().map(|l| l.name.clone()).collect();
    // the lives, on a copy with every float local at the head
    let mut flat = body.clone();
    if without(&mut flat, &|n| floats.contains(n)).is_none() {
        return vec![];
    }
    // `local_flow` reads integer locals; for who is alive where, the type says nothing
    let word = Ty { base: "s32".into(), ..Ty::default() };
    let head = |l: &Local| S::Decl(vec![Var { ty: word.clone(), name: l.name.clone(), init: None, storage: String::new() }]);
    flat.splice(0..0, locals.iter().map(head));
    let whole = printed(source, &func, &flat);
    let Some(flow) = local_flow::analyze(&whole, name, None, true).or_else(|| local_flow::analyze(&whole, name, None, false)) else { return vec![] };
    let known = |n: &str| flow.names.contains(&cs(n));
    let entry_live = |n: &str| flow.entry.and_then(|k| flow.nodes.get(k)).is_some_and(|x| x.live.contains(&cs(n)));
    locals.retain(|l| known(&l.name) && !entry_live(&l.name));
    let apart = |a: &str, b: &str| {
        let (a, b) = (cs(a), cs(b));
        flow.nodes.iter().all(|n| {
            let on = |x: &Text| n.live.contains(x) || n.defines.contains(x);
            // set in the statement that reads the other one last: one takes over from the other
            !(on(&a) && on(&b)) || !(n.live.contains(&a) && n.live.contains(&b)) && {
                let (old, new) = if n.live.contains(&a) { (&a, &b) } else { (&b, &a) };
                n.live.contains(old) && !n.defines.contains(old) && n.defines.contains(new) && n.successors.iter().all(|&s| !flow.nodes[s].live.contains(old))
            }
        })
    };
    let find = |n: &str| locals.iter().find(|l| l.name == n);
    let same = |a: &Local, b: &Local| unit.plain(&a.ty).base == unit.plain(&b.ty).base;
    let mut plans: Vec<BTreeMap<String, String>> = vec![];
    // a later run in the locals of an earlier one
    let mut found = vec![];
    runs(&flat, &floats, &mut found);
    for (k, second) in found.iter().enumerate() {
        for first in &found[..k] {
            let pairs: Vec<(&String, &String)> = second.iter().zip(first).collect();
            let fits = second.len() == first.len()
                && pairs.iter().all(|(b, a)| {
                    let (Some(x), Some(y)) = (find(b), find(a)) else { return false };
                    b != a && !first.contains(b) && same(x, y) && (y.block == 0 || y.block == x.block) && apart(a, b)
                });
            if fits {
                plans.push(pairs.iter().map(|(b, a)| (b.to_string(), a.to_string())).collect());
            }
        }
    }
    // every inner local a function-level one can hold, then one by one
    let mut single = vec![];
    for host in locals.iter().filter(|l| l.block == 0) {
        let mut held: Vec<&Local> = vec![];
        for l in locals.iter().filter(|l| l.block > 0 && same(l, host) && apart(&host.name, &l.name)) {
            if held.iter().all(|h| apart(&h.name, &l.name)) {
                held.push(l);
            }
        }
        // the roles it did hold, largest set first: one too many costs as much as one too few
        let few = held.len().min(4);
        for size in (2..=few).rev() {
            for mask in 0u32..1 << few {
                if mask.count_ones() as usize == size {
                    plans.push((0..few).filter(|k| mask & (1 << k) != 0).map(|k| (held[k].name.clone(), host.name.clone())).collect());
                }
            }
        }
        if held.len() > few {
            plans.push(held.iter().map(|l| (l.name.clone(), host.name.clone())).collect());
        }
        single.extend(held.iter().map(|l| BTreeMap::from([(l.name.clone(), host.name.clone())])));
    }
    plans.extend(single);
    let mut out: Vec<(Text, Text)> = vec![];
    for plan in plans {
        let mut made = body.clone();
        if without(&mut made, &|n| plan.contains_key(n)).is_none() {
            continue;
        }
        for (from, to) in &plan {
            map_body(&mut made, &mut |e| subst(e, from, &id(to)));
        }
        restored(&mut made, &names);
        let child = (cs(FAMILY), printed(source, &func, &made));
        if !out.contains(&child) {
            out.push(child);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// Inner locals back under their own names (`t_2` as `t`), where the block doesn't use that name for something else.
fn restored(list: &mut Vec<S>, names: &BTreeMap<String, String>) {
    let mut back: Vec<(String, String)> = vec![];
    for k in 0..list.len() {
        for b in bodies_mut(&mut list[k]) {
            restored(b, names);
            let mut used: BTreeSet<String> = BTreeSet::new();
            each_expr(b, &mut |e| {
                if let E::Id(n) = e {
                    used.insert(n.clone());
                }
            });
            back.clear();
            for s in b.iter_mut() {
                let S::Decl(vars) = s else { continue };
                for v in vars.iter_mut() {
                    let Some(was) = names.get(&v.name).filter(|w| !used.contains(*w)) else { continue };
                    back.push((v.name.clone(), was.clone()));
                    used.insert(was.clone());
                    v.name = was.clone();
                }
            }
            for (now, was) in &back {
                map_body(b, &mut |e| subst(e, now, &id(was)));
            }
        }
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "float_roles_share_local.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const LAMP: &str = "void f(f32 x, f32 y, f32 r, s32 n) {\n    f32 t;\n    f32 keep;\n\n    keep = y;\n    t = x * x;\n    if (t > r) {\n        return;\n    }\n    if (y < 0.0f) {\n        f32 dd = y * y;\n        if (dd > r) {\n            return;\n        }\n    }\n    while (n--) {\n        s32 k = n;\n        f32 t = 1.0f - keep;\n        t *= r;\n        g(t, k);\n    }\n}\n";

    #[test]
    fn one_local_holds_every_role() {
        let out = all(LAMP);
        assert!(out[0].contains("        t = y * y;\n        if (t > r) {"), "{}", out[0]);
        assert!(out[0].contains("        s32 k = n;\n        t = 1.0f - keep;\n        t *= r;\n        g(t, k);"), "{}", out[0]);
        assert_eq!(out[0].matches("f32 t;").count(), 1);
        // nothing takes the local that lives on
        assert!(out.iter().all(|t| !t.contains("keep = y * y") && !t.contains("keep = 1.0f")), "{out:#?}");
        // one role alone: the other block's `t` is another local again
        assert!(out.iter().any(|t| t.contains("        f32 t = 1.0f - keep;") && t.contains("t = y * y;")), "{out:#?}");
    }

    #[test]
    fn a_run_goes_whole_into_an_earlier_run() {
        let source = "void f(f32 *p, f32 *q) {\n    f32 ox;\n    f32 oy;\n    f32 dx;\n    f32 dy;\n\n    ox = p[0];\n    oy = p[1];\n    q[0] = q[0] - ox;\n    q[1] = q[1] - oy;\n    dx = p[2];\n    dy = p[3];\n    g(dx, dy);\n}\n";
        let out = all(source);
        assert!(out[0].contains("    ox = p[2];\n    oy = p[3];\n    g(ox, oy);") && !out[0].contains("dx"), "{}", out[0]);
        assert!(all(&source.replace("g(dx, dy);", "g(dx, dy, oy);")).is_empty());
    }
}
