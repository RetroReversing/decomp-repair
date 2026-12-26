//! cpp_class_records: a C++ method over an object with an array of objects, from the draft's vtable calls and byte cursors.
//!
//! ```text
//! vt = *(s8 **) (p + 0xB0);                                           struct Rec_p_base {
//! (*(void (**)(s8 *, f32)) (vt + 0x1C))(*(s16 *) (vt + 0x18) + p, x);     u8 unk4[0xA8]; s8 unkAC;
//! copy(p + 4, m);                                                         virtual void vf08(); virtual void vf10();
//! *(s8 *) (p + 0xAC) = 1;                                       ->        virtual void vf18(f32);
//! do {                                                                    void copy4(void *a) { copy(&unk4, a); unkAC = 1; }
//!     *(s16 *) (q + 0x1D2) = (s32) (g * 255.0f);                      };
//!     *(s16 *) (q + 0x1D0) = (s32) (r * 255.0f);                      ..
//!     ..                                                              p->vf18(x);
//!     q += 0x11C;                                                     p->copy4(m);
//! } while (..);                                                       for (i = 0; i < 15; i++) { p->items[i].setE0(r, g, b); ..
//! ```
//!
//! `typed_record_loops` turns the cursors into a counter over arrays in the object's record. Those records alone score worse than the
//! cursors: the source's shape only shows with everything the class had. So in one child:
//! - a record with a pointer that calls go through is a class with virtual functions. The compiler puts that pointer after the members
//!   of the class that first has a virtual function, so what follows it belongs to a class derived from that one;
//! - three or more stores side by side to neighbouring members, each a value or the value times one constant, are an inline method
//!   taking the values, in the members' order; a constant stored just behind them goes with it;
//! - a call on a member followed by a constant stored in the same object is a method too;
//! - a running value and its clamp stand together, in the order the values were set up;
//! - the file is `extern "C"`: the draft's names are not mangled.
//!
//! Why no rule: the records come from every access of the function, and a method from a run of stores of any length.
use super::c_tree::{bin, bodies_mut, each, each_expr, id, map_body, show, uses, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::loop_tree::{addressed, drop_dead, writes};
use super::typed_record_loops::{forms, Options};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

const FAMILY: &str = "cpp_class_records";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 193,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn bare(mut e: &E) -> &E {
    while let E::Cast(_, a) = e {
        e = a;
    }
    e
}

/// What the function adds to one record.
#[derive(Default)]
struct Class {
    /// The member the calls go through.
    pointer: Option<(String, i64)>,
    /// Virtual functions by their slot, with the parameter's type.
    slots: BTreeMap<i64, String>,
    /// Methods with the offset of the first member they write.
    methods: Vec<(i64, String)>,
}

type Classes = BTreeMap<String, Class>;

/// `place` in `place.member`, its record and the member's offset.
fn member<'a>(e: &'a E, d: &Draft) -> Option<(&'a E, String, i64, &'a str)> {
    let E::Mem(p, m, arrow) = e else { return None };
    let t = d.cx.ty(p)?;
    if t.ptr != *arrow as usize || !t.dims.is_empty() {
        return None;
    }
    let at = d.cx.unit.records.get(&t.base)?.members.iter().find(|x| x.name == *m)?.at;
    Some((p, t.base, at, m))
}

fn method(place: &E, arrow: bool, name: &str, args: Vec<E>) -> S {
    S::Expr(E::Call(Box::new(E::Mem(Box::new(place.clone()), name.into(), arrow)), args))
}

/// `vt + k` read as anything: k.
fn through(e: &E, vt: &str) -> Option<i64> {
    let E::Un("*", p) = bare(e) else { return None };
    match bare(p) {
        E::Bin("+", a, k) if *bare(a) == id(vt) => match **k {
            E::Num(k, _) => Some(k),
            _ => None,
        },
        E::Id(n) if n == vt => Some(0),
        _ => None,
    }
}

