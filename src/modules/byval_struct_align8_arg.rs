//! Promote a 4-byte-aligned by-value `typedef struct { T f[N]; } Name;`
//! (whose size is a multiple of 8 bytes, e.g. a 64-byte `Mtx` / `Blob`) to an
//! 8-byte-aligned `typedef union { s64 align; T f[N]; } Name;`, and when passed
//! to a callee immediately after a spurious 4-byte padding argument at an odd
//! O32 slot (`callee(dst, pad, b)`), drop that padding argument together with
//! the alignment promotion.
//!
//! Under MIPS O32 ABI, an 8-byte-aligned aggregate passed as an odd-indexed
//! argument (e.g. 2nd argument after a 4-byte pointer in `$a0`) skips `$a1`
//! (`4($sp)`) for alignment padding and starts at `8($sp)` (`$a2`, `$a3`, ...).
//! Decompilers and agents frequently model that gap with a 4-byte-aligned
//! struct plus a dummy 2nd argument, which emits an extra `$a1` materialisation
//! that the target lacks. Neither edit helps alone: dropping the dummy arg
//! without 8-byte alignment shifts the struct to `4($sp)`, while adding 8-byte
//! alignment without dropping the dummy arg keeps the extra `$a1` setup.
//!
//! Proven on `aero-fighters-assaul` `func_80222D4C` (`ido-7.1 -O2`: 395 -> 50;
//! `ido-5.3 -O2`: 350 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

const FAMILY: &str = "byval_struct_align8_arg";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 123,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn elem_size(ty: &str) -> Option<usize> {
    match ty.trim() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "unsigned int" | "float" | "long" | "unsigned long" => {
            Some(4)
        }
        _ => None,
    }
}

fn parse_usize(s: &str) -> Option<usize> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<usize>().ok()
    }
}

struct TypedefCandidate {
    start: usize,
    end: usize,
    type_name: String,
    replacement: String,
}

/// Find file-scope `typedef struct [Tag] { <single array field>; } <Name>;`
/// whose byte size is >= 8 and a multiple of 8.
fn find_align8_typedefs(source: &[char], clean: &[char], limit: usize) -> Vec<TypedefCandidate> {
    let pat = re(&format!(
        r"\btypedef\s+struct(?:\s+({IDENT}))?\s*\{{\s*((?:(?:unsigned|signed)\s+)?(?:s8|u8|s16|u16|s32|u32|f32|char|short|int|long|float))\s+({IDENT})\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]\s*;\s*\}}\s*({IDENT})\s*;"
    ));
    let mut out = Vec::new();
    for m in finditer(&pat, clean, 0, limit) {
        let (s0, s1) = span(&m, 0);
        if clean[s0..s1] != source[s0..s1] {
            continue;
        }
        let elem_ty = to_string(group(clean, &m, 2));
        let field_name = to_string(group(clean, &m, 3));
        let count_str = to_string(group(clean, &m, 4));
        let type_name = to_string(group(clean, &m, 5));
        let Some(esz) = elem_size(&elem_ty) else {
            continue;
        };
        let Some(count) = parse_usize(&count_str) else {
            continue;
        };
        let total = esz.saturating_mul(count);
        if total < 8 || total % 8 != 0 {
            continue;
        }
        let tag_slice = group(clean, &m, 1);
        let replacement = if tag_slice.is_empty() {
            format!("typedef union {{ s64 align; {elem_ty} {field_name}[{count_str}]; }} {type_name};")
        } else {
            let tag = to_string(tag_slice);
            format!(
                "typedef union {tag} {{ s64 align; {elem_ty} {field_name}[{count_str}]; }} {type_name};"
            )
        };
        out.push(TypedefCandidate {
            start: s0,
            end: s1,
            type_name,
            replacement,
        });
    }
    out
}

/// Find variables (parameters or locals) declared with plain by-value type `type_name`.
fn find_byval_vars(
    clean: &[char],
    def_start: usize,
    opening: usize,
    end: usize,
    type_name: &str,
) -> Vec<String> {
    let mut vars = Vec::new();
    let mut seen = HashSet::new();
    let pat = re(&format!(r"\b{type_name}\s+({IDENT})\s*(?=[,);=])"));
    for m in finditer(&pat, clean, def_start, end) {
        let (v0, v1) = span(&m, 1);
        // Ensure not a pointer declaration (`Type *var`) — pattern requires whitespace directly before IDENT.
        let v = to_string(&clean[v0..v1]);
        if v != type_name && seen.insert(v.clone()) {
            vars.push(v);
        }
    }
    let _ = opening;
    vars
}

