//! float_products_by_home: the shared float products of a straight-line m2c draft written in one block before the
//! first store, in descending order of the homes their `spNN` names give.
//!
//! ```text
//! spB0[2] = *arg1 * s;               spB8 = *arg1 * s;          (the array as scalars)
//! temp_ft2 = spB0[2] * spB0[2];  ->  sp84 = spB4 * spB4;        (every product above the first store,
//! sp64 = temp_ft2;                   sp80 = spB0 * spB0;         highest home first)
//! out[0] = temp_ft2 + ...;           sp64 = spB8 * spB8;
//! temp_fv0_2 = (f64) spB0[2];        out[0] = sp64 + ...;       (double copies written where read)
//! ```
//!
//! Why (N64 IDO 5.3 `-O2`, a rotation matrix from an axis and an angle, m2c draft 3162 -> 0): uopt gives each shared
//! product a frame temporary in statement order from under the declared locals downwards, while ugen computes it only
//! where it is first needed. The draft writes each product where it is computed, so its order is the interleaved one;
//! the `spNN` names are the target's homes, and descending home is the statement order. Every step alone leaves the
//! score in the thousands (hoisting one product at a time stops at 2192), so the whole set is one child: products
//! hoisted and sorted, their temporaries merged, a local array read by constant index split into scalars, a sum of
//! two products with a home of its own written at its uses, and the declarations laid out top down by home with
//! the unnamed locals filling the holes. The second child leaves a scaled parameter in its own local; the first
//! writes it in place (`arg2 *= 0.5f;`).
//!
//! A JSON rule can't say it: the statements to move are any number, they sort by a number inside a name, and the
//! temporaries are substituted at every later use.
use std::collections::HashMap;

use super::csource::find;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "float_products_by_home";
/// Fewer products than this give the order nothing to decide that `independent_statement_swap` can't.
const MIN_PRODUCTS: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone)]
struct Decl {
    ty: String,
    name: String,
    count: Option<usize>,
}

