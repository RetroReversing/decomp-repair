//! Rust-only repair: rewrite `M2C_FIELD(base + idx * sizeof(T), T *, off)` as a typed array subscript
//! `((T *)(base + off))[idx]`.
//!
//! `M2C_FIELD(base + idx * 4, f32 *, 0x308)` expands to `(*(f32 *)((s8 *)(base + idx * 4) + 0x308))`,
//! where IDO 5.3 (`-O2 -mips2`) emits `addu $v0, $t0, $s0` (scaled index first, base second). Rewriting
//! the access as a typed array subscript `((f32 *)(base + 0x308))[idx]` puts the base register first
//! (`addu $v0, $s0, $t0`), matching the target's commutative operand order. On `aero-fighters-assaul`
//! `func_8029E9BC` (86 insns, `ido-5.3 -O2 -mips2 -G 0 -non_shared -Xcpluscomm -Wab,-r4300_mul`), this
//! closed the last single-row mismatch (score 5 -> 0).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

type Text = Vec<char>;
const FAMILY: &str = "m2c_field_typed_subscript";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn type_size(ty: &str) -> Option<i128> {
    match ty {
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "s64" | "u64" | "f64" => Some(8),
        _ => None,
    }
}

fn is_byte_ptr_decl(text: &[char], ident: &str) -> bool {
    let pat = re_m(&format!(
        r"(?:^|[,(;\s])(?:const\s+)?(?:u8|s8|char)\s*\*\s*{ident}(?:\s*[,;)=]|$)"
    ));
    pat.search(text, 0).is_some()
}

fn st(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let fn_scope = &part.clean[..part.end];
    let at = part.opening + 1;

    // Match M2C_FIELD(base + idx * scale, T *, off) or M2C_FIELD(base + (idx * scale), T *, off)
    // or shift form M2C_FIELD(base + (idx << shift), T *, off).
    let pat = re_m(&format!(
        concat!(
            r"\bM2C_FIELD\s*\(\s*",
            r"(?P<base>{i})\s*\+\s*",
            r"\(?\s*(?P<index>{i})\s*(?P<op>\*|<<)\s*(?P<factor>{n})\s*\)?\s*,\s*",
            r"(?P<ty>s16|u16|s32|u32|f32|s64|u64|f64)\s*\*\s*,\s*",
            r"(?P<off>-?{n})\s*\)"
        ),
        i = IDENT,
        n = NUMBER,
    ));

    let mut sites: Vec<(usize, usize, Text)> = Vec::new();
    for hit in pat.find_all(body) {
        let get = |k| st(group(body, &hit, pat.names[k]));
        let base = get("base");
        let index = get("index");
        let op = get("op");
        let ty = get("ty");
        let off = get("off");

        let Some(elem_size) = type_size(&ty) else {
            continue;
        };
        let Some(factor) = integer(group(body, &hit, pat.names["factor"])) else {
            continue;
        };
        let stride = match op.as_str() {
            "*" => Some(factor),
            "<<" => u32::try_from(factor).ok().and_then(|s| (s < 10).then(|| 1i128 << s)),
            _ => None,
        };
        if stride != Some(elem_size) {
            continue;
        }
        let (s, e) = span(&hit, 0);
        if body[s..e] != source[at + s..at + e] {
            continue;
        }
        let replacement = if is_byte_ptr_decl(fn_scope, &base) {
            format!("(({ty} *)({base} + {off}))[{index}]")
        } else {
            format!("(({ty} *)((s8 *)({base}) + {off}))[{index}]")
        };
        sites.push((at + s, at + e, cs(&replacement)));
    }

    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: HashSet<Text> = HashSet::new();
    let fam = cs(FAMILY);

    for &(s, e, ref repl) in sites.iter().take(LIMIT) {
        let cand = edit(source, &[(s, e, repl.clone())]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((fam.clone(), cand));
        }
    }

    if sites.len() > 1 && out.len() < LIMIT {
        let cand = edit(source, &sites);
        if cand != source && seen.insert(cand.clone()) {
            out.push((fam, cand));
        }
    }

    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_typed_subscript.variants" => {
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
    fn rewrites_scaled_f32_m2c_field_on_byte_ptr_base() {
        let src = "\
u8 func_8029E9BC(u8 *arg0, s32 arg1, f32 arg2) {
    s32 var_v1;
    for (var_v1 = 0; var_v1 != 3; var_v1++) {
        if (M2C_FIELD(arg0 + var_v1, u8 *, 0x2EC) != 0) {
            M2C_FIELD(arg0 + var_v1 * 4, f32 *, 0x308) += arg2;
        }
    }
    return 1;
}
";
        let out = run(src, "func_8029E9BC");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("((f32 *)(arg0 + 0x308))[var_v1] += arg2;"),
            "{}",
            out[0]
        );
    }

    #[test]
    fn rewrites_shift_form_and_casts_non_byte_ptr_base() {
        let src = "\
void f(void *p, s32 i) {
    M2C_FIELD(p + (i << 1), s16 *, 0x20) = 0;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 1);
        assert!(
            out[0].contains("((s16 *)((s8 *)(p) + 0x20))[i] = 0;"),
            "{}",
            out[0]
        );
    }

    #[test]
    fn skips_mismatched_scale() {
        let src = "\
void f(u8 *arg0, s32 i) {
    M2C_FIELD(arg0 + i * 4, s16 *, 0x20) = 0;
    M2C_FIELD(arg0 + i * 3, f32 *, 0x20) = 0.0f;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn emits_individual_and_combined_children_for_multiple_sites() {
        let src = "\
void f(u8 *arg0, s32 i) {
    M2C_FIELD(arg0 + i * 4, f32 *, 0x2F0) = 1.0f;
    M2C_FIELD(arg0 + i * 4, f32 *, 0x308) = 2.0f;
}
";
        let out = run(src, "f");
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("((f32 *)(arg0 + 0x2F0))[i]") && out[0].contains("M2C_FIELD(arg0 + i * 4, f32 *, 0x308)"));
        assert!(out[1].contains("M2C_FIELD(arg0 + i * 4, f32 *, 0x2F0)") && out[1].contains("((f32 *)(arg0 + 0x308))[i]"));
        assert!(out[2].contains("((f32 *)(arg0 + 0x2F0))[i]") && out[2].contains("((f32 *)(arg0 + 0x308))[i]"));
    }

    #[test]
    fn dispatch_answers() {
        let src = "void f(u8 *p, s32 i) { M2C_FIELD(p + i * 4, u32 *, 0x10) = 0; }";
        let a = [src, "f"];
        assert!(dispatch("m2c_field_typed_subscript.variants", &a).is_some());
        assert!(dispatch("other", &a).is_none());
    }
}
