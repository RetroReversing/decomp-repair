//! frame_locals_per_block: a stack array or address-taken local of the whole function, used in blocks the listing gives separate
//! stack places, is declared in each of them.
//!
//! ```text
//! f32 out[3];                                       if (a) {
//! if (a) { if (probe(out)) use(out[0]); }    ->         f32 out[3];
//! if (b) { if (probe(out)) use(out[1]); }               if (probe(out)) use(out[0]);
//!                                                   }
//!                                                   if (b) { f32 out[3]; .. }
//! ```
//!
//! GCC 2.7.2 gives each block's aggregate a slot of its own, so a frame larger than the draft's and calls that pass other
//! `$sp` offsets in a later block mean the source declared the local there. Offered only when the listing's calls show it:
//! each callee is called as often as the source calls it, and the `$sp` addresses formed for the calls of one block are none
//! of those formed for another's. Different places carry no value from one block to the next; each block names the local
//! first as a call's argument or as what it writes, and holds no label a jump could enter by.
//!
//! Why no rule: a rule's site cannot ask in which blocks a local's uses lie, nor insert into each of them.
use super::c_tree::{each, each_expr, kids, own, E, S, Var};
use super::draft_tree::{load_plain, render, Draft};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "frame_locals_per_block";
const ALONE: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 192,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
/// Where a block is: the statement and which of its bodies, from the function's body down.
type Path = Vec<(usize, usize)>;

fn bodies(s: &S) -> Vec<&Vec<S>> {
    super::c_tree::bodies(s)
}

/// The `$sp` offsets formed for each call, by callee, in the listing's order: everything since the call before, its delay slot
/// with it.
fn passed(asm: &str) -> BTreeMap<String, Vec<BTreeSet<String>>> {
    let code: Vec<&str> = asm.lines().filter_map(|l| l.split_once("*/").map(|x| x.1.trim()).filter(|c| !c.is_empty())).collect();
    let formed = |c: &str| -> Option<String> {
        let rest = c.strip_prefix("addiu")?;
        let mut p = rest.split(',').map(str::trim);
        let (to, base, k) = (p.next()?, p.next()?, p.next()?);
        (base == "$sp" && to != "$sp").then(|| k.to_string())
    };
    let mut out: BTreeMap<String, Vec<BTreeSet<String>>> = BTreeMap::new();
    let mut from = 0;
    for (i, c) in code.iter().enumerate() {
        if let Some(callee) = c.strip_prefix("jal ").map(str::trim) {
            let to = (i + 2).min(code.len());
            out.entry(callee.to_string()).or_default().push(code[from.min(to)..to].iter().filter_map(|c| formed(c)).collect());
            from = to;
        }
    }
    out
}

/// Each call's callee and arguments with the block it is in, in the order written.
fn calls<'a>(body: &'a [S], at: &mut Path, out: &mut Vec<(String, &'a [E], Path)>) {
    fn in_expr<'a>(e: &'a E, at: &Path, out: &mut Vec<(String, &'a [E], Path)>) {
        kids(e).into_iter().for_each(|k| in_expr(k, at, out));
        if let E::Call(f, args) = e {
            if let E::Id(n) = &**f {
                out.push((n.clone(), args, at.clone()));
            }
        }
    }
    for (i, s) in body.iter().enumerate() {
        own(s).into_iter().for_each(|e| in_expr(e, at, out));
        for (k, b) in bodies(s).into_iter().enumerate() {
            at.push((i, k));
            calls(b, at, out);
            at.pop();
        }
    }
}

/// The blocks whose own statements name `n`.
fn naming(body: &[S], n: &str, at: &mut Path, out: &mut Vec<Path>) {
    for (i, s) in body.iter().enumerate() {
        if own(s).into_iter().any(|e| super::c_tree::uses(e, n)) && out.last() != Some(at) {
            out.push(at.clone());
        }
        for (k, b) in bodies(s).into_iter().enumerate() {
            at.push((i, k));
            naming(b, n, at, out);
            at.pop();
        }
    }
}

