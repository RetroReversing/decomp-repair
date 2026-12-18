//! Rewrite a constant/local store to a narrow pointer deref followed by a guarded
//! bitwise-OR assignment (`*(s16 *)(p) = k; if (...) { *(s16 *)(p) = k | m; }`) into
//! an unsigned store and compound OR (`*(u16 *)(p) = k; if (...) { *(u16 *)(p) |= m; }`).
//!
//! Hypothesis (IDO source is unavailable): under IDO 7.1 `-O2`, assigning `k | m`
//! folds constants into a fresh `addiu $t4, $zero, 0x201`, whereas `|= m` on a signed
//! `*(s16 *)` forces an `lh` reload before `ori`. Retyping both accesses to unsigned
//! (`u16`/`u8`) and writing `|= m` lets IDO reuse the register holding `k` directly
//! via `ori $t5, $t3, 1`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "unsigned_guarded_or_compound";
const LIMIT: usize = 8;
const MAX_GAP_CHARS: usize = 400;
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 440,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn trim_str(s: &str) -> &str {
    s.trim()
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + ch.len_utf8() < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn strip_cast_prefix(s: &str) -> &str {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix('(') {
        if let Some(close) = rest.find(')') {
            let ty = rest[..close].trim();
            if matches!(ty, "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int" | "short") {
                return strip_outer_parens(&rest[close + 1..]);
            }
        }
    }
    strip_outer_parens(t)
}

fn split_top_level_bitor(expr: &str) -> Option<(&str, &str)> {
    let bytes = expr.as_bytes();
    let mut depth = 0i32;
    let mut split_at = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'|' if depth == 0 => {
                if bytes.get(i + 1) == Some(&b'|') {
                    i += 2;
                    continue;
                }
                if split_at.is_some() {
                    return None;
                }
                split_at = Some(i);
            }
            _ => {}
        }
        i += 1;
    }
    let idx = split_at?;
    Some((expr[..idx].trim(), expr[idx + 1..].trim()))
}

fn unsigned_type(ty: &str) -> &str {
    match ty {
        "s16" => "u16",
        "s8" => "u8",
        other => other,
    }
}

fn same_width(a: &str, b: &str) -> bool {
    unsigned_type(a) == unsigned_type(b)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let store_rx = re(r"\*\(\s*(s16|s8|u16|u8)\s*\*\)\s*\(([^;\n]+?)\)\s*=(?!=)\s*([^;=\n]+?)\s*;");
    let opening = part.opening + 1;
    let hits: Vec<Vec<Option<usize>>> = finditer(&store_rx, clean, opening, part.end);

    let mut children: Vec<(Text, Text)> = Vec::new();
    for (i, first) in hits.iter().enumerate() {
        let (f_lo, f_hi) = span(first, 0);
        let f_ty: String = group(clean, first, 1).iter().collect();
        let f_addr: String = group(clean, first, 2).iter().collect();
        let f_val: String = group(clean, first, 3).iter().collect();
        let f_addr_t = trim_str(&f_addr);
        let f_val_t = strip_outer_parens(&f_val);
        if f_val_t.contains('|') || f_val_t.is_empty() {
            continue;
        }
        let uty = unsigned_type(&f_ty);

        for second in &hits[i + 1..] {
            let (s_lo, s_hi) = span(second, 0);
            if s_lo > f_hi + MAX_GAP_CHARS {
                break;
            }
            let s_ty: String = group(clean, second, 1).iter().collect();
            let s_addr: String = group(clean, second, 2).iter().collect();
            if !same_width(&f_ty, &s_ty) || trim_str(&s_addr) != f_addr_t {
                continue;
            }
            let s_rhs: String = group(clean, second, 3).iter().collect();
            let s_rhs_inner = strip_cast_prefix(&s_rhs);
            let Some((lhs_or, rhs_or)) = split_top_level_bitor(s_rhs_inner) else {
                continue;
            };
            let mask = if strip_outer_parens(lhs_or) == f_val_t {
                rhs_or
            } else if strip_outer_parens(rhs_or) == f_val_t {
                lhs_or
            } else {
                continue;
            };
            if mask.is_empty() {
                continue;
            }

            let first_repl = format!("*({uty} *)({f_addr}) = {f_val};");
            let second_repl = format!("*({uty} *)({s_addr}) |= {mask};");
            let child = edit(
                source,
                &[
                    (f_lo, f_hi, cs(&first_repl)),
                    (s_lo, s_hi, cs(&second_repl)),
                ],
            );
            if child != source && !children.iter().any(|(_, c)| c == &child) {
                children.push((cs(FAMILY), child));
                if children.len() >= LIMIT {
                    return children;
                }
            }
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name_arg] = args else {
        return None;
    };
    (name == "unsigned_guarded_or_compound.variants").then(|| {
        list(&variants(&text(source), &text(name_arg)), |(family, child)| {
            tuple(&[s(family), s(child)])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_signed_halfword_store_and_guarded_or_to_unsigned_compound() {
        let source = concat!(
            "void func_80233BA0(void *arg0, u8 *arg1) {\n",
            "    u8 *v0;\n",
            "    s32 k;\n",
            "    s32 one;\n",
            "    k = 0x200;\n",
            "    one = 1;\n",
            "    v0 = (u8 *)arg0 + 0x18;\n",
            "    if (arg1 != NULL) {\n",
            "        *(s16 *)(v0 + 0x14) = k;\n",
            "        if (arg1[0x22] != one) {\n",
            "            *(s16 *)(v0 + 0x14) = k | one;\n",
            "        }\n",
            "    }\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("func_80233BA0"));
        assert_eq!(out.len(), 1);
        let child: String = out[0].1.iter().collect();
        assert!(child.contains("*(u16 *)(v0 + 0x14) = k;"));
        assert!(child.contains("*(u16 *)(v0 + 0x14) |= one;"));
        assert!(!child.contains("*(s16 *)(v0 + 0x14)"));
    }

    #[test]
    fn handles_reversed_or_operands_and_cast() {
        let source = concat!(
            "void f(u8 *v0, u8 *arg1) {\n",
            "    *(s8 *)(v0 + 4) = 0x10;\n",
            "    if (arg1[0] != 0) {\n",
            "        *(s8 *)(v0 + 4) = (s8)(1 | 0x10);\n",
            "    }\n",
            "}\n",
        );
        let out = variants(&cs(source), &cs("f"));
        assert_eq!(out.len(), 1);
        let child: String = out[0].1.iter().collect();
        assert!(child.contains("*(u8 *)(v0 + 4) = 0x10;"));
        assert!(child.contains("*(u8 *)(v0 + 4) |= 1;"));
    }
}