/// `vt = place->unkB0; (*(F *) (vt + 0x1C))(&place->unk0[*(s16 *) (vt + 0x18)], x);` in one list.
fn virtual_calls(list: &mut Vec<S>, d: &Draft, all: &mut Classes) {
    let mut k = 0;
    while k < list.len() {
        let call = match &list[k] {
            S::Expr(E::Call(f, args)) if !args.is_empty() => Some((f.clone(), args.clone())),
            _ => None,
        };
        if let Some((f, args)) = call {
            let set = (0..k).rev().find_map(|j| match &list[j] {
                S::Expr(E::Asg("=", a, v)) => match &**a {
                    E::Id(n) if through(&f, n).is_some() => Some((j, n.clone(), (**v).clone())),
                    _ => None,
                },
                _ => None,
            });
            if let Some((j, vt, v)) = set {
                let slot = through(&f, &vt).unwrap_or(0) - 4;
                let mut delta = false;
                super::c_tree::walk(&args[0], &mut |e| delta |= matches!(e, E::Un("*", _)) && through(e, &vt) == Some(slot));
                if let (Some((place, record, at, name)), true, true) = (member(bare(&v), d), delta, slot >= 8 && slot % 8 == 0) {
                    let arrow = matches!(bare(&v), E::Mem(_, _, true));
                    // m2c lists a register that still holds the object
                    let own = |e: &E| *bare(e) == *place || matches!(bare(e), E::Un("&", a) if **a == *place);
                    let given: Vec<E> = args[1..].iter().filter(|e| !own(e)).cloned().collect();
                    let kinds: Vec<&str> = given.iter().map(|e| {
                        let t = d.cx.ty(e);
                        if matches!(bare(e), E::Num(0, _)) { return "zero" }
                        if matches!(bare(e), E::Flt(_)) || t.as_ref().is_some_and(|t| t.is_float()) { "f32" } else if t.is_some_and(|t| t.ptr > 0) { "void *" } else { "s32" }
                    }).collect();
                    let class = all.entry(record).or_default();
                    let kinds = kinds.join(", ");
                    if class.pointer.as_ref().map_or(true, |p| p.1 == at) && class.slots.get(&slot).map_or(true, |k| *k == kinds) {
                        class.pointer = Some((name.to_string(), at));
                        class.slots.insert(slot, kinds);
                        list[k] = method(place, arrow, &format!("vf{slot:02X}"), given);
                        let mut more = false;
                        each_expr(&list[j + 1..], &mut |e| more |= *e == id(&vt));
                        if !more {
                            list.remove(j);
                            continue;
                        }
                    }
                }
            }
        }
        bodies_mut(&mut list[k]).into_iter().for_each(|b| virtual_calls(b, d, all));
        k += 1;
    }
}

struct Store {
    place: E,
    arrow: bool,
    record: String,
    at: i64,
    name: String,
    /// The value, and what it is multiplied by.
    value: E,
    scale: Option<String>,
}

fn store(s: &S, d: &Draft) -> Option<Store> {
    let S::Expr(E::Asg("=", a, v)) = s else { return None };
    let (place, record, at, name) = member(a, d)?;
    let t = d.cx.ty(a)?;
    if t.ptr > 0 || !t.dims.is_empty() {
        return None;
    }
    let (value, scale) = match bare(v) {
        E::Bin("*", x, k) if matches!(**k, E::Flt(_)) => ((**x).clone(), Some(show(k))),
        x => (x.clone(), None),
    };
    // a call or a store in the value would move
    super::loop_tree::pure(&value).then(|| Store { place: place.clone(), arrow: matches!(**a, E::Mem(_, _, true)), record, at, name: name.to_string(), value, scale })
}

