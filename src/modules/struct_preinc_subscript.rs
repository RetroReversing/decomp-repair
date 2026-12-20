//! Rust-only repair: fold an m2c field increment + scaled `M2C_FIELD` array lookup on the same base
//! pointer into a local typed-struct view with a preincremented index field:
//!
//! ```c
//! temp_v0 = M2C_FIELD(arg0, s16 *, 0x1C4A) + 1;
//! M2C_FIELD(arg0, s16 *, 0x1C4A) = temp_v0;
//! if (arg1 != M2C_FIELD((arg0 + (temp_v0 * 2)), s16 *, 0x1C34)) {
//! ```
//! ->
//! ```c
//! typedef struct {
//!     u8 _pad0[0x1C34];
//!     s16 arr[11];
//!     s16 idx;
//! } __repair_idx_arr_0;
//! ...
//! if (arg1 != ((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx]) {
//! ```
//!
//! Hypothesis (observed on `aero-fighters-assaul` `func_8030F364`, 52 insns,
//! `ido-5.3 -O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`; IDO's source is not public):
//! writing the increment as a separate `M2C_FIELD` store before the lookup (or even as a separate
//! struct-field store `temp_v0 = arg0->idx + 1; arg0->idx = temp_v0; if (arg1 != arg0->arr[temp_v0])`)
//! schedules `sh $t9, 0x1c4a($a0)` before `addu $t1, $a0, $t0` (score 60), and a raw `M2C_FIELD`
//! preincrement without a struct view regresses to score 1160. Folding both into a typed struct view
//! with `->arr[++...->idx]` places `sh` between `addu` and `lh` and matches byte-identically
//! (score 60 -> 0 from `best.c`).
use super::csource::find;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;
const FAMILY: &str = "struct_preinc_subscript";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 91,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn type_size(ty: &str) -> Option<i128> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        _ => None,
    }
}

