//! Rust-only repair: rewrite pointer element address `p = &base[idx];` or `p = base + idx;`
//! as an unsigned base-first integer sum `p = (T *)((u32)base + (u32)idx * sizeof(T));`,
//! and rewrite byte-pointer shifted-index addresses `base + (idx << K)` (plus any single-assign
//! `temp = idx << K;` staging `base + temp`) as `(u32)base + ((u32)idx << K)`.
//!
//! Under IDO 5.3 `-O2`:
//! - `&arg0[i]` and `arg0 + i` emit `addu dst, offset, base` (scaled index first), and signed
//!   `(T *)(i * 4 + (s32)arg0)` can perturb register allocation / spilling. Casting both
//!   operands to `u32` with the base first emits `addu dst, base, offset` with identical
//!   register allocation (score 5 -> 0 on Aero Fighters Assault `func_802A1B60` and its sibling
//!   cluster).
//! - For byte pointers (`u8 *`, `s8 *`, `char *`, `void *`) indexed by a `u8` loop counter
//!   `base + (i << K) + off`, IDO 5.3 splits the `u8` counter into two induction registers
//!   (an extra `move $a0, $zero` before the loop) and emits index-first `addu`. Rewriting to
//!   `(u32)base + ((u32)i << K) + off` eliminates the IV split and fixes `addu` order (score
//!   120 -> 0 on Aero Fighters Assault `func_80301D60`).
use std::collections::BTreeMap;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_index_u32_base_first",
    families: &["pointer_index_u32_base_first"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_index_u32_base_first";
const LIMIT: usize = 6;
const SIZES: [(&str, usize); 14] = [
    ("s16", 2),
    ("u16", 2),
    ("short", 2),
    ("unsigned short", 2),
    ("s32", 4),
    ("u32", 4),
    ("int", 4),
    ("unsigned int", 4),
    ("f32", 4),
    ("float", 4),
    ("s64", 8),
    ("u64", 8),
    ("f64", 8),
    ("double", 8),
];

fn type_pattern() -> String {
    let mut v: Vec<String> = SIZES.iter().map(|(t, _)| t.replace(' ', r"\s+")).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.chars().count()));
    v.join("|")
}

fn squeeze(t: &[char]) -> String {
    let mut out = String::new();
    let mut gap = false;
    for &c in t {
        if py_isspace(c) {
            gap = true;
        } else {
            if gap {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    if gap {
        out.push(' ');
    }
    out
}

fn size_of(spelling: &str) -> usize {
    SIZES.iter().find(|(t, _)| *t == spelling).map(|x| x.1).unwrap()
}

fn element(clean: &[char], glob: &str, ty: &str) -> Option<(usize, String)> {
    let decl = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?({ty})[ \t]*(\*?)[ \t]*{glob}[ \t]*(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;"
    ));
    for hit in decl.find_all(clean) {
        if span(&hit, 2).0 != span(&hit, 2).1 || hit[6].is_some() {
            let sp = squeeze(group(clean, &hit, 1));
            return Some((size_of(&sp), sp));
        }
    }
    let arg = re(&format!(r"[(,][ \t]*({ty})[ \t]*\*[ \t]*{glob}[ \t]*[,)]"));
    if let Some(hit) = arg.find_all(clean).first() {
        let sp = squeeze(group(clean, hit, 1));
        return Some((size_of(&sp), sp));
    }
    None
}

const BYTE_PTR_TY: &str = r"u8|s8|unsigned\s+char|signed\s+char|char|void";

fn is_byte_ptr(clean: &[char], ident: &str) -> bool {
    let decl = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(?:{BYTE_PTR_TY})[ \t]*\*[ \t]*{ident}\b"
    ));
    if decl.search(clean, 0).is_some() {
        return true;
    }
    let arg = re(&format!(
        r"[(,][ \t]*(?:{BYTE_PTR_TY})[ \t]*\*[ \t]*{ident}[ \t]*[,)]"
    ));
    arg.search(clean, 0).is_some()
}

