//! Rust-only repair: the statements that work on one place, as one `static __inline__` function that takes it.
//!
//! ```c
//! if (scaled) {                                      static __inline__ void f_place(f32 (*w)[4], f32 scale) {
//!     f32 (*w)[4] = o->nodes[i].world;                   w[0][0] *= scale; w[1][1] *= scale; w[2][2] *= scale;
//!     w[0][0] *= scale; w[1][1] *= scale; ...        }
//! }                                                  if (scaled) { f_place(o->nodes[i].world, scale); }
//! ```
//!
//! or, with no pointer, a run of stores to members of one place (`o->nodes[i].world[0][0] *= scale; ...`). GCC copies an
//! inline function's arguments into registers of their own before its body; the text written out forms the address where it
//! is first read and shares the caller's registers. An N64 game's matrix function (SN GCC 2.8.1): 705 to 205, then a shipped
//! rule 0.
//!
//! Rule capability considered: a rule prepends fixed text; this writes a function from the statements it takes, its
//! parameters every local they read, declared as the function declares those.
use super::c_tree::{bodies, bodies_mut, each, each_expr, id, map_body, map_kids, print, read, rewritten, show, walk, Ty, Unit, Var, E, S};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "place_run_inline",
    families: &["place_run_inline"],
    needs: &["source", "name", "header", "flags"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "place_run_inline";
const PARAMS: usize = 6;
const STATEMENTS: usize = 3;
const CHILDREN: usize = 4;

type Types = BTreeMap<String, Ty>;

fn quiet(e: &E) -> bool {
    let mut quiet = true;
    walk(e, &mut |x| quiet &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) | E::Str(_) | E::Init(_)));
    quiet
}

fn count(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| n += usize::from(matches!(e, E::Id(x) if x == name)));
    n
}

fn type_of(unit: &Unit, types: &Types, e: &E) -> Option<Ty> {
    match e {
        E::Id(n) => types.get(n).or_else(|| unit.globals.get(n)).cloned(),
        E::Index(a, _) | E::Un("*", a) => {
            let t = type_of(unit, types, a)?;
            if t.func.is_none() { unit.plain(&t).inner() } else { None }
        }
        E::Mem(a, m, arrow) => {
            let t = type_of(unit, types, a)?;
            let t = if *arrow { t.inner()? } else { t };
            unit.record(&t)?.members.iter().find(|x| x.name == *m).map(|x| x.ty.clone())
        }
        E::Cast(t, _) => Some(t.clone()),
        _ => None,
    }
}

/// The places an expression goes through on its way to what it names, the whole of it first.
fn through(e: &E) -> Vec<&E> {
    let mut out = vec![e];
    let mut at = e;
    while let E::Index(a, _) | E::Mem(a, ..) = at {
        at = a;
        out.push(at);
    }
    out
}

/// A local or a cast of one is in a register as it stands: handing it over compiles to the same code (66 of 66 judged).
fn held_already(e: &E) -> bool {
    match e {
        E::Cast(_, a) => held_already(a),
        e => matches!(e, E::Id(_)),
    }
}

/// What a statement stores to.
fn target(s: &S) -> Option<&E> {
    match s {
        S::Expr(E::Asg(_, a, _)) => Some(a),
        S::Expr(E::Post(_, a) | E::Un("++" | "--", a)) => Some(a),
        _ => None,
    }
}

fn swapped(e: E, place: &E, by: &E, pointer: bool) -> E {
    match e {
        E::Mem(a, m, false) if pointer && *a == *place => E::Mem(Box::new(by.clone()), m, true),
        e if e == *place => {
            if pointer { E::Un("*", Box::new(by.clone())) } else { by.clone() }
        }
        e => map_kids(e, &mut |k| swapped(k, place, by, pointer)),
    }
}

/// Whether nothing in the statements leaves them or can't move into another function.
fn stays(body: &[S], depth: usize) -> bool {
    body.iter().all(|s| match s {
        S::Return(_) | S::Goto(_) | S::Label(_) | S::Raw(_) => false,
        S::Break | S::Continue => depth > 0,
        S::Decl(vars) => vars.iter().all(|v| v.storage.is_empty()),
        S::Switch(_, b) | S::Loop(b) | S::While(_, b) | S::Do(b, _) | S::For(_, _, _, b) => stays(b, depth + 1),
        s => bodies(s).into_iter().all(|b| stays(b, depth)),
    })
}

struct Site {
    list: Vec<usize>,
    from: usize,
    to: usize,
    /// The parameter for the place, what the call gives it, and the statements reading it.
    param: Ty,
    label: String,
    gives: E,
    run: Vec<S>,
}

struct Scan<'a> {
    unit: &'a Unit,
    types: &'a Types,
    spare: String,
    out: Vec<Site>,
}

