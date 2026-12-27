//! Rust-only repair: an expression that reads memory, written in many places over other values (or as the file's macro), as one
//! `static __inline__` function, a value it masks a parameter of that width.
//!
//! ```c
//! #define FLAGS(x, y) (*(u8 *)(D + (((x) & 0xFFFF) + (((y) & 0xFFFF) * W))) & 0x1E)
//! ->  static __inline__ s32 FLAGS(u16 x, u16 y) { return *(u8 *) (D + (x + y * W)) & 0x1E; }
//! ```
//!
//! An inline function works its narrowed arguments out into registers of their own first, and each call folds its address again;
//! a macro, or m2c's text of the same reads, evaluates the masks in place and shares the sums. An N64 game's walk over a grid
//! with twelve such reads (KMC GCC 2.7.2): 4405 with the macro, 2210 with the function and nothing else changed.
//!
//! The expression is found from its uses: three or more that differ in up to three values. The locals it reads are parameters too.
//!
//! Rule capability considered: a rule's sites read the function's body and declarations, not a `#define` and its parameters, and a
//! back-reference can't leave out what differs between the uses. `repeated_block_inline` takes statements; an expression that
//! calls, sets or steps something is left here.
use super::c_tree::{each, each_expr, id, kids, lex, map_body, map_kids, read, rewritten, show, walk, Ty, Unit, E, S, T};
use super::repeated_block_inline::{hole, no_inline, quiet, Merge, Names};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "repeated_expression_inline",
    families: &["repeated_expression_inline"],
    needs: &["source", "name", "header", "flags"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "repeated_expression_inline";
const NODES: usize = 7;
const USES: usize = 3;
const HOLES: usize = 3;
const PARAMS: usize = 5;
const GROUPS: usize = 3;
/// Expressions looked at, the largest first.
const MOST: usize = 240;

type Types = BTreeMap<String, Ty>;

fn word(base: &str) -> Ty {
    Ty { base: base.to_string(), ..Ty::default() }
}

fn nodes(e: &E) -> usize {
    let mut n = 0;
    walk(e, &mut |_| n += 1);
    n
}

fn reads_memory(e: &E) -> bool {
    let mut y = false;
    walk(e, &mut |x| y |= matches!(x, E::Un("*", _) | E::Index(..) | E::Mem(..)));
    y
}

/// What is written to or has its address taken.
fn written(body: &[S]) -> Vec<*const E> {
    let mut out: Vec<*const E> = vec![];
    each_expr(body, &mut |e| {
        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) = e {
            let mut at = &**a;
            out.push(at);
            while let E::Mem(inner, _, false) = at {
                at = inner;
                out.push(at);
            }
        }
    });
    out
}

/// Whether a name in the expression is a macro whose text reads one of the function's own (`#define REC (arg0->rec)`).
fn hides_local(source: &str, t: &E, types: &Types) -> bool {
    let words = |text: &str| text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map(str::to_string).collect::<Vec<_>>();
    source.lines().filter_map(|l| l.trim_start().strip_prefix("#define ")).any(|line| {
        let words = words(line);
        let mut named = false;
        walk(t, &mut |e| named |= matches!(e, E::Id(n) if words.first() == Some(n)));
        named && words[1..].iter().any(|w| types.contains_key(w))
    })
}

struct Kinds<'a> {
    unit: &'a Unit,
    types: &'a Types,
}

