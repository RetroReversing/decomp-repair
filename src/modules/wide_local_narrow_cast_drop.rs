//! Rust-only repair: drop redundant narrow casts (`((u8) x)` / `(u8) x`,
//! `s8`, `u16`, `s16`) on a word local (`s32`/`u32`/`int`) whose every
//! assignment comes from a value of that exact narrow type (a narrow global,
//! parameter, local, `M2C_FIELD(..., T *, ...)`, or `*(T *)(...)`), while
//! keeping the local's wide declaration.
//!
//! Under IDO 7.1 `-O2`, m2c's redundant `((u8) temp_s3)` casts on an `s32`
//! local loaded from an `extern u8` global emit extra `andi $s3, $s4, 0xff`
//! masks and spill an extra saved register (`$s4`), whereas retyping the local
//! to `u8` (`cast_reads_narrow`) still emits `move $s3, $s4` and keeps `$s4`.
//! Dropping the redundant casts while keeping `s32` eliminates both `andi`s
//! and `$s4` (`531 -> 8` on `aero-fighters-assaul` `func_802AF8D8`).
use std::collections::HashMap;

use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "wide_local_narrow_cast_drop",
    families: &["wide_local_narrow_cast_drop"],
    needs: &["source", "name", "header"],
    order: 92,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "wide_local_narrow_cast_drop";
const LIMIT: usize = 6;

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn esc(chars: &[char]) -> String {
    escape(chars).iter().collect()
}

fn normalize_narrow_type(raw: &str) -> Option<&'static str> {
    let compact: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    match compact.as_str() {
        "u8" | "unsigned char" => Some("u8"),
        "s8" | "signed char" => Some("s8"),
        "u16" | "unsigned short" | "unsigned short int" => Some("u16"),
        "s16" | "signed short" | "short" | "short int" => Some("s16"),
        _ => None,
    }
}

fn narrow_range(ty: &str) -> (i128, i128) {
    match ty {
        "s8" => (-128, 127),
        "u8" => (0, 255),
        "s16" => (-32768, 32767),
        _ => (0, 65535),
    }
}

fn parse_int_literal(expr: &str) -> Option<i128> {
    let s = expr.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b.trim()),
        None => (false, s),
    };
    if body.is_empty() {
        return None;
    }
    let val = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -val } else { val })
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim();
        if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
            return trimmed;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, ch) in trimmed.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < trimmed.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &trimmed[1..trimmed.len() - 1];
        } else {
            return trimmed;
        }
    }
}

fn collect_narrow_symbols(context: &[char]) -> HashMap<String, &'static str> {
    let mut map = HashMap::new();
    let decl_re = re(&format!(
        r"(?<![\w.])(?:(?:extern|static|register|const)\s+)*(u8|s8|u16|s16|unsigned\s+char|signed\s+char|unsigned\s+short|signed\s+short)\s+({IDENT})(?=\s*[;,)=])"
    ));
    for m in finditer(&decl_re, context, 0, context.len()) {
        let raw_ty = to_string(group(context, &m, 1));
        let sym = to_string(group(context, &m, 2));
        if let Some(ty) = normalize_narrow_type(&raw_ty) {
            map.insert(sym, ty);
        }
    }
    map
}

enum RhsKind {
    Narrow(&'static str),
    Literal(i128),
    Other,
}

fn classify_rhs(rhs: &str, narrow_syms: &HashMap<String, &'static str>) -> RhsKind {
    let expr = strip_outer_parens(rhs);
    if let Some(val) = parse_int_literal(expr) {
        return RhsKind::Literal(val);
    }
    if let Some(&ty) = narrow_syms.get(expr) {
        return RhsKind::Narrow(ty);
    }
    let expr_chars: Vec<char> = expr.chars().collect();
    // M2C_FIELD(base, T *, offset)
    let m2c_re = re(
        r"^M2C_FIELD\s*\([^,]+,\s*(u8|s8|u16|s16|unsigned\s+char|signed\s+char|unsigned\s+short|signed\s+short)\s*\*\s*,[^)]+\)$",
    );
    if let Some(m) = finditer(&m2c_re, &expr_chars, 0, expr_chars.len()).into_iter().next() {
        if let Some(ty) = normalize_narrow_type(&to_string(group(&expr_chars, &m, 1))) {
            return RhsKind::Narrow(ty);
        }
    }
    // *(T *)(...)
    let deref_re = re(
        r"^\*\s*\(\s*(u8|s8|u16|s16|unsigned\s+char|signed\s+char|unsigned\s+short|signed\s+short)\s*\*\s*\)\s*\(.+\)$",
    );
    if let Some(m) = finditer(&deref_re, &expr_chars, 0, expr_chars.len()).into_iter().next() {
        if let Some(ty) = normalize_narrow_type(&to_string(group(&expr_chars, &m, 1))) {
            return RhsKind::Narrow(ty);
        }
    }
    RhsKind::Other
}

fn infer_narrow_source_type(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    decl_span: (usize, usize),
    init: Option<&str>,
    var_esc: &str,
    narrow_syms: &HashMap<String, &'static str>,
) -> Option<&'static str> {
    let body = slice(clean, body_start, body_end);
    // Reject address-of, increment/decrement, or compound assignment.
    if re(&format!(r"(?&)\s*{var_esc}\b")).search(body, 0).is_some() {
        return None;
    }
    if re(&format!(r"(?:\+\+|--)\s*{var_esc}\b|\b{var_esc}\s*(?:\+\+|--)")).search(body, 0).is_some() {
        return None;
    }
    if re(&format!(r"(?<![\w.>]){var_esc}\s*(?:<<|>>|[-+*/%&|^])=")).search(body, 0).is_some() {
        return None;
    }