impl Scan<'_> {
    /// `T *w = place;` and all that follows it in its block.
    fn pointer(&mut self, body: &[S], path: &[usize]) {
        for (k, s) in body.iter().enumerate() {
            let S::Decl(vars) = s else { continue };
            let [Var { ty, name, init: Some(init), storage }] = vars.as_slice() else { continue };
            let run = &body[k + 1..];
            if ty.ptr != 1 || !ty.dims.is_empty() || !storage.is_empty() || !quiet(init) || matches!(init, E::Num(..)) || run.len() < STATEMENTS {
                continue;
            }
            if !run.iter().all(|s| count(std::slice::from_ref(s), name) > 0) {
                continue;
            }
            self.out.push(Site { list: path.to_vec(), from: k, to: body.len(), param: ty.clone(), label: name.clone(), gives: init.clone(), run: run.to_vec() });
        }
    }

    /// A run of stores that all go through one place no local names.
    fn place(&mut self, body: &[S], path: &[usize]) {
        let mut k = 0;
        while k < body.len() {
            let mut best: Option<(usize, &E)> = None;
            for place in target(&body[k]).map(through).unwrap_or_default().into_iter().skip(1) {
                if held_already(place) || !quiet(place) {
                    continue;
                }
                let end = body[k..].iter().take_while(|s| target(s).is_some_and(|t| through(t).into_iter().skip(1).any(|p| p == place))).count();
                if end >= STATEMENTS && best.is_none_or(|(n, _)| end > n) {
                    best = Some((end, place));
                }
            }
            let Some((n, place)) = best else {
                k += 1;
                continue;
            };
            if let Some(ty) = type_of(self.unit, self.types, place) {
                let by = id(&self.spare);
                let row = !ty.dims.is_empty();
                let held = ty.is_ptr() || row;
                let mut run = body[k..k + n].to_vec();
                map_body(&mut run, &mut |e| swapped(e, place, &by, !held));
                let gives = if held { place.clone() } else { E::Un("&", Box::new(place.clone())) };
                let param = if held { ty } else { ty.pointer() };
                self.out.push(Site { list: path.to_vec(), from: k, to: k + n, param, label: self.spare.clone(), gives, run });
            }
            k += n;
        }
    }

    fn all(&mut self, body: &[S], path: &mut Vec<usize>) {
        self.pointer(body, path);
        self.place(body, path);
        for (k, s) in body.iter().enumerate() {
            for (which, inner) in bodies(s).into_iter().enumerate() {
                path.extend([k, which]);
                self.all(inner, path);
                path.truncate(path.len() - 2);
            }
        }
    }
}

fn list_at<'a>(body: &'a mut Vec<S>, path: &[usize]) -> &'a mut Vec<S> {
    match path {
        [k, which, rest @ ..] => list_at(bodies_mut(&mut body[*k]).swap_remove(*which), rest),
        _ => body,
    }
}

