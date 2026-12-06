//! Rust-only repair: when a function contains two or more `*M2C_FIELD(expr, T **, off) = rhs;`
//! statements sharing the same pointer type `T *`, hoist the loaded pointer into one function-scoped
//! local (`T *__deref_ptr;`) assigned at each site (`__deref_ptr = M2C_FIELD(...); *__deref_ptr = rhs;`).
//!
//! Under GCC 2.7.2 (`sched.c`), an inline `*M2C_FIELD(...) = rhs` loads the pointer into a single-set
//! pseudo whose `birthing_insn_p` priority (`0x7f000001`) pulls the load later in backward scheduling
//! (behind an adjacent call-argument setup such as `addiu $a0, $zero, 6`). Assigning the loaded
//! pointer into a single local reused across two or more sites makes the pseudo multi-set, removing
//! the `birthing_insn_p` boost so the load stays before the argument setup.
//!
//! Case: a 105-instruction N64 sprite-slide spawner under `gcc-2.7.2-kmc -G0 -mips3 -mgp32 -mfp32 -O2 -g`
//! stalled at score 60 with `lw $v1, 0x24($v0)` and `addiu $a0, $zero, 6` swapped; reusing one
//! `s32 *` local across the four `*M2C_FIELD(createEffectTask(...), s32 **, 0x24) = ...;` sites
//! matched byte-for-byte (60 -> 0).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, rstrip, slice};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_deref_pointer_local",
    families: &["shared_deref_pointer_local"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_deref_pointer_local";

struct Site {
    start: usize,
    end: usize,
    field_start: usize,
    field_end: usize,
    rhs_start: usize,
    rhs_end: usize,
    ptr_type: String,
}

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn normalize_ptr_type(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_outer = trimmed.strip_suffix('*')?.trim_end();
    if !without_outer.ends_with('*') {
        return None;
    }
    let parts: Vec<&str> = without_outer.split_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    Some(parts.join(" "))
}

/// Starting at the `(` of `M2C_FIELD(`, return `(close_paren_exclusive, arg_spans)` if balanced
/// and there are exactly 3 top-level comma-separated arguments.
fn parse_m2c_field(clean: &[char], open_paren: usize, limit: usize) -> Option<(usize, [(usize, usize); 3])> {
    if open_paren >= limit || clean[open_paren] != '(' {
        return None;
    }
    let mut depth = 0usize;
    let mut arg_start = open_paren + 1;
    let mut args = Vec::with_capacity(3);
    let mut i = open_paren;
    while i < limit {
        match clean[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    args.push((arg_start, i));
                    if args.len() == 3 {
                        return Some((i + 1, [args[0], args[1], args[2]]));
                    }
                    return None;
                }
            }
            ',' if depth == 1 => {
                args.push((arg_start, i));
                arg_start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_sites(clean: &[char], body_start: usize, body_end: usize) -> Vec<Site> {
    let pat = re(r"\*\s*M2C_FIELD\s*\(");
    let mut out = Vec::new();
    for m in finditer(&pat, clean, body_start, body_end) {
        let start = m[0].unwrap();
        let before = rstrip(slice(clean, body_start.saturating_sub(1), start));
        if !matches!(before.last(), Some(';' | '{' | '}')) {
            continue;
        }
        let match_end = m[1].unwrap();
        let open_paren = match_end - 1;
        let mut field_start = start + 1;
        while field_start < open_paren && clean[field_start].is_whitespace() {
            field_start += 1;
        }
        let Some((field_end, args)) = parse_m2c_field(clean, open_paren, body_end) else {
            continue;
        };
        let type_raw = to_string(&clean[args[1].0..args[1].1]);
        let Some(ptr_type) = normalize_ptr_type(&type_raw) else {
            continue;
        };
        let mut p = field_end;
        while p < body_end && clean[p].is_whitespace() {
            p += 1;
        }
        if p >= body_end || clean[p] != '=' || (p + 1 < body_end && clean[p + 1] == '=') {
            continue;
        }
        p += 1;
        while p < body_end && clean[p].is_whitespace() {
            p += 1;
        }
        let rhs_start = p;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut semi = None;
        while p < body_end {
            match clean[p] {
                '(' => paren += 1,
                ')' => {
                    if paren == 0 {
                        break;
                    }
                    paren -= 1;
                }
                '[' => bracket += 1,
                ']' => {
                    if bracket == 0 {
                        break;
                    }
                    bracket -= 1;
                }
                '{' | '}' => break,
                ';' if paren == 0 && bracket == 0 => {
                    semi = Some(p);
                    break;
                }
                _ => {}
            }
            p += 1;
        }
        let Some(semi_pos) = semi else {
            continue;
        };
        let rhs_end = rstrip(&clean[rhs_start..semi_pos]).len() + rhs_start;
        if rhs_end <= rhs_start {
            continue;
        }
        out.push(Site {
            start,
            end: semi_pos + 1,
            field_start,
            field_end,
            rhs_start,
            rhs_end,
            ptr_type,
        });
    }
    out
}

fn fresh_local_name(body: &[char]) -> String {
    let body_str = to_string(body);
    let base = "__deref_ptr";
    if !body_str.contains(base) {
        return base.to_string();
    }
    for k in 1..100 {
        let cand = format!("{base}_{k}");
        if !body_str.contains(&cand) {
            return cand;
        }
    }
    format!("{base}_x")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let sites = find_sites(clean, part.opening + 1, part.end);
    if sites.len() < 2 {
        return vec![];
    }

    // Preserve first-seen order of pointer types.
    let mut types: Vec<String> = Vec::new();
    for site in &sites {
        if !types.contains(&site.ptr_type) {
            types.push(site.ptr_type.clone());
        }
    }

    let local = fresh_local_name(part.body());
    let decl_pos = source[part.opening + 1..part.end]
        .iter()
        .position(|&c| c == '\n')
        .map_or(part.opening + 1, |off| part.opening + 1 + off + 1);

    let mut out = Vec::new();
    for ptr_type in types {
        let matching: Vec<&Site> = sites.iter().filter(|s| s.ptr_type == ptr_type).collect();
        if matching.len() < 2 {
            continue;
        }
        let mut edits = Vec::with_capacity(matching.len() + 1);
        let decl = format!("    {ptr_type} {local};\n");
        edits.push((decl_pos, decl_pos, cs(&decl)));
        for site in matching {
            let line = source[..site.start]
                .iter()
                .rposition(|&c| c == '\n')
                .map_or(0, |pos| pos + 1);
            let indent: String = source[line..site.start]
                .iter()
                .take_while(|&&c| c == ' ' || c == '\t')
                .collect();
            let field_expr = to_string(&source[site.field_start..site.field_end]);
            let rhs_expr = to_string(&source[site.rhs_start..site.rhs_end]);
            let replacement = format!("{local} = {field_expr};\n{indent}*{local} = {rhs_expr};");
            edits.push((site.start, site.end, cs(&replacement)));
        }
        let cand = edit(source, &edits);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_deref_pointer_local.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"void func(void) {
    s16 i;

    if (hasSpriteWithId(0x1FE) & 0xFF) {
        *M2C_FIELD(createEffectTask(&slide, 0, 0, 0xC3, 0x80, 0x80, 0), s32 **, 0x24) = 0x1FE;
        waitFrames(6);
    }
    for (i = 0x101; i < 0x1FE; i++) {
        if (hasSpriteWithId((u16)i) & 0xFF) {
            *M2C_FIELD(createEffectTask(&slide, 0, 0, 0xC3, 0x80, 0x80, 0), s32 **, 0x24) = i;
            waitFrames(6);
        }
    }
}
"#;

    #[test]
    fn hoists_repeated_m2c_field_deref_into_shared_pointer_local() {
        let res = variants(&cs(SRC), &cs("func"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let got = to_string(&res[0].1);
        assert!(got.contains("    s32 * __deref_ptr;\n"), "{got}");
        assert!(
            got.contains("__deref_ptr = M2C_FIELD(createEffectTask(&slide, 0, 0, 0xC3, 0x80, 0x80, 0), s32 **, 0x24);\n        *__deref_ptr = 0x1FE;"),
            "{got}"
        );
        assert!(
            got.contains("__deref_ptr = M2C_FIELD(createEffectTask(&slide, 0, 0, 0xC3, 0x80, 0x80, 0), s32 **, 0x24);\n            *__deref_ptr = i;"),
            "{got}"
        );
        assert!(!got.contains("*M2C_FIELD("), "{got}");
    }

    #[test]
    fn skips_single_site() {
        let src = "void func(void) {\n    if (a) {\n        *M2C_FIELD(f(), s32 **, 0x24) = 1;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("func")).is_empty());
    }

    #[test]
    fn skips_non_pointer_pointer_type() {
        let src = "void func(void) {\n    if (a) {\n        *M2C_FIELD(f(), s32 *, 0x24) = 1;\n        *M2C_FIELD(f(), s32 *, 0x24) = 2;\n    }\n}\n";
        assert!(variants(&cs(src), &cs("func")).is_empty());
    }
}