    let mut inferred: Option<&'static str> = None;
    let mut literals: Vec<i128> = Vec::new();
    let mut write_count = 0usize;

    let mut record = |rhs: &str| -> bool {
        write_count += 1;
        match classify_rhs(rhs, narrow_syms) {
            RhsKind::Narrow(ty) => {
                if let Some(prev) = inferred {
                    if prev != ty {
                        return false;
                    }
                } else {
                    inferred = Some(ty);
                }
                true
            }
            RhsKind::Literal(v) => {
                literals.push(v);
                true
            }
            RhsKind::Other => false,
        }
    };

    if let Some(init_rhs) = init {
        if !record(init_rhs) {
            return None;
        }
    }

    let assign_re = re(&format!(r"(?<![\w.>]){var_esc}\s*=(?!=)\s*([^;]+)"));
    for m in finditer(&assign_re, clean, body_start, body_end) {
        let a = m[0].unwrap();
        if decl_span.0 <= a && a < decl_span.1 {
            continue;
        }
        let rhs = to_string(group(clean, &m, 1));
        if !record(&rhs) {
            return None;
        }
    }

    if write_count == 0 {
        return None;
    }
    let ty = inferred?;
    let (lo, hi) = narrow_range(ty);
    if literals.iter().any(|&v| v < lo || v > hi) {
        return None;
    }
    Some(ty)
}