fn without(body: &mut Vec<S>, gone: &BTreeSet<String>) {
    for s in body.iter_mut() {
        if let S::Decl(vars) = s {
            vars.retain(|v| !gone.contains(&v.name));
        }
        for b in bodies_mut(s) {
            without(b, gone);
        }
    }
    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

/// The locals the statements store to, and those whose address they or anything else takes.
fn marked(body: &[S], types: &Types) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut set, mut taken) = (BTreeSet::new(), BTreeSet::new());
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => {
            if let Some(E::Id(n)) = through(a).last() {
                // (a member of a record held in a local is the local's)
                if matches!(**a, E::Id(_)) || types.get(n).is_some_and(|t| t.dims.is_empty() && t.ptr == 0) {
                    set.insert(n.clone());
                }
            }
        }
        E::Un("&", a) => {
            if let E::Id(n) = &**a {
                taken.insert(n.clone());
            }
        }
        _ => {}
    });
    (set, taken)
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[String]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    // IDO's C front end has no inline functions.
    if flags.iter().any(|f| f == "-non_shared" || f == "-Xcpluscomm" || f.starts_with("-Wab,")) {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &name) else {
        return vec![];
    };
    if !unit.local.is_empty() {
        return vec![];
    }
    let mut types: Types = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let (mut twice, mut plain) = (BTreeSet::new(), BTreeSet::new());
    each(&func.body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars.iter().filter(|v| v.storage != "extern") {
                if types.insert(v.name.clone(), v.ty.clone()).is_some() {
                    twice.insert(v.name.clone());
                }
                if v.init.is_none() && v.storage.is_empty() {
                    plain.insert(v.name.clone());
                }
            }
        }
    });
    let whole: String = source.iter().collect();
    let unused = |word: &str| {
        let mut word = word.to_string();
        while whole.contains(&word) {
            word.push('_');
        }
        word
    };
    let label = unused(&format!("{name}_place"));
    let mut scan = Scan { unit: &unit, types: &types, spare: unused("place"), out: vec![] };
    scan.all(&func.body, &mut vec![]);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for site in scan.out {
        if out.len() == CHILDREN {
            break;
        }
        if !stays(&site.run, 0) {
            continue;
        }
        let mut inside = BTreeSet::new();
        each(&site.run, &mut |s| {
            if let S::Decl(vars) = s {
                inside.extend(vars.iter().map(|v| v.name.clone()));
            }
        });
        let (set, taken) = marked(&site.run, &types);
        // `(void *) &w`: the pointer itself stays the function's
        if set.contains(&site.label) || taken.contains(&site.label) {
            continue;
        }
        let mut names: Vec<String> = vec![];
        each_expr(&site.run, &mut |e| {
            if let E::Id(n) = e {
                if types.contains_key(n) && *n != site.label && !inside.contains(n) && !names.contains(n) {
                    names.push(n.clone());
                }
            }
        });
        // What the place is found by must not change on the way.
        let mut moved = false;
        walk(&site.gives, &mut |e| moved |= matches!(e, E::Id(n) if set.contains(n)));
        if moved || names.iter().any(|n| twice.contains(n)) || inside.iter().any(|n| twice.contains(n)) {
            continue;
        }
        let own: BTreeSet<String> = names
            .iter()
            .filter(|n| (set.contains(*n) || taken.contains(*n)) && plain.contains(*n) && count(&func.body, n) == count(&site.run, n))
            .cloned()
            .collect();
        let given: Vec<&String> = names.iter().filter(|n| !own.contains(*n)).collect();
        if given.len() + 1 > PARAMS || given.iter().any(|n| set.contains(*n) || taken.contains(*n) || types[*n].quals.contains("volatile")) {
            continue;
        }
        let mut head = vec![site.param.declare(&site.label)];
        head.extend(given.iter().map(|n| types[*n].declare(n)));
        let mut inner: Vec<S> =
            own.iter().map(|n| S::Decl(vec![Var { ty: types[n].clone(), name: n.clone(), init: None, storage: String::new() }])).collect();
        inner.extend(site.run.iter().cloned());
        let mut text = format!("static __inline__ void {label}({}) {{\n", head.join(", "));
        print(&inner, 1, &mut text);
        text.push_str("}\n\n");
        let mut args = vec![site.gives.clone()];
        args.extend(given.iter().map(|n| id(n)));
        let mut body = func.body.clone();
        list_at(&mut body, &site.list).splice(site.from..site.to, [S::Expr(E::Call(Box::new(id(&label)), args))]);
        without(&mut body, &own);
        let after = rewritten(source, &unit, &func, &body);
        let mut child = after[..func.start].to_vec();
        child.extend(text.chars());
        child.extend_from_slice(&after[func.start..]);
        debug_assert!(!show(&site.gives).is_empty());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "place_run_inline.variants" => {
            let flags: Vec<String> = a.get(3).map(|f| items(f).into_iter().map(|w| text(w).into_iter().collect()).collect()).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str = "typedef struct { f32 mtx[4][4]; s32 on; } Part;\ntypedef struct { s32 n; Part *parts; } Body;\n";

    fn children(body: &str) -> Vec<String> {
        let source = format!("{HEAD}{body}");
        variants(&cs(&source), &cs("f"), &[], &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const BLOCK: &str = "void f(Body *b, s32 i, f32 k) {\n    if (k != 0.0f) {\n        f32 (*w)[4] = b->parts[i].mtx;\n        w[0][0] *= k;\n        w[1][1] *= k;\n        w[2][2] = w[0][0] + k;\n    }\n}\n";

    #[test]
    fn a_block_on_its_pointer_is_a_function() {
        let out = children(BLOCK);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("static __inline__ void f_place(f32 (*w)[4], f32 k) {\n    w[0][0] *= k;"), "{}", out[0]);
        assert!(out[0].contains("if (k != 0.0f) {\n        f_place(b->parts[i].mtx, k);\n    }"), "{}", out[0]);
    }

    #[test]
    fn stores_through_one_place_are_a_function() {
        let out = children("void f(Body *b, s32 i, f32 k) {\n    f32 t;\n    b->n = 1;\n    b->parts[i].mtx[0][0] = k;\n    b->parts[i].mtx[1][1] = k;\n    b->parts[i].on = 1;\n}\n");
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("f_place(Part *place, f32 k) {\n    place->mtx[0][0] = k;\n    place->mtx[1][1] = k;\n    place->on = 1;\n}"), "{}", out[0]);
        assert!(out[0].contains("b->n = 1;\n    f_place(&b->parts[i], k);\n"), "{}", out[0]);
    }

    #[test]
    fn what_the_run_changes_for_others_keeps_it() {
        assert!(children(&BLOCK.replace("w[1][1] *= k;", "w[1][1] *= k; i++;")).len() == 0);
        assert!(children(&BLOCK.replace("w[1][1] *= k;", "if (w[1][1] < k) return;")).is_empty());
        assert!(children(&BLOCK.replace("w[1][1] *= k;", "w++;")).is_empty());
        assert!(children(&BLOCK.replace("        w[2][2] = w[0][0] + k;\n", "")).is_empty());
        // a local's own members, through a cast too: the same code
        assert!(children("void f(u8 *b) {\n    ((Part *) b)->on = 1;\n    ((Part *) b)->on = 2;\n    ((Part *) b)->on = 3;\n}\n").is_empty());
        // IDO has no inline functions
        let source = format!("{HEAD}{BLOCK}");
        assert!(variants(&cs(&source), &cs("f"), &[], &["-non_shared".to_string()]).is_empty());
    }
}