fn shared(a: &[(usize, usize)], b: &[(usize, usize)]) -> usize {
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// The blocks to declare `n` in: below the deepest block that holds every use, one for each body of it that does.
fn homes(uses: &[Path]) -> Option<Vec<Path>> {
    let first = uses.first()?;
    let common = uses.iter().map(|u| shared(first, u)).min()?;
    let mut groups: BTreeMap<(usize, usize), Vec<&Path>> = BTreeMap::new();
    for u in uses {
        // a use in the common block itself keeps the declaration where it is
        groups.entry(*u.get(common)?).or_default().push(u);
    }
    (groups.len() > 1).then(|| {
        groups.values().map(|g| {
            let deep = g.iter().map(|u| shared(g[0], u)).min().unwrap_or(0);
            g[0][..deep].to_vec()
        }).collect()
    })
}

fn block<'a>(body: &'a mut Vec<S>, at: &[(usize, usize)]) -> &'a mut Vec<S> {
    match at.split_first() {
        None => body,
        Some((&(i, k), rest)) => block(super::c_tree::bodies_mut(&mut body[i]).remove(k), rest),
    }
}

/// The first mention in the block gives the local away or writes it: nothing it held before is read. Only an array's
/// name gives its address away; a scalar or record passed by name is read.
fn starts_fresh(body: &[S], n: &str, array: bool) -> bool {
    fn first(e: &E, n: &str, array: bool) -> Option<bool> {
        match e {
            E::Id(x) if x == n => Some(false),
            E::Call(_, args) if args.iter().any(|a| array && matches!(a, E::Id(x) if x == n) || matches!(a, E::Un("&", x) if **x == E::Id(n.to_string()))) => Some(true),
            E::Asg("=", a, v) => first(v, n, array).or_else(|| if **a == E::Id(n.to_string()) || matches!(&**a, E::Index(x, _) | E::Mem(x, _, false) if **x == E::Id(n.to_string())) { Some(true) } else { first(a, n, array) }),
            e => kids(e).into_iter().find_map(|k| first(k, n, array)),
        }
    }
    let mut found = None;
    each(body, &mut |s| {
        for e in own(s) {
            if found.is_none() {
                found = first(e, n, array);
            }
        }
    });
    found == Some(true)
}

fn wanted(v: &Var, d: &Draft) -> bool {
    if v.init.is_some() || !v.storage.is_empty() {
        return false;
    }
    let mut taken = false;
    each_expr(&d.body, &mut |e| taken |= matches!(e, E::Un("&", x) if **x == E::Id(v.name.clone())));
    !v.ty.dims.is_empty() || d.cx.unit.record(&v.ty).is_some() || taken
}

/// Whether `a` hands on where `v` lies: `&v`, `&v.m`, `&v[k]`, or an array's own name.
fn addresses(a: &E, v: &Var) -> bool {
    match a {
        E::Id(n) => *n == v.name && !v.ty.dims.is_empty(),
        E::Un("&", x) => super::c_tree::uses(x, &v.name),
        E::Cast(_, x) => addresses(x, v),
        E::Bin("+" | "-", x, y) => addresses(x, v) || addresses(y, v),
        _ => false,
    }
}

/// The homes of `v` when the listing shows its blocks apart.
fn separate(v: &Var, d: &mut Draft, listed: &BTreeMap<String, Vec<BTreeSet<String>>>) -> Option<Vec<Path>> {
    let mut uses = vec![];
    naming(&d.body, &v.name, &mut vec![], &mut uses);
    let homes = homes(&uses)?;
    for home in &homes {
        let b = block(&mut d.body, home);
        let mut jumped = false;
        each(b, &mut |s| jumped |= matches!(s, S::Label(_) | S::Case(_) | S::Default));
        if home.is_empty() || jumped || !starts_fresh(b, &v.name, !v.ty.dims.is_empty()) {
            return None;
        }
    }
    let mut all = vec![];
    calls(&d.body, &mut vec![], &mut all);
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut offsets: Vec<BTreeSet<&String>> = vec![BTreeSet::new(); homes.len()];
    for (callee, args, at) in &all {
        let k = count.entry(callee).or_default();
        let nth = *k;
        *k += 1;
        // only a call given the address shows where the local lies
        if !args.iter().any(|a| addresses(a, v)) {
            continue;
        }
        let home = homes.iter().position(|h| at.starts_with(h))?;
        let sites = listed.get(callee)?;
        if sites.len() != all.iter().filter(|c| c.0 == *callee).count() {
            return None;
        }
        offsets[home].extend(sites.get(nth)?);
    }
    let apart = offsets.iter().enumerate().all(|(i, a)| !a.is_empty() && offsets.iter().skip(i + 1).all(|b| a.is_disjoint(b)));
    apart.then_some(homes)
}

