//! unread_store_frame_vectors: values a target stores in its frame and never loads are members of local vectors.
//!
//! ```text
//! f32 sp[7]; f32 t0; f32 t1;                      Vec3f vec10; Vec3f vec20; Vec3f vec30;
//! sp[0] = p->x; sp[2] = p->z;                     vec20.x = p->x; vec20.z = p->z;
//! sp[4] = q->x; sp[6] = q->z;                ->   vec30.x = q->x; vec30.z = q->z;
//! t0 = sp[4] - sp[0]; t1 = sp[6] - sp[2];         vec10.x = vec30.x - vec20.x; vec10.z = vec30.z - vec20.z;
//! if (t0 != 0.0f || t1 != 0.0f) f(t1, t0);        if (vec10.x != 0.0f || vec10.z != 0.0f) f(vec10.z, vec10.x);
//! g(&sp[0]);                                      g(&vec20.x);
//! ```
//!
//! GCC never deletes a store to a local that lives in memory, and a record of three floats does. m2c sees `swc1 $f12,
//! 0x10($sp)` that nothing loads and leaves it out, so the draft has a register's worth of the vector and the frame is
//! short of it: the target's own stores say which. Each store of a float register is paired with the draft's assignment to
//! the local m2c named after that register (`temp_fa0_2`), in order, by what computed the value and by the slots its operands
//! came from. The draft's own frame array and `sp18` scalars go to the same vectors by their offsets, and all of the frame
//! is one child: one vector alone leaves the others out of place.
//!
//! Children: the vectors with the values m2c carried in temporaries read from their members, and with the temporaries kept.
//! Each is offered only where the draft with one plain local for each member does what the draft does on made-up memories
//! (`typed_record_loops::Checked`): what is left is where those locals are kept.
//!
//! Why no rule: which local is which member is in the target's stores, paired with the whole function's assignments.
use super::c_tree::{bodies_mut, each, each_expr, id, kids, map_body, map_kids, num, own, un, Ty, Var, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::hand_found_support::{instructions, memory, number};
use super::loop_tree::pure;
use super::record_layout::stack_offset;
use super::typed_record_loops::Checked;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "unread_store_frame_vectors";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 188,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// A float register put in the frame.
#[derive(Clone, Debug)]
struct Store {
    /// `fa0`, as m2c's names have it.
    register: String,
    at: i64,
    /// What computed the value, and the slots its operands were last stored in.
    how: How,
    from: Vec<Option<i64>>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    Converted,
    Read,
    Sum(&'static str),
    Other,
}

struct Frame {
    width: i64,
    stores: Vec<Store>,
    loaded: BTreeSet<i64>,
    named: BTreeSet<i64>,
}

fn how(op: &str) -> How {
    match op.split('.').next().unwrap_or("") {
        "cvt" if op.ends_with(".w") => How::Converted,
        "lwc1" | "ldc1" => How::Read,
        "sub" => How::Sum("-"),
        "add" => How::Sum("+"),
        "mul" => How::Sum("*"),
        "div" => How::Sum("/"),
        _ => How::Other,
    }
}

/// The float stores, loads and addresses of the target's frame, for values of `width` bytes.
fn frame(asm: &[char], width: i64) -> Frame {
    let mut f = Frame { width, stores: vec![], loaded: BTreeSet::new(), named: BTreeSet::new() };
    let text = |t: &[char]| t.iter().collect::<String>();
    // what is in each float register, and the float a word register is a copy of
    let mut held: BTreeMap<String, (How, Vec<Option<i64>>, Option<i64>)> = BTreeMap::new();
    let mut moved: BTreeMap<String, String> = BTreeMap::new();
    let (store, load) = if width == 8 { ("sdc1", "ldc1") } else { ("swc1", "lwc1") };
    for (op, args) in instructions(asm) {
        let op = text(&op);
        let a: Vec<String> = args.iter().map(|x| text(x).trim_start_matches('$').to_string()).collect();
        let slot = args.last().and_then(|x| memory(x).ok().flatten()).filter(|m| text(&m.1) == "$sp").map(|m| m.0 as i64);
        if let (Some(at), [r, _]) = (slot, &a[..]) {
            let float = if op == store { Some(r.clone()) } else if op == "sw" && width == 4 { moved.get(r).cloned() } else { None };
            if let Some(r) = float {
                let h = held.entry(r.clone()).or_insert((How::Other, vec![], None));
                h.2 = Some(at);
                f.stores.push(Store { register: r, at, how: h.0, from: h.1.clone() });
                continue;
            }
            if op.starts_with('l') {
                f.loaded.insert(at);
            }
        }
        if let ("addiu", [_, b, _]) = (op.as_str(), &a[..]) {
            if let (true, Ok(k)) = (b == "sp", number(&args[2])) {
                f.named.insert(k as i64);
            }
        }
        if op == "mfc1" && a.len() == 2 {
            moved.insert(a[0].clone(), a[1].clone());
            continue;
        }
        let Some(to) = a.first() else { continue };
        moved.remove(to);
        let made = op == load || op.contains('.') && !op.starts_with("c.") || op == "mtc1";
        if op.starts_with("jal") {
            held.clear();
        } else if op == "mtc1" {
            held.insert(a[1].clone(), (How::Other, vec![], None));
        } else if made {
            let from = a[1..].iter().map(|r| held.get(r).and_then(|h| h.2)).collect();
            held.insert(to.clone(), (how(&op), from, None));
        }
    }
    f
}

impl Frame {
    /// The vectors: where each starts. Three places in a row, the first and one more stored, apart from the next vector,
    /// one of them at least never loaded.
    fn vectors(&self) -> Vec<i64> {
        let w = self.width;
        let all: BTreeSet<i64> = self.stores.iter().map(|s| s.at).collect();
        let own = |k: i64| all.contains(&k) && !self.saved(k);
        let mut out: Vec<i64> = vec![];
        for &k in &all {
            let clear = out.last().map_or(true, |p| p + 3 * w <= k);
            let n = (0..3).filter(|i| own(k + i * w)).count();
            if clear && own(k) && k % 8 == 0 && n > 1 && (w == 8 || !own(k + 3 * w)) {
                out.push(k);
            }
        }
        out
    }
    /// A register the function saves for its caller: stored once and loaded.
    fn saved(&self, k: i64) -> bool {
        self.loaded.contains(&k) && self.stores.iter().filter(|s| s.at == k).all(|s| s.how == How::Other)
    }
}

/// The value's own kind, without casts that change nothing.
fn made(e: &E, d: &Draft) -> (How, Vec<E>) {
    match e {
        E::Cast(t, a) if t.is_float() => {
            let from = d.cx.ty(a);
            if from.is_some_and(|t| t.is_float()) { made(a, d) } else { (How::Converted, vec![]) }
        }
        E::Bin(op @ ("-" | "+" | "*" | "/"), a, b) => (How::Sum(op), vec![(**a).clone(), (**b).clone()]),
        E::Un("*", _) | E::Index(..) | E::Mem(..) => (How::Read, vec![]),
        _ => (How::Other, vec![]),
    }
}

/// The register m2c named a local after: `fa0` of `temp_fa0_2`.
fn register(n: &str) -> Option<&str> {
    n.strip_prefix("temp_").or_else(|| n.strip_prefix("var_"))?.split('_').next()
}

struct Plan {
    /// Where each local, or element of the draft's frame array, is.
    at: BTreeMap<String, i64>,
    arrays: BTreeMap<String, i64>,
    vectors: Vec<i64>,
    width: i64,
    base: &'static str,
}

const PARTS: [&str; 3] = ["x", "y", "z"];

impl Plan {
    fn member(&self, k: i64) -> Option<E> {
        let v = self.vectors.iter().find(|v| (**v..**v + 3 * self.width).contains(&k))?;
        ((k - v) % self.width == 0).then(|| E::Mem(Box::new(id(&name(*v))), PARTS[((k - v) / self.width) as usize].into(), false))
    }
    fn element(&self, e: &E) -> Option<i64> {
        match e {
            E::Index(a, n) => match (&**a, &**n) {
                (E::Id(a), E::Num(n, _)) => self.arrays.get(a).map(|k| k + n * self.width),
                _ => None,
            },
            E::Id(n) => self.at.get(n).copied(),
            _ => None,
        }
    }
    fn put(&self, e: E) -> E {
        if let Some(m) = self.element(&e).and_then(|k| self.member(k)) {
            return m;
        }
        match e {
            E::Id(n) if self.arrays.contains_key(&n) => self.member(self.arrays[&n]).map_or(E::Id(n), |m| un("&", m)),
            e => map_kids(e, &mut |k| self.put(k)),
        }
    }
}

fn name(k: i64) -> String {
    format!("vec{k:X}")
}

/// Whether the draft's array is only ever read and written at constant places, or handed over whole.
fn fixed(d: &Draft, n: &str) -> bool {
    fn go(e: &E, n: &str, good: &mut bool) {
        match e {
            E::Index(a, k) if **a == id(n) => *good &= matches!(**k, E::Num(..)),
            E::Un("*" | "sizeof", a) if **a == id(n) => *good = false,
            E::Bin(_, a, b) if **a == id(n) || **b == id(n) => *good = false,
            e => kids(e).into_iter().for_each(|k| go(k, n, good)),
        }
    }
    let mut good = true;
    each(&d.body, &mut |s| own(s).into_iter().for_each(|e| go(e, n, &mut good)));
    good
}

fn plan(d: &Draft, f: &Frame) -> Option<Plan> {
    let base = if f.width == 8 { "f64" } else { "f32" };
    let vectors = f.vectors();
    if vectors.is_empty() {
        return None;
    }
    let mut p = Plan { at: BTreeMap::new(), arrays: BTreeMap::new(), vectors, width: f.width, base };
    let float = |v: &&Var| d.cx.unit.plain(&Ty { dims: vec![], ..v.ty.clone() }) == Ty::of(base) && v.storage.is_empty();
    // the draft's frame arrays, where the target stores what the draft puts in each element as often
    for v in d.locals.iter().filter(float).filter(|v| v.ty.dims.len() == 1) {
        let mut count: BTreeMap<i64, usize> = BTreeMap::new();
        each_expr(&d.body, &mut |e| if let E::Asg("=", a, _) = e {
            if let E::Index(x, n) = &**a {
                if let (true, E::Num(n, _)) = (**x == id(&v.name), &**n) {
                    *count.entry(*n).or_default() += 1;
                }
            }
        });
        let fits = |k: i64| count.iter().all(|(n, c)| f.stores.iter().filter(|s| s.at == k + n * f.width).count() == *c);
        // (a place whose address the target takes before one it only stores to)
        let mut places: Vec<i64> = f.named.iter().copied().filter(|k| fits(*k)).collect();
        if places.is_empty() {
            places = p.vectors.iter().copied().filter(|k| fits(*k)).collect();
        }
        let at = match (stack_offset(&v.name), &places[..]) {
            (Some(k), all) if all.contains(&k) => k,
            (_, [one]) => *one,
            _ => return None,
        };
    let whole = count.keys().all(|n| p.member(at + n * f.width).is_some());
        if count.is_empty() || !whole || !fixed(d, &v.name) {
            return None;
        }
        p.arrays.insert(v.name.clone(), at);
    }
    // `sp18`: its own name says where
    for v in d.locals.iter().filter(float).filter(|v| v.ty.dims.is_empty()) {
        if let Some(k) = stack_offset(&v.name).filter(|k| p.member(*k).is_some() && f.stores.iter().any(|s| s.at == *k)) {
            p.at.insert(v.name.clone(), k);
        }
    }
    let known: BTreeSet<i64> = {
        let mut known: BTreeSet<i64> = p.at.values().copied().collect();
        each_expr(&d.body, &mut |e| known.extend(p.element(e)));
        known
    };
    // the slot a local's value is also put in
    let mut copied: BTreeMap<String, i64> = BTreeMap::new();
    let mut sets: Vec<(String, How, Vec<E>)> = vec![];
    each(&d.body, &mut |s| if let S::Expr(E::Asg("=", a, v)) = s {
        if let (Some(k), E::Id(n)) = (p.element(a), &**v) {
            copied.insert(n.clone(), k);
        }
        if let E::Id(n) = &**a {
            if d.locals.iter().filter(float).any(|v| v.name == *n && v.ty.dims.is_empty()) && !p.at.contains_key(n) {
                let (how, from) = made(v, d);
                sets.push((n.clone(), how, from));
            }
        }
    });
    let mut next: BTreeMap<&str, usize> = BTreeMap::new();
    let unread: Vec<&Store> = f.stores.iter().filter(|s| p.member(s.at).is_some() && !known.contains(&s.at) && s.how != How::Other).collect();
    for s in unread {
        let from = next.entry(&s.register).or_default();
        let slot = |e: &E| match e {
            E::Id(n) => copied.get(n).or(p.at.get(n)).copied(),
            e => p.element(e),
        };
        let fits = |(n, how, of): &(String, How, Vec<E>)| {
            let same = of.len() != s.from.len() || of.iter().zip(&s.from).all(|(a, b)| slot(a).zip(*b).map_or(true, |(a, b)| a == b));
            register(n) == Some(s.register.as_str()) && *how == s.how && same
        };
        let Some(k) = (*from..sets.len()).find(|&k| fits(&sets[k])) else { return None };
        *from = k + 1;
        if p.at.get(&sets[k].0).is_some_and(|x| *x != s.at) {
            return None;
        }
        p.at.insert(sets[k].0.clone(), s.at);
    }
    // every vector must have something in it, and one member the draft kept in a register
    let filled = |v: &i64| p.at.values().chain(&known).any(|k| (*v..*v + 3 * f.width).contains(k));
    let fresh = p.at.keys().any(|n| stack_offset(n).is_none());
    (fresh && p.vectors.iter().all(filled)).then_some(p)
}

/// `t = E; sp[4] = t;` with `t` set only there: the member is set, and `t` read from it.
fn carried(d: &Draft, p: &Plan) -> BTreeMap<String, i64> {
    let mut sets: BTreeMap<String, usize> = BTreeMap::new();
    let mut to: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    each_expr(&d.body, &mut |e| match e {
        E::Asg(_, a, v) => {
            if let E::Id(n) = &**a {
                *sets.entry(n.clone()).or_default() += 1;
            }
            if let (Some(k), E::Id(n)) = (p.element(a), &**v) {
                to.entry(n.clone()).or_default().push(k);
            }
        }
        E::Un("&", a) => if let E::Id(n) = &**a {
            *sets.entry(n.clone()).or_default() += 2;
        },
        _ => {}
    });
    to.into_iter().filter(|(n, k)| k.len() == 1 && sets.get(n) == Some(&1) && d.locals.iter().any(|v| v.name == *n && v.ty.is_float()) && !p.at.contains_key(n)).map(|(n, k)| (n, k[0])).collect()
}

fn no_copies(list: &mut Vec<S>) {
    list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, v)) if a == v && pure(a)));
    list.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(no_copies));
}