fn preceded_by_member_or_u32(body: &[char], start: usize) -> bool {
    let mut i = start;
    while i > 0 && py_isspace(body[i - 1]) {
        i -= 1;
    }
    if i > 0 && matches!(body[i - 1], '.' | '>') {
        return true;
    }
    if i >= 5 {
        let tail: String = body[i - 5..i].iter().collect();
        if tail == "(u32)" {
            return true;
        }
    }
    false
}

fn shifted_byte_ptr_variants(
    source: &[char],
    clean: &[char],
    body: &[char],
    opening: usize,
) -> Vec<(Vec<char>, Vec<char>)> {
    // Map single-assigned `temp = idx << K;` locals to `(idx, K)`.
    let stage_re = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*\(?\s*({IDENT})\s*<<\s*(\d+)\s*\)?\s*;"
    ));
    let mut staged: BTreeMap<String, (String, String)> = BTreeMap::new();
    for hit in stage_re.find_all(body) {
        let tmp: String = group(body, &hit, 1).iter().collect();
        let idx: String = group(body, &hit, 2).iter().collect();
        let sh: String = group(body, &hit, 3).iter().collect();
        if tmp == idx {
            continue;
        }
        // Only inline if `tmp` is assigned once in the body.
        let assign_re = re(&format!(r"\b{tmp}\s*=(?!=)"));
        if assign_re.find_all(body).len() == 1 {
            staged.insert(tmp, (idx, sh));
        }
    }

    // Group edits by `(base, idx, shift)`.
    let mut groups: BTreeMap<(String, String, String), Vec<(usize, usize, Vec<char>)>> =
        BTreeMap::new();

    // Direct: `base + (idx << K)`
    let direct_re = re(&format!(
        r"\b({IDENT})\s*\+\s*\(\s*({IDENT})\s*<<\s*(\d+)\s*\)"
    ));
    for hit in direct_re.find_all(body) {
        let (h0, h1) = span(&hit, 0);
        if preceded_by_member_or_u32(body, h0) {
            continue;
        }
        let base: String = group(body, &hit, 1).iter().collect();
        let idx: String = group(body, &hit, 2).iter().collect();
        let sh: String = group(body, &hit, 3).iter().collect();
        if !is_byte_ptr(clean, &base) {
            continue;
        }
        let repl = cs(&format!("(u32){base} + ((u32){idx} << {sh})"));
        groups
            .entry((base, idx, sh))
            .or_default()
            .push((opening + h0, opening + h1, repl));
    }

    // Staged: `base + temp` where `temp = idx << K;`
    for (tmp, (idx, sh)) in &staged {
        let staged_use_re = re(&format!(r"\b({IDENT})\s*\+\s*{tmp}\b"));
        for hit in staged_use_re.find_all(body) {
            let (h0, h1) = span(&hit, 0);
            if preceded_by_member_or_u32(body, h0) {
                continue;
            }
            let base: String = group(body, &hit, 1).iter().collect();
            if !is_byte_ptr(clean, &base) {
                continue;
            }
            let repl = cs(&format!("(u32){base} + ((u32){idx} << {sh})"));
            groups
                .entry((base, idx.clone(), sh.clone()))
                .or_default()
                .push((opening + h0, opening + h1, repl));
        }
    }

    let mut out = Vec::new();
    for (_, mut edits) in groups.into_iter().take(LIMIT) {
        edits.sort_by_key(|e| (e.0, e.1));
        let mut dedup: Vec<(usize, usize, Vec<char>)> = Vec::with_capacity(edits.len());
        for e in edits {
            if let Some(last) = dedup.last() {
                if e.0 < last.1 {
                    continue;
                }
            }
            dedup.push(e);
        }
        if !dedup.is_empty() {
            out.push((cs(FAMILY), edit(source, &dedup)));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end.min(clean.len())];
    let ty = type_pattern();
    let index = format!(r"(?:{IDENT}|\d+)(?:\s*[-+*]\s*(?:{IDENT}|\d+))?");
    let assign = re_m(&format!(
        r"^([ \t]*)((?:{IDENT}[ \t]*\*[ \t]*)?)({IDENT})\s*=\s*(?:(?&)\s*({IDENT})\s*\[\s*({index})\s*\]|({IDENT})\s*\+\s*({index}))\s*;"
    ));

    let mut found: Vec<(usize, usize, Vec<char>)> = vec![];
    for hit in assign.find_all(body) {
        let glob: String = if hit[8].is_some() {
            group(body, &hit, 4)
        } else {
            group(body, &hit, 6)
        }
        .iter()
        .collect();
        let idx_t = if hit[10].is_some() {
            group(body, &hit, 5)
        } else {
            group(body, &hit, 7)
        };
        let idx_s: String = idx_t.iter().collect();
        let idx = idx_s.trim_matches(|c: char| py_isspace(c)).to_string();
        let Some((size, spelling)) = element(clean, &glob, &ty) else {
            continue;
        };
        if !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let lhs: String = group(body, &hit, 3).iter().collect();
        if re(&format!(r"\b{lhs}\b")).search(&cs(&idx), 0).is_some() || lhs == glob {
            continue;
        }
        let scaled = if idx.contains(['-', '+', '*']) {
            format!("(u32)({idx}) * {size}")
        } else {
            format!("(u32){idx} * {size}")
        };
        let indent: String = group(body, &hit, 1).iter().collect();
        let decl: String = group(body, &hit, 2).iter().collect();
        let text = format!("{indent}{decl}{lhs} = ({spelling} *)((u32){glob} + {scaled});");
        let (h0, h1) = span(&hit, 0);
        found.push((part.opening + h0, part.opening + h1, cs(&text)));
    }
    found.truncate(LIMIT);
    let mut out: Vec<(Vec<char>, Vec<char>)> = found
        .iter()
        .map(|one| (cs(FAMILY), edit(source, std::slice::from_ref(one))))
        .collect();
    out.extend(shifted_byte_ptr_variants(source, clean, body, part.opening));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_index_u32_base_first.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_string(slice: &[char]) -> String {
        slice.iter().collect()
    }

    #[test]
    fn rewrites_indexed_address_to_u32_base_first() {
        let src = cs(
            "s32 func(s32 *arg0, u8 i) {\n\
             \x20   s32 *sp2C;\n\
             \x20   sp2C = &arg0[i];\n\
             \x20   return *sp2C;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        assert!(to_string(&res[0].1).contains("sp2C = (s32 *)((u32)arg0 + (u32)i * 4);"));
    }

    #[test]
    fn rewrites_pointer_add_to_u32_base_first() {
        let src = cs(
            "u16 func(u16 *base, s32 k) {\n\
             \x20   u16 *p;\n\
             \x20   p = base + k;\n\
             \x20   return *p;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("p = (u16 *)((u32)base + (u32)k * 2);"));
    }

    #[test]
    fn skips_constant_index() {
        let src = cs(
            "s32 func(s32 *arg0) {\n\
             \x20   s32 *p;\n\
             \x20   p = &arg0[3];\n\
             \x20   return *p;\n\
             }\n",
        );
        assert!(variants(&src, &cs("func")).is_empty());
    }

    #[test]
    fn rewrites_byte_ptr_shifted_index_and_staged_temp() {
        let src = cs(
            "void func(u8 *arg0, u8 arg1) {\n\
             \x20   u8 i;\n\
             \x20   for (i = 0; i < 0xFF; i++) {\n\
             \x20       int temp;\n\
             \x20       temp = i << 5;\n\
             \x20       if ((*(s32 *)(arg0 + temp + 0x18)) >= 0 && (f32)(*(s32 *)(arg0 + (i << 5) + 0x18)) < 99999.0f) {\n\
             \x20           arg0[0x2020] = i;\n\
             \x20           return;\n\
             \x20       }\n\
             \x20   }\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let out = to_string(&res[0].1);
        assert!(out.contains("*(s32 *)((u32)arg0 + ((u32)i << 5) + 0x18)) >= 0"));
        assert!(out.contains("*(s32 *)((u32)arg0 + ((u32)i << 5) + 0x18)) < 99999.0f"));
        assert!(!out.contains("arg0 + temp"));
    }

    #[test]
    fn skips_already_u32_cast_byte_ptr_shift() {
        let src = cs(
            "s32 func(u8 *arg0, u8 i) {\n\
             \x20   return *(s32 *)((u32)arg0 + ((u32)i << 5) + 0x18);\n\
             }\n",
        );
        assert!(variants(&src, &cs("func")).is_empty());
    }
}
