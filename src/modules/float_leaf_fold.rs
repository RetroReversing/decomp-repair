//! Rust-only repair: a straight-line float function's m2c temporaries folded back into the expressions that read them,
//! all at once, and its trailing stores put in a source order.
//!
//! m2c names every loaded field and shared product of a matrix or determinant leaf. Each named local is a pseudo with
//! its own life, which changes what gets an even FP register and what spills, and folding them one at a time never
//! helps: the allocation only comes right when all are gone. `m2c_temporaries_inline_all` refuses `M2C_FIELD` reads (it
//! takes them for calls), `*=` updates and reordering. Cases (KMC GCC 2.7.2 on an N64 game): a 4x4 determinant
//! (16285 -> 0) and a 4x4 cofactor matrix, which only matches with every temporary folded, the input fields read once
//! into locals and the stores written column by column (50867 -> 0); and a rotation matrix under SN GCC 2.8.1, stores
//! sorted by offset with the zeros chained.
//!
//! Only bodies with no branch or loop (`do { } while (0)` fences are opened). A local assigned an expression with no
//! call is substituted into every later read; a local holding a call's result stays. At most six children:
//! folded in the draft's order; fields in locals with the stores in offset order (and zero runs chained last), or in
//! column order for a 4x4; each of those also with two-field products in offset order.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_leaf_fold",
    families: &["float_leaf_fold"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_leaf_fold";
/// Fewer folded temporaries than this and the one-at-a-time families already reach it.
const FEWEST: usize = 4;
/// A body that grows past this by substitution is not offered.
const LONGEST: usize = 40_000;

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The identifiers of `text` as `(start, end)` byte spans, members and number suffixes left out.
fn idents(text: &str) -> Vec<(usize, usize)> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if word(b[i] as char) {
            let s = i;
            while i < b.len() && word(b[i] as char) {
                i += 1;
            }
            let member = (s > 0 && b[s - 1] == b'.') || (s > 1 && &b[s - 2..s] == b"->");
            if !b[s].is_ascii_digit() && !member {
                out.push((s, i));
            }
        } else {
            i += 1;
        }
    }
    out
}

fn mentions(text: &str, name: &str) -> bool {
    idents(text).iter().any(|&(s, e)| &text[s..e] == name)
}

/// The index of the `)` closing the `(` at `open`.
fn closing(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in text.bytes().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn has_call(text: &str) -> bool {
    idents(text).iter().any(|&(s, e)| {
        text[e..].trim_start().starts_with('(') && !matches!(&text[s..e], "M2C_FIELD" | "sizeof")
    })
}

/// `expr` as one operand.
fn operand(expr: &str) -> String {
    let atom = expr.chars().all(|c| word(c) || c == '.')
        || (expr.starts_with('(') && closing(expr, 0) == Some(expr.len() - 1))
        || (expr.starts_with("M2C_FIELD(") && closing(expr, 9) == Some(expr.len() - 1));
    if atom {
        expr.to_string()
    } else {
        format!("({expr})")
    }
}

fn substitute(text: &str, env: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut from = 0;
    for (s, e) in idents(text) {
        if let Some(value) = env.get(&text[s..e]) {
            out.push_str(&text[from..s]);
            out.push_str(value);
            from = e;
        }
    }
    out.push_str(&text[from..]);
    out
}

/// `T name` or `T *name`, with or without `= init`: `(type, name, init)`.
fn declaration(stmt: &str) -> Option<(String, String, Option<String>)> {
    let (head, init) = match stmt.split_once('=') {
        Some((h, i)) => (h.trim(), Some(i.trim().to_string())),
        None => (stmt.trim(), None),
    };
    let at = head.rfind(|c: char| !word(c))? + 1;
    let (ty, name) = (head[..at].trim(), &head[at..]);
    let words_only = ty.chars().all(|c| word(c) || c == ' ' || c == '*' || c == '\n');
    let first = ty.split_whitespace().next()?;
    if name.is_empty() || !words_only || matches!(first, "return" | "goto" | "else") || ty.starts_with('*') {
        return None;
    }
    Some((ty.to_string(), name.to_string(), init))
}

/// `lhs = rhs` or `lhs op= rhs`: `(lhs, op, rhs)`.
fn assignment(stmt: &str) -> Option<(&str, &str, &str)> {
    let b = stmt.as_bytes();
    let mut depth = 0;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                if b.get(i + 1) == Some(&b'=') || i == 0 || matches!(b[i - 1], b'=' | b'!' | b'<' | b'>') {
                    return None;
                }
                let op = if matches!(b[i - 1], b'+' | b'-' | b'*' | b'/') { &stmt[i - 1..i] } else { "" };
                return Some((stmt[..i - op.len()].trim(), op, stmt[i + 1..].trim()));
            }
            _ => {}
        }
    }
    None
}

