//! Rust-only repair: a value looked up, replaced by a call's under a guard and adjusted, as one `static __inline__` function.
//!
//! ```c
//! top = o->body->top; h = o->ground;                 static __inline__ s16 f_value(Obj *o, s16 x, s16 z) {
//! if (top - h > 85.0f) {                                 f32 top; s16 h; s16 result;
//!     h = floorAt((s16) x, (s16) z, top);                top = o->body->top; h = o->ground;
//! }                                                      if (top - h > 85.0f) { result = floorAt(x, z, top); } else { result = h; }
//! y = h + 3;                                             result = result + 3;
//!                                                        return result;
//!                                                    }
//!                                                    y = f_value(o, x, z);
//! ```
//!
//! GCC 2.7.2 copies an inline function's narrow parameters into registers of their own before its body, and its result once more
//! after it; the text written out does neither. An N64 game's shadow drawer (KMC GCC 2.7.2): 2940 to 1745
//! with the two coordinates declared as narrow as the call reads them, 2910 without.
//!
//! Rule capability considered: a rule prepends fixed text; this writes a function from what the site matched, its parameters
//! declared with the types the function gives those locals, and asks where else each local is read.
use super::c_tree::{each, each_expr, id, map_kids, print, read, rewritten, walk, Ty, Unit, Var, E, S};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_value_inline",
    families: &["guarded_value_inline"],
    needs: &["source", "name", "header", "flags"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guarded_value_inline";
const PARAMS: usize = 5;
const SITES: usize = 3;

type Types = BTreeMap<String, Ty>;

fn small(t: &Ty) -> bool {
    t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "s16" | "u16" | "s8" | "u8")
}

fn whole(t: &Ty) -> bool {
    t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "s32" | "u32" | "int" | "s16" | "u16" | "s8" | "u8")
}

fn quiet(e: &E) -> bool {
    let mut quiet = true;
    walk(e, &mut |x| quiet &= !matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _) | E::Str(_) | E::Init(_)));
    quiet
}

/// `x = e;`: the local and what it gets.
fn set(s: &S) -> Option<(&String, &E)> {
    match s {
        S::Expr(E::Asg("=", a, b)) => match &**a {
            E::Id(n) => Some((n, &**b)),
            _ => None,
        },
        _ => None,
    }
}

fn count(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |e| n += usize::from(matches!(e, E::Id(x) if x == name)));
    n
}

/// The locals an expression reads, each once, in the order it does.
fn reads(body: &[S], types: &Types) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            if types.contains_key(n) && !out.contains(n) {
                out.push(n.clone());
            }
        }
    });
    out
}

/// The narrow type every read of `name` in the run casts it to.
fn cast_to(run: &[S], name: &str) -> Option<Ty> {
    let mut casts: Vec<Ty> = vec![];
    each_expr(run, &mut |e| {
        if let E::Cast(t, a) = e {
            if small(t) && matches!(&**a, E::Id(n) if n == name) {
                casts.push(t.clone());
            }
        }
    });
    let first = casts.first()?.clone();
    (casts.len() == count(run, name) && casts.iter().all(|t| *t == first)).then_some(first)
}

fn uncast(e: E, narrow: &Types) -> E {
    match e {
        E::Cast(t, a) if matches!(&*a, E::Id(n) if narrow.get(n) == Some(&t)) => *a,
        e => map_kids(e, &mut |k| uncast(k, narrow)),
    }
}

/// The type of what is stored to, where the text says it.
fn stored(unit: &Unit, types: &Types, e: &E) -> Option<Ty> {
    let named = |n: &String| types.get(n).or_else(|| unit.globals.get(n)).cloned();
    match e {
        E::Id(n) => named(n),
        E::Un("*", a) => match &**a {
            E::Cast(t, _) => t.inner(),
            E::Id(n) => named(n)?.inner(),
            _ => None,
        },
        E::Mem(a, m, _) => {
            let base = match &**a {
                E::Id(n) => named(n)?,
                E::Cast(t, _) => t.clone(),
                E::Index(b, _) => match &**b {
                    E::Id(n) => named(n)?.inner()?,
                    _ => return None,
                },
                _ => return None,
            };
            let base = unit.plain(&base).base;
            Some(unit.records.get(&base)?.members.iter().find(|x| x.name == *m)?.ty.clone())
        }
        _ => None,
    }
}

