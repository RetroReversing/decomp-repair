//! Rust-only repair: wrap two adjacent constant field stores in a plain compound block `{ ... }`.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` and `ido-7.1-ncc -O2 -mips2` without compiler
//! source): wrapping two consecutive single-use constant `s16` field stores
//! (`*(s16 *)(arg0 + 0x9C) = 0x18D; *(s16 *)(arg0 + 0xA6) = 1;`) in a plain `{ ... }` block
//! preserves their `addiu` register allocation order (`addiu $t8, 0x18D; addiu $t9, 1`) while
//! swapping their `sh` store scheduling order (`sh $t9, 0xA6($s0); sh $t8, 0x9C($s0)`) with
//! zero stack-frame cost. Measured 22 -> 2 under `ido-7.1` and 20 -> 0 under `ido-7.1-ncc` on
//! `func_8031F81C` (`aero-fighters-assaul`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_store_pair_compound_block";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 116,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const CONST_RHS: &str = r"(?:-?0x[0-9a-fA-F]+[uUlL]*|-?[0-9]+(?:\.[0-9]*)?[fFuUlL]*)";

fn is_const_field_store(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.ends_with(';') || trimmed.starts_with('{') || trimmed.contains("if ") || trimmed.contains("return ") {
        return false;
    }
    // Raw pointer-offset store: `*(s16 *)(arg0 + 0x9C) = 0x18D;`
    let raw_pat = re(&format!(
        r"^\*\s*\([^)]+\)\s*\([^;]+\)\s*=\s*{CONST_RHS}\s*;$"
    ));
    let chars = cs(trimmed);
    if raw_pat.search(&chars, 0).is_some() {
        return true;
    }
    // Struct field store: `arg0->f9C = 0x18D;`
    let field_pat = re(&format!(
        r"^{IDENT}(?:\s*(?:->|\.)\s*{IDENT})+\s*=\s*{CONST_RHS}\s*;$"
    ));
    field_pat.search(&chars, 0).is_some()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];

    let line_pat = re(r"(?m)^[^\n]+$");
    let lines: Vec<(usize, usize, String)> = finditer(&line_pat, body, 0, body.len())
        .into_iter()
        .map(|m| {
            let (ls, le) = span(&m, 0);
            let text: String = body[ls..le].iter().collect();
            (body_start + ls, body_start + le, text)
        })
        .collect();

    let mut out = Vec::new();
    for pair in lines.windows(2) {
        let (s1, e1, ref t1) = pair[0];
        let (s2, e2, ref t2) = pair[1];
        // Require the two statements to be directly adjacent lines (only a newline between them).
        if s2 != e1 + 1 || source.get(e1) != Some(&'\n') {
            continue;
        }
        if !is_const_field_store(t1) || !is_const_field_store(t2) {
            continue;
        }
        // Require matching indentation so we never span across block boundaries.
        let indent1: String = t1.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let indent2: String = t2.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if indent1 != indent2 {
            continue;
        }
        let wrapped = format!("{indent1}{{ {} {} }}", t1.trim(), t2.trim());
        out.push((cs(FAMILY), edit(source, &[(s1, e2, cs(&wrapped))])));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_store_pair_compound_block.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_adjacent_constant_field_stores() {
        let before = "\
void func_8031F81C(u8 *arg0) {
    *(s16 *)(arg0 + 0xB4) = 0x14;
    *(s16 *)(arg0 + 0x9C) = 0x18D;
    *(s16 *)(arg0 + 0xA6) = 1;
}
";
        let expected = "\
void func_8031F81C(u8 *arg0) {
    *(s16 *)(arg0 + 0xB4) = 0x14;
    { *(s16 *)(arg0 + 0x9C) = 0x18D; *(s16 *)(arg0 + 0xA6) = 1; }
}
";
        let out = variants(&cs(before), &cs("func_8031F81C"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))));
    }

    #[test]
    fn wraps_struct_field_stores_and_skips_non_const() {
        let before = "\
void f(struct S *p, s16 x) {
    p->a = x;
    p->b = 0x18D;
    p->c = 1;
}
";
        let expected = "\
void f(struct S *p, s16 x) {
    p->a = x;
    { p->b = 0x18D; p->c = 1; }
}
";
        let out = variants(&cs(before), &cs("f"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], (cs(FAMILY), cs(expected)));
    }
}
