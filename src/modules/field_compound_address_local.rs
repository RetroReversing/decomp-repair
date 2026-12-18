//! Extract a field compound assignment's lvalue address into a block-local pointer:
//! `b->prev->size += expr;` -> `{ u32 *fp0 = &b->prev->size; *fp0 += expr; }`
//! (and likewise for `M2C_FIELD(base, T *, off) += expr;`).
//!
//! Hypothesis (IDO source is unavailable): under IDO 7.1 `-O2`, a direct compound
//! update `b->prev->size += expr;` emits `lw`/`sw` at offset `4($r)` off the base
//! pointer, whereas staging `&b->prev->size` in a local pointer causes IDO to
//! materialize `addiu $v1, $a1, 4` (often hoisted above the enclosing guard branch)
//! and access `0($v1)`, shifting the surrounding register allocation to match.
//! Proven on `aero-fighters-assaul` `func_802C66AC` (465 -> 0).
use std::collections::HashMap;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "field_compound_address_local";
const LIMIT: usize = 8;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 446,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn tx(t: &[char]) -> String {
    t.iter().collect()
}

fn fresh(source: &[char], stem: &str) -> String {
    let mut index = 0;
    while re(&format!(r"\b{stem}{index}\b")).search(source, 0).is_some() {
        index += 1;
    }
    format!("{stem}{index}")
}

/// Collect unambiguous scalar field types declared inside `struct` definitions in `source`.
fn collect_struct_field_types(clean: &[char]) -> HashMap<String, Option<String>> {
    let mut map: HashMap<String, Option<String>> = HashMap::new();
    let struct_rx = re(r"\bstruct\b[^{;]*\{");
    let field_rx = re_m(
        r"^[ \t]*((?:unsigned\s+|signed\s+)?(?:u8|s8|u16|s16|u32|s32|f32|f64|char|short|int|long|float|double))\s+([A-Za-z_][A-Za-z0-9_]*)\s*;",
    );
    let mut pos = 0;
    while let Some(hit) = struct_rx.search(clean, pos) {
        let open = hit[1].unwrap() - 1;
        // Find matching '}'
        let mut depth = 0i32;
        let mut close = None;
        for (i, &c) in clean.iter().enumerate().skip(open) {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    close = Some(i);
                    break;
                }
            }
        }
        let Some(end) = close else {
            break;
        };
        for fhit in finditer(&field_rx, clean, open + 1, end) {
            let ftype = tx(group(clean, &fhit, 1))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let fname = tx(group(clean, &fhit, 2));
            map.entry(fname)
                .and_modify(|existing| {
                    if existing.as_deref() != Some(ftype.as_str()) {
                        *existing = None;
                    }
                })
                .or_insert(Some(ftype));
        }
        pos = end + 1;
    }
    map
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let field_types = collect_struct_field_types(clean);
    let local = fresh(source, "fp");

    // 1. Struct member chain compound assignment: `a->b->field += rhs;`
    let member_rx = re_m(&format!(
        r"^([ \t]*)({IDENT}(?:\s*->\s*{IDENT})*\s*->\s*({IDENT}))\s*(\+=|-=|\|=|&=|\^=)\s*([^\n;{{}}]+);[ \t]*$"
    ));
    // 2. M2C_FIELD compound assignment: `M2C_FIELD(base, T *, off) += rhs;`
    let m2c_rx = re_m(
        r"^([ \t]*)(M2C_FIELD\s*\([^,\n;]+,\s*([A-Za-z_][A-Za-z0-9_\s]*?)\s*\*\s*,[^)\n;]+\))\s*(\+=|-=|\|=|&=|\^=)\s*([^\n;{}]+);[ \t]*$",
    );

    let mut out: Vec<(Text, Text)> = Vec::new();

    for hit in finditer(&member_rx, clean, part.opening + 1, part.end) {
        let field = tx(group(clean, &hit, 3));
        let Some(Some(ftype)) = field_types.get(&field) else {
            continue;
        };
        let indent = tx(group(clean, &hit, 1));
        let lhs = tx(group(clean, &hit, 2));
        let op = tx(group(clean, &hit, 4));
        let rhs = tx(group(clean, &hit, 5));
        let repl = format!("{indent}{{ {ftype} *{local} = &{lhs}; *{local} {op} {rhs}; }}");
        let child = edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&repl))]);
        if child != source && !out.iter().any(|(_, c)| c == &child) {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }

    for hit in finditer(&m2c_rx, clean, part.opening + 1, part.end) {
        let ftype = tx(group(clean, &hit, 3))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if ftype.is_empty() || ftype.contains('*') {
            continue;
        }
        let indent = tx(group(clean, &hit, 1));
        let lhs = tx(group(clean, &hit, 2));
        let op = tx(group(clean, &hit, 4));
        let rhs = tx(group(clean, &hit, 5));
        let repl = format!("{indent}{{ {ftype} *{local} = &{lhs}; *{local} {op} {rhs}; }}");
        let child = edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), cs(&repl))]);
        if child != source && !out.iter().any(|(_, c)| c == &child) {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg] = args else {
        return None;
    };
    (name == "field_compound_address_local.variants").then(|| {
        list(&variants(&text(source), &text(name_arg)), |(family, child)| {
            tuple(&[s(family), s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_struct_field_compound_address_pointer() {
        let source = concat!(
            "typedef struct Blk {\n",
            "    s16 magic;\n",
            "    s16 used;\n",
            "    u32 size;\n",
            "    struct Blk *next;\n",
            "    struct Blk *prev;\n",
            "} Blk;\n",
            "\n",
            "void func_802C66AC(Blk **arg0, void *arg1) {\n",
            "    Blk *b;\n",
            "    b = (Blk *)arg1 - 1;\n",
            "    if (b->prev != NULL && b->prev->used != 0) {\n",
            "        b->prev->size += b->size + sizeof(Blk);\n",
            "    }\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("func_802C66AC"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs(FAMILY));
        let got = tx(&out[0].1);
        assert!(got.contains("        { u32 *fp0 = &b->prev->size; *fp0 += b->size + sizeof(Blk); }"));
    }

    #[test]
    fn extracts_m2c_field_compound_address_pointer() {
        let source = concat!(
            "void f(void *temp_a1, void *temp_v0) {\n",
            "    M2C_FIELD(temp_a1, s32 *, 4) += M2C_FIELD(temp_v0, s32 *, 4) + 0x10;\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("f"));
        assert_eq!(out.len(), 1);
        let got = tx(&out[0].1);
        assert!(got.contains("    { s32 *fp0 = &M2C_FIELD(temp_a1, s32 *, 4); *fp0 += M2C_FIELD(temp_v0, s32 *, 4) + 0x10; }"));
    }

    #[test]
    fn skips_unknown_or_ambiguous_struct_field_types() {
        let source = concat!(
            "typedef struct A { u32 size; } A;\n",
            "typedef struct B { s16 size; } B;\n",
            "void f(A *p) {\n",
            "    p->size += 4;\n",
            "    p->other += 1;\n",
            "}\n",
        );
        assert!(variants(&cs(source), &cs("f")).is_empty());
    }
}