/// Whether `e` reads `name` only as a term of a sum, whose low half is all that is kept.
fn term(e: &E, name: &str) -> bool {
    match e {
        E::Id(_) | E::Num(..) => true,
        E::Bin("+" | "-", a, b) => term(a, name) && term(b, name),
        e => {
            let mut used = false;
            walk(e, &mut |x| used |= matches!(x, E::Id(n) if n == name));
            !used
        }
    }
}

/// Whether the local can be declared `t`: every read of it is cast to that or ends in a halfword or byte store of a sum.
fn narrows(unit: &Unit, types: &Types, body: &[S], name: &str, t: &Ty) -> bool {
    let bits = |t: &Ty| if t.base.ends_with("16") { 16 } else { 8 };
    let (mut fine, mut all) = (0, 0);
    each_expr(body, &mut |e| match e {
        E::Id(n) if n == name => all += 1,
        E::Cast(k, a) if small(k) && bits(k) <= bits(t) && matches!(&**a, E::Id(n) if n == name) => fine += 1,
        E::Asg("=", a, b) => {
            if matches!(&**a, E::Id(n) if n == name) {
                fine += 1;
            } else if stored(unit, types, a).is_some_and(|k| small(&unit.plain(&k)) && bits(&unit.plain(&k)) <= bits(t)) && term(b, name) {
                walk(b, &mut |x| fine += usize::from(matches!(x, E::Id(n) if n == name)));
            }
        }
        _ => {}
    });
    all > 0 && fine == all
}

struct Site {
    list: Vec<usize>,
    from: usize,
    guard: usize,
}

/// The guards of one call that replace a local's value, by the path of the list each is in.
fn sites(body: &[S], path: &mut Vec<usize>, out: &mut Vec<Site>) {
    for (k, s) in body.iter().enumerate() {
        if let S::If(c, then, other) = s {
            if let ([one], true, true) = (then.as_slice(), other.is_empty(), quiet(c)) {
                let called = |e: &E| match e {
                    E::Call(f, args) => matches!(&**f, E::Id(_)) && args.iter().all(quiet),
                    _ => false,
                };
                if set(one).is_some_and(|(_, e)| called(e) || matches!(e, E::Cast(_, a) if called(a))) {
                    let mut from = k;
                    while from > 0 && set(&body[from - 1]).is_some_and(|(_, e)| quiet(e)) {
                        from -= 1;
                    }
                    out.push(Site { list: path.clone(), from, guard: k });
                }
            }
        }
        for (which, inner) in super::c_tree::bodies(s).into_iter().enumerate() {
            path.extend([k, which]);
            sites(inner, path, out);
            path.truncate(path.len() - 2);
        }
    }
}

fn list_at<'a>(body: &'a mut Vec<S>, path: &[usize]) -> &'a mut Vec<S> {
    match path {
        [k, which, rest @ ..] => list_at(super::c_tree::bodies_mut(&mut body[*k]).swap_remove(*which), rest),
        _ => body,
    }
}

fn declared(ty: &Ty, name: &str) -> S {
    S::Decl(vec![Var { ty: ty.clone(), name: name.to_string(), init: None, storage: String::new() }])
}