/// The runs of stores of a list as methods.
fn setters(list: &mut Vec<S>, d: &Draft, all: &mut Classes) {
    let mut k = 0;
    while k < list.len() {
        bodies_mut(&mut list[k]).into_iter().for_each(|b| setters(b, d, all));
        let Some(first) = store(&list[k], d) else {
            k += 1;
            continue;
        };
        let mut run = vec![first];
        while let Some(s) = list.get(k + run.len()).and_then(|s| store(s, d)).filter(|s| s.place == run[0].place) {
            run.push(s);
        }
        let n = run.len();
        // two stores of one member keep their order
        let mut at: Vec<i64> = run.iter().map(|s| s.at).collect();
        at.sort();
        if n < 3 || at.windows(2).any(|w| w[0] == w[1]) {
            k += n;
            continue;
        }
        let seen: BTreeMap<i64, usize> = run.iter().enumerate().map(|(k, s)| (s.at, k)).collect();
        run.sort_by_key(|s| s.at);
        let size = |s: &Store| d.cx.unit.records[&s.record].members.iter().find(|m| m.at == s.at).and_then(|m| d.cx.unit.size(&m.ty)).unwrap_or(0);
        let constant = |s: &Store| s.scale.is_none() && matches!(s.value, E::Num(..));
        let mut groups: Vec<Vec<Store>> = vec![];
        for s in run {
            let next = groups.last().and_then(|g| g.last()).is_some_and(|l| l.at + size(l) == s.at && l.scale == s.scale && constant(l) == constant(&s) && size(l) == size(&s));
            let behind = constant(&s) && groups.last().is_some_and(|g| g.len() > 2);
            if next || behind {
                groups.last_mut().unwrap().push(s);
            } else {
                groups.push(vec![s]);
            }
        }
        groups.sort_by_key(|g| g.iter().filter_map(|s| seen.get(&s.at)).min().copied());
        let mut out = vec![];
        for g in groups {
            let place = |s: &Store| E::Mem(Box::new(s.place.clone()), s.name.clone(), s.arrow);
            if g.len() < 3 || constant(&g[0]) {
                for s in g {
                    let v = match &s.scale {
                        Some(k) => bin("*", s.value.clone(), E::Flt(k.clone())),
                        None => s.value.clone(),
                    };
                    out.push(super::c_tree::asg(place(&s), v));
                }
                continue;
            }
            let (mut params, mut body, mut args) = (vec![], String::new(), vec![]);
            for (j, s) in g.iter().enumerate() {
                if constant(s) {
                    body.push_str(&format!("{} = {}; ", s.name, show(&s.value)));
                    continue;
                }
                let kind = match (&s.scale, d.cx.ty(&s.value)) {
                    (Some(_), _) => "f32".to_string(),
                    (None, Some(t)) if t.ptr == 0 && t.dims.is_empty() => t.base,
                    _ => "s32".to_string(),
                };
                params.push(format!("{kind} a{j}"));
                body.push_str(&match &s.scale {
                    Some(k) => format!("{} = a{j} * {k}; ", s.name),
                    None => format!("{} = a{j}; ", s.name),
                });
                args.push(s.value.clone());
            }
            let name = format!("set{:X}", g[0].at);
            let text = format!("void {name}({}) {{ {body}}}", params.join(", "));
            let class = all.entry(g[0].record.clone()).or_default();
            if !class.methods.iter().any(|m| m.1 == text) {
                class.methods.push((g[0].at, text));
            }
            out.push(method(&g[0].place, g[0].arrow, &name, args));
        }
        let made = out.len();
        list.splice(k..k + n, out);
        k += made;
    }
}

/// `copy(&place->unk4, m); place->unkAC = 1;` as `place->copy4(m);`.
fn flagged(list: &mut Vec<S>, d: &Draft, all: &mut Classes) {
    let mut k = 0;
    while k < list.len() {
        bodies_mut(&mut list[k]).into_iter().for_each(|b| flagged(b, d, all));
        let made = match (&list[k], list.get(k + 1).and_then(|s| store(s, d))) {
            (S::Expr(E::Call(f, args)), Some(s)) if s.scale.is_none() && matches!((&**f, &s.value), (E::Id(_), E::Num(..))) && args.len() > 1 => {
                let first = match bare(&args[0]) {
                    E::Un("&", m) => member(m, d),
                    m => member(m, d),
                };
                first.filter(|m| *m.0 == s.place && m.2 < s.at).map(|(place, record, at, name)| {
                    let whole = matches!(bare(&args[0]), E::Un("&", _));
                    let params: Vec<String> = (1..args.len()).map(|j| match d.cx.ty(&args[j]) {
                        Some(t) if t.is_float() => format!("f32 a{j}"),
                        Some(t) if t.ptr == 0 && t.dims.is_empty() => format!("s32 a{j}"),
                        _ => format!("void *a{j}"),
                    }).collect();
                    let given: Vec<String> = (1..args.len()).map(|j| format!("a{j}")).collect();
                    let call = format!("call{at:X}");
                    let text = format!("void {call}({}) {{ {}({}{name}, {}); {} = {}; }}", params.join(", "), show(f), if whole { "&" } else { "" }, given.join(", "), s.name, show(&s.value));
                    (record, at, text, method(place, s.arrow, &call, args[1..].to_vec()))
                })
            }
            _ => None,
        };
        if let Some((record, at, text, call)) = made {
            let class = all.entry(record).or_default();
            if !class.methods.iter().any(|m| m.1 == text) {
                class.methods.push((at, text));
            }
            list[k] = call;
            list.remove(k + 1);
        }
        k += 1;
    }
}

