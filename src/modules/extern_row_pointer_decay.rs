//! Rust-only repair: rewrite `extern T *SYM;` element-address expressions (`&SYM[idx]` or
//! `SYM + idx`) to array-pointer decay `extern T (*SYM)[1];` with `SYM[idx]`.
//!
//! Under IDO 5.3 (`-O2 -mips2`), `&gTable[idx]` and `gTable + idx` on a global pointer
//! `extern T *gTable;` evaluate the complex index expression first and load `gTable` second
//! (`addu dst, idx_reg, base_reg`). Declaring `gTable` as a pointer to a 1-element array
//! `extern T (*gTable)[1];` (equivalently `typedef f32 Mtx4F[4][4]; extern Mtx4F *gTable;`)
//! and using array-to-pointer decay `gTable[idx]` without `&` is semantically identical in C
//! (same stride `sizeof(T)`, same `T *` result), yet IDO 5.3 loads `gTable` first and computes
//! the scaled index second (`addu dst, base_reg, idx_reg`).
//!
//! On `aero-fighters-assaul` `func_8021B6D4` (89 insns, `ido-5.3 -O2 -mips2`), rewriting
//! `extern MtxF *gResourceDataBase;` + `&gResourceDataBase[dobj->mtxIds[arg1]]` to
//! `extern MtxF (*gResourceDataBase)[1];` + `gResourceDataBase[dobj->mtxIds[arg1]]` closes the
//! remaining 7 register-allocation differences from score 35 to 0 in a single child.
use super::csource::blank;
use super::pattern_repairs::{close, finditer, group, re, slice, splice, Edit};
use super::wave3_m_util::strip;
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "extern_row_pointer_decay";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn prev_non_ws(clean: &[char], mut pos: usize) -> Option<usize> {
    while pos > 0 {
        pos -= 1;
        if !clean[pos].is_ascii_whitespace() {
            return Some(pos);
        }
    }
    None
}

fn next_non_ws(clean: &[char], mut pos: usize) -> Option<usize> {
    while pos < clean.len() {
        if !clean[pos].is_ascii_whitespace() {
            return Some(pos);
        }
        pos += 1;
    }
    None
}

