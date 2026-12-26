//! A vector filled by three sums of products, `r.x = x * m[0][0] + y * m[0][1] + z * m[0][2]; r.y = ..; r.z = ..;`, as a
//! rotation whose one component is begun first and stored last: `a = m[0][0]; b = m[0][1]; c = m[0][2]; p = x * a;` before
//! the other two, and `r.x = p + y * b + z * c;` after the statements that follow, up to the next call or use of `r`.
//!
//! Where the target reads one row between another component's sum and its store, and stores that row's component past stores
//! to other records, no order of the plain statements gives it: GCC's scheduler keeps the loads of a row next to their
//! products, and a store never sinks below a later statement's. A static helper that does the rotation, `rotate(&r, in, m);`,
//! is written out at its call first, since its statements can't move past the call's end. One child for each component.
//!
//! `static_helper_opened` writes a helper out and changes nothing else, `store_value_before_stores` moves a value ahead of
//! stores one at a time.
//!
//! Case: SN GCC 2.8.1 -O2, a 146-instruction N64 emitter: 2746 with a plain helper (1277 with its first row staged) -> 65,
//! then 0 with `member_chain_element_member_integer_sum`.
use super::c_tree::{bin, each, each_expr, id, map_body, map_kids, read, rewritten, walk, Func, Ty, Unit, Var, E, S};
use super::loop_tree::pure;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "vector_component_stored_late";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 120,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The record and member a statement stores to, and the value.
fn store(s: &S) -> Option<(&str, &str, &E)> {
    let S::Expr(E::Asg("=", a, v)) = s else { return None };
    match &**a {
        E::Mem(r, m, false) => match &**r {
            E::Id(r) => Some((r, m, v)),
            _ => None,
        },
        _ => None,
    }
}

fn mentions(s: &S, name: &str) -> bool {
    let mut found = false;
    each_expr(std::slice::from_ref(s), &mut |e| found |= matches!(e, E::Id(n) if n == name));
    found
}

fn calls(s: &S) -> bool {
    let mut found = false;
    each_expr(std::slice::from_ref(s), &mut |e| found |= matches!(e, E::Call(..)));
    found
}

/// `t1 + t2 + t3`, as its terms.
fn terms(e: &E) -> Vec<&E> {
    match e {
        E::Bin("+", a, b) => {
            let mut out = terms(a);
            out.push(b);
            out
        }
        e => vec![e],
    }
}

fn words(source: &[char]) -> BTreeSet<String> {
    let text: String = source.iter().collect();
    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).map(str::to_string).collect()
}

fn fresh(name: &str, taken: &mut BTreeSet<String>) -> String {
    let mut out = name.to_string();
    let mut n = 2;
    while !taken.insert(out.clone()) {
        out = format!("{name}_{n}");
        n += 1;
    }
    out
}

/// A helper's statements at its call `helper(&record, ..)`, and the locals they need.
fn opened(helper: &Func, args: &[E], taken: &mut BTreeSet<String>) -> Option<(Vec<Var>, Vec<S>)> {
    let (E::Un("&", record), Some(out)) = (args.first()?, helper.params.first()) else { return None };
    let E::Id(record) = &**record else { return None };
    if helper.params.len() != args.len() || helper.ret.base != "void" || helper.ret.ptr > 0 || !args.iter().all(pure) {
        return None;
    }
    let mut vars = vec![];
    let mut list = vec![];
    let mut names = vec![];
    for (p, value) in helper.params.iter().zip(args).skip(1) {
        let name = fresh(&p.name, taken);
        names.push((p.name.clone(), name.clone()));
        list.push(S::Expr(E::Asg("=", Box::new(id(&name)), Box::new(value.clone()))));
        vars.push(Var { name, init: None, ..p.clone() });
    }
    let own = list.len();
    for s in &helper.body {
        match s {
            S::Decl(v) => {
                for v in v {
                    if !v.storage.is_empty() || !v.ty.dims.is_empty() && v.init.is_some() {
                        return None;
                    }
                    let name = fresh(&v.name, taken);
                    names.push((v.name.clone(), name.clone()));
                    if let Some(value) = &v.init {
                        list.push(S::Expr(E::Asg("=", Box::new(id(&v.name)), Box::new(value.clone()))));
                    }
                    vars.push(Var { name, init: None, ..v.clone() });
                }
            }
            S::Expr(E::Asg("=", ..)) if !calls(s) => list.push(s.clone()),
            _ => return None,
        }
    }
    let mut inner = list.split_off(own);
    // at once: a new name may be another's old one
    fn renamed(e: E, names: &[(String, String)]) -> E {
        match e {
            E::Id(n) => id(names.iter().find(|x| x.0 == n).map_or(&n, |x| &x.1)),
            e => map_kids(e, &mut |k| renamed(k, names)),
        }
    }
    fn direct(e: E, out: &str, record: &str) -> E {
        match map_kids(e, &mut |k| direct(k, out, record)) {
            E::Mem(a, m, true) if *a == id(out) => E::Mem(Box::new(id(record)), m, false),
            e => e,
        }
    }
    map_body(&mut inner, &mut |e| direct(renamed(e, &names), &out.name, record));
    if inner.iter().any(|s| mentions(s, &out.name)) && out.name != *record {
        return None;
    }
    list.extend(inner);
    Some((vars, list))
}