#[derive(Clone)]
struct Statement {
    /// Empty for a call or a `return`: the whole statement is then `rhs`.
    lhs: String,
    rhs: String,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_identifier(t: &str) -> bool {
    t.chars().next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_') && t.chars().all(is_word)
}

/// Identifiers, numbers (with their point and suffix) and single punctuation, `->` kept whole.
fn tokens(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < c.len() {
        let start = i;
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        if is_word(c[i]) {
            let number = c[i].is_ascii_digit();
            while i < c.len() && (is_word(c[i]) || number && c[i] == '.') {
                i += 1;
            }
        } else if c[i] == '-' && c.get(i + 1) == Some(&'>') {
            i += 2;
        } else {
            i += 1;
        }
        out.push(c[start..i].iter().collect());
    }
    out
}

/// `text` with every whole identifier `name` (not a member) written `with`.
fn substitute(text: &str, name: &str, with: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < c.len() {
        if !is_word(c[i]) {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && is_word(c[i]) {
            i += 1;
        }
        let word: String = c[start..i].iter().collect();
        let member = out.ends_with('.') || out.ends_with("->");
        out.push_str(if word == name && !member { with } else { &word });
    }
    out
}

fn reads(text: &str, name: &str) -> usize {
    tokens(text).iter().filter(|t| *t == name).count()
}

/// Arithmetic on names and literals only: no call, load, address or index, so it can be computed anywhere its names hold.
fn is_pure(rhs: &str) -> bool {
    let t = tokens(rhs);
    let (mut i, mut value) = (0, false);
    while i < t.len() {
        if t[i] == "(" && matches!(t.get(i + 1).map(String::as_str), Some("f32" | "f64")) && t.get(i + 2).map(String::as_str) == Some(")") {
            i += 3;
            continue;
        }
        match t[i].as_str() {
            "(" if !value => {}
            ")" if value => {}
            "+" | "*" | "/" if value => value = false,
            // A minus is binary after a value and a negation before one.
            "-" => value = false,
            w if !value && w.chars().all(|c| is_word(c) || c == '.') => value = true,
            _ => return false,
        }
        i += 1;
    }
    value
}

/// Whether `rhs` has `op` outside any parentheses.
fn has_operator(rhs: &str, ops: &[char]) -> bool {
    let mut depth = 0i32;
    rhs.chars().any(|c| {
        depth += (c == '(') as i32 - (c == ')') as i32;
        depth == 0 && ops.contains(&c)
    })
}

/// The value of `rhs` as an operand: parenthesised when it has a binary operator or a cast of its own.
fn operand(rhs: &str) -> String {
    let single = is_identifier(rhs) || rhs.starts_with('(') && rhs.ends_with(')') && !has_operator(rhs, &['+', '-', '*', '/']) && rhs.matches('(').count() == 1;
    if single { rhs.to_string() } else { format!("({rhs})") }
}

fn home(name: &str) -> Option<usize> {
    let hex = name.strip_prefix("sp")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn declaration(line: &str) -> Option<Decl> {
    let body = line.trim().strip_suffix(';')?.trim();
    let (body, count) = match body.strip_suffix(']') {
        Some(rest) => {
            let (rest, n) = rest.rsplit_once('[')?;
            (rest.trim(), Some(n.trim().parse().ok()?))
        }
        None => (body, None),
    };
    let at = body.rfind(|c| !is_word(c))?;
    let (ty, name) = (body[..=at].trim(), &body[at + 1..]);
    let base = ty.trim_end_matches(['*', ' ']);
    if !is_identifier(name) || !is_identifier(base) || base == "return" {
        return None;
    }
    Some(Decl { ty: ty.to_string(), name: name.to_string(), count })
}

fn statement(line: &str) -> Option<Statement> {
    let body = line.trim().strip_suffix(';')?.trim();
    if body.contains(['{', '}', ';', '"', '\'', '?']) || body.contains("/*") || body.contains("//") {
        return None;
    }
    let first = tokens(body).first()?.clone();
    if matches!(first.as_str(), "if" | "for" | "while" | "do" | "goto" | "switch" | "else" | "case" | "break" | "continue") {
        return None;
    }
    let c: Vec<char> = body.chars().collect();
    let mut depth = 0i32;
    for i in 0..c.len() {
        depth += matches!(c[i], '(' | '[') as i32 - matches!(c[i], ')' | ']') as i32;
        if c[i] == '=' && depth == 0 {
            let before = i.checked_sub(1).map(|k| c[k]);
            if c.get(i + 1) == Some(&'=') || before.map_or(true, |b| "=!<>+-*/%&|^".contains(b)) {
                return None; // A comparison or a compound assignment: not a draft's plain line.
            }
            let lhs: String = c[..i].iter().collect();
            let rhs: String = c[i + 1..].iter().collect();
            return Some(Statement { lhs: lhs.trim().to_string(), rhs: rhs.trim().to_string() });
        }
    }
    if body.contains("++") || body.contains("--") {
        return None;
    }
    Some(Statement { lhs: String::new(), rhs: body.to_string() })
}

/// The function's header (through `{`), declarations and plain statements; `None` for anything with control flow.
fn parse(function: &str) -> Option<(String, Vec<Decl>, Vec<Statement>, String)> {
    let open = function.find('{')?;
    let close = function.rfind('}')?;
    let (mut decls, mut statements) = (vec![], vec![]);
    for line in function.get(open + 1..close)?.lines().filter(|l| !l.trim().is_empty()) {
        if statements.is_empty() && !line.contains('=') && !line.contains('(') {
            if let Some(d) = declaration(line) {
                decls.push(d);
                continue;
            }
        }
        statements.push(statement(line)?);
    }
    Some((function[..=open].to_string(), decls, statements, function[close..].to_string()))
}

fn assignments(statements: &[Statement], name: &str) -> Vec<usize> {
    (0..statements.len()).filter(|&i| statements[i].lhs == name).collect()
}

fn address_taken(statements: &[Statement], name: &str) -> bool {
    statements.iter().any(|s| {
        [&s.lhs, &s.rhs].iter().any(|text| {
            let t = tokens(text);
            (1..t.len()).any(|i| t[i] == name && t[i - 1] == "&")
        })
    })
}

fn replace_everywhere(statements: &mut [Statement], name: &str, with: &str) {
    for s in statements {
        s.lhs = substitute(&s.lhs, name, with);
        s.rhs = substitute(&s.rhs, name, with);
    }
}

/// An `f32 spB0[3];` read only by constant index, as `spB8`, `spB4`, `spB0`: an array keeps one home for the whole,
/// while the target's locals were numbered apart.
fn split_arrays(header: &str, decls: &mut Vec<Decl>, statements: &mut [Statement]) {
    let mut k = 0;
    while k < decls.len() {
        let d = decls[k].clone();
        k += 1;
        let (Some(count), Some(base), "f32") = (d.count, home(&d.name), d.ty.as_str()) else { continue };
        let names: Vec<String> = (0..count).rev().map(|i| format!("sp{:X}", base + 4 * i)).collect();
        let taken = |n: &str| n != d.name && (decls.iter().any(|o| o.name == n) || reads(header, n) > 0);
        if count < 2 || count > 16 || names.iter().any(|n| taken(n)) {
            continue;
        }
        let mut changed: Vec<Statement> = statements.to_vec();
        for s in &mut changed {
            for text in [&mut s.lhs, &mut s.rhs] {
                // `spB0[2]` -> a marker first: the last element's name is the array's own.
                for i in 0..count {
                    let mut from = 0;
                    let element = format!("{}[{i}]", d.name);
                    while let Some(p) = text[from..].find(&element).map(|p| p + from) {
                        if text[..p].chars().next_back().map_or(false, is_word) {
                            from = p + element.len();
                            continue;
                        }
                        text.replace_range(p..p + element.len(), &format!("__element{i}"));
                        from = p;
                    }
                }
            }
        }
        if changed.iter().any(|s| reads(&s.lhs, &d.name) + reads(&s.rhs, &d.name) > 0) {
            continue; // Read whole or by a variable index.
        }
        for i in 0..count {
            replace_everywhere(&mut changed, &format!("__element{i}"), &format!("sp{:X}", base + 4 * i));
        }
        statements.clone_from_slice(&changed);
        let parts = names.into_iter().map(|name| Decl { ty: d.ty.clone(), name, count: None });
        decls.splice(k - 1..k, parts);
        k += count - 1;
    }
}

/// Every name `rhs` reads is a parameter or a local assigned once, above statement `at`.
fn operands_hold(statements: &[Statement], rhs: &str, at: usize) -> bool {
    tokens(rhs).iter().filter(|t| is_identifier(t) && *t != "f32" && *t != "f64").all(|t| {
        let set = assignments(statements, t);
        set.len() <= 1 && set.iter().all(|&i| i < at)
    })
}

/// A temporary copied into a home local is that local; a `f64` temporary is written where it is read. Returns the
/// declarations whose locals are gone.
fn merge_temporaries(decls: &mut Vec<Decl>, statements: &mut Vec<Statement>) -> Vec<Decl> {
    let mut gone = vec![];
    let mut k = 0;
    while k < decls.len() {
        let d = decls[k].clone();
        let set = assignments(statements, &d.name);
        let plain = d.count.is_none() && home(&d.name).is_none() && set.len() == 1 && !address_taken(statements, &d.name);
        if !plain || !is_pure(&statements[set[0]].rhs) || !operands_hold(statements, &statements[set[0]].rhs, set[0]) {
            k += 1;
            continue;
        }
        let at = set[0];
        if statements[..=at].iter().any(|s| reads(&s.rhs, &d.name) > 0) {
            k += 1;
            continue;
        }
        let copy = (at + 1..statements.len()).find(|&i| {
            let s = &statements[i];
            s.rhs == d.name && home(&s.lhs).is_some() && assignments(statements, &s.lhs).len() == 1
                && decls.iter().any(|o| o.name == s.lhs && o.ty == d.ty)
        });
        if let Some(i) = copy {
            let into = statements[i].lhs.clone();
            // Nothing may read the home before the copy: it held nothing yet.
            if statements[..i].iter().any(|s| reads(&s.rhs, &into) > 0) {
                k += 1;
                continue;
            }
            statements.remove(i);
            replace_everywhere(statements, &d.name, &into);
        } else if d.ty == "f64" {
            let value = operand(&statements[at].rhs);
            statements.remove(at);
            replace_everywhere(statements, &d.name, &value);
        } else {
            k += 1;
            continue;
        }
        gone.push(decls.remove(k));
        // A temporary that fed this one may be a plain copy now.
        k = 0;
    }
    gone
}

/// A home local that only adds or subtracts other home locals has no statement of its own: it is uopt's.
fn inline_sums(decls: &mut Vec<Decl>, statements: &mut Vec<Statement>) {
    let mut k = 0;
    while k < decls.len() {
        let name = decls[k].name.clone();
        let set = assignments(statements, &name);
        if home(&name).is_some() && set.len() == 1 && !address_taken(statements, &name) {
            let rhs = statements[set[0]].rhs.clone();
            let sum = has_operator(&rhs, &['+', '-'])
                && !rhs.contains(['*', '/'])
                && is_pure(&rhs)
                && tokens(&rhs).iter().all(|t| !is_identifier(t) || home(t).is_some())
                && operands_hold(statements, &rhs, set[0])
                && statements[..=set[0]].iter().all(|s| reads(&s.rhs, &name) == 0);
            if sum {
                statements.remove(set[0]);
                replace_everywhere(statements, &name, &operand(&rhs));
                decls.remove(k);
                continue;
            }
        }
        k += 1;
    }
}

/// Moves every home-named product above the first memory store, highest home first. Returns the names moved.
fn hoist_products(decls: &[Decl], statements: &mut Vec<Statement>) -> Option<Vec<String>> {
    let store = statements.iter().position(|s| !s.lhs.is_empty() && !is_identifier(&s.lhs))?;
    let mut products: Vec<(usize, Statement)> = vec![];
    for d in decls.iter().filter(|d| d.ty == "f32" && d.count.is_none()) {
        let (Some(at), set) = (home(&d.name), assignments(statements, &d.name)) else { continue };
        if set.len() != 1 || address_taken(statements, &d.name) {
            continue;
        }
        let s = &statements[set[0]];
        if tokens(&s.rhs).iter().any(|t| t == "*") && is_pure(&s.rhs) {
            products.push((at, s.clone()));
        }
    }
    if products.len() < MIN_PRODUCTS {
        return None;
    }
    products.sort_by(|a, b| b.0.cmp(&a.0));
    let names: Vec<String> = products.iter().map(|p| p.1.lhs.clone()).collect();
    // The block goes where the first store is, or below the last operand set after it: then there is no place for it.
    let kept: Vec<Statement> = statements.iter().filter(|s| !names.contains(&s.lhs)).cloned().collect();
    let insert = kept.iter().position(|s| !s.lhs.is_empty() && !is_identifier(&s.lhs))?;
    for (rank, (_, p)) in products.iter().enumerate() {
        for word in tokens(&p.rhs).iter().filter(|t| is_identifier(t) && *t != "f32" && *t != "f64") {
            if let Some(other) = names.iter().position(|n| n == word) {
                if other >= rank {
                    return None; // Read before it would be written.
                }
                continue;
            }
            let set = assignments(&kept, word);
            if set.len() > 1 || set.iter().any(|&i| i >= insert) {
                return None;
            }
        }
    }
    // Nothing reads a product above the block.
    if statements[..store].iter().filter(|s| !names.contains(&s.lhs)).any(|s| names.iter().any(|n| reads(&s.rhs, n) > 0)) {
        return None;
    }
    let mut out = kept;
    out.splice(insert..insert, products.into_iter().map(|p| p.1));
    *statements = out;
    Some(names)
}

/// `t = p * 0.5f;` passed on, with the parameter `p` read nowhere else, as `p *= 0.5f;`.
fn scale_parameter_in_place(header: &str, decls: &[Decl], statements: &mut [Statement]) -> bool {
    for i in 0..statements.len() {
        let (temp, rhs) = (statements[i].lhs.clone(), statements[i].rhs.clone());
        let t = tokens(&rhs);
        if t.len() != 3 || t[1] != "*" || !t[2].starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let parameter = &t[0];
        if reads(header, parameter) != 1 || !decls.iter().any(|d| d.name == temp && d.count.is_none() && home(&temp).is_none()) {
            continue;
        }
        let uses = |name: &str| statements.iter().map(|s| reads(&s.lhs, name) + reads(&s.rhs, name)).sum::<usize>();
        if uses(parameter) != 1 || assignments(statements, &temp).len() != 1 || address_taken(statements, &temp) {
            continue;
        }
        if statements[..i].iter().any(|s| reads(&s.rhs, &temp) > 0) {
            continue;
        }
        let value = format!("{} {}", parameter, t[2]);
        replace_everywhere(statements, &temp, parameter);
        statements[i] = Statement { lhs: String::new(), rhs: value.replacen(' ', " *= ", 1) };
        return true;
    }
    false
}

/// Declarations top down: the home locals by home with the unnamed ones (then the merged-away ones, as unread locals)
/// in the holes between them, any unnamed left over, then the products by home.
fn lay_out(decls: &[Decl], gone: &[Decl], products: &[String]) -> Vec<Decl> {
    let word = |d: &Decl| d.count.is_none() && (matches!(d.ty.as_str(), "f32" | "s32" | "u32") || d.ty.ends_with('*'));
    if !decls.iter().all(word) {
        return decls.to_vec();
    }
    let mut named: Vec<&Decl> = decls.iter().filter(|d| home(&d.name).is_some() && !products.contains(&d.name)).collect();
    named.sort_by(|a, b| home(&b.name).cmp(&home(&a.name)));
    let mut fillers = decls.iter().filter(|d| home(&d.name).is_none()).chain(gone.iter().filter(|d| d.ty == "f32")).peekable();
    let live = decls.iter().filter(|d| home(&d.name).is_none()).count();
    let (mut out, mut used) = (vec![], 0);
    let mut above: Option<usize> = None;
    for d in named {
        let at = home(&d.name).unwrap_or(0);
        for _ in 0..above.map_or(0, |a| (a.saturating_sub(at) / 4).saturating_sub(1).min(64)) {
            if let Some(f) = fillers.next() {
                out.push(f.clone());
                used += 1;
            }
        }
        out.push(d.clone());
        above = Some(at);
    }
    out.extend(fillers.take(live.saturating_sub(used)).cloned());
    let mut rest: Vec<&Decl> = decls.iter().filter(|d| products.contains(&d.name)).collect();
    rest.sort_by(|a, b| home(&b.name).cmp(&home(&a.name)));
    out.extend(rest.into_iter().cloned());
    out
}

fn rewrite(function: &str, in_place: bool) -> Option<String> {
    let (header, mut decls, mut statements, tail) = parse(function)?;
    split_arrays(&header, &mut decls, &mut statements);
    let gone = merge_temporaries(&mut decls, &mut statements);
    inline_sums(&mut decls, &mut statements);
    let products = hoist_products(&decls, &mut statements)?;
    if in_place && !scale_parameter_in_place(&header, &decls, &mut statements) {
        return None;
    }
    let mut out = header;
    out.push('\n');
    for d in lay_out(&decls, &gone, &products) {
        let count = d.count.map_or(String::new(), |n| format!("[{n}]"));
        let gap = if d.ty.ends_with('*') { "" } else { " " };
        out.push_str(&format!("    {}{gap}{}{count};\n", d.ty, d.name));
    }
    out.push('\n');
    for s in statements {
        if s.lhs.is_empty() {
            out.push_str(&format!("    {};\n", s.rhs));
        } else {
            out.push_str(&format!("    {} = {};\n", s.lhs, s.rhs));
        }
    }
    out.push_str(&tail);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let body: String = source[s..e].iter().collect();
    // Cheap refusal before parsing: the homes must be m2c's names.
    if !body.contains(" sp") {
        return vec![];
    }
    [true, false]
        .into_iter()
        .filter_map(|in_place| rewrite(&body, in_place))
        .map(|text| {
            let mut child: Vec<char> = source[..s].to_vec();
            child.extend(text.chars());
            child.extend_from_slice(&source[e..]);
            (cs(FAMILY), child)
        })
        .filter(|(_, child)| child != source)
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_products_by_home.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const DRAFT: &str = "void f(f32 *out, f32 *in, f32 angle) {
    f32 spC4;
    f32 spB0[3];
    f32 sp84;
    f32 sp80;
    f32 sp7C;
    f32 sp70;
    f32 sp6C;
    f32 sp68;
    f32 temp_fs0;
    f32 temp_ft0;
    f32 temp_ft1;
    f32 temp_fv0;
    f64 temp_fv1;

    temp_fs0 = angle * 0.5f;
    spC4 = cosine(temp_fs0);
    temp_fv0 = sine(temp_fs0);
    spB0[2] = in[0] * temp_fv0;
    spB0[1] = in[1] * temp_fv0;
    spB0[0] = in[2] * temp_fv0;
    temp_ft0 = spC4 * spC4;
    sp68 = temp_ft0;
    temp_ft1 = spB0[1] * spB0[1];
    sp84 = temp_ft1;
    sp70 = spB0[0] * spB0[0];
    out[0] = temp_ft0 + temp_ft1;
    sp6C = sp68 - sp70;
    out[1] = sp6C + sp84;
    temp_fv1 = (f64) spC4;
    sp80 = (f32) (2.0 * temp_fv1);
    out[2] = sp80;
    sp7C = (f32) (temp_fv1 * spB0[2]);
    out[3] = sp7C - sp80;
}
";

    #[test]
    fn hoists_products_by_home_in_one_child() {
        let out = all(DRAFT);
        assert_eq!(out.len(), 2, "{out:?}");
        let want = "void f(f32 *out, f32 *in, f32 angle) {
    f32 spC4;
    f32 temp_fs0;
    f32 temp_fv0;
    f32 spB8;
    f32 spB4;
    f32 spB0;
    f32 sp84;
    f32 sp80;
    f32 sp7C;
    f32 sp70;
    f32 sp68;

    angle *= 0.5f;
    spC4 = cosine(angle);
    temp_fv0 = sine(angle);
    spB8 = in[0] * temp_fv0;
    spB4 = in[1] * temp_fv0;
    spB0 = in[2] * temp_fv0;
    sp84 = spB4 * spB4;
    sp80 = (f32) (2.0 * ((f64) spC4));
    sp7C = (f32) (((f64) spC4) * spB8);
    sp70 = spB0 * spB0;
    sp68 = spC4 * spC4;
    out[0] = sp68 + sp84;
    out[1] = (sp68 - sp70) + sp84;
    out[2] = sp80;
    out[3] = sp7C - sp80;
}
";
        assert_eq!(out[0], want);
        assert!(out[1].contains("temp_fs0 = angle * 0.5f;") && out[1].contains("cosine(temp_fs0)"), "{}", out[1]);
    }

    #[test]
    fn declines_control_flow_few_products_and_a_moving_operand() {
        assert!(all(&DRAFT.replace("out[2] = sp80;", "if (angle) out[2] = sp80;")).is_empty());
        assert!(all("void f(f32 *o, f32 a) {\n    f32 sp10;\n    f32 sp14;\n\n    sp14 = a * a;\n    sp10 = a * a;\n    o[0] = sp10 + sp14;\n}\n").is_empty());
        // `spC4` written again below the first store: a product reading it can't move above.
        assert!(all(&DRAFT.replace("out[2] = sp80;", "spC4 = in[0];")).is_empty());
    }
}
