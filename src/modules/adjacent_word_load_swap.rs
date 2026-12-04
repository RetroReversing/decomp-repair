//! Rust-only repair: swap evaluation order of two word (`s32`/`u32`) field loads from the same pointer.
//!
//! Word-load counterpart of `adjacent_byte_load_swap`: when GCC emits `lw $s1, 0x10($s0); lw $a1, 0xc($s0)`
//! instead of `lw $a1, 0xc($s0); lw $s1, 0x10($s0)`, staging the second word load into a local first
//! flips their load order.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "adjacent_word_load_swap",
    families: &["adjacent_word_load_swap"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "adjacent_word_load_swap";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let read_re = re(&format!(r"M2C_FIELD\(({IDENT}),\s*(s32|u32)\s*\*,\s*{NUM}\)"));
    let stmt_re = re(r"([ \t]*)([^\n;]+;)");
    let mut count = 0usize;
    for sm in finditer(&stmt_re, clean, part.opening, part.end) {
        if count >= 6 {
            break;
        }
        let s_start = sm[0].unwrap();
        let s_end = sm[1].unwrap();
        let indent = to_string(group(clean, &sm, 1));
        let reads: Vec<_> = finditer(&read_re, clean, s_start, s_end);
        if reads.len() < 2 {
            continue;
        }
        let base0 = to_string(group(clean, &reads[0], 1));
        let base1 = to_string(group(clean, &reads[1], 1));
        if base0.is_empty() || base0 != base1 {
            continue;
        }
        let ty1 = to_string(group(clean, &reads[1], 2));
        let r1_s = reads[1][0].unwrap();
        let r1_e = reads[1][1].unwrap();
        let r1_txt = to_string(&source[r1_s..r1_e]);
        let stmt_txt = to_string(&source[s_start..s_end]);
        let rel_s = r1_s - s_start;
        let rel_e = r1_e - s_start;
        let mut new_stmt = String::new();
        new_stmt.push_str(&format!("{indent}{{ {ty1} __word_first = {r1_txt}; "));
        new_stmt.push_str(stmt_txt[..rel_s].trim_start());
        new_stmt.push_str("__word_first");
        new_stmt.push_str(&stmt_txt[rel_e..]);
        new_stmt.push_str(" }");
        push(edit(source, &[(s_start, s_end, cs(&new_stmt))]));
        count += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_word_load_swap.variants" => {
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
    fn stages_second_word_load_first() {
        let src = cs("void func(void *s0) {\n    bar(M2C_FIELD(s0, s32 *, 0x10), M2C_FIELD(s0, s32 *, 0xC));\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("__word_first = M2C_FIELD(s0, s32 *, 0xC)")));
    }
}
