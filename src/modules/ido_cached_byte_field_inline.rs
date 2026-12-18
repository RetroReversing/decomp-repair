//! Rust-only repair: inline a cached byte-element local (`idx = rec[2];` with reloads) back
//! into direct `rec[2]` / `rec[2]++` / `rec[2]--` accesses, and lift raw strided pointer-table
//! reads `*(T *)((s8 *)(*(s32 *)(base)) + expr * S + off)` into typed struct-pointer indexing
//! `(*(__repair_entry_S_off **)(base))[expr].field`.
//!
//! Under IDO 7.1 `-O2`, m2c / saved-best C that caches a `u8` field in an `s32` local (`idx = rec[2]`)
//! and reads an indexed sub-table via raw `(s8 *)(*(s32 *)(...)) + idx * 8 + 4` byte arithmetic
//! prevents IDO from keeping the byte field in `$v0` with the target's register allocation and
//! `move $v1, $v0` / `bnel` layout. Dropping the cache local alone degrades the score (140 -> 1645)
//! unless paired with `rec[2]++`/`rec[2]--` and the typed strided table pointer; together (with
//! the `a + rec[2] - 1` -> `rec[2] + a - 1` operand order in modulo wrap) they reach 0.
//!
//! Case: `aero-fighters-assaul` `func_8021E1BC` (IDO 7.1 `-O2 -mips2`, 133 insns): 140 -> 0.

use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, re};
use super::{cs, escape, RustRepairMeta};
use std::collections::BTreeSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_cached_byte_field_inline",
    families: &["ido_cached_byte_field_inline"],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_cached_byte_field_inline";
const LIMIT: usize = 6;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_u64(s: &str) -> Option<u64> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

fn scalar_size(ty: &str) -> Option<u64> {
    match ty.trim() {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" | "short" => Some(2),
        "u32" | "s32" | "int" | "f32" => Some(4),
        "u64" | "s64" | "f64" => Some(8),
        _ => None,
    }
}

fn esc_str(s: &str) -> String {
    escape(&cs(s)).iter().collect()
}

/// Remove whole lines (or statements) matching `pattern` in `body`.
fn remove_stmt_lines(body: &str, stmt_re: &str) -> String {
    let r = re(stmt_re);
    let chars = cs(body);
    let hits = finditer(&r, &chars, 0, chars.len());
    if hits.is_empty() {
        return body.to_string();
    }
    let mut out = String::with_capacity(body.len());
    let mut last = 0usize;
    for h in hits {
        let s = h[0].unwrap();
        let e = h[1].unwrap();
        out.push_str(&to_string(&chars[last..s]));
        last = e;
    }
    out.push_str(&to_string(&chars[last..]));
    out
}

fn replace_all_re(text: &str, pat: &str, repl: &str) -> String {
    let r = re(pat);
    let chars = cs(text);
    let hits = finditer(&r, &chars, 0, chars.len());
    if hits.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for h in hits {
        let s = h[0].unwrap();
        let e = h[1].unwrap();
        out.push_str(&to_string(&chars[last..s]));
        out.push_str(repl);
        last = e;
    }
    out.push_str(&to_string(&chars[last..]));
    out
}

/// Rewrite raw strided pointer-table derefs:
/// `*(TYPE *)((s8 *)(*(s32 *)(BASE)) + IDX * STRIDE + FOFF)`
/// into `(*(__repair_entry_STRIDE_FOFF **)(BASE))[IDX].field`, returning `(typedefs, new_body)`.
fn lift_strided_table_derefs(body: &str, existing_source: &str) -> (String, String) {
    let pat = re(
        r"\*\s*\(\s*(f32|f64|[su](?:8|16|32|64)|int|short|char)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\(\s*\*\s*\(\s*(?:s32|u32|int|void\s*\*|s8\s*\*|u8\s*\*)\s*\*\s*\)\s*\(([^()]+)\)\s*\)\s*\+\s*([A-Za-z_]\w*(?:\[\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\])?)\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*\+\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)",
    );
    let chars = cs(body);
    let hits = finditer(&pat, &chars, 0, chars.len());
    if hits.is_empty() {
        return (String::new(), body.to_string());
    }

    let mut typedefs = String::new();
    let mut emitted_types: BTreeSet<String> = BTreeSet::new();
    let mut out = String::with_capacity(body.len());
    let mut last = 0usize;

    for h in hits {
        let full_s = h[0].unwrap();
        let full_e = h[1].unwrap();
        let ty = to_string(&chars[h[2].unwrap()..h[3].unwrap()]);
        let base_expr = to_string(&chars[h[4].unwrap()..h[5].unwrap()]);
        let idx_expr = to_string(&chars[h[6].unwrap()..h[7].unwrap()]);
        let stride_s = to_string(&chars[h[8].unwrap()..h[9].unwrap()]);
        let foff_s = to_string(&chars[h[10].unwrap()..h[11].unwrap()]);

        let (Some(tsize), Some(stride), Some(foff)) =
            (scalar_size(&ty), parse_u64(&stride_s), parse_u64(&foff_s))
        else {
            continue;
        };
        if stride == 0 || foff + tsize > stride || foff % tsize != 0 {
            continue;
        }

        let tname = format!("__repair_entry_{stride}_{foff}_{ty}");
        if !emitted_types.contains(&tname) && !existing_source.contains(&tname) {
            emitted_types.insert(tname.clone());
            let mut td = String::from("typedef struct {\n");
            if foff > 0 {
                td.push_str(&format!("    u8 pad0[{foff}];\n"));
            }
            td.push_str(&format!("    {ty} field;\n"));
            let trailing = stride - (foff + tsize);
            if trailing > 0 {
                td.push_str(&format!("    u8 pad1[{trailing}];\n"));
            }
            td.push_str(&format!("}} {tname};\n\n"));
            typedefs.push_str(&td);
        }

        out.push_str(&to_string(&chars[last..full_s]));
        out.push_str(&format!("(*({tname} **)({base_expr}))[{idx_expr}].field"));
        last = full_e;
    }

    out.push_str(&to_string(&chars[last..]));
    (typedefs, out)
}