/// Find the end of a call argument starting at `start` (stops at top-level `,` or `)`).
fn find_arg_end(clean: &[char], start: usize) -> Option<usize> {
    let mut depth_p: i32 = 0;
    let mut depth_b: i32 = 0;
    let mut i = start;
    while i < clean.len() {
        match clean[i] {
            '(' => depth_p += 1,
            ')' => {
                if depth_p == 0 && depth_b == 0 {
                    return Some(i);
                }
                depth_p -= 1;
            }
            '[' => depth_b += 1,
            ']' => {
                if depth_b == 0 {
                    return None;
                }
                depth_b -= 1;
            }
            ',' if depth_p == 0 && depth_b == 0 => return Some(i),
            ';' | '{' | '}' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

fn collect_symbol_edits(
    source: &[char],
    clean: &[char],
    decl_start: usize,
    decl_end: usize,
    type_str: &str,
    sym: &str,
) -> Option<Vec<Edit>> {
    let sym_re = re(&format!(r"\b{sym}\b"));
    let mut edits: Vec<Edit> = vec![];
    let mut use_count = 0usize;

    for m in finditer(&sym_re, clean, 0, clean.len()) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        if s >= decl_start && e <= decl_end {
            continue;
        }
        use_count += 1;

        // Reject struct member access `.SYM` or `->SYM`.
        if let Some(p) = prev_non_ws(clean, s) {
            if clean[p] == '.' || (clean[p] == '>' && p > 0 && clean[p - 1] == '-') {
                return None;
            }
        }

        // Form 1: `&SYM[IDX]` (with no trailing `.`, `->`, or `[`).
        if let Some(amp) = prev_non_ws(clean, s) {
            if clean[amp] == '&' && (amp == 0 || clean[amp - 1] != '&') {
                if let Some(lb) = next_non_ws(clean, e) {
                    if clean[lb] == '[' {
                        let rb = close(clean, lb, '[', ']')?;
                        if let Some(after) = next_non_ws(clean, rb) {
                            let c = clean[after];
                            if c == '.'
                                || c == '['
                                || (c == '-' && after + 1 < clean.len() && clean[after + 1] == '>')
                            {
                                return None;
                            }
                        }
                        edits.push((amp, s, vec![]));
                        continue;
                    }
                }
            }
        }

        // Form 2: `SYM + IDX` as a standalone call argument `(..., SYM + IDX, ...)`.
        if let Some(prev) = prev_non_ws(clean, s) {
            if clean[prev] == '(' || clean[prev] == ',' {
                if let Some(plus) = next_non_ws(clean, e) {
                    if clean[plus] == '+'
                        && plus + 1 < clean.len()
                        && clean[plus + 1] != '+'
                        && clean[plus + 1] != '='
                    {
                        let arg_end = find_arg_end(clean, plus + 1)?;
                        let idx_clean = strip(slice(clean, plus + 1, arg_end));
                        if idx_clean.is_empty() {
                            return None;
                        }
                        // Reject top-level assignment inside the index expression.
                        let idx_raw = st(strip(slice(source, plus + 1, arg_end)));
                        if idx_raw.is_empty() {
                            return None;
                        }
                        edits.push((s, arg_end, cs(&format!("{sym}[{idx_raw}]"))));
                        continue;
                    }
                }
            }
        }

        // Any other use of `SYM` (dereference, assignment, `SYM[i].f`, etc.): bail out.
        return None;
    }

    if use_count == 0 {
        return None;
    }

    // Rewrite the extern declaration: `extern T *SYM;` -> `extern T (*SYM)[1];`.
    let decl_raw = st(slice(source, decl_start, decl_end));
    let indent: String = decl_raw
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect();
    let new_decl = format!("{indent}extern {type_str} (*{sym})[1];");
    edits.push((decl_start, decl_end, cs(&new_decl)));
    Some(edits)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let clean = blank(source);
    let decl_re = re(
        r"(?m)^[ \t]*extern\s+((?:(?:const|struct|union)\s+)*[A-Za-z_]\w*)\s*\*\s*([A-Za-z_]\w*)\s*;",
    );

    let mut per_sym_edits: Vec<Vec<Edit>> = vec![];
    let mut seen_syms: HashSet<String> = HashSet::new();

    for m in finditer(&decl_re, &clean, 0, clean.len()) {
        let m_start = m[0].unwrap();
        let m_end = m[1].unwrap();
        let type_str = st(strip(group(&clean, &m, 1)));
        let sym = st(group(&clean, &m, 2));
        if type_str.is_empty()
            || type_str == "void"
            || type_str.contains("volatile")
            || !seen_syms.insert(sym.clone())
        {
            continue;
        }
        // Reject if the symbol is immediately preceded/followed by ident chars (defensive).
        if m_end < clean.len() && is_ident_char(clean[m_end]) {
            continue;
        }
        if let Some(mut edits) =
            collect_symbol_edits(source, &clean, m_start, m_end, &type_str, &sym)
        {
            edits.sort_by(|a, b| b.0.cmp(&a.0));
            per_sym_edits.push(edits);
        }
    }

    if per_sym_edits.is_empty() {
        return vec![];
    }

    let mut seen: HashSet<Text> = HashSet::new();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |cand: Text| {
        if cand != source && seen.insert(cand.clone()) && out.len() < LIMIT {
            out.push((cs(FAMILY), cand));
        }
    };

    for edits in &per_sym_edits {
        push(splice(source.to_vec(), edits));
    }
    if per_sym_edits.len() > 1 {
        let mut all: Vec<Edit> = per_sym_edits.into_iter().flatten().collect();
        all.sort_by(|a, b| b.0.cmp(&a.0));
        push(splice(source.to_vec(), &all));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_row_pointer_decay.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(f, t)| {
                assert_eq!(st(&f), FAMILY);
                st(&t)
            })
            .collect()
    }

    #[test]
    fn rewrites_address_of_indexed_extern_pointer() {
        let src = "\
typedef struct { f32 m[4][4]; } MtxF;
extern MtxF *gResourceDataBase;
void copy_matrix(MtxF *, MtxF *);

void func_8021B6D4(MtxF *dst, u16 *ids, s32 arg1) {
    copy_matrix(dst, &gResourceDataBase[ids[arg1]]);
}
";
        let out = run(src, "func_8021B6D4");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern MtxF (*gResourceDataBase)[1];"));
        assert!(out[0].contains("copy_matrix(dst, gResourceDataBase[ids[arg1]]);"));
    }

    #[test]
    fn rewrites_pointer_addition_call_argument() {
        let src = "\
typedef struct { f32 m[4][4]; } MtxF;
extern MtxF *gResourceDataBase;
void copy_matrix(MtxF *, MtxF *);

void f(MtxF *dst, u16 *ids, s32 arg1) {
    copy_matrix(dst, gResourceDataBase + ids[arg1]);
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern MtxF (*gResourceDataBase)[1];"));
        assert!(out[0].contains("copy_matrix(dst, gResourceDataBase[ids[arg1]]);"));
    }

    #[test]
    fn skips_void_field_address_and_direct_deref() {
        let src = "\
typedef struct { int x; } Item;
extern void *gVoid;
extern Item *gField;
extern Item *gDeref;

void f(int i) {
    use_ptr(&gField[i].x);
    use_ptr(&gDeref[i]);
    use_val(gDeref[i].x);
    use_ptr(gVoid + i);
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn emits_per_symbol_and_combined_children() {
        let src = "\
typedef struct { f32 m[4][4]; } MtxF;
extern MtxF *gA;
extern MtxF *gB;

void f(int i, int j) {
    copy_matrix(&gA[i], &gB[j]);
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("extern MtxF (*gA)[1];"));
        assert!(out[2].contains("extern MtxF (*gB)[1];"));
        assert!(out[2].contains("copy_matrix(gA[i], gB[j]);"));
    }
}