fn without(body: &mut Vec<S>, gone: &[String]) {
    for s in body.iter_mut() {
        if let S::Decl(vars) = s {
            vars.retain(|v| !gone.contains(&v.name));
        }
        for b in super::c_tree::bodies_mut(s) {
            without(b, gone);
        }
    }
    body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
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
    let mut plain: Vec<String> = vec![];
    let mut twice = false;
    each(&func.body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars.iter().filter(|v| v.storage != "extern") {
                twice |= types.insert(v.name.clone(), v.ty.clone()).is_some();
                if v.init.is_none() && v.storage != "static" && v.ty.dims.is_empty() && !v.ty.quals.contains("volatile") {
                    plain.push(v.name.clone());
                }
            }
        }
    });
    let whole_text: String = source.iter().collect();
    if twice || types.contains_key("result") {
        return vec![];
    }
    let mut taken: Vec<String> = vec![];
    each_expr(&func.body, &mut |e| {
        if let E::Un("&", a) = e {
            if let E::Id(n) = &**a {
                taken.push(n.clone());
            }
        }
    });
    let mut found = vec![];
    sites(&func.body, &mut vec![], &mut found);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for site in found.into_iter().take(SITES) {
        let mut body = func.body.clone();
        let list = list_at(&mut body, &site.list).clone();
        let S::If(cond, then, _) = &list[site.guard] else {
            continue;
        };
        let Some((value, called)) = set(&then[0]) else {
            continue;
        };
        if !plain.contains(value) || !whole(&types[value]) || taken.contains(value) {
            continue;
        }
        // The run starts where every local it sets, but the value, is its own.
        let own = |from: usize| {
            list[from..site.guard].iter().all(|s| {
                let x = set(s).unwrap().0;
                x == value || plain.contains(x) && !taken.contains(x) && count(&func.body, x) == count(&list[from..=site.guard], x)
            })
        };
        let Some(from) = (site.from..site.guard).find(|f| own(*f)) else {
            continue;
        };
        let run = &list[from..=site.guard];
        if !run[..run.len() - 1].iter().any(|s| set(s).unwrap().0 == value) {
            continue;
        }
        let mut sets: Vec<String> = vec![];
        for s in &run[..run.len() - 1] {
            let (x, e) = set(s).unwrap();
            // (what it had before is no value of the function's)
            let mut before = false;
            walk(e, &mut |k| before |= matches!(k, E::Id(n) if (n == x || n == value) && !sets.contains(n)));
            if before {
                sets.clear();
                break;
            }
            if !sets.contains(x) {
                sets.push(x.clone());
            }
        }
        let params: Vec<String> = reads(run, &types).into_iter().filter(|n| !sets.contains(n)).collect();
        if sets.is_empty() || params.len() > PARAMS || params.iter().any(|p| !types[p].dims.is_empty() || types[p].func.is_some() || taken.contains(p)) {
            continue;
        }
        let after = count(&func.body, value) - count(run, value);
        // `y = h + 3;`, the one other read of the value
        let adjusted = list.get(site.guard + 1).and_then(set).filter(|(y, e)| {
            *y != value && types.get(*y).is_some_and(whole) && quiet(e) && !matches!(e, E::Id(_)) && after == 1 && count(&[S::Expr((*e).clone())], value) == 1
                && reads(&[S::Expr((*e).clone())], &types).len() == 1
        });
        let narrow: Types = params.iter().filter(|p| !small(&types[*p])).filter_map(|p| Some((p.clone(), cast_to(run, p)?))).collect();
        let lower: Vec<String> =
            narrow.iter().filter(|(p, t)| plain.contains(p) && whole(&types[*p]) && narrows(&unit, &types, &func.body, p, t)).map(|(p, _)| p.clone()).collect();
        let mut label = format!("{name}_value");
        while whole_text.contains(&label) {
            label.push('_');
        }
        for adjust in [true, false] {
            if adjust && adjusted.is_none() || after == 0 {
                continue;
            }
            let ret = Ty { quals: String::new(), ..types[value].clone() };
            let mut inner: Vec<S> = sets.iter().map(|x| declared(&types[x], x)).collect();
            inner.push(declared(&ret, "result"));
            inner.extend(run[..run.len() - 1].iter().cloned());
            let give = |e: E| S::Expr(E::Asg("=", Box::new(id("result")), Box::new(e)));
            inner.push(S::If(cond.clone(), vec![give(called.clone())], vec![give(id(value))]));
            if let (true, Some((_, e))) = (adjust, adjusted) {
                inner.push(give(super::c_tree::subst(e.clone(), value, &id("result"))));
            }
            inner.push(S::Return(Some(id("result"))));
            super::c_tree::map_body(&mut inner, &mut |e| uncast(e, &narrow));
            let head = params.iter().map(|p| narrow.get(p).unwrap_or(&types[p]).declare(p)).collect::<Vec<_>>().join(", ");
            let mut text = format!("static __inline__ {} {label}({}) {{\n", ret.declare(""), if head.is_empty() { "void" } else { &head });
            print(&inner, 1, &mut text);
            text.push_str("}\n\n");
            let call = E::Call(Box::new(id(&label)), params.iter().map(|p| id(p)).collect());
            let gets = if adjust { adjusted.unwrap().0 } else { value };
            let mut made = func.body.clone();
            let end = site.guard + usize::from(adjust);
            list_at(&mut made, &site.list).splice(from..=end, [S::Expr(E::Asg("=", Box::new(id(gets)), Box::new(call)))]);
            let gone: Vec<String> = sets.iter().filter(|x| adjust || *x != value).cloned().collect();
            without(&mut made, &gone);
            for lowered in [true, false] {
                if lowered && lower.is_empty() {
                    continue;
                }
                let mut body = made.clone();
                if lowered {
                    lowered_to(&mut body, &lower, &narrow);
                }
                let after = rewritten(source, &unit, &func, &body);
                let mut child = after[..func.start].to_vec();
                child.extend(text.chars());
                child.extend_from_slice(&after[func.start..]);
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

fn lowered_to(body: &mut [S], which: &[String], to: &Types) {
    for s in body.iter_mut() {
        if let S::Decl(vars) = s {
            for v in vars.iter_mut().filter(|v| which.contains(&v.name)) {
                v.ty = to[&v.name].clone();
            }
        }
        for b in super::c_tree::bodies_mut(s) {
            lowered_to(b, which, to);
        }
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_value_inline.variants" => {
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

    const SOURCE: &str = "typedef struct { s16 x, y, z; } Dot;\nextern Dot *DOTS;\ns16 floorAt(s16, s16, s32);\nvoid f(u8 *o, f32 a, f32 b) {\n    f32 top;\n    s32 cx, cz;\n    s16 h, y;\n    cx = (s32) a;\n    cz = (s32) b;\n    top = *(f32 *) (o + 0x1C);\n    h = *(s16 *) (o + 0x42);\n    if (top - (f32) h > 85.0f) {\n        h = floorAt((s16) cx, (s16) cz, (s32) top);\n    }\n    y = h + 3;\n    DOTS->x = cx - 25;\n    DOTS->y = y;\n    DOTS->z = cz + 25;\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_guarded_lookup_is_a_function_of_narrow_values() {
        let out = children(SOURCE);
        assert_eq!(out.len(), 4, "{out:?}");
        assert!(out[0].contains("static __inline__ s16 f_value(u8 *o, s16 cx, s16 cz) {"), "{}", out[0]);
        assert!(out[0].contains("result = floorAt(cx, cz, (s32) top);") && out[0].contains("result = h;") && out[0].contains("result = result + 3;"), "{}", out[0]);
        let body = out[0].split("void f(").nth(1).unwrap();
        assert!(body.contains("y = f_value(o, cx, cz);") && body.contains("s16 cx") && !body.contains("top") && !body.contains("s16 h"), "{body}");
        // the locals left wide, then the sum left outside
        assert!(out[1].split("void f(").nth(1).unwrap().contains("s32 cx"), "{}", out[1]);
        assert!(out[2].contains("h = f_value(o, cx, cz);") && out[2].contains("y = h + 3;"), "{}", out[2]);
    }

    #[test]
    fn a_wide_read_keeps_the_local_wide() {
        let out = children(&SOURCE.replace("DOTS->x = cx - 25;", "DOTS->x = cx / 25;"));
        assert!(out.iter().all(|t| t.split("void f(").nth(1).unwrap().contains("s32 cx")), "{out:?}");
        assert!(out[0].split("void f(").nth(1).unwrap().contains("s16 cz"), "{}", out[0]);
    }

    #[test]
    fn what_the_run_sets_for_others_is_left() {
        // the first value is read again below: the run starts after it, and it is handed over
        let out = children(&SOURCE.replace("DOTS->y = y;", "DOTS->y = y + (s16) top;"));
        assert!(out[0].contains("f_value(u8 *o, f32 top, s16 cx, s16 cz)") || out[0].contains("f_value(f32 top, u8 *o") || out[0].contains("f_value(u8 *o, f32 top"), "{}", out[0]);
        // no value before the guard, an address taken, another statement in the arm
        assert!(children(&SOURCE.replace("    h = *(s16 *) (o + 0x42);\n", "")).is_empty());
        assert!(children(&SOURCE.replace("y = h + 3;", "y = h + 3; keep(&h);")).is_empty());
        assert!(children(&SOURCE.replace("        h = floorAt(", "        cx++;\n        h = floorAt(")).is_empty());
    }
}