/// The `M2C_FIELD(p, T, K)` reads of `text`: `(start, end, p, K)`.
fn fields(text: &str) -> Vec<(usize, usize, String, i64)> {
    let mut out = vec![];
    for (s, e) in idents(text) {
        if &text[s..e] != "M2C_FIELD" || !text[e..].starts_with('(') {
            continue;
        }
        let Some(end) = closing(text, e) else { continue };
        let parts: Vec<&str> = text[e + 1..end].split(',').map(str::trim).collect();
        if parts.len() != 3 || !parts[0].chars().all(word) {
            continue;
        }
        let offset = match parts[2].strip_prefix("0x") {
            Some(h) => i64::from_str_radix(h, 16).ok(),
            None => parts[2].parse().ok(),
        };
        if let Some(offset) = offset {
            out.push((s, end + 1, parts[0].to_string(), offset));
        }
    }
    out
}

/// One statement left after folding.
#[derive(Clone)]
struct Stmt {
    /// `Some` for a store through `M2C_FIELD`: `(target text, base, offset)`.
    store: Option<(String, String, i64)>,
    value: String,
    /// The chained assignment a zero store joins.
    chain: Option<(i64, i64)>,
}

struct Body {
    decls: Vec<(String, String)>,
    stmts: Vec<Stmt>,
    result: Option<String>,
    folded: usize,
    /// Whether every read of memory sits before the first store, so the draft's order may be kept as it is.
    loads_first: bool,
}

fn open_fences(body: &str) -> Option<String> {
    let mut text = body.to_string();
    loop {
        let found = idents(&text).into_iter().find(|&(s, e)| &text[s..e] == "do");
        let Some((s, e)) = found else { return Some(text) };
        let open = e + text[e..].find('{')?;
        if !text[e..open].trim().is_empty() {
            return None;
        }
        let mut depth = 0;
        let close = text.bytes().enumerate().skip(open).find_map(|(i, c)| {
            depth += match c {
                b'{' => 1,
                b'}' => -1,
                _ => 0,
            };
            (depth == 0).then_some(i)
        })?;
        let end = close + 1 + text[close + 1..].find(';')?;
        let tail: String = text[close + 1..end].split_whitespace().collect();
        if tail != "while(0)" {
            return None;
        }
        text = format!("{} {} {}", &text[..s], &text[open + 1..close], &text[end + 1..]);
    }
}

fn fold(body: &str) -> Option<Body> {
    let body = open_fences(body)?;
    const CONTROL: &[&str] = &["if", "else", "for", "while", "switch", "goto", "case", "default", "break", "continue", "asm", "__asm__", "static"];
    if idents(&body).iter().any(|&(s, e)| CONTROL.contains(&&body[s..e])) || body.contains('?') || body.contains("++") || body.contains("--") {
        return None;
    }
    // scaffold braces only: no initialiser lists
    if body.split('=').skip(1).any(|after| after.trim_start().starts_with('{')) {
        return None;
    }
    let flat = body.replace(['{', '}'], " ");
    let mut types: HashMap<String, String> = HashMap::new();
    let mut decls = vec![];
    let mut env: HashMap<String, String> = HashMap::new();
    let mut stmts: Vec<Stmt> = vec![];
    let mut result = None;
    let mut read_by_env: HashSet<String> = HashSet::new();
    let (mut folded, mut stored, mut loads_first) = (0, false, true);
    for raw in flat.split(';') {
        let stmt = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if stmt.is_empty() {
            continue;
        }
        if result.is_some() {
            return None;
        }
        if let Some(value) = stmt.strip_prefix("return ") {
            result = Some(substitute(value, &env));
            continue;
        }
        let mut stmt = stmt;
        if let Some((ty, name, init)) = declaration(&stmt) {
            types.insert(name.clone(), ty.clone());
            decls.push((ty, name.clone()));
            match init {
                Some(init) => stmt = format!("{name} = {init}"),
                None => continue,
            }
        }
        let Some((lhs, op, rhs)) = assignment(&stmt) else {
            // a bare call
            if !has_call(&stmt) || stored {
                return None;
            }
            stmts.push(Stmt { chain: None, store: None, value: substitute(&stmt, &env) });
            continue;
        };
        let local = types.get(lhs).filter(|ty| !ty.contains("volatile"));
        let address_taken = flat.contains(&format!("&{lhs}"));
        if let (Some(ty), false) = (local, address_taken) {
            let value = substitute(rhs, &env);
            if !has_call(rhs) {
                let value = if op.is_empty() {
                    value
                } else {
                    let old = env.get(lhs).cloned().unwrap_or_else(|| lhs.to_string());
                    format!("{old} {op} {}", operand(&value))
                };
                let value = if ty == "f32" || value.starts_with(&format!("({ty})")) { value } else { format!("({ty}) {}", operand(&value)) };
                if value.len() > LONGEST {
                    return None;
                }
                for (s, e) in idents(&value) {
                    read_by_env.insert(value[s..e].to_string());
                }
                env.insert(lhs.to_string(), operand(&value));
                folded += 1;
                continue;
            }
            if !op.is_empty() || stored || read_by_env.contains(lhs) {
                return None;
            }
            env.remove(lhs);
            stmts.push(Stmt { chain: None, store: None, value: format!("{lhs} = {value}") });
            continue;
        }
        // anything else writes memory
        if !op.is_empty() || has_call(rhs) || read_by_env.contains(lhs) {
            return None;
        }
        let value = substitute(rhs, &env);
        if stored && (value.contains("M2C_FIELD") || value.contains("->")) {
            loads_first = false;
        }
        stored = true;
        let store = match fields(lhs).first() {
            Some((0, end, base, offset)) if *end == lhs.len() => Some((lhs.to_string(), base.clone(), *offset)),
            _ => None,
        };
        let value = if store.is_some() { value } else { format!("{lhs} = {value}") };
        stmts.push(Stmt { chain: None, store, value });
    }
    Some(Body { decls, stmts, result, folded, loads_first })
}

