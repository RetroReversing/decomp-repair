//! Rust-only repair: cast stored `s32` value to `(s16)` when target sign-extends (`sll 0x10; sra 0x10`).
//!
//! When target assembly has `sll $v0, $s0, 0x10; sra $v0, $v0, 0x10; sw $v0, ($v1)` while candidate
//! stores `$s0` directly, casting the RHS to `(s16)` restores the sign-extension.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "s16_store_sign_extend",
    families: &["s16_store_sign_extend"],
    needs: &["source", "name", "asm"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "s16_store_sign_extend";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// The offsets the listing stores a sign-extended halfword at, as a word: `sll r, x, 0x10; sra r, r, 0x10` and an
/// `sw r, OFF(..)` after it.
fn extended_stores(asm: &str) -> Vec<u64> {
    let extend = re(r"\bsra\s+(\$\w+)\s*,\s*\$\w+\s*,\s*(?:0x10|16)\b");
    let shift = re(r"\bsll\s+\$\w+\s*,\s*\$\w+\s*,\s*(?:0x10|16)\b");
    let store = re(r"\bsw\s+(\$\w+)\s*,\s*(0x[0-9A-Fa-f]+|\d+)?\s*\(");
    let lines: Vec<Vec<char>> = asm.lines().map(cs).collect();
    let mut found = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = extend.search(line, 0) else { continue };
        if !lines[i.saturating_sub(4)..i].iter().any(|l| shift.search(l, 0).is_some()) {
            continue;
        }
        let register = group(line, &m, 1).to_vec();
        for later in lines[i + 1..].iter().take(8) {
            let Some(s) = store.search(later, 0) else { continue };
            if group(later, &s, 1) == register {
                let off = to_string(group(later, &s, 2));
                found.push(number(&off).unwrap_or(0));
            }
        }
    }
    found
}

fn number(text: &str) -> Option<u64> {
    match text.trim().strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.trim().parse().ok(),
    }
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let offsets = extended_stores(&to_string(asm));
    if offsets.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `*dst = var;` or `M2C_FIELD(dst, s32 *, off) = var;`
    let store_re = re(&format!(r"(\*{IDENT}|M2C_FIELD\([^;\n]+,\s*s32 \*,\s*[^)\n]+\))\s*=\s*({IDENT})\s*;"));
    let mut count = 0usize;
    for m in finditer(&store_re, clean, part.opening, part.end) {
        if count >= 6 {
            break;
        }
        let rhs = to_string(group(clean, &m, 2));
        if rhs == "NULL" || rhs == "0" {
            continue;
        }
        let target = to_string(group(clean, &m, 1));
        let offset = if target.starts_with('*') {
            Some(0)
        } else {
            target.trim_end_matches(')').rsplit(',').next().and_then(number)
        };
        if !offset.is_some_and(|o| offsets.contains(&o)) {
            continue;
        }
        let (rs, re_end) = (m[4].unwrap(), m[5].unwrap());
        push(edit(source, &[(rs, re_end, cs(&format!("(s16){rhs}")))]));
        count += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "s16_store_sign_extend.variants" => {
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

    #[test]
    fn casts_stored_word_to_s16() {
        let src = cs("void func(s32 *dst, s32 var_s0) {\n    *dst = var_s0;\n}\n");
        let asm = cs("sll $v0, $s0, 0x10\nsra $v0, $v0, 0x10\nsw $v0, ($v1)\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("*dst = (s16)var_s0;")));
    }
}