/// `x += d; .. if (x > 1.0f) { x = 1.0f; }`: the local a statement is about.
fn running(s: &S) -> Option<(String, bool)> {
    let own = |b: &[S]| match b {
        [S::Expr(E::Asg(_, a, v))] => match (&**a, bare(v)) {
            (E::Id(n), E::Num(..) | E::Flt(_)) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    };
    match s {
        S::Expr(E::Asg(op, a, v)) => match &**a {
            E::Id(n) if super::loop_tree::pure(v) && (*op != "=" || uses(v, n)) => Some((n.clone(), false)),
            _ => None,
        },
        S::If(c, a, b) if b.is_empty() => own(a).filter(|n| super::loop_tree::pure(c) && uses(c, n)).map(|n| (n, true)),
        _ => None,
    }
}

/// Every running value with its clamp behind it, in the order `first` names them.
fn clamps(list: &mut Vec<S>, first: &[String], sorted: bool) {
    let mut k = 0;
    while k < list.len() {
        bodies_mut(&mut list[k]).into_iter().for_each(|b| clamps(b, first, sorted));
        let n = list[k..].iter().take_while(|s| running(s).is_some()).count();
        if n < 3 {
            k += n.max(1);
            continue;
        }
        let run = &list[k..k + n];
        let mut groups: Vec<(String, Vec<S>)> = vec![];
        for s in run {
            let (x, _) = running(s).unwrap();
            match groups.iter_mut().find(|g| g.0 == x) {
                Some(g) => g.1.push(s.clone()),
                None => groups.push((x, vec![s.clone()])),
            }
        }
        // none reads another's value
        let apart = groups.iter().all(|(x, _)| groups.iter().all(|(y, b)| {
            let mut any = false;
            each(b, &mut |s| super::c_tree::own(s).into_iter().for_each(|e| any |= uses(e, x)));
            x == y || !any
        }));
        if apart && groups.iter().filter(|g| g.1.iter().any(|s| matches!(s, S::If(..)))).count() > 1 {
            if sorted {
                groups.sort_by_key(|g| first.iter().position(|x| *x == g.0).unwrap_or(usize::MAX));
            }
            list.splice(k..k + n, groups.into_iter().flat_map(|g| g.1));
        }
        k += n;
    }
}

/// The class a record's typedef becomes: what is before the pointer in a base, the rest derived from it.
fn declared(text: &str, name: &str, class: &Class) -> Option<String> {
    let tail = format!("}} {name};\n");
    let end = text.find(&tail)?;
    let from = text[..end].rfind("typedef struct {\n")?;
    let lines: Vec<&str> = text[from..end].lines().skip(1).collect();
    let mut out = String::new();
    let write = |out: &mut String, low: i64, high: i64| {
        for (_, m) in class.methods.iter().filter(|m| (low..high).contains(&m.0)) {
            out.push_str(&format!("    {m}\n"));
        }
    };
    match &class.pointer {
        Some((pointer, at)) => {
            let is = |l: &&str| l.trim_end().trim_end_matches(';').rsplit([' ', '*']).next() == Some(pointer.as_str());
            let cut = lines.iter().position(|l| is(&l))?;
            out.push_str(&format!("struct {name}_base {{\n"));
            // the compiler aligns the pointer itself
            let last = cut - (cut > 0 && lines[cut - 1].trim_start().starts_with("u8 pad")) as usize;
            lines[..last].iter().for_each(|l| out.push_str(&format!("{l}\n")));
            let most = *class.slots.keys().max()?;
            for slot in (8..=most).step_by(8) {
                out.push_str(&format!("    virtual void vf{slot:02X}({});\n", class.slots.get(&slot).map_or("", |k| k)));
            }
            write(&mut out, 0, *at);
            out.push_str(&format!("}};\nstruct {name} : {name}_base {{\n"));
            lines[cut + 1..].iter().for_each(|l| out.push_str(&format!("{l}\n")));
            write(&mut out, *at, i64::MAX);
        }
        None => {
            out.push_str(&format!("struct {name} {{\n"));
            lines.iter().for_each(|l| out.push_str(&format!("{l}\n")));
            write(&mut out, 0, i64::MAX);
        }
    }
    out.push_str("};\n");
    Some(format!("{}{out}{}", &text[..from], &text[end + tail.len()..]))
}

/// Reads a local that is set once to a value of locals and literals as that value, where nothing in it changes before the last read.
fn once(body: &mut Vec<S>, x: &str, d: &Draft) -> bool {
    let (mut sets, mut reads) = (0, 0);
    each_expr(body, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) if **a == id(x) => sets += 1,
        e => reads += (*e == id(x)) as usize,
    });
    sets == 1 && put(body, x, reads - 1, d)
}