/// Split a top-level comma-separated argument list inside `(lparen, rparen)`
/// into byte/char spans `(arg_start, arg_end)` trimmed of whitespace, plus the
/// raw span including separator for removal.
fn split_call_args(clean: &[char], lparen: usize, rparen: usize) -> Vec<(usize, usize)> {
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut start = lparen + 1;
    let mut i = lparen + 1;
    while i < rparen {
        match clean[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                args.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < rparen {
        let trimmed = to_string(&clean[start..rparen]);
        if !trimmed.trim().is_empty() {
            args.push((start, rparen));
        }
    }
    args
}

fn find_matching_rparen(clean: &[char], lparen: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = lparen;
    while i < limit {
        match clean[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_c_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "if" | "while" | "for" | "switch" | "return" | "sizeof" | "typedef" | "struct" | "union"
    )
}

fn line_start(buf: &[char], idx: usize) -> usize {
    let mut i = idx;
    while i > 0 && buf[i - 1] != '\n' {
        i -= 1;
    }
    i
}

fn func_def_line_start(clean: &[char], name: &[char], opening: usize) -> Option<usize> {
    let name_str = to_string(name);
    let prefix = to_string(&clean[..opening]);
    let pos = prefix.rfind(&name_str)?;
    Some(line_start(clean, pos))
}

fn non_overlapping(edits: &[Edit]) -> bool {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.0, e.1));
    for w in sorted.windows(2) {
        if w[0].1 > w[1].0 {
            return false;
        }
    }
    true
}

/// If the file declares an explicit non-empty prototype for `callee` with
/// `expected_args` parameters, return an edit that drops parameter `drop_idx`.
fn prototype_drop_param_edit(
    source: &[char],
    clean: &[char],
    limit: usize,
    callee: &str,
    expected_args: usize,
    drop_idx: usize,
) -> Option<Edit> {
    let pat = re(&format!(r"\b{callee}\s*\("));
    for m in finditer(&pat, clean, 0, limit) {
        let (_, call_end) = span(&m, 0);
        let lparen = call_end - 1;
        let Some(rparen) = find_matching_rparen(clean, lparen, limit) else {
            continue;
        };
        // Must be a declaration ending in `;`.
        let mut after = rparen + 1;
        while after < limit && clean[after].is_whitespace() {
            after += 1;
        }
        if after >= limit || clean[after] != ';' {
            continue;
        }
        let params = split_call_args(clean, lparen, rparen);
        if params.len() != expected_args || drop_idx >= params.len() {
            continue;
        }
        let (p0, p1) = params[drop_idx];
        // Drop from p0 through the following comma (since drop_idx < params.len() - 1).
        if drop_idx + 1 < params.len() {
            let mut end_del = p1 + 1; // past ','
            while end_del < rparen && (clean[end_del] == ' ' || clean[end_del] == '\t') {
                end_del += 1;
            }
            if clean[p0..end_del] == source[p0..end_del] {
                return Some((p0, end_del, vec![]));
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(def_start) = func_def_line_start(clean, name, part.opening) else {
        return vec![];
    };

    let typedefs = find_align8_typedefs(source, clean, def_start);
    if typedefs.is_empty() {
        return vec![];
    }

    let call_pat = re(&format!(r"\b({IDENT})\s*\("));
    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();

    let mut push_edits = |mut edits: Vec<Edit>| {
        if out.len() >= 6 || !non_overlapping(&edits) {
            return;
        }
        edits.sort_by_key(|e| (e.0, e.1));
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for td in &typedefs {
        let vars = find_byval_vars(clean, def_start, part.opening, part.end, &td.type_name);
        if vars.is_empty() {
            continue;
        }
        let var_set: HashSet<&str> = vars.iter().map(|s| s.as_str()).collect();
        let td_edit: Edit = (td.start, td.end, cs(&td.replacement));

        let mut saw_odd_arg_pass = false;

        for m in finditer(&call_pat, clean, part.opening + 1, part.end) {
            let callee = to_string(group(clean, &m, 1));
            if is_c_keyword(&callee) {
                continue;
            }
            let (_, m_end) = span(&m, 0);
            let lparen = m_end - 1;
            let Some(rparen) = find_matching_rparen(clean, lparen, part.end) else {
                continue;
            };
            let args = split_call_args(clean, lparen, rparen);
            for (idx, &(a0, a1)) in args.iter().enumerate() {
                let arg_text = to_string(&clean[a0..a1]);
                if !var_set.contains(arg_text.trim()) {
                    continue;
                }
                if idx >= 2 && idx % 2 == 0 {
                    // Preceding arg at `idx - 1` sits in an odd O32 slot (e.g. `$a1`).
                    // Drop it so `v` moves to odd slot `idx - 1` and 8-byte alignment
                    // supplies the padding slot automatically.
                    let (p0, p1) = args[idx - 1];
                    let mut del_start = p0;
                    while del_start < p1 && (clean[del_start] == ' ' || clean[del_start] == '\t') {
                        del_start += 1;
                    }
                    let mut del_end = p1 + 1; // past the comma following arg `idx - 1`
                    while del_end < rparen && (clean[del_end] == ' ' || clean[del_end] == '\t') {
                        del_end += 1;
                    }
                    if clean[del_start..del_end] == source[del_start..del_end] {
                        let mut edits = vec![td_edit.clone(), (del_start, del_end, vec![])];
                        if let Some(proto_edit) = prototype_drop_param_edit(
                            source,
                            clean,
                            def_start,
                            &callee,
                            args.len(),
                            idx - 1,
                        ) {
                            edits.push(proto_edit);
                        }
                        push_edits(edits);
                    }
                } else if idx % 2 == 1 {
                    saw_odd_arg_pass = true;
                }
            }
        }

        if saw_odd_arg_pass {
            push_edits(vec![td_edit]);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byval_struct_align8_arg.variants" => {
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
    fn promotes_struct_to_align8_union_and_drops_pad_arg() {
        let src = cs(
            "typedef struct { s32 w[16]; } Blob;\n\
s32 func_80228EB0();\n\
s32 uvSysPropsCheckCapacity();\n\
extern s16 gDrawSlotIndex;\n\
extern u16 gActiveBufferIdx;\n\
extern s32 gDrawSlotBuffers[];\n\
extern char gDlQueryValues[];\n\
extern char sDlNdbmtxsStr2[];\n\
\n\
void func_80222D4C(Blob b) {\n\
    gDrawSlotIndex += 1;\n\
    if (uvSysPropsCheckCapacity(gDrawSlotIndex, sDlNdbmtxsStr2, gDlQueryValues + 2) != 0) {\n\
        gDrawSlotIndex -= 1;\n\
        return;\n\
    }\n\
    func_80228EB0(gDrawSlotBuffers[gActiveBufferIdx] + (gDrawSlotIndex << 6), sDlNdbmtxsStr2, b);\n\
}\n",
        );
        let res = variants(&src, &cs("func_80222D4C"));
        assert!(!res.is_empty(), "expected at least one variant");
        let cand = to_string(&res[0].1);
        assert!(cand.contains("typedef union { s64 align; s32 w[16]; } Blob;"));
        assert!(cand.contains("func_80228EB0(gDrawSlotBuffers[gActiveBufferIdx] + (gDrawSlotIndex << 6), b);"));
        assert!(!cand.contains("func_80228EB0(gDrawSlotBuffers[gActiveBufferIdx] + (gDrawSlotIndex << 6), sDlNdbmtxsStr2, b);"));
    }

    #[test]
    fn promotes_struct_alone_when_already_at_odd_arg_index() {
        let src = cs(
            "typedef struct { s32 w[16]; } Mtx;\n\
void copy_mtx(void *dst, Mtx m);\n\
void f(void *dst, Mtx m) {\n\
    copy_mtx(dst, m);\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let cand = to_string(&res[0].1);
        assert!(cand.contains("typedef union { s64 align; s32 w[16]; } Mtx;"));
        assert!(cand.contains("copy_mtx(dst, m);"));
    }

    #[test]
    fn skips_non_multiple_of_8_struct() {
        let src = cs(
            "typedef struct { s32 w[3]; } Vec3;\n\
void use(void *dst, s32 pad, Vec3 v);\n\
void f(void *dst, Vec3 v) {\n\
    use(dst, 0, v);\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