#[derive(Clone, Copy, PartialEq)]
enum Order {
    Draft,
    Offset,
    Column,
}

/// A product of two field locals written with the lower offset first.
fn commute(text: &str, offsets: &HashMap<String, i64>) -> String {
    let mut out = text.to_string();
    for (a, x) in offsets {
        for (b, y) in offsets {
            if x > y {
                out = out.replace(&format!("({a} * {b})"), &format!("({b} * {a})"));
                out = out.replace(&format!("({a} * {b} "), &format!("({b} * {a} "));
            }
        }
    }
    out
}

/// A constant after casts and parentheses.
fn bare(value: &str) -> &str {
    let mut v = value.trim();
    loop {
        if let Some(rest) = v.strip_prefix("(f32)") {
            v = rest.trim_start();
        } else if v.starts_with('(') && closing(v, 0) == Some(v.len() - 1) {
            v = v[1..v.len() - 1].trim();
        } else {
            return v;
        }
    }
}

fn render(body: &Body, order: Order, commuted: bool) -> Option<String> {
    let mut stmts = body.stmts.clone();
    let mut result = body.result.clone();
    let mut inputs: Vec<(i64, String, String)> = vec![];
    let mut offsets: HashMap<String, i64> = HashMap::new();
    if order != Order::Draft {
        // stores last, through one pointer, each offset once
        let first = stmts.iter().position(|s| s.store.is_some())?;
        let stores = &stmts[first..];
        let base = stores[0].store.as_ref()?.1.clone();
        let mut seen = HashSet::new();
        if stores.len() < 4 || !stores.iter().all(|s| s.store.as_ref().is_some_and(|(_, b, k)| *b == base && seen.insert(*k))) {
            return None;
        }
        if order == Order::Column && !(seen.len() == 16 && seen.iter().all(|k| (0..64).contains(k) && k % 4 == 0)) {
            return None;
        }
        // every field read becomes a local set before the first store
        let mut lift = |text: &str| {
            let mut out = String::new();
            let mut from = 0;
            for (s, e, p, k) in fields(text) {
                if s < from {
                    continue;
                }
                let name = format!("in_{p}_{k:X}");
                if !offsets.contains_key(&name) {
                    offsets.insert(name.clone(), k);
                    inputs.push((k, name.clone(), text[s..e].to_string()));
                }
                out.push_str(&text[from..s]);
                out.push_str(&name);
                from = e;
            }
            out.push_str(&text[from..]);
            out
        };
        for s in &mut stmts {
            s.value = lift(&s.value);
        }
        if let Some(r) = &mut result {
            *r = lift(r);
        }
        if order == Order::Offset && !body.loads_first && inputs.is_empty() {
            return None;
        }
        inputs.sort();
        let zeros: Vec<i64> = stmts[first..].iter().filter(|s| bare(&s.value) == "0.0f").filter_map(|s| s.store.as_ref().map(|x| x.2)).collect();
        for s in &mut stmts[first..] {
            let Some((_, _, k)) = &s.store else { continue };
            let k = *k;
            // the zeros of one row of four chain together; a row's only zero chains with its column's
            if order == Order::Offset && bare(&s.value) == "0.0f" {
                let row = zeros.iter().filter(|z| *z / 16 == k / 16).count() > 1;
                s.chain = Some(if row { (1, k / 16) } else { (0, k % 16) });
            }
        }
        stmts[first..].sort_by_key(|s| {
            let k = s.store.as_ref().map_or(0, |x| x.2);
            if order == Order::Column {
                (0, ((k / 4) % 4, k / 16), k)
            } else if let Some(chain) = s.chain {
                (1, chain, k)
            } else {
                let constant = bare(&s.value).chars().all(|c| word(c) || c == '.');
                (if constant { 2 } else { 0 }, (0, 0), k)
            }
        });
    }
    let mut lines: Vec<String> = vec![];
    let mut i = 0;
    while i < stmts.len() {
        let s = &stmts[i];
        match &s.store {
            None => lines.push(format!("{};", s.value)),
            Some((target, _, k)) => {
                let mut targets = vec![target.clone()];
                while s.chain.is_some() && stmts.get(i + 1).is_some_and(|n| n.chain == s.chain) {
                    i += 1;
                    targets.push(stmts[i].store.as_ref()?.0.clone());
                }
                lines.push(format!("{} = {};", targets.join(" = "), if targets.len() > 1 { "0.0f" } else { s.value.as_str() }));
            }
        }
        i += 1;
    }
    if let Some(r) = &result {
        lines.push(format!("return {r};"));
    }
    if commuted {
        let before = lines.clone();
        lines = lines.iter().map(|l| commute(l, &offsets)).collect();
        if lines == before {
            return None;
        }
    }
    let used = |name: &str| lines.iter().any(|l| mentions(l, name));
    let mut out: Vec<String> = body.decls.iter().filter(|(ty, n)| ty.contains("volatile") || used(n)).map(|(ty, n)| format!("{ty} {n};")).collect();
    out.extend(inputs.iter().map(|(_, name, read)| format!("f32 {name} = {read};")));
    out.extend(lines);
    Some(out.iter().map(|l| format!("    {l}\n")).collect())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let a = part.opening + 1;
    let Some(b) = (a..part.end.min(source.len())).rev().find(|&i| source[i] == '}') else { return vec![] };
    let text: String = part.clean[a..b].iter().collect();
    if !text.is_ascii() {
        return vec![];
    }
    // only functions that compute floats
    if !idents(&text).iter().any(|&(s, e)| &text[s..e] == "f32") {
        return vec![];
    }
    let Some(body) = fold(&text) else { return vec![] };
    if body.folded < FEWEST {
        return vec![];
    }
    let mut seen: Vec<String> = vec![];
    for (order, commuted) in [(Order::Draft, false), (Order::Offset, false), (Order::Column, false), (Order::Column, true), (Order::Offset, true)] {
        if order == Order::Draft && !body.loads_first {
            continue;
        }
        let Some(new) = render(&body, order, commuted) else { continue };
        if new.len() <= LONGEST && !seen.contains(&new) {
            seen.push(new);
        }
    }
    seen.into_iter()
        .map(|new| {
            let mut out: Vec<char> = source[..a].to_vec();
            out.push('\n');
            out.extend(new.chars());
            out.extend_from_slice(&source[b..]);
            (cs(FAMILY), out)
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_leaf_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn temporaries_fold_into_the_return() {
        let src = "f32 f(void *p) {\n    f32 a;\n    f32 b;\n    f32 c;\n    do { a = M2C_FIELD(p, f32 *, 0); } while (0);\n    { b = M2C_FIELD(p, f32 *, 4); }\n    c = a * b;\n    c *= a;\n    return c + b;\n}\n";
        let r = run(src);
        assert_eq!(r.len(), 1);
        assert_eq!(
            r[0],
            "f32 f(void *p) {\n    return ((M2C_FIELD(p, f32 *, 0) * M2C_FIELD(p, f32 *, 4)) * M2C_FIELD(p, f32 *, 0)) + M2C_FIELD(p, f32 *, 4);\n}\n"
        );
    }

    #[test]
    fn stores_are_sorted_and_zero_runs_chained() {
        let src = "void f(void *p, f32 x) {\n    f32 z;\n    f32 a;\n    f32 b;\n    f32 c;\n    f32 d;\n    z = 0.0f;\n    d = x;\n    a = g(x);\n    b = a * d;\n    c = d * d;\n    M2C_FIELD(p, f32 *, 8) = c;\n    M2C_FIELD(p, f32 *, 0x10) = z;\n    M2C_FIELD(p, f32 *, 0x14) = z;\n    M2C_FIELD(p, f32 *, 0) = b;\n}\n";
        let r = run(src);
        assert!(r.iter().any(|t| t.contains("    a = g(x);\n    M2C_FIELD(p, f32 *, 0) = (a * x);\n    M2C_FIELD(p, f32 *, 8) = (x * x);\n    M2C_FIELD(p, f32 *, 0x10) = M2C_FIELD(p, f32 *, 0x14) = 0.0f;\n")), "{r:?}");
    }

    #[test]
    fn a_branch_keeps_the_body() {
        assert!(run("void f(f32 x) {\n    f32 a;\n    a = x;\n    if (a) g(a);\n}\n").is_empty());
    }
}
