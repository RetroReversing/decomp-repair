//! Rust-only repair: descale double-scaled pointer arithmetic emitted by m2c.
//!
//! m2c frequently emits byte deltas (`*arg1 += 4`, `ptr + byte_off`, `M2C_FIELD(arg, s32 **, 4) + byte_off`)
//! on typed pointers (`s32 *`, `f32 *`, `u16 *`), causing the C compiler to multiply the offset a second time
//! by `sizeof(T)` (`addiu 0x10` instead of `4`, `addiu 8` instead of `4`, or an extra `sll 2`).
//!
//! A cast decides the stride, not the variable's own type: `(s8 *)p + 0x5C` counts bytes whatever `p` is. Read as `u16 *p`
//! it became `(s8 *)p + 0x2E`, another address, which a search then kept because it scored closer (755 -> 345).
use super::adjacent_halfword_fields::int_base0;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_stride_descale",
    families: &["pointer_stride_descale", "pointer_byte_offset_cast"],
    needs: &["source", "name"],
    order: 80,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAM_DESCALE: &str = "pointer_stride_descale";
const FAM_CAST: &str = "pointer_byte_offset_cast";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn elem_size(ty: &str) -> Option<i128> {
    match ty.trim() {
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "unsigned int" | "float" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

fn spell_num(orig: &[char], val: i128) -> Vec<char> {
    if orig.len() >= 2 && orig[0] == '0' && (orig[1] == 'x' || orig[1] == 'X') {
        cs(&format!("0x{val:X}"))
    } else {
        cs(&val.to_string())
    }
}

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

/// What the text before a name makes of it in `name + N`.
#[derive(PartialEq)]
enum Before {
    /// The name itself is the operand.
    Bare,
    /// A cast to a pointer whose elements are this many bytes.
    Stride(i128),
    /// Bytes, an integer, a loaded value (`*p + 4`) or another object's member (`q->p + 4`): not this pointer's stride.
    Other,
}

fn before(clean: &[char], at: usize) -> Before {
    let text = &clean[..at];
    let end = text.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
    match text[..end].last() {
        Some('*' | '&' | '.') => return Before::Other,
        Some('>') if end > 1 && text[end - 2] == '-' => return Before::Other,
        Some(')') => {}
        _ => return Before::Bare,
    }
    let mut depth = 0;
    let open = text[..end].iter().rposition(|&c| {
        depth += i32::from(c == ')') - i32::from(c == '(');
        depth == 0
    });
    let Some(open) = open else { return Before::Other };
    let kind = to_string(&text[open + 1..end - 1]);
    let base = kind.trim_end().strip_suffix('*').map(|t| t.replace("const", " ").replace("volatile", " "));
    base.and_then(|t| elem_size(&t.split_whitespace().collect::<Vec<_>>().join(" "))).map_or(Before::Other, Before::Stride)
}

/// Whether the name ending at `end` is only the start of a longer operand (`p->x`, `p[i]`, `p(x)`).
fn goes_on(clean: &[char], end: usize) -> bool {
    let rest: Vec<char> = clean[end..].iter().copied().skip_while(|c| c.is_whitespace()).take(2).collect();
    matches!(rest.first(), Some('[' | '(' | '.')) || rest == ['-', '>']
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |fam: &str, cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(fam), cand));
        }
    };

    // Collect parameter and local pointer-to-pointer (`T **p`) and pointer (`T *p`) element sizes.
    let mut ptr_ptr_sizes: std::collections::HashMap<String, i128> = std::collections::HashMap::new();
    let mut ptr_sizes: std::collections::HashMap<String, i128> = std::collections::HashMap::new();
    let mut extern_sizes: std::collections::HashMap<String, i128> = std::collections::HashMap::new();

    let sig_start = source[..part.opening].iter().rposition(|&c| c == '\n').map(|i| i + 1).unwrap_or(0);
    // Scan declarations in signature + function body.
    let pp_re = re(&format!(r"\b(s16|u16|s32|u32|f32|s64|u64|f64|int|float|short|double|M2C_UNK)\s*\*\*\s*({IDENT})\b"));
    for m in finditer(&pp_re, clean, sig_start, part.end) {
        if let Some(sz) = elem_size(&to_string(group(clean, &m, 1))) {
            ptr_ptr_sizes.insert(to_string(group(clean, &m, 2)), sz);
        }
    }
    let p_re = re(&format!(r"\b(s16|u16|s32|u32|f32|s64|u64|f64|int|float|short|double|M2C_UNK)\s*\*\s*({IDENT})\b"));
    for m in finditer(&p_re, clean, sig_start, part.end) {
        let var = to_string(group(clean, &m, 2));
        if !ptr_ptr_sizes.contains_key(&var) {
            if let Some(sz) = elem_size(&to_string(group(clean, &m, 1))) {
                ptr_sizes.insert(var, sz);
            }
        }
    }
    let ext_re = re(&format!(r"\bextern\s+(?:const\s+)?(s16|u16|s32|u32|f32|s64|u64|f64|int|float|short|double|M2C_UNK)\s+({IDENT})\s*;"));
    for m in finditer(&ext_re, clean, 0, part.opening) {
        if let Some(sz) = elem_size(&to_string(group(clean, &m, 1))) {
            extern_sizes.insert(to_string(group(clean, &m, 2)), sz);
        }
    }

    // 1. `*arg += N;` where `arg` is `T **` and `N` is a multiple of `sizeof(T)`.
    let deref_inc_re = re(&format!(r"\*({IDENT})\s*(\+=|-=)\s*({NUM})\s*;"));
    for m in finditer(&deref_inc_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        if let Some(&sz) = ptr_ptr_sizes.get(&var) {
            let num_s = group(clean, &m, 3);
            if let Some(n) = int_base0(num_s) {
                if n >= sz && n % sz == 0 {
                    let (ns, ne) = (m[6].unwrap(), m[7].unwrap());
                    push(FAM_DESCALE, edit(source, &[(ns, ne, spell_num(num_s, n / sz))]));
                }
            }
        }
    }

    // 2. `p + N` or `p - N` where `p` is `T *` (`sizeof(T) > 1`) and `N` is a multiple of `sizeof(T)`.
    let ptr_add_num_re = re(&format!(r"\b({IDENT})\s*([+-])\s*({NUM})\b"));
    for m in finditer(&ptr_add_num_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        if let Some(&own) = ptr_sizes.get(&var) {
            let sz = match before(clean, m[0].unwrap()) {
                Before::Bare => own,
                Before::Stride(cast) => cast,
                Before::Other => continue,
            };
            let num_s = group(clean, &m, 3);
            if let Some(n) = int_base0(num_s) {
                if n >= sz && n % sz == 0 {
                    let (ns, ne) = (m[6].unwrap(), m[7].unwrap());
                    push(FAM_DESCALE, edit(source, &[(ns, ne, spell_num(num_s, n / sz))]));
                }
            }
            // Also propose byte-cast `((s8 *)p + N)` when N might not be a multiple of sz (e.g. +7) or in general.
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            let op = to_string(group(clean, &m, 2));
            let repl = cs(&format!("((s8 *){var} {op} {})", to_string(num_s)));
            push(FAM_CAST, edit(source, &[(ms, me, repl)]));
        }
    }

    // 3. `M2C_FIELD(base, T **, off) + expr` -> `M2C_FIELD(base, s8 **, off) + expr` (single & all).
    let mf_ptr_re = re(&format!(r"M2C_FIELD\(([^,]+),\s*(s16|u16|s32|u32|f32|s64|u64|f64|int|M2C_UNK)\s*\*\*,\s*({NUM})\)\s*\+"));
    let mut all_mf_edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in finditer(&mf_ptr_re, clean, part.opening, part.end) {
        if before(clean, m[0].unwrap()) != Before::Bare {
            continue;
        }
        let (ts, te) = (m[4].unwrap(), m[5].unwrap());
        push(FAM_CAST, edit(source, &[(ts, te, cs("s8"))]));
        all_mf_edits.push((ts, te, cs("s8")));
    }
    if all_mf_edits.len() > 1 {
        push(FAM_CAST, edit(source, &all_mf_edits));
    }

    // 4. `T *param` added to a non-constant expression: `param + expr` or `(expr) + param` -> cast `param` to `(s8 *)param`.
    if !ptr_sizes.is_empty() {
        let add_lhs_re = re(&format!(r"\b({IDENT})\s*\+\s*"));
        let add_rhs_re = re(&format!(r"\+\s*({IDENT})\b"));
        // (a BTreeMap: a HashMap gave the same children in a different order on every run)
        let mut by_var: std::collections::BTreeMap<String, Vec<(usize, usize, Vec<char>)>> = std::collections::BTreeMap::new();
        for m in finditer(&add_lhs_re, clean, part.opening, part.end) {
            let var = to_string(group(clean, &m, 1));
            if ptr_sizes.contains_key(&var) {
                let (vs, ve) = (m[2].unwrap(), m[3].unwrap());
                if before(clean, vs) == Before::Bare {
                    by_var.entry(var.clone()).or_default().push((vs, ve, cs(&format!("(s8 *){var}"))));
                }
            }
        }
        for m in finditer(&add_rhs_re, clean, part.opening, part.end) {
            let var = to_string(group(clean, &m, 1));
            if ptr_sizes.contains_key(&var) {
                let (vs, ve) = (m[2].unwrap(), m[3].unwrap());
                if !goes_on(clean, ve) {
                    by_var.entry(var.clone()).or_default().push((vs, ve, cs(&format!("(s8 *){var}"))));
                }
            }
        }
        for (_, edits) in by_var {
            if let Some(first) = edits.first() {
                push(FAM_CAST, edit(source, std::slice::from_ref(first)));
            }
            if edits.len() > 1 {
                let mut dedup = edits;
                dedup.sort_by_key(|e| e.0);
                dedup.dedup_by_key(|e| e.0);
                push(FAM_CAST, edit(source, &dedup));
            }
        }
    }

    // 5. `&global + N` where `extern T global;` has `sizeof(T) > 1` -> `((s8 *)&global + N)`.
    if !extern_sizes.is_empty() {
        let addr_re = re(&format!(r"(?&)({IDENT})\s*\+\s*({NUM})\b"));
        for m in finditer(&addr_re, clean, part.opening, part.end) {
            let sym = to_string(group(clean, &m, 1));
            if extern_sizes.contains_key(&sym) && before(clean, m[0].unwrap()) != Before::Other {
                let (ms, me) = (m[0].unwrap(), m[1].unwrap());
                let num_s = to_string(group(clean, &m, 2));
                push(FAM_CAST, edit(source, &[(ms, me, cs(&format!("((s8 *)&{sym} + {num_s})")))]));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_stride_descale.variants" => {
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
    fn descales_f32_ptr_ptr_increment() {
        let src = cs("s32 func(void *arg0, f32 **arg1) {\n    M2C_FIELD(arg0, f32 *, 0x5C) = (f32) **arg1;\n    *arg1 += 4;\n    return 0;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_DESCALE && to_string(t).contains("*arg1 += 1;")));
    }

    #[test]
    fn descales_u16_ptr_ptr_increment() {
        let src = cs("s32 func(void *arg0, u16 **arg1) {\n    M2C_FIELD(arg0, u16 *, 0x60) = (u16) **arg1;\n    *arg1 += 4;\n    return 1;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_DESCALE && to_string(t).contains("*arg1 += 2;")));
    }

    #[test]
    fn a_cast_sets_the_stride() {
        let run = |expression: &str| -> Vec<String> {
            let src = cs(&format!("extern s32 D_1;\nvoid f(u16 *p, S *q, s32 i) {{\n    g({expression});\n}}\n"));
            variants(&src, &cs("f")).iter().map(|(_, t)| to_string(t).split_once("g(").unwrap().1.split_once(");\n").unwrap().0.to_string()).collect()
        };
        // already bytes, an integer, a loaded value, another object's member
        for done in ["*(u32 *)((s8 *)p + 0x5C)", "(u8 *) p + 0x5C", "(void *)p - 4", "(s32)p + 4", "*p + 4", "q->p + 4", "(s8 *)p + i", "*p + i", "i + p[2]", "(s8 *)M2C_FIELD(q, s32 **, 4) + i", "(s8 *)&D_1 + 8"] {
            assert!(run(done).is_empty(), "{done}: {:?}", run(done));
        }
        assert_eq!(run("p + 0x5C"), ["p + 0x2E", "((s8 *)p + 0x5C)", "(s8 *)p + 0x5C"]);
        assert_eq!(run("(u32 *)p + 0x5C"), ["(u32 *)p + 0x17", "(u32 *)((s8 *)p + 0x5C)"]);
        assert_eq!(run("p + i"), ["(s8 *)p + i"]);
        assert_eq!(run("i + p"), ["i + (s8 *)p"]);
    }

    #[test]
    fn casts_s32_ptr_addition_to_byte_ptr() {
        let src = cs("void *func(s32 *arg0) {\n    return arg0 + *(s32 *)0x10;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_CAST && to_string(t).contains("(s8 *)arg0 +")));
    }

    #[test]
    fn retypes_m2c_field_double_pointer_addition() {
        let src = cs("s32 func(void *arg0) {\n    return ((s32)(M2C_FIELD(arg0, s32 **, 4) + 7) & ~7) + 8;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_CAST && to_string(t).contains("M2C_FIELD(arg0, s8 **, 4)")));
    }

    #[test]
    fn casts_extern_s32_address_addition() {
        let src = cs("extern s32 D_80125678;\nvoid func(void) {\n    foo(&D_80125678, &D_80125678 + 0x7F8);\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_CAST && to_string(t).contains("((s8 *)&D_80125678 + 0x7F8)")));
    }
}
