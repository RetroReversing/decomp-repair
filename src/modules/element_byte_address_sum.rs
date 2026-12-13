//! Rust-only repair: a pointer to an element of a global array (`T *v = &G[i];`, `T *v = G + i;`) written as the
//! byte sum the game computed, with the array's address in a local (`T *base = G; T *v = (T *)(i * sizeof(T) +
//! (u32)base);`).
//!
//! A 422-instruction N64 sprite-drawing routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) walks a global table of 20-byte
//! records by index. The target scales the index first and adds the table's address after (`sll; addu; sll; lui;
//! addiu; addu $a0, $v1, $v0`), keeping the multiply in the loop. `&G[i]` and `G + i` let loop optimisation turn
//! `i * 20` into an induction variable; the sum through an integer keeps the order: 1323 -> 0 with the rest right
//! (695 -> 665 on an earlier draft). `address_indexed_global` and `scaled_index_byte_offset` write other shapes.
//!
//! The same program: `(u32)base` is the address on a 32-bit target, `i * sizeof(T)` the element's byte offset, and the
//! cast back gives the pointer `&G[i]` gave. Only declarations with an initializer at the head of a block, a global
//! (not a local or parameter) as the array, and a plain identifier as the index.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "element_byte_address_sum",
    families: &["element_byte_address_sum"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "element_byte_address_sum";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn fresh(body: &[char]) -> Text {
    for n in ["base", "table", "records", "first"] {
        if re(&format!(r"\b{n}\b")).search(body, 0).is_none() {
            return cs(n);
        }
    }
    cs("table_base")
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = slice(clean, 0, part.opening);
    let body = slice(clean, part.opening, part.end);
    let pattern = re(&format!(
        r"({IDENT})\s*\*\s*({IDENT})\s*=\s*(?:(?&)\s*({IDENT})\s*\[\s*({IDENT})\s*\]|({IDENT})\s*\+\s*({IDENT}))\s*;"
    ));
    let base = fresh(body);
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (s, e) = span(&m, 0);
        if s > 0 && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_') {
            continue;
        }
        // a declaration at a block's head: after `{` or another declaration's `;`
        if !matches!(rstrip(slice(clean, 0, s)).last(), Some(';') | Some('{')) {
            continue;
        }
        let t = group(clean, &m, 1);
        let ts: String = t.iter().collect();
        if matches!(ts.as_str(), "return" | "else" | "goto" | "case") {
            continue;
        }
        let (g, i) = if m[2 * 3].is_some() { (group(clean, &m, 3), group(clean, &m, 4)) } else { (group(clean, &m, 5), group(clean, &m, 6)) };
        let gs: String = g.iter().collect();
        let is: String = i.iter().collect();
        // the array is a global: declared before the function, never in it or its parameters
        // declared before the function (`extern T G[];`, `T *G;`) and not again inside it
        let global = re(&format!(r"\b{gs}\s*(?:\[|;)")).search(head, 0).is_some()
            && re(&format!(r"\b(?!return\b){IDENT}\s+\**\s*{gs}\s*[\[;=,]")).search(body, 0).is_none();
        if !global {
            continue;
        }
        if gs == is || re(r"^\d").search(i, 0).is_some() {
            continue;
        }
        let indent: Text = {
            let ls = clean[..s].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            clean[ls..s].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
        };
        let v = group(clean, &m, 2);
        let mut text: Text = vec![];
        text.extend_from_slice(t);
        text.extend(cs(" *"));
        text.extend_from_slice(&base);
        text.extend(cs(" = "));
        text.extend_from_slice(g);
        text.extend(cs(";\n"));
        text.extend_from_slice(&indent);
        text.extend_from_slice(t);
        text.extend(cs(" *"));
        text.extend_from_slice(v);
        text.extend(cs(" = ("));
        text.extend_from_slice(t);
        text.extend(cs(" *)("));
        text.extend_from_slice(i);
        text.extend(cs(" * sizeof("));
        text.extend_from_slice(t);
        text.extend(cs(") + (u32)"));
        text.extend_from_slice(&base);
        text.extend(cs(");"));
        let candidate = edit(source, &[(s, e, text)]);
        if candidate.as_slice() != source && !out.iter().any(|(_, c)| *c == candidate) {
            out.push((cs(FAMILY), candidate));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "element_byte_address_sum.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn writes_the_element_address_as_a_byte_sum() {
        let src = "typedef struct { s16 x, y; } Item;\nextern Item D_801E1E28[];\nextern s32 n;\nvoid f(void) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        Item *item = &D_801E1E28[i];\n        g(item->x);\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("        Item *base = D_801E1E28;\n        Item *item = (Item *)(i * sizeof(Item) + (u32)base);"), "{}", out[0]);
    }

    #[test]
    fn reads_the_pointer_sum_spelling_too() {
        let src = "typedef struct { s16 x; } Item;\nextern Item *D_8000;\nvoid f(s32 i) {\n    Item *item = D_8000 + i;\n    g(item->x);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("(Item *)(i * sizeof(Item) + (u32)base)"), "{}", out[0]);
    }

    #[test]
    fn leaves_locals_parameters_and_constant_indexes() {
        assert!(run("typedef struct { s16 x; } Item;\nvoid f(Item *a, s32 i) {\n    Item *item = &a[i];\n    g(item->x);\n}\n").is_empty());
        assert!(run("typedef struct { s16 x; } Item;\nextern Item G[];\nvoid f(void) {\n    Item *item = &G[3];\n    g(item->x);\n}\n").is_empty());
        assert!(run("typedef struct { s16 x; } Item;\nextern Item G[];\nvoid f(s32 i) {\n    Item G[4];\n    Item *item = &G[i];\n    g(item->x);\n}\n").is_empty());
    }
}
