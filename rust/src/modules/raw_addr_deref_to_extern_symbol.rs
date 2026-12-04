//! Rust-only repair: replace hardcoded KSEG0 RAM dereferences `*(T *)0x80XXXXXX`
//! with `extern T D_80XXXXXX;` declarations and symbol references `D_80XXXXXX`.
//!
//! When m2c emits `*(f32 *)0x8003C6AC` for an un-symbolized global address, IDO 7.1
//! loads the address through a general-purpose register (`lui $v0; lwc1 $f0, ($v0)`)
//! instead of `$at` (`lui $at, %hi(D_...); lwc1 $f0, %lo(D_...)($at)`). Replacing
//! `*(T *)0x80XXXXXX` with `extern T D_80XXXXXX;` produces exact 0-score matches on
//! 100+ functions in F-1 World Grand Prix (IDO 7.1).
use std::collections::{BTreeMap, HashSet};

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "raw_addr_deref_to_extern_symbol",
    families: &["raw_addr_deref_to_extern_symbol"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "raw_addr_deref_to_extern_symbol";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(r"\*\(\s*(f32|f64|s32|u32|s16|u16|s8|u8)\s*\*\s*\)\s*0x(80[0-9A-Fa-f]{6})\b");
    let mut edits = vec![];
    let mut decls: BTreeMap<String, String> = BTreeMap::new();

    for m in finditer(&pat, clean, part.opening, part.end) {
        let ty = to_string(group(clean, &m, 1));
        let addr = to_string(group(clean, &m, 2)).to_uppercase();
        let sym = format!("D_{addr}");
        decls.entry(sym.clone()).or_insert(ty);
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(&sym)));
    }
    if edits.is_empty() {
        return vec![];
    }

    let mut decl_lines = String::new();
    let src_str = to_string(source);
    for (sym, ty) in &decls {
        if !src_str.contains(&format!(" {sym};")) {
            decl_lines.push_str(&format!("extern {ty} {sym};\n"));
        }
    }

    if !decl_lines.is_empty() {
        let insert_pos = src_str
            .find("#endif")
            .map(|i| {
                let after = i + 6;
                src_str[after..]
                    .find('\n')
                    .map(|nl| after + nl + 1)
                    .unwrap_or(after)
            })
            .unwrap_or(0);
        let char_pos = src_str[..insert_pos].chars().count();
        edits.push((char_pos, char_pos, cs(&decl_lines)));
    }

    let cand = edit(source, &edits);
    let mut out = vec![];
    let mut seen = HashSet::new();
    if cand != source && seen.insert(cand.clone()) {
        out.push((cs(FAMILY), cand));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "raw_addr_deref_to_extern_symbol.variants" => {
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
    fn replaces_raw_addr_deref_with_extern_symbol() {
        let src = cs("f32 func_000032D0(void) {\n    return *(f32 *)0x8003C6AC;\n}\n");
        let res = variants(&src, &cs("func_000032D0"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("extern f32 D_8003C6AC;"));
        assert!(out.contains("return D_8003C6AC;"));
    }
}
