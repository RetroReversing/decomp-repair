//! Rust-only repair: promote `extern char D_...[]` + byte-offset dereference to a typed array.
//!
//! Turns `extern char D_801DFF98[]; ... *(s16 *) ((u8 *) D_801DFF98 + (arg0 * 2))` into
//! `extern s16 D_801DFF98[]; ... D_801DFF98[arg0]` (and struct-array declarations for non-scalar
//! strides like `0x14` or `0x30`), allowing GCC/as to emit `$at`-indexed global loads/stores.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "typed_global_array_promote",
    families: &["typed_global_array_promote"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "typed_global_array_promote";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_int(s: &str) -> Option<usize> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<usize>().ok()
    }
}

fn scalar_size(ty: &str) -> Option<usize> {
    match ty.trim() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "f32" => Some(4),
        "s64" | "u64" | "f64" => Some(8),
        _ => None,
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let decl_re = re(&format!(r"extern\s+(?:char|u8|s8)\s+({IDENT})\s*\[\s*\]\s*;"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for dm in finditer(&decl_re, clean, 0, part.opening) {
        let sym = to_string(group(clean, &dm, 1));
        let decl_span = (dm[0].unwrap(), dm[1].unwrap());

        // Match `*(TYPE *) ((u8 *) SYM + (IDX * STRIDE))` or `*(TYPE *)(SYM + (IDX * STRIDE))`
        let use_pat = format!(
            r"\*\s*\(\s*(s8|u8|s16|u16|s32|u32|f32)\s*\*\s*\)\s*\(\s*(?:\(\s*(?:u8|s8|char)\s*\*\s*\)\s*)?{sym}\s*\+\s*\(\s*({IDENT})\s*\*\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)\s*\)"
        );
        let use_re = re(&use_pat);
        let uses = finditer(&use_re, clean, part.opening, part.end);
        if uses.is_empty() {
            continue;
        }
        let ty = to_string(group(clean, &uses[0], 1));
        let Some(stride) = parse_int(&to_string(group(clean, &uses[0], 3))) else {
            continue;
        };
        let Some(elem_sz) = scalar_size(&ty) else {
            continue;
        };
        if stride < elem_sz {
            continue;
        }

        let mut edits = vec![];
        if stride == elem_sz {
            edits.push((decl_span.0, decl_span.1, cs(&format!("extern {ty} {sym}[];"))));
            for um in &uses {
                let idx = to_string(group(clean, um, 2));
                edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("{sym}[{idx}]"))));
            }
        } else {
            let pad = stride - elem_sz;
            edits.push((
                decl_span.0,
                decl_span.1,
                cs(&format!("extern struct {{ {ty} f0; char pad[0x{pad:X}]; }} {sym}[];")),
            ));
            for um in &uses {
                let idx = to_string(group(clean, um, 2));
                edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("{sym}[{idx}].f0"))));
            }
        }
        push(edit(source, &edits));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "typed_global_array_promote.variants" => {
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
    fn promotes_scalar_and_struct_global_arrays() {
        let src = cs(
            "extern char D_801DFF98[];\nextern char D_800994D0[];\nvoid func(s32 arg0) {\n    s16 a = *(s16 *) ((u8 *) D_801DFF98 + (arg0 * 2));\n    s32 b = *(s32 *) ((u8 *) D_800994D0 + (arg0 * 0x14));\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("extern s16 D_801DFF98[];") && s.contains("D_801DFF98[arg0]")
        }));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("char pad[0x10]") && s.contains("D_800994D0[arg0].f0")
        }));
    }
}