/// Commute `OTHER + PTR[OFF] - 1` -> `PTR[OFF] + OTHER - 1` for a byte element `PTR[OFF]`.
fn commute_sub_minus_one(body: &str, ptr: &str, off: &str) -> Option<String> {
    let pat_str = format!(
        r"([A-Za-z_]\w*\s*\[\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*\]|[A-Za-z_]\w*)\s*\+\s*{}\s*\[\s*{}\s*\]\s*-\s*1\b",
        esc_str(ptr),
        esc_str(off),
    );
    let pat = re(&pat_str);
    let chars = cs(body);
    let hits = finditer(&pat, &chars, 0, chars.len());
    if hits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(body.len());
    let mut last = 0usize;
    let mut changed = false;
    for h in hits {
        let s = h[0].unwrap();
        let e = h[1].unwrap();
        let other = to_string(&chars[h[2].unwrap()..h[3].unwrap()]);
        let elem = format!("{ptr}[{off}]");
        if other.trim() == elem {
            continue;
        }
        out.push_str(&to_string(&chars[last..s]));
        out.push_str(&format!("{elem} + {} - 1", other.trim()));
        last = e;
        changed = true;
    }
    out.push_str(&to_string(&chars[last..]));
    changed.then_some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening;
    let body_end = part.end;
    let body_str = to_string(&source[body_start..body_end]);
    let clean_body = to_string(&clean[body_start..body_end]);
    let full_str = to_string(source);

    // Find candidate local integer variables: `s32 V;`, `u32 V;`, or `int V;`.
    let decl_re = re(&format!(r"(?m)^[ \t]*(?:s32|u32|int)\s+({IDENT})\s*;\s*\r?\n?"));
    let clean_body_chars = cs(&clean_body);
    let decl_hits = finditer(&decl_re, &clean_body_chars, 0, clean_body_chars.len());
    if decl_hits.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(full_str.clone());

    let mut push = |cand: String| {
        if out.len() < LIMIT && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cs(&cand)));
        }
    };

    for dh in decl_hits {
        let var = to_string(&clean_body_chars[dh[2].unwrap()..dh[3].unwrap()]);
        let var_e = esc_str(&var);

        // Must not have address taken or compound/inc/dec mutations.
        let bad_mut_re = re(&format!(
            r"(?:&\s*{var_e}\b|\b{var_e}\s*(?:\+\+|--|[+\-*/%&|^]=)|(?:\+\+|--)\s*{var_e}\b)"
        ));
        if bad_mut_re.search(&clean_body_chars, 0).is_some() {
            continue;
        }

        // Find all assignments `var = RHS;` in clean_body.
        let assign_re = re(&format!(r"\b{var_e}\s*=(?!=)\s*([^;]+);"));
        let assigns = finditer(&assign_re, &clean_body_chars, 0, clean_body_chars.len());
        if assigns.len() < 2 {
            continue;
        }

        // Every assignment to `var` must be `var = PTR[OFF];` for the SAME `PTR[OFF]`.
        let elem_re = re(&format!(r"^\s*({IDENT})\s*\[\s*(0[xX][0-9a-fA-F]+|\d+)\s*\]\s*$"));
        let mut target_elem: Option<(String, String)> = None;
        let mut all_same = true;
        for ah in &assigns {
            let rhs = to_string(&clean_body_chars[ah[2].unwrap()..ah[3].unwrap()]);
            let rhs_chars = cs(&rhs);
            let Some(em) = elem_re.match_at(&rhs_chars, 0) else {
                all_same = false;
                break;
            };
            let ptr = to_string(&rhs_chars[em[2].unwrap()..em[3].unwrap()]);
            let off = to_string(&rhs_chars[em[4].unwrap()..em[5].unwrap()]);
            match &target_elem {
                None => target_elem = Some((ptr, off)),
                Some((p0, o0)) if p0 == &ptr && o0 == &off => {}
                _ => {
                    all_same = false;
                    break;
                }
            }
        }
        if !all_same {
            continue;
        }
        let Some((ptr, off)) = target_elem else {
            continue;
        };

        // Check that `ptr` is declared as a byte pointer (`u8 *ptr` / `s8 *ptr` / `char *ptr`).
        let ptr_e = esc_str(&ptr);
        let ptr_decl_re = re(&format!(r"\b(?:u8|s8|unsigned\s+char|signed\s+char|char)\s*\*\s*{ptr_e}\b"));
        if ptr_decl_re.search(clean, 0).is_none() {
            continue;
        }

        let off_e = esc_str(&off);
        let elem = format!("{ptr}[{off}]");

        // 1. Remove `var = ptr[off];` lines.
        let reload_pat = format!(r"(?m)^[ \t]*{var_e}\s*=\s*{ptr_e}\s*\[\s*{off_e}\s*\]\s*;\s*\r?\n?");
        let mut new_body = remove_stmt_lines(&body_str, &reload_pat);

        // 2. Replace `ptr[off] = var + 1;` -> `ptr[off]++;` and `ptr[off] = var - 1;` -> `ptr[off]--;`.
        let inc_pat = format!(r"\b{ptr_e}\s*\[\s*{off_e}\s*\]\s*=\s*{var_e}\s*\+\s*1\s*;");
        new_body = replace_all_re(&new_body, &inc_pat, &format!("{elem}++;"));
        let dec_pat = format!(r"\b{ptr_e}\s*\[\s*{off_e}\s*\]\s*=\s*{var_e}\s*-\s*1\s*;");
        new_body = replace_all_re(&new_body, &dec_pat, &format!("{elem}--;"));

        // 3. Remove the now-unused `s32 var;` declaration line.
        let var_decl_pat = format!(r"(?m)^[ \t]*(?:s32|u32|int)\s+{var_e}\s*;\s*\r?\n?");
        new_body = remove_stmt_lines(&new_body, &var_decl_pat);

        // 4. Replace remaining `\bvar\b` in body with `ptr[off]`.
        let var_use_pat = format!(r"(?<![.\w>]){var_e}\b");
        new_body = replace_all_re(&new_body, &var_use_pat, &elem);

        // 5. Lift raw strided pointer-table derefs into typed struct-pointer indexing.
        let (typedefs, lifted_body) = lift_strided_table_derefs(&new_body, &full_str);

        let prefix = to_string(&source[..body_start]);
        let suffix = to_string(&source[body_end..]);

        let cand1 = format!("{typedefs}{prefix}{lifted_body}{suffix}");
        push(cand1);

        if let Some(commuted) = commute_sub_minus_one(&lifted_body, &ptr, &off) {
            let cand2 = format!("{typedefs}{prefix}{commuted}{suffix}");
            push(cand2);
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_cached_byte_field_inline.variants" => {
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
    fn inlines_cached_byte_field_and_lifts_strided_table() {
        let src = cs(r#"extern s32 gPool;
f32 get_dt(void);

void step(s32 arg0)
{
    u8 *rec;
    u8 *sub;
    s32 idx;

    rec = (u8 *)((arg0 * 0x18) + gPool);
    sub = rec + 8;
    *(f32 *)(rec + 4) -= *(f32 *)(sub + 0xC) * get_dt();
    if (!(0.0f < *(f32 *)(rec + 4)) && (*(f32 *)(rec + 4) <= 0.0f)) {
        idx = rec[2];
        do {
            switch (sub[8]) {
            case 0:
                if (sub[9] == 0) {
                    rec[2] = (u8)((idx + 1) % sub[0]);
                } else {
                    rec[2] = (u8)((sub[0] + idx - 1) % sub[0]);
                }
                idx = rec[2];
                break;
            case 1:
                rec[2] = idx + 1;
                idx = rec[2];
                break;
            case 2:
                rec[2] = idx - 1;
                idx = rec[2];
                break;
            }
            *(f32 *)(rec + 4) += *(f32 *)((s8 *)(*(s32 *)(sub + 4)) + idx * 8 + 4);
        } while (*(f32 *)(rec + 4) <= 0.0f);
    }
}
"#);
        let res = variants(&src, &cs("step"));
        assert_eq!(res.len(), 2);
        let c1 = to_string(&res[0].1);
        let c2 = to_string(&res[1].1);
        assert!(c1.contains("typedef struct {"));
        assert!(c1.contains("__repair_entry_8_4_f32"));
        assert!(c1.contains("rec[2]++;"));
        assert!(c1.contains("rec[2]--;"));
        assert!(!c1.contains("s32 idx;"));
        assert!(c1.contains("(*(__repair_entry_8_4_f32 **)(sub + 4))[rec[2]].field"));
        assert!(c2.contains("(rec[2] + sub[0] - 1)"));
    }

    #[test]
    fn skips_when_local_is_reassigned_to_other_value() {
        let src = cs(r#"void f(u8 *rec) {
    s32 idx;
    idx = rec[2];
    idx = idx + 1;
    rec[2] = idx;
}
"#);
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
