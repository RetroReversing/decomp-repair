//! Rust-only repair: `dst = a & ~b;` written as `b = ~b; dst = b & a;` when `b` is dead afterwards.
//!
//! A hypothesis from the dumps, not checked in the compiler source: GCC's combine keeps the
//! complement of a narrow (`u16`) local as its own pseudo, and the commutative `and` then keeps a
//! `(subreg:SI (reg:HI a))` operand first whatever order the C names them in, so swapping `a & ~b`
//! to `~b & a` changes nothing. Complementing the local in place (or into a local of the same type)
//! makes both operands narrow pseudos, and the source order then decides `and $v0,$v0,$v1` versus
//! `and $v0,$v1,$v0`. Measured on an N64 game's controller-read loop under SN GCC 2.8.1
//! (`-G0 -mips3 -O2 -mgas -meb -mcpu=VR4300 -mhard-float -mfp64`): `D[i] = cur & ~prev;` scored 5
//! (one register row), `prev = ~prev; D[i] = prev & cur;` was exact.
//!
//! The rewrite is only offered when `b`'s next mention after the statement is a plain assignment
//! to it (or there is none), and its first mention in the function is an assignment, so a loop
//! that re-reads `b` at its top still sees a freshly assigned value.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "complement_operand_inplace",
    families: &["complement_operand_inplace"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "complement_operand_inplace";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// Whether the mention of `name` at `at` is a bare declaration (`T name;` or `T name, ...`).
fn declared_at(clean: &[char], at: usize, name: &str) -> bool {
    let mut i = at + name.chars().count();
    while i < clean.len() && (clean[i] == ' ' || clean[i] == '\t') {
        i += 1;
    }
    if !(i < clean.len() && (clean[i] == ';' || clean[i] == ',')) {
        return false;
    }
    // A declaration's name follows its type (`u16 prev;`, `u16 *prev;`); `x = prev;` and
    // `return prev;` are reads.
    let before: String = clean[..at].iter().collect();
    let before = before.trim_end();
    let word: String = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (before.ends_with('*') || !word.is_empty()) && word != "nruter"
}

/// Whether the mention of `name` at `at` in `clean` is a plain assignment (`name = ...`, not `==`).
fn assigned_at(clean: &[char], at: usize, name: &str) -> bool {
    let mut i = at + name.chars().count();
    while i < clean.len() && (clean[i] == ' ' || clean[i] == '\t') {
        i += 1;
    }
    i < clean.len() && clean[i] == '=' && clean.get(i + 1) != Some(&'=')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    // `dst = a OP ~b;` and `dst = ~b OP a;` with plain identifiers (dst may be an lvalue expression).
    let left = re(&format!(
        r"([ \t]*)([^;\{{\}}\n=]+?)\s*=\s*({IDENT})\s*([&|])\s*~\s*({IDENT})\s*;"
    ));
    let right = re(&format!(
        r"([ \t]*)([^;\{{\}}\n=]+?)\s*=\s*~\s*({IDENT})\s*([&|])\s*({IDENT})\s*;"
    ));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let mut found = vec![];
    for m in finditer(&left, clean, part.opening, part.end) {
        found.push((
            m.clone(),
            to_string(group(clean, &m, 3)),
            to_string(group(clean, &m, 5)),
        ));
    }
    for m in finditer(&right, clean, part.opening, part.end) {
        found.push((
            m.clone(),
            to_string(group(clean, &m, 5)),
            to_string(group(clean, &m, 3)),
        ));
    }

    for (m, a, b) in found {
        let indent = to_string(group(clean, &m, 1));
        let dst = to_string(group(clean, &m, 2)).trim().to_string();
        let op = to_string(group(clean, &m, 4));
        if a == b || dst.is_empty() {
            continue;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let mention = re(&format!(r"(?<![\w.>]){}\b", to_string(&escape(&cs(&b)))));
        let mentions: Vec<usize> = finditer(&mention, clean, part.opening, part.end)
            .iter()
            .map(|x| x[0].unwrap())
            .filter(|&p| !declared_at(clean, p, &b))
            .collect();
        // `dst` itself must not be `b` (the complement would be stored over the result).
        if dst == b {
            continue;
        }
        let Some(&first) = mentions.first() else {
            continue;
        };
        if !assigned_at(clean, first, &b) {
            continue;
        }
        if let Some(&next) = mentions.iter().find(|&&p| p >= end) {
            if !assigned_at(clean, next, &b) {
                continue;
            }
        }
        for ordered in [format!("{b} {op} {a}"), format!("{a} {op} {b}")] {
            let repl = format!("{indent}{b} = ~{b};\n{indent}{dst} = {ordered};");
            push(edit(source, &[(start, end, cs(&repl))]));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "complement_operand_inplace.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP: &str = "void func(void) {\n    s32 i;\n    u16 prev;\n    u16 cur;\n    for (i = 0; i < 4; i++) {\n        prev = D_held[i];\n        cur = D_pad[i];\n        D_held[i] = cur;\n        D_down[i] = cur & ~prev;\n    }\n}\n";

    #[test]
    fn complements_the_dead_operand_in_place() {
        let res = variants(&cs(LOOP), &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("        prev = ~prev;\n        D_down[i] = prev & cur;")
        }));
    }

    #[test]
    fn complement_written_first_is_found_too() {
        let src = LOOP.replace("cur & ~prev", "~prev & cur");
        let res = variants(&cs(&src), &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("prev = ~prev;\n        D_down[i] = prev & cur;")));
    }

    #[test]
    fn leaves_an_operand_that_is_read_later() {
        let src = LOOP.replace("cur & ~prev;\n", "cur & ~prev;\n        D_last = prev;\n");
        assert!(variants(&cs(&src), &cs("func")).is_empty());
    }

    #[test]
    fn leaves_a_parameter_read_on_the_next_iteration() {
        let src = "void func(u16 prev, u16 cur) {\n    s32 i;\n    for (i = 0; i < 4; i++) {\n        D_down[i] = cur & ~prev;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("func")).is_empty());
    }
}