impl Kinds<'_> {
    fn float(&self, t: &Ty) -> bool {
        t.ptr == 0 && matches!(self.unit.plain(t).base.as_str(), "f32" | "float" | "f64" | "double")
    }

    /// The type of a value, `s32` for whatever integer arithmetic gives; None where the text doesn't say.
    fn of(&self, e: &E) -> Option<Ty> {
        Some(match e {
            E::Num(..) => word("s32"),
            E::Flt(f) => word(if f.ends_with(['f', 'F']) { "f32" } else { "f64" }),
            E::Cast(t, _) => t.clone(),
            E::Id(n) => {
                let t = self.types.get(n).or_else(|| self.unit.globals.get(n))?.clone();
                if !t.dims.is_empty() || t.func.is_some() || t.ptr == 0 && self.unit.records.contains_key(&self.unit.plain(&t).base) {
                    return None;
                }
                t
            }
            E::Un("*", a) => {
                let mut t = self.of(a)?;
                t.ptr = t.ptr.checked_sub(1)?;
                t.quals = String::new();
                if t.ptr == 0 && (t.base == "void" || self.unit.records.contains_key(&self.unit.plain(&t).base)) {
                    return None;
                }
                t
            }
            E::Un("!", _) | E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||", ..) => word("s32"),
            E::Un("-" | "~" | "+", a) => self.number(self.of(a)?)?,
            E::Bin("<<" | ">>" | "&" | "|" | "^" | "%", a, b) => {
                let (a, b) = (self.of(a)?, self.of(b)?);
                if a.ptr + b.ptr > 0 || self.float(&a) || self.float(&b) {
                    return None;
                }
                word("s32")
            }
            E::Bin(_, a, b) => {
                let (a, b) = (self.of(a)?, self.of(b)?);
                match (a.ptr > 0, b.ptr > 0) {
                    (true, false) => a,
                    (false, true) => b,
                    (true, true) => return None,
                    _ if self.float(&a) == self.float(&b) => self.number(a)?,
                    _ => return None,
                }
            }
            E::Index(a, _) => match &**a {
                E::Id(n) if !self.types.get(n).or_else(|| self.unit.globals.get(n))?.dims.is_empty() => {
                    let mut t = self.types.get(n).or_else(|| self.unit.globals.get(n))?.clone();
                    t.dims.remove(0);
                    if !t.dims.is_empty() || t.ptr == 0 && self.unit.records.contains_key(&self.unit.plain(&t).base) {
                        return None;
                    }
                    t
                }
                _ => self.of(&E::Un("*", a.clone()))?,
            },
            E::Mem(a, m, _) => {
                let record = match &**a {
                    E::Index(b, _) => self.record(b)?,
                    a => self.record(a)?,
                };
                let t = self.unit.records.get(&record)?.members.iter().find(|x| x.name == *m)?.ty.clone();
                if !t.dims.is_empty() || t.func.is_some() || t.ptr == 0 && self.unit.records.contains_key(&self.unit.plain(&t).base) {
                    return None;
                }
                t
            }
            _ => return None,
        })
    }

    /// The record a name or a cast stands for or points to.
    fn record(&self, e: &E) -> Option<String> {
        let t = match e {
            E::Id(n) => self.types.get(n).or_else(|| self.unit.globals.get(n))?.clone(),
            E::Cast(t, _) => t.clone(),
            E::Un("*", a) => return self.record(a),
            _ => self.of(e)?,
        };
        let base = self.unit.plain(&t).base;
        self.unit.records.contains_key(&base).then_some(base)
    }

    fn number(&self, t: Ty) -> Option<Ty> {
        if t.ptr > 0 || self.float(&t) {
            return Some(t);
        }
        Some(word("s32"))
    }
}

/// `e` as a use of `t`: the values its parameters take, None when it is no use of it.
fn fit(t: &E, e: &E, params: &[String], out: &mut BTreeMap<String, E>) -> bool {
    if let E::Id(p) = t {
        if params.contains(p) {
            return match out.get(p) {
                Some(old) => old == e,
                None => {
                    out.insert(p.clone(), e.clone());
                    true
                }
            };
        }
    }
    let shape = match (t, e) {
        (E::Num(x, _), E::Num(y, _)) => return x == y,
        (E::Flt(x), E::Flt(y)) | (E::Str(x), E::Str(y)) | (E::Id(x), E::Id(y)) => return x == y,
        (E::SizeOf(x), E::SizeOf(y)) => return x == y,
        (E::Un(o, _), E::Un(p, _)) | (E::Bin(o, ..), E::Bin(p, ..)) => o == p,
        (E::Mem(_, m, r), E::Mem(_, n, q)) => m == n && r == q,
        (E::Cast(x, _), E::Cast(y, _)) => x == y,
        (E::Index(..), E::Index(..)) | (E::Tern(..), E::Tern(..)) => true,
        _ => false,
    };
    let (a, b) = (kids(t), kids(e));
    shape && a.len() == b.len() && a.into_iter().zip(b).all(|(x, y)| fit(x, y, params, out))
}