/// The draft with each value in one place: what m2c kept in registers in a plain local for each member, what a temporary
/// carried read from the draft's own frame array.
fn in_places(source: &[char], mut d: Draft, p: &Plan, carry: bool) -> Text {
    let mut by: BTreeMap<String, E> = BTreeMap::new();
    let mut made: BTreeMap<String, i64> = BTreeMap::new();
    for (n, k) in p.at.iter().filter(|(n, _)| stack_offset(n).is_none()) {
        made.insert(format!("{}_{:X}", name(*k), k), *k);
        by.insert(n.clone(), id(&format!("{}_{:X}", name(*k), k)));
    }
    if carry {
        let kept = |k: i64| {
            let scalar = p.at.iter().find(|(n, at)| **at == k && stack_offset(n).is_some()).map(|(n, _)| id(n));
            let element = || p.arrays.iter().filter(|(_, at)| (k - **at) % p.width == 0 && k >= **at).max_by_key(|x| x.1).map(|(n, at)| E::Index(Box::new(id(n)), Box::new(num((k - at) / p.width))));
            scalar.or_else(element)
        };
        by.extend(carried(&d, p).into_iter().filter_map(|(n, k)| Some((n, kept(k)?))));
    }
    fn put(e: E, by: &BTreeMap<String, E>) -> E {
        match e {
            E::Id(n) if by.contains_key(&n) => by[&n].clone(),
            e => map_kids(e, &mut |k| put(k, by)),
        }
    }
    map_body(&mut d.body, &mut |e| put(e, &by));
    no_copies(&mut d.body);
    d.locals.extend(made.into_keys().map(|n| Var { ty: Ty::of(p.base), name: n, init: None, storage: String::new() }));
    render(source, &d)
}

