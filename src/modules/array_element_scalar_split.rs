//! Rust-only repair: a stack array m2c made from a local and its neighbour, split back into the scalars.
//!
//! m2c names a frame slot by its offset and folds the next slot into it when one call takes the first one's address:
//! `s32 sp120[2];` with `f(&sp120[0])` (or `f(sp120)`) and `sp120[1] = 1;` elsewhere. The game had two locals, `s32
//! sp120; s32 sp124;`. To the compiler they are not the same: an array is one stack object, never a register, so
//! every `sp120[1]` is a load or store at 0x124; a scalar whose address is never taken is a pseudo with its own refs
//! and live length, which global.c may keep in a register or spill to a slot of its own (the target's reloads of 0x124
//! through `t8`/`t9` are a spilled pseudo, not an array element). A 3,000-instruction N64 model drawer (SN64 GCC 2.8.1,
//! `-O2`) went 560 points closer with the flag at `sp120[1]` written as its own `sp124`.
//!
//! Offered for `T spNN[K];` (T a plain integer, float or pointer type, NN hexadecimal) whose every use in the function
//! is `spNN[c]` with a constant `c`, the bare `spNN` or `&spNN` / `&spNN[0]`, with some `c` above 0: element 0 and the
//! address uses become `spNN` / `&spNN`, and each other element read or written becomes `sp<NN + c * size(T)>`
//! (declared after it, in offset order), unless that name is already declared.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "array_element_scalar_split",
    families: &["array_element_scalar_split"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "array_element_scalar_split";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn size_of(ty: &str) -> Option<usize> {
    let t: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.ends_with('*') {
        return Some(4);
    }
    Some(match t.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "signed int" | "long" | "unsigned long" | "f32" | "float" => 4,
        _ => return None,
    })
}

fn number(t: &str) -> Option<usize> {
    let t = t.trim().trim_end_matches(['u', 'U']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl = re(r"(?m)^[ \t]*((?:unsigned\s+|signed\s+)?[A-Za-z_]\w*(?:\s*\*+)?)\s+(sp([0-9A-Fa-f]+))\s*\[\s*(0[xX][0-9A-Fa-f]+|[0-9]+)\s*\]\s*;[ \t]*\n?");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&decl, clean, part.opening, part.end) {
        let ty = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let var = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        let hex = s(&clean[m[6].unwrap()..m[7].unwrap()]);
        let Some(count) = number(&s(&clean[m[8].unwrap()..m[9].unwrap()])) else { continue };
        let Some(size) = size_of(&ty) else { continue };
        let Ok(base) = usize::from_str_radix(&hex, 16) else { continue };
        let lower = hex.chars().any(|c| c.is_ascii_lowercase());
        let (dstart, dend) = (m[0].unwrap(), m[1].unwrap());
        // every mention after the declaration
        let mention = re(&format!(r"(?<![\w.>])((?&)\s*)?{var}\b"));
        let mut edits = vec![];
        let mut used: Vec<usize> = vec![];
        let mut ok = true;
        for u in finditer(&mention, clean, dend, part.end) {
            let (a, b) = (u[0].unwrap(), u[1].unwrap());
            let amp = u[2].is_some();
            let mut k = b;
            while k < part.end && clean[k].is_whitespace() {
                k += 1;
            }
            if clean.get(k) == Some(&'[') {
                let Some(close) = (k..part.end).find(|&j| clean[j] == ']') else {
                    ok = false;
                    break;
                };
                let Some(c) = number(&s(&clean[k + 1..close])) else {
                    ok = false;
                    break;
                };
                if c >= count {
                    ok = false;
                    break;
                }
                let scalar = if c == 0 {
                    var.clone()
                } else {
                    let off = base + c * size;
                    if lower { format!("sp{off:x}") } else { format!("sp{off:X}") }
                };
                if c > 0 && !used.contains(&c) {
                    used.push(c);
                }
                let text = if amp { format!("&{scalar}") } else { scalar };
                edits.push((a, close + 1, cs(&text)));
            } else {
                edits.push((a, b, cs(&format!("&{var}"))));
            }
        }
        if !ok || used.is_empty() {
            continue;
        }
        used.sort();
        let names: Vec<String> = used
            .iter()
            .map(|c| {
                let off = base + c * size;
                if lower { format!("sp{off:x}") } else { format!("sp{off:X}") }
            })
            .collect();
        let taken = names.iter().any(|n| re(&format!(r"\b{n}\b")).search(&clean[part.opening..part.end].to_vec(), 0).is_some());
        if taken {
            continue;
        }
        let line = s(&source[dstart..dend]);
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut text = format!("{indent}{ty} {var};\n");
        for n in &names {
            text.push_str(&format!("{indent}{ty} {n};\n"));
        }
        if !line.ends_with('\n') {
            text.pop();
        }
        edits.push((dstart, dend, cs(&text)));
        edits.sort_by_key(|e| e.0);
        let t = edit(source, &edits);
        if t != source {
            out.push((cs(FAMILY), t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_element_scalar_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_later_element_into_its_own_scalar() {
        let src = "void f(void) {\n    s32 sp120[2];\n    s32 x;\n    sp120[1] = 0;\n    sp120[0] = 0;\n    g(sp120);\n    if (sp120[0] == 0) {\n        sp120[1] = 1;\n    }\n    h(&sp120[0], sp120[1]);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("    s32 sp120;\n    s32 sp124;\n    s32 x;\n"), "{t}");
        assert!(t.contains("    sp124 = 0;\n    sp120 = 0;\n    g(&sp120);\n    if (sp120 == 0) {\n        sp124 = 1;"), "{t}");
        assert!(t.contains("h(&sp120, sp124);"), "{t}");
    }

    #[test]
    fn uses_the_element_size_and_the_name_case() {
        let src = "void f(void) {\n    s16 sp4a[3];\n    sp4a[2] = 1;\n    g(sp4a);\n}\n";
        let t = s(&variants(&cs(src), &cs("f"))[0].1);
        assert!(t.contains("s16 sp4a;\n    s16 sp4e;\n    sp4e = 1;\n    g(&sp4a);"), "{t}");
    }

    #[test]
    fn leaves_an_array_indexed_by_a_variable() {
        let src = "void f(s32 i) {\n    s32 sp20[2];\n    sp20[1] = 0;\n    sp20[i] = 1;\n    g(sp20);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_an_array_whose_element_name_is_taken() {
        let src = "void f(void) {\n    s32 sp20[2];\n    s32 sp24;\n    sp20[1] = 0;\n    sp24 = 1;\n    g(sp20);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_an_array_only_its_first_element_is_used() {
        let src = "void f(void) {\n    s32 sp20[2];\n    sp20[0] = 0;\n    g(sp20);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