fn put(list: &mut Vec<S>, x: &str, reads: usize, d: &Draft) -> bool {
    let at = list.iter().position(|s| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(x)));
    let Some(k) = at else { return list.iter_mut().any(|s| bodies_mut(s).into_iter().any(|b| put(b, x, reads, d))) };
    let S::Expr(E::Asg(_, _, v)) = list[k].clone() else { return false };
    let count = |s: &[S]| {
        let mut n = 0;
        each_expr(s, &mut |e| n += (*e == id(x)) as usize);
        n
    };
    let Some(last) = (k + 1..list.len()).rev().find(|&j| count(&list[j..=j]) > 0) else { return false };
    let changed = writes(&list[k + 1..=last]).0;
    if !super::loop_tree::pure(&v) || d.cx.loads(&v) || count(&list[k + 1..]) != reads || changed.iter().any(|n| uses(&v, n)) {
        return false;
    }
    let mut rest = list.split_off(k + 1);
    list.pop();
    map_body(&mut rest, &mut |e| super::c_tree::subst(e, x, &v));
    list.extend(rest);
    true
}

fn classed(base: &[char], header: &[char], name: &str, sorted: bool) -> Option<Text> {
    let mut d = load_plain(base, header, name)?;
    d.body = d.func.body.iter().filter(|s| !matches!(s, S::Decl(_))).cloned().collect();
    let keep = addressed(&d.body);
    let mut body = std::mem::take(&mut d.body);
    for v in d.locals.iter().filter(|v| !keep.contains(&v.name) && v.ty.dims.is_empty()) {
        once(&mut body, &v.name, &d);
    }
    d.body = body;
    drop_dead(&mut d.body, &d.cx.vars, &keep);
    let first: Vec<String> = d.body.iter().flat_map(|s| writes(std::slice::from_ref(s)).0).collect();
    let mut body = std::mem::take(&mut d.body);
    let mut all = Classes::new();
    virtual_calls(&mut body, &d, &mut all);
    if all.is_empty() {
        return None;
    }
    // `vf18(0)` of one class and `vf18(0.0f)` of another: one interface
    let floats: Vec<i64> = all.values().flat_map(|c| c.slots.iter().filter(|s| s.1 == "f32").map(|s| *s.0)).collect();
    for class in all.values_mut() {
        class.slots.iter_mut().filter(|s| floats.contains(s.0) && s.1 == "zero").for_each(|s| *s.1 = "f32".into());
        class.slots.values_mut().for_each(|k| *k = k.replace("zero", "s32"));
    }
    flagged(&mut body, &d, &mut all);
    setters(&mut body, &d, &mut all);
    clamps(&mut body, &first, sorted);
    d.body = body;
    let mut out: String = render(base, &d).into_iter().collect();
    for (name, class) in &all {
        out = declared(&out, name, class)?;
    }
    Some(cs(&format!("extern \"C\" {{\n{}\n}}\n", out.trim_end())))
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (n, listing): (String, String) = (name.iter().collect(), asm.iter().collect());
    let text: String = source.iter().collect();
    if text.contains("virtual ") || text.contains("extern \"C\"") || !listing.contains("jalr") {
        return vec![];
    }
    let flat = Options { shared: true, inlined: true, flat: true, ..Options::default() };
    let mut out: Vec<Text> = vec![];
    for base in forms(source, &n, header, &listing, &[flat, Options { flat: false, ..flat }]) {
        for sorted in [true, false] {
            if let Some(made) = classed(&base, header, &n, sorted).filter(|m| !out.contains(m)) {
                out.push(made);
            }
        }
    }
    out.truncate(4);
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "cpp_class_records.variants" {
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

    const DRAFT: &str = "extern void copy(void *, void *);\nextern f32 step(void);\nvoid build(s8 *arg0, s8 *arg1) {\n    s8 *vt;\n    s8 *cur;\n    s32 n;\n    f32 one;\n    f32 d;\n    f32 a;\n    f32 b;\n    f32 c;\n\n    one = 1.0f;\n    a = 1.0f;\n    b = 0.5f;\n    c = 0.25f;\n    vt = *(s8 **) (arg0 + 0x20);\n    ((void (*)(s8 *, f32, s8 *)) (*(void **) (vt + 0x14)))(*(s16 *) (vt + 0x10) + arg0, 0.0f, arg0);\n    copy(arg0 + 4, arg1);\n    *(s8 *) (arg0 + 0x1C) = 1;\n    cur = arg0;\n    n = 0;\n    do {\n        d = step();\n        c += d;\n        a += d;\n        b += d;\n        if (a > one) {\n            a = one;\n        }\n        if (b > one) {\n            b = one;\n        }\n        if (c > one) {\n            c = one;\n        }\n        *(s16 *) (cur + 0x36) = (s16) (s32) (b * 255.0f);\n        *(s16 *) (cur + 0x34) = (s16) (s32) (a * 255.0f);\n        *(s16 *) (cur + 0x3A) = 1;\n        *(s16 *) (cur + 0x38) = (s16) (s32) (c * 255.0f);\n        n += 0x10;\n        cur += 0x10;\n    } while (n != 0x80);\n}\n";
    const ASM: &str = "lw $s1, 0x20($a0)\nlw $t9, 0x14($s1)\nlh $t8, 0x10($s1)\njalr $t9\naddiu $a0, $a0, 0x4\njal copy\njal step\naddiu $s0, $s0, 0x10\naddiu $at, $zero, 0x80\njr $ra\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("build"), &[], &cs(ASM)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn records_with_a_vtable_pointer_become_classes_with_methods() {
        let out = all(DRAFT);
        assert!(!out.is_empty());
        let one = &out[0];
        assert!(one.starts_with("extern \"C\" {\n") && one.ends_with("}\n}\n"), "{one}");
        assert!(one.contains("    virtual void vf08();\n    virtual void vf10(f32);\n"), "{one}");
        assert!(one.contains("struct Rec_arg0 : Rec_arg0_base {") && !one.contains("unk20;"), "{one}");
        assert!(one.contains("arg0->vf10(0.0f);\n    arg0->call4(arg1);\n") && one.contains("copy(&unk4, a1); unk1C = 1; }"), "{one}");
    }

    #[test]
    fn stores_side_by_side_are_a_setter_and_clamps_follow_their_values() {
        let one = all(DRAFT).remove(0);
        assert!(one.contains(" = a0 * 255.0f; ") && one.contains(" = a2 * 255.0f; "), "{one}");
        assert!(one.contains("(a, b, c);"), "{one}");
        let at = |t: &str| one.find(t).unwrap_or_else(|| panic!("{t}: {one}"));
        assert!(at("a += d;") < at("if (a > 1.0f)") && at("if (a > 1.0f)") < at("b += d;") && at("if (b > 1.0f)") < at("c += d;"), "{one}");
    }

    #[test]
    fn a_draft_without_calls_through_its_records_or_one_that_is_cpp_is_left_alone() {
        assert!(all(&DRAFT.replace("(vt + 0x10)", "(vt + 0xC)")).is_empty());
        assert!(all(&format!("extern \"C\" {{\n{DRAFT}}}\n")).is_empty());
    }
}