fn written(source: &[char], mut d: Draft, p: &Plan, carry: bool) -> Text {
    let mut at = p.at.clone();
    if carry {
        at.extend(carried(&d, p));
    }
    let p = Plan { at, arrays: p.arrays.clone(), vectors: p.vectors.clone(), ..*p };
    map_body(&mut d.body, &mut |e| p.put(e));
    // `&(&vec20.x)` where the draft wrote `&sp`
    fn plain(e: E) -> E {
        match map_kids(e, &mut plain) {
            E::Un("&", a) if matches!(*a, E::Un("&", _)) => *a,
            e => e,
        }
    }
    map_body(&mut d.body, &mut plain);
    no_copies(&mut d.body);
    let kind = if p.width == 8 { "Vec3FrameD" } else { "Vec3FrameF" };
    d.above.push(format!("typedef struct {{\n    {0} x;\n    {0} y;\n    {0} z;\n}} {kind};", p.base));
    d.locals.retain(|v| !p.arrays.contains_key(&v.name));
    let vectors = p.vectors.iter().map(|k| Var { ty: Ty::of(kind), name: name(*k), init: None, storage: String::new() });
    d.locals.splice(0..0, vectors);
    render(source, &d)
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(d) = load_plain(source, header, &n) else { return vec![] };
    if source.windows(9).any(|w| w.iter().collect::<String>() == "Vec3Frame") {
        return vec![];
    }
    let mut out = vec![];
    for width in [4, 8] {
        let Some(p) = plan(&d, &frame(asm, width)) else { continue };
        let Some(on) = Checked::new(&render(source, &d), header, &n, &listing) else { return vec![] };
        for carry in [true, false] {
            let Some(own) = load_plain(source, header, &n) else { continue };
            if !on.agrees(&in_places(source, own, &p, carry), header, &listing) {
                continue;
            }
            let Some(own) = load_plain(source, header, &n) else { continue };
            let made = written(source, own, &p, carry);
            if !out.iter().any(|(_, t)| *t == made) {
                out.push((cs(FAMILY), made));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "unread_store_frame_vectors.variants" {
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

    const DRAFT: &str = "void turn(f32, f32);\nvoid aim(f32 *);\n\nvoid f(f32 *arg0, f32 *arg1) {\n    f32 sp[7];\n    f32 temp_fa0;\n    f32 temp_fa1;\n    f32 temp_fv0;\n    f32 temp_fv1;\n\n    temp_fv1 = arg0[0];\n    sp[0] = temp_fv1;\n    sp[2] = arg0[2];\n    temp_fv0 = arg1[0];\n    sp[4] = temp_fv0;\n    temp_fa1 = temp_fv0 - temp_fv1;\n    sp[6] = arg1[2];\n    temp_fa0 = sp[6] - sp[2];\n    if ((temp_fa0 != 0.0f) || (temp_fa1 != 0.0f)) {\n        turn(temp_fa0, temp_fa1);\n    }\n    aim(&sp[0]);\n}\n";
    const ASM: &str = "lwc1 $fv1, 0x0($a0)\nswc1 $fv1, 0x20($sp)\nlwc1 $ft0, 0x8($a0)\nswc1 $ft0, 0x28($sp)\nlwc1 $fv0, 0x0($a1)\nswc1 $fv0, 0x30($sp)\nsub.s $fa1, $fv0, $fv1\nlwc1 $fv0, 0x8($a1)\nswc1 $fv0, 0x38($sp)\nsub.s $fa0, $fv0, $ft0\nswc1 $fa1, 0x10($sp)\nswc1 $fa0, 0x18($sp)\njal turn\nnop\njal aim\naddiu $a0, $sp, 0x20\njr $ra\nnop\n";

    fn all(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(asm)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn values_the_target_stores_and_never_loads_are_members() {
        let out = all(DRAFT, ASM);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("Vec3FrameF vec10;\n    Vec3FrameF vec20;\n    Vec3FrameF vec30;"), "{}", out[0]);
        assert!(out[0].contains("vec10.x = vec30.x - vec20.x;") && out[0].contains("vec10.z = vec30.z - vec20.z;"), "{}", out[0]);
        assert!(out[0].contains("turn(vec10.z, vec10.x);") && out[0].contains("aim(&vec20.x);") && !out[0].contains("temp_"), "{}", out[0]);
        assert!(out[1].contains("vec10.x = temp_fv0 - temp_fv1;"), "{}", out[1]);
    }

    #[test]
    fn a_slot_that_is_loaded_or_walked_makes_no_vector() {
        // the frame has no third vector: nothing is missing from the draft
        assert!(all(DRAFT, &ASM.replace("swc1 $fa1, 0x10($sp)\nswc1 $fa0, 0x18($sp)\n", "")).is_empty());
        // an array read by a counter is one array
        assert!(all(&DRAFT.replace("aim(&sp[0]);", "aim(&sp[0]); turn(sp[(s32) arg0[1]], 0.0f);"), ASM).is_empty());
        // the value stored is no difference the draft has
        assert!(all(DRAFT, &ASM.replace("sub.s $fa1, $fv0, $fv1", "add.s $fa1, $fv0, $fv1")).is_empty());
    }

    #[test]
    fn two_values_alive_at_once_are_not_one_member() {
        let two = DRAFT.replace("    aim(&sp[0]);\n", "    temp_fa0_2 = sp[4] - sp[0];\n    aim(&sp[0]);\n    turn(temp_fa0, temp_fa0_2);\n").replace("    f32 temp_fa1;\n", "    f32 temp_fa1;\n    f32 temp_fa0_2;\n");
        let asm = ASM.replace("jal aim\n", "sub.s $fa0, $fv0, $fv1\nswc1 $fa0, 0x18($sp)\njal aim\n");
        assert!(all(&two, &asm).is_empty());
    }
}
