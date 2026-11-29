//! Rust-only repair: swap evaluation order of two byte field loads from the same base pointer.
//!
//! When GCC emits `lbu $v0, 7($a1); lbu $v1, ($a1)` instead of `lbu $v0, ($a1); lbu $v1, 7($a1)`,
//! staging the second byte load into a local right before the statement flips their load order.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "adjacent_byte_load_swap",
    families: &["adjacent_byte_load_swap"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "adjacent_byte_load_swap";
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

    // Match statements containing two `(*(u8 *)((char *)(base) + off))` or `M2C_FIELD(base, u8 *, off)` reads.
    let read_re = re(&format!(
        r"(?:\(\*\(u8 \*\)\(\((?:char|s8|u8) \*\)\(?({IDENT})\)?\s*\+\s*{NUM}\)\)|M2C_FIELD\(({IDENT}),\s*u8 \*,\s*{NUM}\))"
    ));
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
        let base0 = if reads[0][2].is_some() {
            to_string(group(clean, &reads[0], 1))
        } else if reads[0][4].is_some() {
            to_string(group(clean, &reads[0], 2))
        } else {
            String::new()
        };
        let base1 = if reads[1][2].is_some() {
            to_string(group(clean, &reads[1], 1))
        } else if reads[1][4].is_some() {
            to_string(group(clean, &reads[1], 2))
        } else {
            String::new()
        };
        if base0.is_empty() || base0 != base1 {
            continue;
        }
        let r1_s = reads[1][0].unwrap();
        let r1_e = reads[1][1].unwrap();
        let r1_txt = to_string(&source[r1_s..r1_e]);
        let stmt_txt = to_string(&source[s_start..s_end]);
        let rel_s = r1_s - s_start;
        let rel_e = r1_e - s_start;
        let mut new_stmt = String::new();
        new_stmt.push_str(&format!("{indent}{{ u8 __byte_first = {r1_txt}; "));
        new_stmt.push_str(stmt_txt[..rel_s].trim_start());
        new_stmt.push_str("__byte_first");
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
        "adjacent_byte_load_swap.variants" => {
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
    fn stages_second_byte_load_first() {
        let src = cs("s32 func(void *ev) {\n    return M2C_FIELD(ev, u8 *, 7) + M2C_FIELD(ev, u8 *, 0);\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("__byte_first = M2C_FIELD(ev, u8 *, 0)")));
    }
}
