//! pointer_slot_base_local: a slot of a table reached through a global pointer (`extern Node *gNodes;`), written
//! `v = &gNodes[i];`, rewritten with the pointer copied into a local first and the byte offset added to it
//! (`t = gNodes; v = (Node *)(i * sizeof(Node) + (s32)t);`).
//!
//! Why (SN64 GCC 2.8.1 `-O2 -mfp64`, a 626-instruction N64 actor update, 170 -> 0): `&gNodes[i]` adds the scaled
//! index to the loaded pointer as `addu $v1, $v1(base), $v0(scaled)`, the base register first and reused as the
//! destination; the target adds `addu $v0, $v0(scaled), $v1(base)`, the scaled index first and kept as the result.
//! The integer spelling `i * sizeof(Node) + (s32)gNodes` gives that order but loads the pointer early (`lui` moved
//! up next to the index arithmetic, 170 -> 355); the pointer copied into its own local just before keeps the load
//! where the target has it and the operands in its order. The plain cast form is offered too.
//!
//! Offered for each statement `v = &P[i];` (at any depth) where `P` is declared `extern T *P;` (before the function
//! or in the header) and `v` is a pointer local of the function: one child with the base local (`<v>_base`, declared
//! after `v`), one with the cast alone.
use super::arm_block_support::{brace_pairs, local_declaration, statements, IDENT};
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_slot_base_local",
    families: &["pointer_slot_base_local"],
    needs: &["source", "name", "header"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "pointer_slot_base_local";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `extern T *NAME;` declarations: (NAME, T).
fn pointers(text: &[char]) -> Vec<(String, String)> {
    let clean = blank(text);
    re_m(&format!(r"^[ \t]*extern\s+((?:(?:const|volatile|struct|union|unsigned|signed)\s+)*{IDENT})\s*\*\s*({IDENT})\s*;"))
        .find_all(&clean)
        .iter()
        .map(|m| (st(&clean[m[4].unwrap()..m[5].unwrap()]), st(&clean[m[2].unwrap()..m[3].unwrap()])))
        .collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut known = pointers(slice(clean, 0, part.opening));
    known.extend(pointers(header));
    if known.is_empty() {
        return vec![];
    }
    let Some(Some(mut pairs)) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    pairs.sort();
    let slot = re(&format!(r"\A\s*({IDENT})\s*=(?!=)\s*&\s*({IDENT})\s*\[([^\[\];]+)\]\s*;\s*\Z"));
    let body = st(&clean[part.opening..part.end]);
    let mut out: Vec<(String, Text)> = vec![];
    for (open, shut) in pairs {
        let Some(spans) = statements(clean, open as isize + 1, shut as isize) else { continue };
        for (start, end) in spans {
            let text = &clean[start..end];
            let Some(m) = slot.match_at(text, 0) else { continue };
            let v = st(&text[m[2].unwrap()..m[3].unwrap()]);
            let sym = st(&text[m[4].unwrap()..m[5].unwrap()]);
            let idx = st(&text[m[6].unwrap()..m[7].unwrap()]).trim().to_string();
            let Some((_, ty)) = known.iter().find(|(n, _)| *n == sym) else { continue };
            let Some((dty, stars)) = local_declaration(clean, part.opening, &cs(&v)) else { continue };
            if st(&stars).trim() != "*" || st(&dty).trim() != ty.trim() {
                continue;
            }
            let base = format!("{v}_base");
            if re(&format!(r"\b{base}\b")).search(&cs(&body), 0).is_some() {
                continue;
            }
            // the declaration of `v`: the line to put the base local after
            let decl = re_m(&format!(r"^([ \t]*)[^;\n]*\*\s*{v}\s*;[ \t]*\n"));
            let Some(d) = decl.search(clean, part.opening) else { continue };
            if d[0].unwrap() > start {
                continue;
            }
            let pad = st(&clean[d[2].unwrap()..d[3].unwrap()]);
            let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let lpad: String = clean[line..start].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            let own_line = clean[line..start].iter().all(|c| c.is_whitespace());
            let cast = format!("{v} = ({ty} *)(({idx}) * sizeof({ty}) + (s32){sym});");
            let staged = if own_line {
                format!("{base} = {sym};\n{lpad}{v} = ({ty} *)(({idx}) * sizeof({ty}) + (s32){base});")
            } else {
                format!("{base} = {sym}; {v} = ({ty} *)(({idx}) * sizeof({ty}) + (s32){base});")
            };
            let (a, b) = (start + m[0].unwrap() + text[m[0].unwrap()..].iter().take_while(|c| c.is_whitespace()).count(), end);
            let at = d[1].unwrap();
            for child in [
                edit(source, &[(at, at, cs(&format!("{pad}{ty} *{base};\n"))), (a, b, cs(&staged))]),
                edit(source, &[(a, b, cs(&cast))]),
            ] {
                if child != source && !out.iter().any(|(_, t)| *t == child) {
                    out.push((FAMILY.to_string(), child));
                }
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
        "pointer_slot_base_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, header: &str) -> Vec<String> {
        variants(&cs(src), &cs("func"), &cs(header)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn the_base_is_staged_in_a_local() {
        let src = "typedef struct { f32 x; f32 y; } Node;\nextern Node *gNodes;\nvoid func(s32 i) {\n    Node *n;\n    f32 a;\n    if (i) {\n        n = &gNodes[i + 1];\n        a = n->x;\n    }\n}\n";
        let got = kids(src, "");
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("    Node *n;\n    Node *n_base;\n"));
        assert!(got[0].contains("        n_base = gNodes;\n        n = (Node *)((i + 1) * sizeof(Node) + (s32)n_base);\n"));
        assert!(got[1].contains("        n = (Node *)((i + 1) * sizeof(Node) + (s32)gNodes);\n"));
        assert!(!got[1].contains("n_base"));
    }

    #[test]
    fn the_pointer_may_be_declared_in_the_header() {
        let src = "void func(s32 i) {\n    Node *n;\n    n = &gNodes[i];\n    g(n);\n}\n";
        assert_eq!(kids(src, "extern Node *gNodes;\n").len(), 2);
    }

    #[test]
    fn left_alone() {
        // an array, not a pointer
        assert!(kids("extern Node gNodes[4];\nvoid func(s32 i) {\n    Node *n;\n    n = &gNodes[i];\n}\n", "").is_empty());
        // the local's type differs from the table's
        assert!(kids("extern Node *gNodes;\nvoid func(s32 i) {\n    u8 *n;\n    n = &gNodes[i];\n}\n", "").is_empty());
        // the name it would use is taken
        assert!(kids("extern Node *gNodes;\nvoid func(s32 i) {\n    Node *n;\n    s32 n_base;\n    n = &gNodes[i];\n}\n", "").is_empty());
    }
}