fn st(chars: &[char]) -> String {
    chars.iter().collect()
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn has_word(chars: &[char], word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    if w.is_empty() || chars.len() < w.len() {
        return false;
    }
    let mut i = 0;
    while i + w.len() <= chars.len() {
        if chars[i..i + w.len()] == w[..] {
            let before_ok = i == 0 || !is_word_char(chars[i - 1]);
            let after_ok = i + w.len() == chars.len() || !is_word_char(chars[i + w.len()]);
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Check that the gap between the store statement and the subscript expression stays within the
/// immediately following statement and contains no assignment or control-flow boundary.
fn safe_gap(gap: &[char]) -> bool {
    let mut i = 0;
    while i < gap.len() {
        match gap[i] {
            ';' | '{' | '}' => return false,
            '+' if gap.get(i + 1) == Some(&'+') => return false,
            '-' if gap.get(i + 1) == Some(&'-') => return false,
            '=' => {
                let prev = i.checked_sub(1).and_then(|j| gap.get(j).copied());
                let next = gap.get(i + 1).copied();
                let cmp = matches!(prev, Some('!' | '=' | '<' | '>')) || next == Some('=');
                if !cmp {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    true
}

fn build_struct_typedef(
    struct_name: &str,
    arr_off: i128,
    elem_ty: &str,
    elem_size: i128,
    idx_off: i128,
    idx_ty: &str,
    idx_size: i128,
) -> Option<String> {
    if arr_off < 0 || idx_off < 0 {
        return None;
    }
    if arr_off % elem_size != 0 || idx_off % idx_size != 0 {
        return None;
    }
    let mut fields = String::new();
    if arr_off < idx_off {
        let span_bytes = idx_off - arr_off;
        if span_bytes < elem_size {
            return None;
        }
        if arr_off > 0 {
            fields.push_str(&format!("    u8 _pad0[0x{arr_off:X}];\n"));
        }
        let count = span_bytes / elem_size;
        let rem = span_bytes % elem_size;
        fields.push_str(&format!("    {elem_ty} arr[{count}];\n"));
        if rem > 0 {
            fields.push_str(&format!("    u8 _pad1[0x{rem:X}];\n"));
        }
        fields.push_str(&format!("    {idx_ty} idx;\n"));
    } else if idx_off < arr_off {
        let gap_bytes = arr_off - (idx_off + idx_size);
        if gap_bytes < 0 {
            return None;
        }
        if idx_off > 0 {
            fields.push_str(&format!("    u8 _pad0[0x{idx_off:X}];\n"));
        }
        fields.push_str(&format!("    {idx_ty} idx;\n"));
        if gap_bytes > 0 {
            fields.push_str(&format!("    u8 _pad1[0x{gap_bytes:X}];\n"));
        }
        fields.push_str(&format!("    {elem_ty} arr[1];\n"));
    } else {
        return None;
    }
    Some(format!("typedef struct {{\n{fields}}} {struct_name};\n"))
}

fn fresh_struct_name(source: &[char]) -> String {
    for i in 0..100 {
        let name = format!("__repair_idx_arr_{i}");
        if !has_word(source, &name) {
            return name;
        }
    }
    "__repair_idx_arr_99".to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let at = part.opening + 1;

    // Match:
    //   temp = M2C_FIELD(base, idx_ty *, idx_off) + 1;
    //   M2C_FIELD(base, idx_ty *, idx_off) = temp;
    let inc_pat = re_m(&format!(
        concat!(
            r"(?P<indent>[ \t]*)",
            r"(?P<temp>{i})\s*=\s*M2C_FIELD\s*\(\s*(?P<base>{i})\s*,\s*(?P<idx_ty>s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*(?P<idx_off>{n})\s*\)\s*\+\s*1\s*;\s*",
            r"M2C_FIELD\s*\(\s*(?P<base2>{i})\s*,\s*(?P<idx_ty2>s8|u8|s16|u16|s32|u32)\s*\*\s*,\s*(?P<idx_off2>{n})\s*\)\s*=\s*(?P<temp2>{i})\s*;\s*"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    // Match either:
    //   M2C_FIELD((base + (temp * scale)), elem_ty *, arr_off)
    //   M2C_FIELD(base + temp * scale, elem_ty *, arr_off)
    //   M2C_FIELD((base + temp), elem_ty *, arr_off)             (when sizeof(elem_ty) == 1)
    let sub_base_pat = re_m(&format!(
        concat!(
            r"\bM2C_FIELD\s*\(\s*\(?\s*(?P<base>{i})\s*\+\s*",
            r"(?:\(?\s*(?P<idx>{i})\s*(?P<op>\*|<<)\s*(?P<factor>{n})\s*\)?|(?P<idx1>{i}))\s*\)?\s*,\s*",
            r"(?P<elem_ty>s8|u8|s16|u16|s32|u32|f32)\s*\*\s*,\s*",
            r"(?P<arr_off>{n})\s*\)"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    // Also match:
    //   M2C_FIELD(base, elem_ty *, (temp * scale) + arr_off)
    //   M2C_FIELD(base, elem_ty *, arr_off + (temp * scale))
    let sub_off_pat = re_m(&format!(
        concat!(
            r"\bM2C_FIELD\s*\(\s*(?P<base>{i})\s*,\s*",
            r"(?P<elem_ty>s8|u8|s16|u16|s32|u32|f32)\s*\*\s*,\s*",
            r"\(?\s*(?P<idx>{i})\s*(?P<op>\*|<<)\s*(?P<factor>{n})\s*\)?\s*\+\s*(?P<arr_off>{n})\s*\)"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    let Some((fn_start, _)) = find(source, name) else {
        return vec![];
    };
    let insert_at = source[..fn_start]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let struct_name = fresh_struct_name(source);

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();
    let fam = cs(FAMILY);

    for hit in inc_pat.find_all(body) {
        let get = |k| st(group(body, &hit, inc_pat.names[k]));
        let temp = get("temp");
        let base = get("base");
        let idx_ty = get("idx_ty");
        let idx_off_s = get("idx_off");

        if temp != get("temp2")
            || base != get("base2")
            || idx_ty != get("idx_ty2")
            || idx_off_s != get("idx_off2")
        {
            continue;
        }
        let Some(idx_size) = type_size(&idx_ty) else {
            continue;
        };
        let Some(idx_off) = integer(group(body, &hit, inc_pat.names["idx_off"])) else {
            continue;
        };
        let (inc_s, inc_e) = span(&hit, 0);
        if body[inc_s..inc_e] != source[at + inc_s..at + inc_e] {
            continue;
        }

        // Search for the first matching M2C_FIELD subscript after inc_e.
        let rest = &body[inc_e..];
        let mut matched: Option<(usize, usize, String, i128, i128)> = None;

        if let Some(sh) = sub_base_pat.search(rest, 0) {
            let sget = |k| st(group(rest, &sh, sub_base_pat.names[k]));
            let s_base = sget("base");
            let s_idx = if !sget("idx").is_empty() {
                sget("idx")
            } else {
                sget("idx1")
            };
            let elem_ty = sget("elem_ty");
            if s_base == base && s_idx == temp {
                if let (Some(elem_size), Some(arr_off)) = (
                    type_size(&elem_ty),
                    integer(group(rest, &sh, sub_base_pat.names["arr_off"])),
                ) {
                    let op = sget("op");
                    let stride = if op.is_empty() {
                        Some(1i128)
                    } else if let Some(factor) =
                        integer(group(rest, &sh, sub_base_pat.names["factor"]))
                    {
                        match op.as_str() {
                            "*" => Some(factor),
                            "<<" => u32::try_from(factor)
                                .ok()
                                .and_then(|s| (s < 10).then(|| 1i128 << s)),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if stride == Some(elem_size) {
                        let (ss, se) = span(&sh, 0);
                        matched = Some((inc_e + ss, inc_e + se, elem_ty, elem_size, arr_off));
                    }
                }
            }
        }

        if matched.is_none() {
            if let Some(sh) = sub_off_pat.search(rest, 0) {
                let sget = |k| st(group(rest, &sh, sub_off_pat.names[k]));
                let s_base = sget("base");
                let s_idx = sget("idx");
                let elem_ty = sget("elem_ty");
                if s_base == base && s_idx == temp {
                    if let (Some(elem_size), Some(arr_off)) = (
                        type_size(&elem_ty),
                        integer(group(rest, &sh, sub_off_pat.names["arr_off"])),
                    ) {
                        if let Some(factor) =
                            integer(group(rest, &sh, sub_off_pat.names["factor"]))
                        {
                            let stride = match sget("op").as_str() {
                                "*" => Some(factor),
                                "<<" => u32::try_from(factor)
                                    .ok()
                                    .and_then(|s| (s < 10).then(|| 1i128 << s)),
                                _ => None,
                            };
                            if stride == Some(elem_size) {
                                let (ss, se) = span(&sh, 0);
                                matched =
                                    Some((inc_e + ss, inc_e + se, elem_ty, elem_size, arr_off));
                            }
                        }
                    }
                }
            }
        }

        let Some((sub_s, sub_e, elem_ty, elem_size, arr_off)) = matched else {
            continue;
        };
        if body[sub_s..sub_e] != source[at + sub_s..at + sub_e] {
            continue;
        }
        if !safe_gap(&body[inc_e..sub_s]) {
            continue;
        }
        // Ensure `temp` is not referenced anywhere after the subscript expression.
        if has_word(&body[sub_e..], &temp) {
            continue;
        }
        let Some(typedef) = build_struct_typedef(
            &struct_name,
            arr_off,
            &elem_ty,
            elem_size,
            idx_off,
            &idx_ty,
            idx_size,
        ) else {
            continue;
        };

        let indent = get("indent");
        let sub_repl = format!("(({struct_name} *){base})->arr[++(({struct_name} *){base})->idx]");
        let cand = edit(
            source,
            &[
                (insert_at, insert_at, cs(&typedef)),
                (at + inc_s, at + inc_e, cs(&indent)),
                (at + sub_s, at + sub_e, cs(&sub_repl)),
            ],
        );
        if cand != source && seen.insert(cand.clone()) {
            out.push((fam.clone(), cand));
            if out.len() >= LIMIT {
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "struct_preinc_subscript.variants" => {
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
            .map(|(_, t)| st(&t))
            .collect()
    }

    #[test]
    fn rewrites_m2c_field_preinc_subscript_into_struct_view() {
        let src = "\
extern s8 D_8032AA90;

void func_8030F364(u8 *arg0, s16 arg1) {
    s16 temp_v0;

    temp_v0 = M2C_FIELD(arg0, s16 *, 0x1C4A) + 1;
    M2C_FIELD(arg0, s16 *, 0x1C4A) = temp_v0;
    if (arg1 != M2C_FIELD((arg0 + (temp_v0 * 2)), s16 *, 0x1C34)) {
        M2C_FIELD(arg0, s16 *, 0x1C4A) = 0;
    }
    D_8032AA90 = 1;
}
";
        let out = run(src, "func_8030F364");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("typedef struct {\n    u8 _pad0[0x1C34];\n    s16 arr[11];\n    s16 idx;\n} __repair_idx_arr_0;\n"),
            "{}",
            out[0]
        );
        assert!(
            out[0].contains("if (arg1 != ((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx])"),
            "{}",
            out[0]
        );
        assert!(!out[0].contains("temp_v0 = M2C_FIELD"));
    }

    #[test]
    fn handles_offset_sum_form_and_idx_before_array() {
        let src = "\
void f(u8 *arg0, s16 arg1) {
    s16 t;
    t = M2C_FIELD(arg0, s16 *, 0x10) + 1;
    M2C_FIELD(arg0, s16 *, 0x10) = t;
    if (arg1 != M2C_FIELD(arg0, s16 *, (t * 2) + 0x20)) {
        M2C_FIELD(arg0, s16 *, 0x10) = 0;
    }
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("    u8 _pad0[0x10];\n    s16 idx;\n    u8 _pad1[0xE];\n    s16 arr[1];\n"),
            "{}",
            out[0]
        );
        assert!(
            out[0].contains("if (arg1 != ((__repair_idx_arr_0 *)arg0)->arr[++((__repair_idx_arr_0 *)arg0)->idx])"),
            "{}",
            out[0]
        );
    }

    #[test]
    fn a_byte_subscript_without_a_scale_does_not_panic() {
        // An error report: `(base + idx)` takes the pattern's `idx1` branch, so `idx` didn't take part and reading it
        // panicked (struct_preinc_subscript.rs:260).
        let src = "\
void f(u8 *arg0, s8 arg1) {
    s8 t;
    t = M2C_FIELD(arg0, s8 *, 0x10) + 1;
    M2C_FIELD(arg0, s8 *, 0x10) = t;
    if (arg1 != M2C_FIELD((arg0 + t), s8 *, 0x20)) {
        M2C_FIELD(arg0, s8 *, 0x10) = 0;
    }
}
";
        let _ = run(src, "f");
    }

    #[test]
    fn skips_when_temp_is_used_later() {
        let src = "\
s16 f(u8 *arg0, s16 arg1) {
    s16 t;
    t = M2C_FIELD(arg0, s16 *, 0x1C4A) + 1;
    M2C_FIELD(arg0, s16 *, 0x1C4A) = t;
    if (arg1 != M2C_FIELD((arg0 + (t * 2)), s16 *, 0x1C34)) {
        return t;
    }
    return 0;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn dispatch_answers() {
        let src = "void f(u8 *arg0, s16 arg1) { s16 t; t = M2C_FIELD(arg0, s16 *, 0x20) + 1; M2C_FIELD(arg0, s16 *, 0x20) = t; if (arg1 != M2C_FIELD((arg0 + (t * 2)), s16 *, 0x10)) {} }";
        let a = [src, "f"];
        assert!(dispatch("struct_preinc_subscript.variants", &a).is_some());
        assert!(dispatch("other", &a).is_none());
    }
}
