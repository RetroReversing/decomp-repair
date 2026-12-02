//! One straight-line statement that names a constant's local (a local set only from a literal or an address,
//! `kd = 0x1388;`) wrapped in a one-shot scope one or two deep: `do { do { o->x6C = one; } while (0); } while (0);`.
//!
//! GCC 2.x local-alloc and global-alloc rank pseudos by references weighted by loop depth (flow.c counts one more
//! per loop round a reference), and a `do { } while (0);` is a loop that emits nothing. Constants named in locals
//! to launch them before a fence (`store_target_order_groups`, `store_group_constant_fence`) then compete for the
//! same few registers, and which one the target gives `$v0` or `$v1` is decided by such weight. A 55-instruction
//! camera initialiser (SN64 GCC 2.8.1, -mfp32) went 55 -> 30 with its `x6C = one` store two deep, then 30 -> 0 with
//! the `ke = 0x3E8` set and one `x94 = kd` store one deep each (the second alone scores 280: the chain's lookahead
//! or combination step takes the pair). Statements inside loops are `statement_weight_scope`'s.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "constant_local_weight_scope";
const MAX_STATEMENTS: usize = 40;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 172,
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

fn is_constant(value: &str) -> bool {
    let v = value.trim();
    let w = v.strip_prefix('-').unwrap_or(v).trim();
    let number = !w.is_empty()
        && (w.chars().all(|c| c.is_ascii_digit())
            || (w.len() > 2 && (w.starts_with("0x") || w.starts_with("0X")) && w[2..].chars().all(|c| c.is_ascii_hexdigit())));
    // an address: `&sym`, `(T *)&sym + 8`, a bare function name is not told from a variable, so leave it out
    number || (v.contains('&') && !v.contains("&&") && !v.contains("->") && !v.contains('['))
}

fn words(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).collect()
}

/// `(local, value)` of `local = value;` on its own line.
fn set(line: &str) -> Option<(String, String)> {
    let text = line.trim().strip_suffix(';')?;
    let (left, right) = text.split_once('=')?;
    let left = left.trim();
    if !is_ident(left) || right.starts_with('=') || text.contains(';') {
        return None;
    }
    Some((left.to_string(), right.trim().to_string()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || ["goto", "for", "while (1)", "switch"].iter().any(|w| body.contains(w)) {
        return vec![];
    }
    // the constants' locals: set exactly once, from a literal or an address
    let mut sets: Vec<(String, usize, bool)> = Vec::new(); // (local, times set, constant)
    for line in &clean {
        if let Some((local, value)) = set(line) {
            match sets.iter_mut().find(|(l, _, _)| *l == local) {
                Some(entry) => entry.1 += 1,
                None => sets.push((local, 1, is_constant(&value))),
            }
        }
    }
    let constants: Vec<&String> = sets.iter().filter(|(_, n, c)| *n == 1 && *c).map(|(l, _, _)| l).collect();
    if constants.is_empty() {
        return vec![];
    }
    // straight code: brace depth counted only from `do {`/`} while (0);` fences
    let mut output = Vec::new();
    let mut count = 0;
    let mut candidates: Vec<usize> = Vec::new();
    for (k, line) in clean.iter().enumerate() {
        let t = line.trim();
        if k + 1 == clean.len() && t == "}" {
            break; // the body's own closing brace
        }
        if t.contains('{') || t.contains('}') {
            let fence = t == "do {" || t == "} while (0);";
            let one_line = t.starts_with("do {") && t.ends_with("} while (0);");
            if !fence && !one_line {
                return vec![];
            }
            continue;
        }
        if !t.ends_with(';') || t.starts_with("return") || !t.contains('=') || t.contains("==") {
            continue;
        }
        let names = words(t);
        if !constants.iter().any(|c| names.contains(&c.as_str())) {
            continue;
        }
        // a declaration (`s32 k0 = 1;`) cannot be wrapped
        if names.first().map(|w| matches!(*w, "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "int" | "void")).unwrap_or(false) {
            continue;
        }
        count += 1;
        if count > MAX_STATEMENTS {
            break;
        }
        candidates.push(k);
    }
    let wrap = |k: usize, deep: usize| -> String {
        let indent: String = lines[k].chars().take_while(|c| c.is_whitespace()).collect();
        format!("{indent}{}{}{}", "do { ".repeat(deep), lines[k].trim(), " } while (0);".repeat(deep))
    };
    let emit = |edits: &[(usize, usize)], output: &mut Vec<(Vec<char>, Vec<char>)>| {
        let mut all: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for &(k, deep) in edits {
            all[k] = wrap(k, deep);
        }
        let mut child: Vec<char> = source[..part.opening + 1].to_vec();
        child.extend(all.join("\n").chars());
        child.extend(source[part.end - 1..].iter());
        output.push((cs(FAMILY), child));
    };
    for &k in &candidates {
        for deep in 1..=2 {
            emit(&[(k, deep)], &mut output);
        }
    }
    // a constant's set one deep with one statement naming another constant (and not it) one deep: two rivals'
    // weights moved together, where either alone can score worse (the camera initialiser's last 30)
    for &k in &candidates {
        let Some((local, _)) = set(clean[k]) else { continue };
        if !constants.contains(&&local) {
            continue;
        }
        for &j in &candidates {
            let names = words(clean[j].trim());
            if j != k && !names.contains(&local.as_str()) && set(clean[j]).map(|(l, _)| !constants.contains(&&l)).unwrap_or(true) {
                emit(&[(k, 1), (j, 1)], &mut output);
            }
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_local_weight_scope.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(Obj *o) {\n    s32 one, kd;\n    one = 1;\n    kd = 0x1388;\n    do {\n    o->x6C = one;\n    } while (0);\n    o->x94 = kd;\n    o->x10 = 0;\n    g(o);\n}\n";

    #[test]
    fn wraps_each_statement_naming_a_constant_local() {
        let texts: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect();
        assert!(texts.iter().any(|t| t.contains("    do { do { o->x6C = one; } while (0); } while (0);\n")), "{}", texts.join("\n--\n"));
        assert!(texts.iter().any(|t| t.contains("    do { kd = 0x1388; } while (0);\n")));
        assert!(texts.iter().any(|t| t.contains("    do { o->x94 = kd; } while (0);\n")));
        assert!(texts.iter().all(|t| !t.contains("do { o->x10")));
        assert!(texts.iter().any(|t| t.contains("    do { kd = 0x1388; } while (0);\n") && t.contains("    do { do { o->x6C = one; } while (0); } while (0);\n") == false && t.contains("    do { o->x6C = one; } while (0);\n")));
        assert_eq!(texts.len(), 8 + 2);
    }

    #[test]
    fn declines_loops_and_locals_set_twice() {
        let looped = SOURCE.replace("    o->x10 = 0;\n", "    while (o->x10) { o->x10--; }\n");
        assert!(variants(&cs(&looped), &cs("f")).is_empty());
        let twice = "void f(Obj *o) {\n    s32 k;\n    k = 1;\n    o->a = k;\n    k = 2;\n    o->b = k;\n}\n";
        assert!(variants(&cs(twice), &cs("f")).is_empty());
    }
}