/// Each use of the expression in the function called instead. What is written to, or has its address taken, stays.
fn called(e: E, t: &E, params: &[String], name: &str, uses: &mut usize) -> E {
    let mut found = BTreeMap::new();
    if fit(t, &e, params, &mut found) && found.values().all(quiet) {
        *uses += 1;
        return E::Call(Box::new(id(name)), params.iter().map(|p| found[p].clone()).collect());
    }
    let place = matches!(&e, E::Asg(..) | E::Post(..) | E::Un("&" | "++" | "--", _));
    let mut first = true;
    map_kids(e, &mut |k| {
        if place && std::mem::take(&mut first) {
            return map_kids(k, &mut |x| called(x, t, params, name, uses));
        }
        called(k, t, params, name, uses)
    })
}

/// The width a parameter is masked or cast to wherever the expression reads it.
fn narrow(t: &E, name: &str) -> Option<Ty> {
    fn look(e: &E, name: &str, out: &mut Vec<Option<Ty>>) {
        let this = |a: &E| matches!(a, E::Id(n) if n == name);
        match e {
            E::Bin("&", a, b) if this(a) && matches!(**b, E::Num(0xffff | 0xff, _)) => {
                out.push(Some(word(if matches!(**b, E::Num(0xff, _)) { "u8" } else { "u16" })));
            }
            E::Cast(t, a) if this(a) && t.ptr == 0 && matches!(t.base.as_str(), "u16" | "s16" | "u8" | "s8") => out.push(Some(word(&t.base))),
            e if this(e) => out.push(None),
            e => kids(e).into_iter().for_each(|k| look(k, name, out)),
        }
    }
    let mut out = vec![];
    look(t, name, &mut out);
    let first = out.first()?.clone()?;
    out.iter().all(|x| x.as_ref() == Some(&first)).then_some(first)
}

fn unmasked(e: E, narrowed: &Types) -> E {
    match e {
        E::Bin("&", a, b) if matches!((&*a, &*b), (E::Id(n), E::Num(..)) if narrowed.contains_key(n)) => *a,
        E::Cast(_, a) if matches!(&*a, E::Id(n) if narrowed.contains_key(n)) => *a,
        e => map_kids(e, &mut |k| unmasked(k, narrowed)),
    }
}

/// The function for the expression, given what its uses hand it.
fn helper(kinds: &Kinds, t: &E, params: &[String], uses: &[BTreeMap<String, E>], name: &str) -> Option<String> {
    // Two groups can cover the same reads: once the first is written, the second has none left (an app's crash report:
    // `given[0]` of no uses).
    if uses.is_empty() {
        return None;
    }
    let mut types = Types::new();
    let mut narrowed = Types::new();
    for p in params {
        let given: Vec<Ty> = uses.iter().map(|u| kinds.of(&u[p])).collect::<Option<_>>()?;
        let kind = if let Some(t) = narrow(t, p) {
            if given.iter().any(|g| g.ptr > 0 || kinds.float(g)) {
                return None;
            }
            narrowed.insert(p.clone(), t.clone());
            t
        } else if given.iter().all(|g| *g == given[0]) {
            given[0].clone()
        } else if given.iter().all(|g| g.ptr == 0 && !kinds.float(g)) {
            word("s32")
        } else {
            return None;
        };
        types.insert(p.clone(), kind);
    }
    let mut all = kinds.types.clone();
    all.extend(types.clone());
    let gives = Kinds { unit: kinds.unit, types: &all }.of(t)?;
    let head = params.iter().map(|p| types[p].declare(p)).collect::<Vec<_>>().join(", ");
    Some(format!("static __inline__ {} {name}({head}) {{\n    return {};\n}}\n\n", gives.declare("").trim_end(), show(&unmasked(t.clone(), &narrowed))))
}