fn child(source: &[char], d: &mut Draft, above: &[(Var, Vec<Path>)]) -> Text {
    let (body, locals) = (d.body.clone(), d.locals.clone());
    let mut into: BTreeMap<Path, Vec<Var>> = BTreeMap::new();
    for (v, homes) in above {
        for h in homes {
            into.entry(h.clone()).or_default().push(v.clone());
        }
        d.locals.retain(|x| x.name != v.name);
    }
    // the deepest first, so the statement numbers of the paths above stay true
    for (at, vars) in into.into_iter().rev() {
        let b = block(&mut d.body, &at);
        b.splice(0..0, vars.into_iter().map(|v| S::Decl(vec![v])));
    }
    let out = render(source, d);
    d.body = body;
    d.locals = locals;
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(mut d) = load_plain(source, header, &n) else { return vec![] };
    let listed = passed(&listing);
    let locals = d.locals.clone();
    let mut found = vec![];
    for v in locals.iter().filter(|v| wanted(v, &d)).cloned().collect::<Vec<_>>() {
        if let Some(h) = separate(&v, &mut d, &listed) {
            found.push((v, h));
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let mut out = vec![child(source, &mut d, &found)];
    if found.len() > 1 {
        for one in found.iter().take(ALONE) {
            out.push(child(source, &mut d, std::slice::from_ref(one)));
        }
    }
    out.into_iter().filter(|m| m != source).map(|m| (cs(FAMILY), m)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "frame_locals_per_block.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "s32 probe(f32 *, s32 *);\nvoid use(f32);\nvoid step(s32 a, s32 b) {\n    f32 out[3];\n    s32 box;\n\n    if (a != 0) {\n        if (probe(out, &box) != 0) {\n            keep(out[0]);\n        }\n    }\n    if (b != 0) {\n        if (probe(out, &box) != 0) {\n            use(out[1]);\n        }\n    }\n}\n";

    fn listing(second: &str) -> String {
        format!("/* 0 80001000 0 */  addiu $a0, $sp, 0x20\n/* 4 80001004 0 */  jal probe\n/* 8 80001008 0 */  addiu $a1, $sp, 0x30\n/* C 8000100C 0 */  jal use\n/* 10 80001010 0 */  nop\n/* 14 80001014 0 */  addiu $a0, $sp, {second}\n/* 18 80001018 0 */  jal probe\n/* 1C 8000101C 0 */  addiu $a1, $sp, 0x48\n/* 20 80001020 0 */  jal use\n/* 24 80001024 0 */  nop\n")
    }

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("step"), &[], &cs(asm)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn blocks_with_places_of_their_own_declare_the_locals() {
        let out = all(DRAFT, &listing("0x38"));
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].matches("f32 out[3];").count(), 2, "{}", out[0]);
        assert_eq!(out[0].matches("s32 box;").count(), 2, "{}", out[0]);
        assert!(out[0].contains("if (a != 0) {\n        f32 out[3];") || out[0].contains("if (a != 0) {\n        s32 box;"), "{}", out[0]);
    }

    #[test]
    fn a_shared_place_or_a_value_read_first_keeps_them() {
        assert!(!all(DRAFT, &listing("0x20")).iter().any(|o| o.matches("f32 out[3];").count() > 1));
        // a scalar passed by value is read, not given away
        let by_value = DRAFT.replace("    if (b != 0) {\n", "    if (b != 0) {\n        use(box);\n");
        assert!(!all(&by_value, &listing("0x38")).iter().any(|o| o.matches("s32 box;").count() > 1));
        let read = DRAFT.replace("    if (b != 0) {\n", "    if (b != 0) {\n        use(out[2]);\n");
        assert!(!all(&read, &listing("0x38")).iter().any(|o| o.matches("f32 out[3];").count() > 1));
    }
}
