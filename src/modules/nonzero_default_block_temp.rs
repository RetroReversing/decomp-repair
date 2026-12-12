//! Rust-only repair: a copy and a guarded default (`x = e; if (x == 0) { x = d; }`) written with the value in a
//! block temporary and both outcomes as arms (`{ s32 p = e; if (p != 0) { x = p; } else { x = d; } }`).
//!
//! A 422-instruction N64 sprite-drawing routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) picks a palette as a sprite's own
//! palette field, or one computed from its tile when the field is zero. The target loads the field into one register
//! and copies it into the palette's register in a jump's delay slot (`lh $a2, 6($t6); beqz $a2, L; ...; j J; move $a3,
//! $a2`): two pseudos, one for the field and one for the palette. `nonzero_default_split` gives the right branch, but
//! with one pseudo there is no copy; the temporary adds it, and with the rest of the routine right it was the last
//! step: 500 -> 0. No family offered it.
//!
//! The same program: the value is a plain read (an identifier, a field, an element with a plain index) that does not
//! name the variable; the variable is a 32-bit local; the temporary's name is new in the function.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nonzero_default_block_temp",
    families: &["nonzero_default_block_temp"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nonzero_default_block_temp";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// A name for the temporary that the function does not use yet.
fn fresh(body: &[char]) -> Text {
    for n in ["p", "v", "q", "val", "pick"] {
        if re(&format!(r"\b{n}\b")).search(body, 0).is_none() {
            return cs(n);
        }
    }
    cs("pick_value")
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let wide = |n: &[char]| {
        let n: String = n.iter().collect();
        re(&format!(
            r"(?<![\w])(?:s32|u32|int|signed\s+int|unsigned\s+int|unsigned|long|unsigned\s+long)\s+(?:{IDENT}\s*(?:=[^,;]*)?,\s*)*{n}\s*[,;=]"
        ))
        .search(body, 0)
        .is_some()
    };
    let read = format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[\s*(?:{IDENT}|\d+)\s*\])*");
    let pattern = re(&format!(
        r"({IDENT})\s*=\s*({read})\s*;\s*if\s*\(\s*(\1)\s*==\s*0\s*\)\s*\{{?\s*(\1)\s*=\s*([^;{{}}]+?)\s*;\s*\}}?"
    ));
    let temp = fresh(body);
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (s, e) = span(&m, 0);
        if !matches!(rstrip(slice(clean, 0, s)).last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        if s > 0 && (clean[s - 1].is_alphanumeric() || clean[s - 1] == '_') {
            continue;
        }
        let x = group(clean, &m, 1);
        let value = group(clean, &m, 2);
        // braces must pair: `{ x = d; }` or `x = d;` (a `}` alone closes an enclosing block)
        let text = slice(clean, s, e);
        if text.iter().filter(|&&c| c == '{').count() != text.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        if !wide(x) {
            continue;
        }
        let xs: String = x.iter().collect();
        if re(&format!(r"(?<!->)(?<!\.)\b{xs}\b")).search(value, 0).is_some() {
            continue;
        }
        // an `else` after the guard would change meaning
        let after: String = clean[e..].iter().take(16).collect();
        if after.trim_start().starts_with("else") {
            continue;
        }
        let mut out: Text = cs("{ s32 ");
        out.extend_from_slice(&temp);
        out.extend(cs(" = "));
        out.extend_from_slice(&source[span(&m, 2).0..span(&m, 2).1]);
        out.extend(cs("; if ("));
        out.extend_from_slice(&temp);
        out.extend(cs(" != 0) { "));
        out.extend_from_slice(x);
        out.extend(cs(" = "));
        out.extend_from_slice(&temp);
        out.extend(cs("; } else { "));
        out.extend_from_slice(x);
        out.extend(cs(" = "));
        out.extend_from_slice(&source[span(&m, 5).0..span(&m, 5).1]);
        out.extend(cs("; } }"));
        sites.push((s, e, out));
    }
    let mut groups: Vec<Vec<usize>> = (0..sites.len()).map(|i| vec![i]).collect();
    if sites.len() > 1 {
        groups.push((0..sites.len()).collect());
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for chosen in groups {
        let changes: Vec<(usize, usize, Text)> = chosen.iter().map(|&i| sites[i].clone()).collect();
        let candidate = edit(source, &changes);
        if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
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
        "nonzero_default_block_temp.variants" => {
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
    fn writes_the_pick_with_a_block_temporary() {
        let src = "void f(S *spr, s32 tile, s32 tex) {\n    s32 pal;\n\n    pal = spr->pal;\n    if (pal == 0) { pal = tile + tex * 16; }\n    g(pal);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("{ s32 p = spr->pal; if (p != 0) { pal = p; } else { pal = tile + tex * 16; } }"), "{}", out[0]);
    }

    #[test]
    fn offers_each_site_and_both() {
        let src = "void f(S *a, S *b) {\n    s32 x, y;\n\n    x = a->k;\n    if (x == 0) {\n        x = 3;\n    }\n    y = b->k;\n    if (y == 0) y = 4;\n    g(x, y);\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[2].contains("x = p;") && out[2].contains("y = p;"));
    }

    #[test]
    fn leaves_guards_with_else_narrow_locals_and_self_reads() {
        assert!(run("void f(S *a) {\n    s32 x;\n    x = a->k;\n    if (x == 0) { x = 3; } else { x = 4; }\n    g(x);\n}\n").is_empty());
        assert!(run("void f(S *a) {\n    s16 x;\n    x = a->k;\n    if (x == 0) { x = 3; }\n    g(x);\n}\n").is_empty());
        assert!(run("void f(S *a) {\n    s32 x;\n    x = a[x];\n    if (x == 0) { x = 3; }\n    g(x);\n}\n").is_empty());
    }

    #[test]
    fn picks_a_name_the_function_does_not_use() {
        let src = "void f(S *spr, s32 p) {\n    s32 pal;\n    pal = spr->pal;\n    if (pal == 0) { pal = p; }\n    g(pal);\n}\n";
        let out = run(src);
        assert!(out[0].contains("s32 v = spr->pal;"), "{}", out[0]);
    }
}
