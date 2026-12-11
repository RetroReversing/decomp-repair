//! Rust-only repair: change `extern T *D_...;` to `extern T D_...[];` when target indexes the symbol directly.
//!
//! When target assembly uses `lui $at, %hi(D_...); addu $at, $at, $v0; l* $v0, %lo(D_...)($at)`
//! instead of dereferencing a pointer (`lw $v1, %lo(D_...)($v1)`), retyping `extern T *D_...;`
//! to `extern T D_...[];` eliminates the extra pointer load. A high relocation alone
//! also appears when reading a global pointer object, so every relocation pair for
//! the symbol must show a register index added before the final memory access.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_ptr_to_array",
    families: &["extern_ptr_to_array"],
    needs: &["source", "name", "asm"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "extern_ptr_to_array";

fn instruction(line: &str) -> String {
    let line = line.trim();
    let line = if line.starts_with("/*") {
        line.split_once("*/").map_or(line, |(_, instruction)| instruction)
    } else {
        line
    };
    line.split_whitespace().collect::<Vec<_>>().join(" ").replace(", ", ",")
}

fn indexes_symbol_directly(asm: &[String], symbol: &str) -> bool {
    let hi = format!("%hi({symbol}");
    let lo = format!("%lo({symbol}");
    let mut relocations = asm.iter().enumerate().filter(|(_, line)| {
        line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|word| word == symbol)
    });
    let mut found_pair = false;
    while let Some((index, high)) = relocations.next() {
        // Check every relocation for this symbol. A different use may load or
        // store the pointer object even if one reference looks indexed.
        let Some((base, _)) = high.strip_prefix("lui ").and_then(|line| line.split_once(',')) else {
            return false;
        };
        if !base.starts_with('$') || base == "$zero" || base == "$0" || !high.ends_with(&format!("{hi})")) {
            return false;
        }
        let Some((next, low)) = relocations.next() else {
            return false;
        };
        if next != index + 2 {
            return false;
        }
        let add = &asm[index + 1];
        let Some(add) = add.strip_prefix("addu ").or_else(|| add.strip_prefix("daddu ")) else {
            return false;
        };
        let operands: Vec<_> = add.split(',').collect();
        let [address, left, right] = operands.as_slice() else {
            return false;
        };
        let index_register = if left == &base { right } else if right == &base { left } else { return false };
        if !index_register.starts_with('$') || [base, "$0", "$zero"].contains(index_register) {
            return false;
        }
        let Some((op, _)) = low.split_once(' ') else {
            return false;
        };
        if !matches!(op, "lb" | "lbu" | "lh" | "lhu" | "lw" | "lwu" | "ld" | "lwc1" | "ldc1"
            | "sb" | "sh" | "sw" | "sd" | "swc1" | "sdc1")
            || !address.starts_with('$') || ["$0", "$zero"].contains(address)
            || !low.ends_with(&format!(",{lo})({address})"))
        {
            return false;
        }
        found_pair = true;
    }
    found_pair
}

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let asm: Vec<_> = to_string(asm).lines().map(instruction).filter(|line| !line.is_empty()).collect();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let ext_ptr_re = re(&format!(
        r"\bextern\s+((?:const\s+)?(?:s8|u8|s16|u16|s32|u32|f32|f64|char|short|int|float|M2C_UNK))\s*\*\s*({IDENT})\s*;"
    ));
    for m in finditer(&ext_ptr_re, clean, 0, part.opening) {
        let ty = to_string(group(clean, &m, 1));
        let sym = to_string(group(clean, &m, 2));
        if !indexes_symbol_directly(&asm, &sym) {
            continue;
        }
        let symbol = re(&format!(r"\b{sym}\b"));
        let indexed = re(r"^\s*\[\s*[^\s\]]");
        let decl = (m[0].unwrap(), m[1].unwrap());
        let uses: Vec<_> = finditer(&symbol, clean, 0, clean.len()).into_iter()
            .map(|hit| (hit[0].unwrap(), hit[1].unwrap()))
            .filter(|&(start, end)| start < decl.0 || end > decl.1)
            .collect();
        if uses.is_empty() || uses.iter().any(|&(start, end)| {
            start <= part.opening || end >= part.end || indexed.search(&clean[end..part.end], 0).is_none()
        }) {
            continue;
        }
        let repl = cs(&format!("extern {ty} {sym}[];"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_ptr_to_array.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern const s16 *table;\ns32 read(s32 i) {\n    return table[i];\n}\n";
    const DIRECT: &str = "/* 0 0 0 */ lui $at, %hi(table)\naddu $t0, $v0, $at\nlh $v0, %lo(table)($t0)\n";
    const INDIRECT: &str = "lui $s3, %hi(table)\nnop\nlw $v1, %lo(table)($s3)\nsll $v0, $t0, 1\naddu $v0, $v0, $v1\nlh $v0, 0($v0)\n";

    #[test]
    fn rewrites_an_indexed_symbol_and_keeps_its_element_qualifier() {
        let res = variants(&cs(SOURCE), &cs("read"), &cs(DIRECT));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("extern const s16 table[];"));
    }

    #[test]
    fn leaves_a_global_pointer_load_before_indexing() {
        assert!(variants(&cs(SOURCE), &cs("read"), &cs(INDIRECT)).is_empty());
    }

    #[test]
    fn leaves_missing_or_mixed_symbol_evidence() {
        for asm in ["".to_string(), format!("{DIRECT}{INDIRECT}"), format!("{DIRECT}lw $v1,%gp_rel(table)($gp)")] {
            assert!(variants(&cs(SOURCE), &cs("read"), &cs(&asm)).is_empty(), "{asm}");
        }
    }

    #[test]
    fn leaves_unrelated_index_arithmetic_and_pointer_value_uses() {
        let wrong_register = DIRECT.replace("($t0)", "($at)");
        assert!(variants(&cs(SOURCE), &cs("read"), &cs(&wrong_register)).is_empty());
        let pointer_use = SOURCE.replace("return table[i];", "save_pointer(table);\n    return table[i];");
        assert!(variants(&cs(&pointer_use), &cs("read"), &cs(DIRECT)).is_empty());
        let other_function = format!("{SOURCE}const s16 *other(void) {{ return table; }}\n");
        assert!(variants(&cs(&other_function), &cs("read"), &cs(DIRECT)).is_empty());
    }
}