/// The locals an expression reads, in the order it does.
fn locals_of(t: &E, types: &Types, holes: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    walk(t, &mut |e| {
        if let E::Id(n) = e {
            if (types.contains_key(n) || (0..holes).any(|k| hole(k) == *n)) && !out.contains(n) {
                out.push(n.clone());
            }
        }
    });
    out
}

fn uses_of(body: &[S], t: &E, params: &[String]) -> Vec<BTreeMap<String, E>> {
    let mut out = vec![];
    each_expr(body, &mut |e| {
        let mut found = BTreeMap::new();
        if fit(t, e, params, &mut found) && found.values().all(quiet) {
            out.push(found);
        }
    });
    out
}

/// Expressions the body has at least USES of, up to HOLES values: (what they have in common, its parameters).
fn groups(body: &[S], types: &Types) -> Vec<(E, Vec<String>)> {
    let mut all: Vec<&E> = vec![];
    let places = written(body);
    each_expr(body, &mut |e| {
        if (NODES..=60).contains(&nodes(e)) && quiet(e) && reads_memory(e) && !matches!(e, E::Cast(..)) {
            all.push(e);
        }
    });
    all.retain(|e| !places.iter().any(|p| std::ptr::eq(*p, *e)));
    all.sort_by_key(|e| std::cmp::Reverse(nodes(e)));
    all.truncate(MOST);
    let none = Names::new();
    let mut taken: Vec<*const E> = vec![];
    let mut out: Vec<(E, Vec<String>, usize)> = vec![];
    for (k, seed) in all.iter().enumerate() {
        if taken.iter().any(|p| std::ptr::eq(*p, *seed)) {
            continue;
        }
        let mut t = (*seed).clone();
        let (mut holes, mut same) = (0, vec![*seed]);
        for e in &all[k + 1..] {
            if taken.iter().any(|p| std::ptr::eq(*p, *e)) {
                continue;
            }
            let mut m = Merge { set: [&none, &none], pairs: BTreeMap::new(), holes: vec![], most: HOLES };
            let Some(next) = m.e(&t, e, false) else { continue };
            // What is left in common is still most of it, and still the read.
            if matches!(next, E::Id(_)) || nodes(&next) < NODES || nodes(&next) * 10 < nodes(seed) * 6 || !reads_memory(&next) || std::mem::discriminant(&next) != std::mem::discriminant(*seed) {
                continue;
            }
            (t, holes) = (next, m.holes.len());
            same.push(e);
        }
        if same.len() < USES || holes == 0 {
            continue;
        }
        for e in &same {
            walk(e, &mut |x| taken.push(x));
        }
        let params = locals_of(&t, types, holes);
        if params.len() <= PARAMS {
            out.push((t.clone(), params, nodes(&t) * (same.len() - 1)));
        }
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.2));
    out.truncate(GROUPS);
    out.into_iter().map(|(t, p, _)| (t, p)).collect()
}