fn find_redundant_cast_edits(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    var: &[char],
    var_esc: &str,
    ty: &str,
) -> Vec<Edit> {
    let mut edits: Vec<Edit> = Vec::new();
    let mut covered: Vec<(usize, usize)> = Vec::new();

    // First match parenthesized redundant casts: `((u8) temp_s3)` -> `temp_s3`
    let paren_cast_re = re(&format!(
        r"\(\s*\(\s*{ty}\s*\)\s*{var_esc}\s*\)(?!\s*(?:\[|\.|->|\+\+|--|\(|(?:<<|>>|[-+*/%&|^])?=(?!=)))"
    ));
    for m in finditer(&paren_cast_re, clean, body_start, body_end) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        covered.push((a, b));
        edits.push((a, b, var.to_vec()));
    }

    // Then match unparenthesized redundant casts: `(u8) temp_s3` -> `temp_s3`
    let bare_cast_re = re(&format!(
        r"\(\s*{ty}\s*\)\s*{var_esc}\b(?!\s*(?:\[|\.|->|\+\+|--|\(|(?:<<|>>|[-+*/%&|^])?=(?!=)))"
    ));
    for m in finditer(&bare_cast_re, clean, body_start, body_end) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if covered.iter().any(|&(ca, cb)| ca <= a && b <= cb) {
            continue;
        }
        covered.push((a, b));
        edits.push((a, b, var.to_vec()));
    }

    edits
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    if re(r"#|\b(?:asm|__asm__)\b")
        .search(slice(clean, part.opening, part.end), 0)
        .is_some()
    {
        return vec![];
    }

    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean[..part.end.min(clean.len())]);
    let narrow_syms = collect_narrow_symbols(&context);

    let decl_re = re(&format!(
        r"(?<=[;{{}}])\s*(?:s32|u32|int|signed\s+int|unsigned\s+int|unsigned)\s+({IDENT})\s*(?:=\s*([^;]+))?;"
    ));
    let mut plans: Vec<Vec<Edit>> = Vec::new();
    let mut seen: Vec<Vec<char>> = Vec::new();

    for decl in finditer(&decl_re, clean, part.opening, part.end) {
        let var = group(clean, &decl, 1).to_vec();
        if seen.contains(&var) {
            continue;
        }
        let var_esc = esc(&var);
        let body = slice(clean, part.opening, part.end);
        let decl_count = re(&format!(
            r"(?:\b(?:[su](?:8|16|32)|int|unsigned|char|short|float|double|f32|f64)|\*)\s+\*?\s*{var_esc}\s*[;=,\[]"
        ))
        .find_all(body)
        .len();
        if decl_count != 1 {
            continue;
        }
        seen.push(var.clone());

        let decl_span = (decl[0].unwrap(), decl[1].unwrap());
        let init = decl[4].map(|a| to_string(&clean[a..decl[5].unwrap()]));
        let Some(ty) = infer_narrow_source_type(
            clean,
            part.opening + 1,
            part.end,
            decl_span,
            init.as_deref(),
            &var_esc,
            &narrow_syms,
        ) else {
            continue;
        };

        let edits = find_redundant_cast_edits(clean, part.opening + 1, part.end, &var, &var_esc, ty);
        if !edits.is_empty() {
            plans.push(edits);
        }
    }

    let mut out: Vec<Vec<char>> = Vec::new();
    if plans.len() > 1 {
        let all: Vec<Edit> = plans.iter().flatten().cloned().collect();
        out.push(edit(source, &all));
    }
    for plan in &plans {
        out.push(edit(source, plan));
    }

    let mut unique: Vec<Vec<char>> = Vec::new();
    for cand in out {
        if cand != source && !unique.contains(&cand) {
            unique.push(cand);
        }
    }
    unique
        .into_iter()
        .take(LIMIT)
        .map(|cand| (cs(FAMILY), cand))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "wide_local_narrow_cast_drop.variants" {
        return None;
    }
    let header = args.get(2).map_or(vec![], |h| text(h));
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &header),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_redundant_u8_casts_on_s32_local_from_u8_global() {
        let src = cs(
            "extern u8 sGameMode;\n\
             void func_802AF8D8(void) {\n\
                 s32 temp_s3;\n\
                 temp_s3 = sGameMode;\n\
                 if ((((u8) temp_s3) != 0x1E) && (((u8) temp_s3) != 0x20)) {\n\
                     if (((s32) ((u8) temp_s3) >= 0x11) && ((s32) ((u8) temp_s3) < 0x1B)) {\n\
                         foo();\n\
                     }\n\
                 }\n\
             }\n",
        );
        let res = variants(&src, &cs("func_802AF8D8"), &[]);
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let out = to_string(&res[0].1);
        assert!(out.contains("s32 temp_s3;"));
        assert!(!out.contains("(u8)"));
        assert!(out.contains("if ((temp_s3 != 0x1E) && (temp_s3 != 0x20))"));
        assert!(out.contains("if (((s32) temp_s3 >= 0x11) && ((s32) temp_s3 < 0x1B))"));
    }

    #[test]
    fn drops_redundant_casts_from_header_global_and_m2c_field() {
        let header = cs("extern s16 gMode;\n");
        let src = cs(
            "void f(u8 *p) {\n\
                 s32 a = gMode;\n\
                 s32 b;\n\
                 b = M2C_FIELD(p, u16 *, 0x10);\n\
                 if ((s16) a < 0 && ((u16) b) == 4) {\n\
                     bar();\n\
                 }\n\
             }\n",
        );
        let res = variants(&src, &cs("f"), &header);
        assert_eq!(res.len(), 3);
        let combined = to_string(&res[0].1);
        assert!(combined.contains("s32 a = gMode;"));
        assert!(combined.contains("s32 b;"));
        assert!(combined.contains("if (a < 0 && b == 4)"));
    }

    #[test]
    fn skips_wide_source_mismatched_cast_or_mutated_local() {
        let wide = cs(
            "extern s32 gWide;\n\
             void f(void) {\n\
                 s32 x = gWide;\n\
                 if (((u8) x) == 1) foo();\n\
             }\n",
        );
        assert!(variants(&wide, &cs("f"), &[]).is_empty());

        let sign_mismatch = cs(
            "extern u8 gByte;\n\
             void f(void) {\n\
                 s32 x = gByte;\n\
                 if (((s8) x) < 0) foo();\n\
             }\n",
        );
        assert!(variants(&sign_mismatch, &cs("f"), &[]).is_empty());

        let mutated = cs(
            "extern u8 gByte;\n\
             void f(void) {\n\
                 s32 x = gByte;\n\
                 x += 1;\n\
                 if (((u8) x) == 0) foo();\n\
             }\n",
        );
        assert!(variants(&mutated, &cs("f"), &[]).is_empty());
    }
}
