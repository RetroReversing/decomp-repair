//! Rust-only repair: a pointer loaded from a row of a flat byte table, read again from the table at each use.
//!
//! ```text
//! extern u8 T[];                               typedef struct { void *m0; char pad4[0x32C]; } __row_T;
//!                                              extern __row_T T[];
//! o = *(void **)(T + i * 0x330);        ->
//! x = *(f32 *)((u8 *)o + 0x24);                x = *(f32 *)((u8 *)T[i].m0 + 0x24);
//! y = *(f32 *)((u8 *)o + 0x2C);                y = *(f32 *)((u8 *)T[i].m0 + 0x2C);
//! ```
//!
//! Why (KMC GCC 2.7.2 `-O2`): the source reads the row in both statements and the load stands twice in the target. With the
//! table declared as bytes, or cast to its type in the body, cc1 loads the table's address first; only a declaration of
//! its rows gives `lw %lo(T)(reg)`. An N64 meter routine: 380 -> 0, and 805 or worse with casts.
//!
//! Not a rule: `row_table` gives a table's declaration a row length, not a type, and one site cannot put a value at every use of
//! the local that holds it.
//!
//! Needs every mention of the table in the file to be such a load, and the target to load from it more often than the
//! source does.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, escape, RustRepairMeta};

const FAMILY: &str = "table_pointer_reread";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "asm"],
    order: 642,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn string(x: &[char]) -> String {
    x.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean[..];
    let mut out = vec![];
    for table in re_m(&format!(r"^extern[ \t]+(?:u8|s8|char)[ \t]+({IDENT})\[\];")).find_all(clean) {
        if let Some(text) = reread(source, clean, (part.opening, part.end), span(&table, 0), group(clean, &table, 1), asm) {
            out.push((FAMILY.to_string(), text));
        }
    }
    out
}

fn reread(source: &[char], clean: &[char], (opening, end): (usize, usize), table: (usize, usize), symbol: &[char], asm: &[char]) -> Option<Text> {
    let t = string(&escape(symbol));
    let load = re_m(&format!(r"^[ \t]*({IDENT}) = \*\(\s*({IDENT})\s*\*\*\s*\)\s*\(\s*{t}\s*\+\s*(\w+)\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*\);[ \t]*\n"));
    let loads = load.find_all(&clean[opening..end]);
    let first = loads.first()?;
    let body = &clean[opening..end];
    let (local, pointee, row) = (group(body, first, 1), group(body, first, 2), group(body, first, 4));
    if loads.iter().any(|m| group(body, m, 1) != local || group(body, m, 2) != pointee || group(body, m, 4) != row) {
        return None;
    }
    let row = match string(row).to_lowercase().strip_prefix("0x") {
        Some(hex) => usize::from_str_radix(hex, 16).ok()?,
        None => string(row).parse().ok()?,
    };
    if row <= 4 || row % 4 != 0 || re(&format!(r"\b{t}\b")).find_all(clean).len() != loads.len() + 1 {
        return None;
    }
    let reads = re(&format!(r"\blw\s+\$\w+,\s*%lo\({t}\)")).find_all(asm).len();
    if reads <= loads.len() {
        return None;
    }
    let l = string(&escape(local));
    let named: Vec<usize> = re(&format!(r"(?<![\w.>]){l}\b")).find_all(body).iter().map(|m| opening + m[0].unwrap()).collect();
    let declared = re_m(&format!(r"^[ \t]*{IDENT}[ \t]*\*[ \t]*{l};[ \t]*\n")).search(body, 0)?;
    let mut edits = vec![(table.0, table.1, cs(&format!("typedef struct {{ {} *m0; char pad4[0x{:X}]; }} __row_{};\nextern __row_{} {}[];", string(pointee), row - 4, string(symbol), string(symbol), string(symbol))))];
    edits.push((opening + declared[0]?, opening + declared[1]?, vec![]));
    let mut seen = 1 + loads.len();
    for (at, m) in loads.iter().enumerate() {
        let (from, to) = (opening + m[0]?, opening + m[1]?);
        let next = loads.get(at + 1).map_or(end, |n| opening + n[0].unwrap());
        let mut depth = 0i64;
        let block = (to..end).find(|&i| {
            depth += i64::from(clean[i] == '{') - i64::from(clean[i] == '}');
            depth < 0
        })?;
        let uses: Vec<usize> = named.iter().copied().filter(|n| (to..next.min(block)).contains(n)).collect();
        let last = *uses.last()?;
        // the local and the row it came from are the same up to the last use
        for held in [local, group(body, m, 3)] {
            let h = string(&escape(held));
            let changed = re(&format!(r"(?<![\w.>]){h}\s*(?:[-+*/%|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{h}\b|\b{h}\s*(?:\+\+|--)|(?<!&)&\s*{h}\b"));
            if changed.search(&clean[to..last + local.len()], 0).is_some() {
                return None;
            }
        }
        seen += uses.len();
        edits.push((from, to, vec![]));
        let read = cs(&format!("{}[{}].m0", string(symbol), string(group(body, m, 3))));
        edits.extend(uses.iter().map(|&u| (u, u + local.len(), read.clone())));
    }
    (seen == named.len()).then(|| edit(source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_pointer_reread.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "lw $v1, %lo(T)($v1)\nlwc1 $f0, 0x24($v1)\nlui $at, %hi(T)\nlw $v0, %lo(T)($at)\n";
    const SOURCE: &str = "extern u8 T[];\nextern s32 slot;\nvoid f(A *a) {\n    void *o;\n    if (a->go) {\n        o = *(void **)(T + slot * 0x330);\n        g(*(f32 *)((u8 *)o + 0x24));\n        h(*(f32 *)((u8 *)o + 0x2C));\n    }\n}\n";

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &['f'], &cs(asm)).into_iter().map(|(_, x)| string(&x)).collect()
    }

    #[test]
    fn a_row_pointer_is_read_from_the_typed_table_at_each_use() {
        assert_eq!(children(SOURCE, ASM), ["typedef struct { void *m0; char pad4[0x32C]; } __row_T;\nextern __row_T T[];\nextern s32 slot;\nvoid f(A *a) {\n    if (a->go) {\n        g(*(f32 *)((u8 *)T[slot].m0 + 0x24));\n        h(*(f32 *)((u8 *)T[slot].m0 + 0x2C));\n    }\n}\n"]);
    }

    #[test]
    fn one_load_in_the_target_or_another_use_of_the_table_is_left() {
        assert!(children(SOURCE, "lw $v1, %lo(T)($v1)\n").is_empty());
        assert!(children(&SOURCE.replace("    void *o;\n", "    void *o;\n    T[3] = 1;\n"), ASM).is_empty());
        assert!(children(&SOURCE.replace("        h(", "        slot++;\n        h("), ASM).is_empty());
        assert!(children(&SOURCE.replace("    }\n}", "    }\n    k(o);\n}"), ASM).is_empty());
    }
}