/// Every version of a list with one component of a filled vector begun first and stored last.
fn late(list: &[S], unit: &Unit, types: &dyn Fn(&str) -> Option<Ty>, taken: &BTreeSet<String>) -> Vec<(Vec<Var>, Vec<S>)> {
    let mut out = vec![];
    let mut at = 0;
    while at < list.len() {
        let Some((record, _, _)) = store(&list[at]) else {
            at += 1;
            continue;
        };
        let end = (at..list.len()).find(|&k| store(&list[k]).is_none_or(|s| s.0 != record)).unwrap_or(list.len());
        let values: Vec<&E> = (at..end).filter_map(|k| store(&list[k])).map(|s| s.2).collect();
        let rotation = values.len() == 3 && values.iter().all(|v| pure(v) && terms(v).len() == 3) && !list[at..end].iter().any(|s| values_mention(s, record));
        let member = types(record).and_then(|t| unit.record(&unit.plain(&t)).cloned());
        // the statements after it that neither call nor touch the vector
        let stop = (end..list.len()).find(|&k| !matches!(list[k], S::Expr(_)) || calls(&list[k]) || mentions(&list[k], record)).unwrap_or(list.len());
        if let (true, Some(member)) = (rotation && stop > end, member) {
            for k in at..end {
                let Some((_, m, value)) = store(&list[k]) else { continue };
                let Some(ty) = member.members.iter().find(|x| x.name == m).map(|x| x.ty.clone()) else { continue };
                // what its value reads must not be set on the way
                let mut read_names = BTreeSet::new();
                walk(value, &mut |e| if let E::Id(n) = e { read_names.insert(n.clone()); });
                let mut set = false;
                each_expr(&list[end..stop], &mut |e| if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
                    set |= matches!(&**a, E::Id(n) if read_names.contains(n));
                });
                if set {
                    continue;
                }
                let mut taken = taken.clone();
                let (mut vars, mut before) = (vec![], vec![]);
                let mut sum: Option<E> = None;
                let mut first: Option<S> = None;
                for (n, t) in terms(value).into_iter().enumerate() {
                    let mut term = t.clone();
                    if let E::Bin("*", x, factor) = t {
                        if !matches!(**factor, E::Id(_) | E::Num(..) | E::Flt(_)) {
                            let name = fresh(["row_a", "row_b", "row_c"][n], &mut taken);
                            before.push(S::Expr(E::Asg("=", Box::new(id(&name)), factor.clone())));
                            vars.push(Var { ty: ty.clone(), name: name.clone(), init: None, storage: String::new() });
                            term = E::Bin("*", x.clone(), Box::new(id(&name)));
                        }
                        if n == 0 {
                            let name = fresh("part", &mut taken);
                            first = Some(S::Expr(E::Asg("=", Box::new(id(&name)), Box::new(term))));
                            vars.push(Var { ty: ty.clone(), name: name.clone(), init: None, storage: String::new() });
                            term = id(&name);
                        }
                    }
                    sum = Some(match sum {
                        Some(s) => bin("+", s, term),
                        None => term,
                    });
                }
                before.extend(first);
                let mut new = list[..at].to_vec();
                new.extend(before);
                new.extend((at..end).filter(|&j| j != k).map(|j| list[j].clone()));
                new.extend_from_slice(&list[end..stop]);
                let place = E::Mem(Box::new(id(record)), m.to_string(), false);
                new.push(S::Expr(E::Asg("=", Box::new(place), Box::new(sum.unwrap_or_else(|| value.clone())))));
                new.extend_from_slice(&list[stop..]);
                out.push((vars, new));
            }
        }
        at = end;
    }
    out
}