/// The file's one-line macros of one expression: (name, parameters, body, the line's span).
fn macros(source: &[char]) -> Vec<(String, Vec<String>, String, (usize, usize))> {
    let mut out = vec![];
    let mut at = 0;
    let text: String = source.iter().collect();
    for line in text.split('\n') {
        let end = at + line.chars().count();
        if let Some((head, body)) = line.trim_start().strip_prefix("#define ").and_then(|rest| rest.split_once(')')) {
            if let Some((name, params)) = head.split_once('(') {
                let params: Vec<String> = params.split(',').map(|p| p.trim().to_string()).collect();
                let ident = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if ident(name) && name != "M2C_FIELD" && params.iter().all(|p| ident(p)) && !body.contains(['#', '\\', ';', '{']) {
                    out.push((name.to_string(), params, body.trim().to_string(), (at, end)));
                }
            }
        }
        at = end + 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[String]) -> Vec<(Vec<char>, Vec<char>)> {
    let name: String = name.iter().collect();
    if no_inline(flags) {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &name) else {
        return vec![];
    };
    if !unit.local.is_empty() {
        return vec![];
    }
    let mut types: Types = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let mut twice = false;
    each(&func.body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars.iter().filter(|v| v.storage != "extern") {
                twice |= types.insert(v.name.clone(), v.ty.clone()).is_some_and(|t| t != v.ty);
            }
        }
    });
    if twice || (0..HOLES).any(|k| types.contains_key(&hole(k))) {
        return vec![];
    }
    let kinds = Kinds { unit: &unit, types: &types };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let toks = lex(source).unwrap_or_default();
    let whole: String = source.iter().collect();
    for (label, params, body, (from, to)) in macros(source) {
        let Some((_, probe)) = read(&cs(&format!("s32 macroBody(void) {{\n    return {body};\n}}\n")), header, "macroBody") else {
            continue;
        };
        let [S::Return(Some(t))] = probe.body.as_slice() else {
            continue;
        };
        // (read without its line, or the tree has the macro's text for its uses)
        let mut without = source.to_vec();
        without[from..to].fill(' ');
        let Some((_, plain)) = read(&without, header, &name) else {
            continue;
        };
        let mut uses: Vec<BTreeMap<String, E>> = vec![];
        let places = written(&plain.body);
        each_expr(&plain.body, &mut |e| {
            if let E::Call(f, args) = e {
                if places.iter().any(|p| std::ptr::eq(*p, e)) {
                    return;
                }
                if matches!(&**f, E::Id(n) if *n == label) && args.len() == params.len() {
                    uses.push(params.iter().cloned().zip(args.iter().cloned()).collect());
                }
            }
        });
        // Used here only, and over nothing of this function's but its arguments.
        let everywhere = toks.iter().filter(|(t, a, b)| matches!(t, T::Id(n) if *n == label) && !(from <= *a && *b <= to)).count();
        let free = locals_of(t, &types, 0).iter().all(|n| params.contains(n));
        if uses.len() < 2 || everywhere != uses.len() || to > func.start || !free || hides_local(&whole, t, &types) || !quiet(t) || !uses.iter().all(|u| u.values().all(quiet)) {
            continue;
        }
        if let Some(text) = helper(&kinds, t, &params, &uses, &label) {
            let mut child = source[..from].to_vec();
            child.extend_from_slice(&source[(to + 1).min(func.start)..func.start]);
            child.extend(text.chars());
            child.extend_from_slice(&source[func.start..]);
            out.push((cs(FAMILY), child));
        }
    }
    let mut found = groups(&func.body, &types);
    found.retain(|(t, _)| !hides_local(&whole, t, &types));
    let write = |some: &[(E, Vec<String>)]| -> Option<Vec<char>> {
        let (mut body, mut above) = (func.body.clone(), String::new());
        for (k, (t, params)) in some.iter().enumerate() {
            let mut label = format!("{name}_read{}", if k == 0 { String::new() } else { (k + 1).to_string() });
            while whole.contains(&label) {
                label.push('_');
            }
            let uses = uses_of(&body, t, params);
            let text = helper(&kinds, t, params, &uses, &label)?;
            let mut made = 0;
            map_body(&mut body, &mut |e| called(e, t, params, &label, &mut made));
            if made < USES {
                return None;
            }
            above.push_str(&text);
        }
        let after = rewritten(source, &unit, &func, &body);
        let mut child = after[..func.start].to_vec();
        child.extend(above.chars());
        child.extend_from_slice(&after[func.start..]);
        Some(child)
    };
    if found.len() > 1 {
        out.extend(write(&found).map(|c| (cs(FAMILY), c)));
    }
    for one in &found {
        out.extend(write(std::slice::from_ref(one)).map(|c| (cs(FAMILY), c)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_expression_inline.variants" => {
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

    const HEAD: &str = "extern s32 W;\nextern u8 *GRID;\nvoid go(s32);\n";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &[]).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn a_macro_that_masks_its_arguments_is_a_function_of_narrow_ones() {
        let source = format!("{HEAD}#define FLAGS(x, y) (*(u8 *)(GRID + (((x) & 0xFFFF) + (((y) & 0xFFFF) * W))) & 0x1E)\nvoid f(s32 x, s32 y) {{\n    if (FLAGS(x + 1, y)) {{\n        go(FLAGS(x, y - 1));\n    }}\n}}\n");
        let out = children(&source);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("static __inline__ s32 FLAGS(u16 x, u16 y) {\n    return (*(u8 *) (GRID + (x + y * W))) & 0x1E;\n}") || out[0].contains("static __inline__ s32 FLAGS(u16 x, u16 y) {\n    return *(u8 *) (GRID + (x + y * W)) & 0x1E;\n}"), "{}", out[0]);
        assert!(!out[0].contains("#define") && out[0].contains("go(FLAGS(x, y - 1));"), "{}", out[0]);
        // another function uses it too
        assert!(children(&source.replace("void f(", "s32 g(s32 a) { return FLAGS(a, a); }\nvoid f(")).is_empty());
    }

    #[test]
    fn the_same_read_over_other_values_is_a_function() {
        let read = |x: &str, y: &str| format!("*(u8 *)(GRID + (({x}) & 0xFFFF) + ((({y}) & 0xFFFF) * W)) & 0x1E");
        let source = format!("{HEAD}void f(s32 x, s32 y) {{\n    if ({}) {{\n        go({});\n    }}\n    if (!({})) {{\n        go(2);\n    }}\n}}\n", read("x + 1", "y"), read("x - 1", "y"), read("x", "y + 1"));
        let out = children(&source);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("static __inline__ s32 f_read(u16 value, u16 value2) {"), "{}", out[0]);
        assert!(out[0].contains("if (f_read(x + 1, y)) {") && out[0].contains("f_read(x, y + 1)") && !out[0].split("void f(").nth(1).unwrap().contains("GRID"), "{}", out[0]);
    }

    #[test]
    fn an_expression_with_no_use_left_has_no_function() {
        let source = format!("{HEAD}s32 f(s32 x) {{\n    return *(u8 *)(GRID + x * W);\n}}\n");
        let (unit, func) = read(&cs(&source), &[], "f").unwrap();
        let types: Types = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
        let kinds = Kinds { unit: &unit, types: &types };
        let [S::Return(Some(t))] = func.body.as_slice() else { panic!("one return") };
        let params = ["x".to_string()];
        let uses = uses_of(&func.body, t, &params);
        assert!(helper(&kinds, t, &params, &uses, "f_read").is_some());
        assert!(helper(&kinds, t, &params, &[], "f_read").is_none());
    }

    #[test]
    fn what_sets_something_or_is_written_to_is_left() {
        let source = format!("{HEAD}void f(s32 x) {{\n    *(u8 *)(GRID + ((x + 1) * W)) = 1;\n    *(u8 *)(GRID + ((x + 2) * W)) = 1;\n    *(u8 *)(GRID + ((x + 3) * W)) = 1;\n}}\n");
        assert!(children(&source).is_empty(), "{:?}", children(&source));
        let two = format!("{HEAD}void f(s32 x) {{\n    go(*(u8 *)(GRID + ((x + 1) * W)));\n    go(*(u8 *)(GRID + ((x + 2) * W)));\n}}\n");
        assert!(children(&two).is_empty());
        // a macro that is written through, and one whose text reads the function's own local
        let place = format!("{HEAD}#define AT(k) (*(u8 *)(GRID + (k) * W + (k)))\nvoid f(s32 x) {{\n    AT(x) = 1;\n    go(AT(x + 1));\n    go(AT(x + 2));\n}}\n");
        assert!(children(&place).is_empty(), "{:?}", children(&place));
        let hidden = format!("{HEAD}#define REC (*(u8 **)(x + 0x4C))\nvoid f(u8 *x) {{\n    go(*(u16 *)(REC + 2) & 3);\n    go(*(u16 *)(REC + 4) & 3);\n    go(*(u16 *)(REC + 6) & 3);\n}}\n");
        assert!(children(&hidden).is_empty(), "{:?}", children(&hidden));
    }
}
