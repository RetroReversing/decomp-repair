//! A straight run of constant stores (`o->x70 = 0x44C; o->x78 = 0x44C; o->x6C = 1; ..`): name the run head's
//! nonzero integer constants in locals set before a `do { } while (0);` that closes the head of the run, every
//! use of each constant in the run reading its local.
//!
//! SN64 GCC 2.8.1 (sched.c, hypothesis from the -dS dumps): the first insn after a loop note depends on every
//! register set before it, so the constants' `li`s are launched together ahead of the fence, in the order they
//! were set, where the target builds them; written as literals each `li` sits beside its first store. A
//! 55-instruction camera initialiser built its four constants first this way (with -mfp32 and two loop-weight
//! wrappers from `local_weight_ladder` for the registers: 240 -> 0).
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "store_group_constant_fence";
const MAX_RUN: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 171,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(word: &str) -> bool {
    let mut chars = word.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn literal_value(word: &str) -> Option<i64> {
    let (neg, w) = match word.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, word),
    };
    let v = if let Some(hex) = w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()?
    } else if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) {
        w.parse().ok()?
    } else {
        return None;
    };
    Some(if neg { -v } else { v })
}

/// A plain lvalue: `a`, `a[k]`, `a->f`, `a.f` (one level).
fn is_lvalue(text: &str) -> bool {
    if is_ident(text) {
        return true;
    }
    if let Some((base, field)) = text.split_once("->").or_else(|| text.split_once('.')) {
        return is_ident(base.trim()) && is_ident(field.trim());
    }
    if let Some((base, rest)) = text.split_once('[') {
        return is_ident(base.trim()) && rest.strip_suffix(']').map(|i| literal_value(i.trim()).is_some()).unwrap_or(false);
    }
    false
}

/// `(lvalue, value)` for a line holding one store of a literal or identifier.
fn parse_store(line: &str) -> Option<(String, String)> {
    let text = line.trim().strip_suffix(';')?;
    if text.contains(';') || text.contains("==") {
        return None;
    }
    let (left, right) = text.split_once('=')?;
    let (left, right) = (left.trim(), right.trim());
    if left.ends_with(|c| "+-*/%&|^<>!".contains(c)) || !is_lvalue(left) {
        return None;
    }
    (literal_value(right).is_some() || is_ident(right)).then(|| (left.to_string(), right.to_string()))
}

fn word_in(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find(word) {
        let start = from + found;
        let end = start + word.len();
        let before = start == 0 || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let after = end == bytes.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

fn fresh(body: &str, taken: &[String], base: &str) -> String {
    let mut n = 0;
    loop {
        let name = format!("{base}{n}");
        if !word_in(body, &name) && !taken.contains(&name) {
            return name;
        }
        n += 1;
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body: String = part.body().iter().collect();
    if word_in(&body, "goto") || word_in(&body, "volatile") || word_in(&body, "asm") {
        return vec![];
    }
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let stores: Vec<Option<(String, String)>> = clean.iter().map(|l| parse_store(l)).collect();
    let decl_at = clean.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
    let mut output = Vec::new();
    let mut i = 0;
    while i < stores.len() {
        if stores[i].is_none() {
            i += 1;
            continue;
        }
        let start = i;
        while i < stores.len() && stores[i].is_some() {
            i += 1;
        }
        let end = i;
        if end - start < 3 || end - start > MAX_RUN {
            continue;
        }
        let run: Vec<&(String, String)> = stores[start..end].iter().map(|s| s.as_ref().unwrap()).collect();
        // the run's stores of nonzero literals; declarations would read as stores too, so skip `T x = ..` lines
        if run.iter().any(|(l, _)| !l.contains("->") && !l.contains('.') && !l.contains('[') && clean[start..end].iter().any(|c| c.trim_start().starts_with("s32 "))) {
            continue;
        }
        let indent: String = lines[start].chars().take_while(|c| c.is_whitespace()).collect();
        for close in 2..=run.len() {
            // constants of the fenced head, in first-use order
            let mut constants: Vec<String> = Vec::new();
            for (_, value) in &run[..close] {
                if literal_value(value).map(|v| v != 0).unwrap_or(false) && !constants.contains(value) {
                    constants.push(value.clone());
                }
            }
            if constants.len() < 2 {
                continue;
            }
            let mut names: Vec<String> = Vec::new();
            for _ in &constants {
                let n = fresh(&body, &names, "k");
                names.push(n);
            }
            let local = |value: &str| constants.iter().position(|c| c == value).map(|k| names[k].clone());
            let mut out: Vec<String> = Vec::new();
            for (n, c) in names.iter().zip(&constants) {
                out.push(format!("{indent}{n} = {c};"));
            }
            out.push(format!("{indent}do {{"));
            for (k, (left, value)) in run.iter().enumerate() {
                if k == close {
                    out.push(format!("{indent}}} while (0);"));
                }
                let v = local(value).unwrap_or_else(|| value.clone());
                out.push(format!("{indent}{left} = {v};"));
            }
            if close == run.len() {
                out.push(format!("{indent}}} while (0);"));
            }
            let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            all.splice(start..end, out);
            all.insert(decl_at, format!("{indent}s32 {};", names.join(", ")));
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(all.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_group_constant_fence.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(Obj *o) {\n    o->x70 = 0x44C;\n    o->x78 = 0x44C;\n    o->x6C = 1;\n    o->x10 = 0;\n    o->x14 = -0x800;\n    o->x80 = -0x800;\n    g(o);\n}\n";

    #[test]
    fn names_the_head_constants_before_a_fence() {
        let texts: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(texts.iter().any(|t| t.contains(
            "    k0 = 0x44C;\n    k1 = 1;\n    do {\n    o->x70 = k0;\n    o->x78 = k0;\n    o->x6C = k1;\n    } while (0);\n    o->x10 = 0;"
        )), "{}", texts.join("\n----\n"));
        assert!(texts.iter().any(|t| t.contains("k2 = -0x800;") && t.contains("o->x80 = k2;")));
        assert!(texts.iter().all(|t| t.starts_with("void f(Obj *o) {\n    s32 k0")));
    }

    #[test]
    fn declines_runs_without_two_constants() {
        let one = "void f(Obj *o) {\n    o->a = 0;\n    o->b = 7;\n    o->c = 0;\n    g(o);\n}\n";
        assert!(variants(&cs(one), &cs("f")).is_empty());
        let jump = SOURCE.replace("    g(o);\n", "    goto out;\n");
        assert!(variants(&cs(&jump), &cs("f")).is_empty());
    }
}