/// The value of a store reads the vector itself.
fn values_mention(s: &S, record: &str) -> bool {
    let mut found = false;
    if let Some((_, _, v)) = store(s) {
        walk(v, &mut |e| found |= matches!(e, E::Id(n) if n == record));
    }
    found
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut vars: Vec<Var> = func.params.clone();
    let mut raw = false;
    each(&func.body, &mut |s| match s {
        S::Decl(v) => vars.extend(v.iter().cloned()),
        S::Raw(_) => raw = true,
        _ => {}
    });
    if raw {
        return vec![];
    }
    let taken = words(source);
    let types = |n: &str| vars.iter().find(|v| v.name == n).filter(|v| v.ty.ptr == 0 && v.ty.dims.is_empty()).map(|v| v.ty.clone());
    let mut lists: Vec<(Vec<Var>, Vec<S>)> = vec![];
    // the function's own list only: a rotation in an arm has nothing to sink past
    for (k, s) in func.body.iter().enumerate() {
        let S::Expr(E::Call(f, args)) = s else { continue };
        let E::Id(f) = &**f else { continue };
        let Some((_, helper)) = read(source, header, f).filter(|h| h.1.storage.contains("static")) else { continue };
        let mut taken = taken.clone();
        let Some((new, inner)) = opened(&helper, args, &mut taken) else { continue };
        let mut body = func.body[..k].to_vec();
        body.extend(inner);
        body.extend_from_slice(&func.body[k + 1..]);
        for (more, list) in late(&body, &unit, &types, &taken) {
            lists.push((new.iter().cloned().chain(more).collect(), list));
        }
    }
    lists.extend(late(&func.body, &unit, &types, &taken));
    let mut out: Vec<(Text, Text)> = vec![];
    for (new, mut list) in lists {
        let at = list.iter().position(|s| !matches!(s, S::Decl(_))).unwrap_or(list.len());
        list.splice(at..at, new.into_iter().map(|v| S::Decl(vec![v])));
        let text = rewritten(source, &unit, &func, &list);
        if !out.iter().any(|o| o.1 == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "vector_component_stored_late.variants" {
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
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    const HELPED: &str = "typedef struct { f32 x, y, z; } V;\nstatic inline void turn(V *out, V *in, f32 (*m)[3]) {\n    f32 x = in->x;\n    f32 y = in->y;\n    f32 z = in->z;\n\n    out->x = x * m[0][0] + y * m[0][1] + z * m[0][2];\n    out->y = x * m[1][0] + y * m[1][1] + z * m[1][2];\n    out->z = x * m[2][0] + y * m[2][1] + z * m[2][2];\n}\nvoid f(V *in, V *to, f32 (*rows)[3]) {\n    V r;\n    V d;\n\n    turn(&r, in, rows);\n    d.x = to->x;\n    d.y = to->y;\n    g(&d, &r);\n}\n";

    #[test]
    fn a_helpers_rotation_is_opened_and_one_component_stored_last() {
        let out = all(HELPED);
        assert_eq!(out.len(), 3);
        let body = &out[0][out[0].find("void f(").unwrap()..];
        assert!(body.contains("    row_a = m_2[0][0];\n") || body.contains("    row_a = m[0][0];\n"), "{body}");
        let order = ["part = ", "r.y = ", "r.z = ", "d.x = to->x;", "d.y = to->y;", "r.x = part + ", "g(&d, &r);"].map(|w| body.find(w).unwrap_or_else(|| panic!("{w}: {body}")));
        assert!(order.is_sorted(), "{body}");
        assert!(!body.contains("turn("), "{body}");
    }

    #[test]
    fn a_rotation_nothing_follows_stays() {
        assert!(all(&HELPED.replace("    d.x = to->x;\n    d.y = to->y;\n", "")).is_empty());
        assert!(all(&HELPED.replace("d.x = to->x;", "d.x = r.x;")).is_empty());
    }
}
