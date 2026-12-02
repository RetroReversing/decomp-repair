//! empty_arm_dead_store: an empty arm of an `else if` chain (`} else if (x == 1) {\n    }`) given a dead store
//! of a scalar local that is assigned again before it is read (`i = 0;`), one child per arm and local.
//!
//! SN GCC 2.8.1 (a 704-instruction N64 model-projection function whose transform is a 50-arm `else if` chain on
//! one field): cse.c follows at most PATHLENGTH (10) branches along one extended basic block, so where a new block
//! starts, and with it where the field is loaded again (`lw $v1, 0x80($a0)`), depends on how many conditional
//! jumps the chain has at cse time. An empty arm is folded into one `beq` to the chain's end by jump.c before
//! cse runs and adds no path entry; the same arm holding a store that flow.c deletes later keeps its own
//! `bne` around it until after cse and adds exactly one. The target reloaded the field one test earlier than
//! every faithful spelling of the chain (70); the dead `i = 0;` in the `== 1` arm moved the reload and matched
//! (70 -> 0). Hypothesis from the cse.c source and that one function: label it so.
use super::pattern_repairs::{finditer, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "empty_arm_dead_store";
const LIMIT: usize = 48;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The next whole-word occurrence of `name` in `text` from `from`.
fn next_word(text: &[char], name: &[char], from: usize) -> Option<usize> {
    let n = name.len();
    let mut i = from;
    while i + n <= text.len() {
        if text[i..i + n] == *name
            && (i == 0 || !is_ident(text[i - 1]))
            && (i + n == text.len() || !is_ident(text[i + n]))
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Whether the occurrence of `name` at `at` is a plain assignment (`name = `, not `==`).
fn assigned_at(text: &[char], at: usize, n: usize) -> bool {
    let mut j = at + n;
    while j < text.len() && (text[j] == ' ' || text[j] == '\t') {
        j += 1;
    }
    j + 1 < text.len() && text[j] == '=' && text[j + 1] != '='
}

/// Scalar integer locals declared alone on a line (`    u32 i;`).
fn scalar_locals(source: &[char]) -> Vec<(usize, Vec<char>)> {
    let rx = re_m(r"^[ \t]+(?:unsigned |signed )?(?:s8|u8|s16|u16|s32|u32|int|short|char|long)[ \t]+([A-Za-z_]\w*)[ \t]*;");
    finditer(&rx, source, 0, source.len())
        .into_iter()
        .map(|m| (m[0].unwrap(), source[m[2].unwrap()..m[3].unwrap()].to_vec()))
        .collect()
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("else if") {
        return vec![];
    }
    let locals = scalar_locals(source);
    if locals.is_empty() {
        return vec![];
    }
    // `} else if (...) {` followed by a line holding only the closing `}` of the arm
    let rx = re_m(r"\}[ \t]*else[ \t]+if[ \t]*\([^\n]*\)[ \t]*\{[ \t]*\n([ \t]*)\}");
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let (ind_a, ind_b) = (m[2].unwrap(), m[3].unwrap());
        let indent: String = source[ind_a..ind_b].iter().collect();
        for (decl, name) in &locals {
            if *decl > ind_a {
                continue;
            }
            // dead: the local's next mention after the arm is an assignment
            let Some(at) = next_word(source, name, ind_b) else { continue };
            if !assigned_at(source, at, name.len()) {
                continue;
            }
            let line: String = format!("{}    {} = 0;\n", indent, name.iter().collect::<String>());
            let mut next: Vec<char> = source[..ind_a].to_vec();
            next.extend(line.chars());
            next.extend_from_slice(&source[ind_a..]);
            if !out.iter().any(|(_, t)| *t == next) {
                out.push((cs(FAMILY), next));
            }
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "empty_arm_dead_store.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn stores_a_later_assigned_local_in_the_empty_arm() {
        let src = "void f(s32 *o) {\n    u32 i;\n    s32 k;\n    if (o[0] == 2) {\n        o[1] = 3;\n    } else if (o[0] == 1) {\n    } else if (o[0] == 4) {\n        o[2] = 1;\n    }\n    i = 0;\n    while (i < 4) {\n        i++;\n    }\n    k = o[1];\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("} else if (o[0] == 1) {\n        i = 0;\n    } else if"));
        assert!(out[1].contains("} else if (o[0] == 1) {\n        k = 0;\n    } else if"));
    }

    #[test]
    fn skips_a_local_read_after_the_arm() {
        let src = "s32 f(s32 *o) {\n    s32 k;\n    k = 2;\n    if (o[0] == 2) {\n        o[1] = 3;\n    } else if (o[0] == 1) {\n    }\n    return k;\n}\n";
        assert!(one(src).is_empty());
    }

    #[test]
    fn needs_an_empty_arm() {
        let src = "void f(s32 *o) {\n    u32 i;\n    if (o[0] == 2) {\n        o[1] = 3;\n    } else if (o[0] == 1) {\n        o[1] = 2;\n    }\n    i = 0;\n}\n";
        assert!(one(src).is_empty());
    }
}
