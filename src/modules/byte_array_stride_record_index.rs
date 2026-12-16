//! Rust-only repair: retype `extern s8/u8/char SYM[];` + `SYM + idx * STRIDE` address
//! arithmetic into a sized struct array `extern struct ... SYM[];` + `(s8 *)&SYM[idx]`.
//!
//! Under IDO (and GCC), byte-array pointer arithmetic `table + arg0 * 0x50` promotes a
//! narrow (`u16`) index parameter differently from struct-array indexing `&table[arg0]`,
//! changing register allocation and spill placement around intervening calls (e.g.
//! `fault_assert` before `copy_matrix(&gObjXformTable[arg0], arg1)`).
//!
//! Also emits a combined child that strips redundant narrow-parameter mask scaffolding
//! (`s32 v; v = arg0 & 0xFFFF; if (v > 0) { arg0 = v; ... }`), which regresses alone
//! (130 -> 425) but matches (130 -> 0) once paired with the struct-array index form.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_array_stride_record_index",
    families: &["byte_array_stride_record_index"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_array_stride_record_index";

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

fn is_deref_prefix(clean: &[char], pos: usize) -> bool {
    // Skip whitespace and opening parens right before `pos` to see if preceded by `*(` or `*(T *)`
    let mut i = pos;
    while i > 0 && clean[i - 1].is_whitespace() {
        i -= 1;
    }
    if i > 0 && clean[i - 1] == '(' {
        let mut j = i - 1;
        while j > 0 && clean[j - 1].is_whitespace() {
            j -= 1;
        }
        if j > 0 && clean[j - 1] == ')' {
            // Possibly `*(T *)(SYM + ...)`
            let mut depth = 0usize;
            let mut k = j;
            while k > 0 {
                k -= 1;
                if clean[k] == ')' {
                    depth += 1;
                } else if clean[k] == '(' {
                    depth -= 1;
                    if depth == 0 {
                        while k > 0 && clean[k - 1].is_whitespace() {
                            k -= 1;
                        }
                        if k > 0 && clean[k - 1] == '*' {
                            return true;
                        }
                        break;
                    }
                }
            }
        } else if j > 0 && clean[j - 1] == '*' {
            return true;
        }
    }
    false
}

/// If the function has a redundant `u16`/`u8` parameter mask-copy local:
///   `s32 v; v = arg & 0xFFFF; if (v <op> K) { arg = v; ... }`
/// (or `s32 v = arg & 0xFFFF;`), return the rewritten source with `v` stripped.
fn strip_narrow_mask_scaffold(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;

    // Locate the parameter list `(...)` immediately preceding `part.opening`
    let mut close_p = part.opening;
    while close_p > 0 && clean[close_p - 1].is_whitespace() {
        close_p -= 1;
    }
    if close_p == 0 || clean[close_p - 1] != ')' {
        return None;
    }
    let mut depth = 0usize;
    let mut open_p = close_p;
    while open_p > 0 {
        open_p -= 1;
        if clean[open_p] == ')' {
            depth += 1;
        } else if clean[open_p] == '(' {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
    }
    if depth != 0 {
        return None;
    }

    // Find a `u16 <param>` or `u8 <param>` parameter in the signature
    let param_re = re(&format!(r"\b(u16|u8)\s+({IDENT})\b"));

    for pm in finditer(&param_re, clean, open_p, close_p) {
        let pty = to_string(group(clean, &pm, 1));
        let pname = to_string(group(clean, &pm, 2));
        let mask_pat = if pty == "u16" {
            r"(?:0x[fF]{4}|65535)"
        } else {
            r"(?:0x[fF]{2}|255)"
        };

        // Match either `s32 v;\n v = P & MASK;\n if (v OP K) {` or `s32 v = P & MASK;\n if (v OP K) {`
        let pat = format!(
            r"(?s)\b(?:s32|u32|int)\s+({IDENT})\s*(?:;\s*\1\s*)?=\s*{pname}\s*&\s*{mask_pat}\s*;\s*if\s*\(\s*\1\s*([><=!]=?)\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)\s*\{{"
        );
        let scaf_re = re(&pat);
        let matches = finditer(&scaf_re, clean, part.opening, part.end);
        let Some(m) = matches.first() else {
            continue;
        };
        let vname = to_string(group(clean, m, 1));
        let op = to_string(group(clean, m, 2));
        let rhs = to_string(group(clean, m, 3));
        let m_start = m[0].unwrap();
        let m_end = m[1].unwrap();

        // Check if there's an optional `pname = vname;` right after the `{`
        let copyback_re = re(&format!(r"\s*{pname}\s*=\s*{vname}\s*;"));
        let tail_start = m_end;
        let mut drop_end = m_end;
        if let Some(cb) = copyback_re.search(clean, tail_start) {
            if cb[0] == Some(tail_start) {
                drop_end = cb[1].unwrap();
            }
        }

        // Verify `vname` is not referenced anywhere else in the function body outside [m_start..drop_end]
        let v_word_re = re(&format!(r"\b{vname}\b"));
        let before_uses = finditer(&v_word_re, clean, part.opening, m_start);
        let after_uses = finditer(&v_word_re, clean, drop_end, part.end);
        if !before_uses.is_empty() || !after_uses.is_empty() {
            continue;
        }
        let repl = format!("if ({pname} {op} {rhs}) {{");
        return Some(edit(source, &[(m_start, drop_end, cs(&repl))]));
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let decl_re = re(&format!(
        r"extern\s+(char|u8|s8)\s+({IDENT})\s*\[\s*\]\s*;"
    ));
    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for dm in finditer(&decl_re, clean, 0, part.opening) {
        let byte_ty = to_string(group(clean, &dm, 1));
        let sym = to_string(group(clean, &dm, 2));
        let decl_span = (dm[0].unwrap(), dm[1].unwrap());

        // Match `SYM + IDX * STRIDE` or `SYM + (IDX * STRIDE)` or `(u8 *)SYM + IDX * STRIDE`
        let use_pat = format!(
            r"(?:\(\s*(?:u8|s8|char)\s*\*\s*\)\s*)?\b{sym}\b\s*\+\s*\(?\s*({IDENT})\s*\*\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)?"
        );
        let use_re = re(&use_pat);
        let uses: Vec<_> = finditer(&use_re, clean, part.opening, part.end)
            .into_iter()
            .filter(|m| !is_deref_prefix(clean, m[0].unwrap()))
            .collect();
        if uses.is_empty() {
            continue;
        }

        // Ensure every occurrence of `sym` in the function body is covered by `uses`
        let sym_re = re(&format!(r"(?<![\w.>]){sym}(?!\w)"));
        let all_uses = finditer(&sym_re, clean, part.opening, part.end);
        if all_uses.len() != uses.len() {
            continue;
        }

        // Require one consistent stride >= 2
        let mut strides = HashSet::new();
        for um in &uses {
            let Some(stride) = parse_int(&to_string(group(clean, um, 2))) else {
                strides.clear();
                break;
            };
            if stride < 2 || stride > 0x10000 {
                strides.clear();
                break;
            }
            strides.insert(stride);
        }
        if strides.len() != 1 {
            continue;
        }
        let stride = *strides.iter().next().unwrap();

        let rec_name = format!("__StrideRec_{sym}");
        let new_decl = format!(
            "struct {rec_name} {{ {byte_ty} pad[0x{stride:X}]; }};\nextern struct {rec_name} {sym}[];"
        );
        let mut edits = vec![(decl_span.0, decl_span.1, cs(&new_decl))];
        for um in &uses {
            let idx = to_string(group(clean, um, 1));
            edits.push((
                um[0].unwrap(),
                um[1].unwrap(),
                cs(&format!("({byte_ty} *)&{sym}[{idx}]")),
            ));
        }
        let rewritten = edit(source, &edits);
        push(rewritten.clone());

        // Also emit combined child stripping redundant narrow-param mask scaffolding
        if let Some(combined) = strip_narrow_mask_scaffold(&rewritten, name) {
            push(combined);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_array_stride_record_index.variants" => {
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
    fn retypes_byte_array_stride_and_strips_narrow_mask_scaffold() {
        let src = cs(
            "void copy_matrix(s8 *, s32);\n\
void fault_assert(s32, s32, s32);\n\
extern s8 gObjXformTable[];\n\
extern s8 sAssertMsgIndexLtAudNears[];\n\
extern s8 sAssertFileAear[];\n\
\n\
void func_80200144(u16 arg0, s32 arg1) {\n\
    s32 v;\n\
    v = arg0 & 0xFFFF;\n\
    if (v > 0) {\n\
        arg0 = v;\n\
        fault_assert((s32) sAssertMsgIndexLtAudNears, (s32) sAssertFileAear, 0x42);\n\
    }\n\
    copy_matrix(gObjXformTable + arg0 * 0x50, arg1);\n\
}\n",
        );
        let res = variants(&src, &cs("func_80200144"));
        assert_eq!(res.len(), 2);
        let plain = to_string(&res[0].1);
        assert!(plain.contains("struct __StrideRec_gObjXformTable { s8 pad[0x50]; };"));
        assert!(plain.contains("extern struct __StrideRec_gObjXformTable gObjXformTable[];"));
        assert!(plain.contains("copy_matrix((s8 *)&gObjXformTable[arg0], arg1);"));

        let combined = to_string(&res[1].1);
        assert!(combined.contains("if (arg0 > 0) {"));
        assert!(!combined.contains("arg0 & 0xFFFF"));
        assert!(!combined.contains("arg0 = v;"));
        assert!(combined.contains("copy_matrix((s8 *)&gObjXformTable[arg0], arg1);"));
    }

    #[test]
    fn skips_dereferenced_byte_array_uses() {
        let src = cs(
            "extern char D_801DFF98[];\n\
void func(s32 arg0) {\n\
    s16 a = *(s16 *) ((u8 *) D_801DFF98 + (arg0 * 2));\n\
}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.is_empty());
    }
}
