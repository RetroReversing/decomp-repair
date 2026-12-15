//! Rust-only repair: m2c's scaled-offset temporary + counter increment + field store, written as a post-incremented
//! indexed store.
//!
//! ```text
//! temp_t2 = arg0 + (D_8032B424 * 2);
//! D_8032B424 += 1;                              ->    ((s16 *)((s8 *)arg0 + 0x402))[D_8032B424++] = var_s2;
//! (*(s16 *)((s8 *)temp_t2 + 0x402)) = var_s2;
//! ```
//!
//! When a function stores into a struct-embedded array using a post-incremented counter (`arg0->arr[count++] = val;`),
//! m2c splits the scaled base pointer into a temporary, increments the counter, and stores through `temp + offset`
//! (sometimes with `M2C_FIELD` or a `do { ... } while (0);` fence around the temporary assignment). Under IDO 7.1 NCC
//! (`-O2 -mips2`), the split form shifts the `addiu`/`sll` schedule and registers, while the indexed post-increment
//! form reproduces the target's `lh; addiu; sll; addu; sh; sh` sequence. On `func_80312504` (N64, `ido-7.1-ncc -O2`),
//! combining this rewrite with the `switch` form dropped the score from 358 to 78 (and contributed directly to the
//! score-0 match).
//!
//! Offered when the scale (`* 2`/`<< 1`, `* 4`/`<< 2`, `* 8`/`<< 3`) matches the stored element type's size, `temp` is
//! dead after the store, and neither `base` nor `val` mentions `temp` or `counter`.

use super::integer_repair_support::{edit, view_with_defines, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_offset_postinc_store",
    families: &["scaled_offset_postinc_store"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "scaled_offset_postinc_store";
const LIMIT: usize = 16;

type Text = Vec<char>;

fn words(t: &[char], w: &str) -> usize {
    re(&format!(r"(?<![\w.>]){w}\b")).find_all(t).len()
}

fn type_size(ty: &str) -> Option<u64> {
    let t = ty.trim();
    if t.ends_with('*') {
        return Some(4);
    }
    match t {
        "s16" | "u16" | "short" | "unsigned short" | "signed short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "unsigned int" | "signed int" | "float" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        "s64" | "u64" | "f64" | "double" | "long long" | "unsigned long long" => Some(8),
        _ => None,
    }
}

fn parse_scale(op: &str, num: &str) -> Option<u64> {
    let s = num.trim();
    let v = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()?
    } else {
        s.parse::<u64>().ok()?
    };
    if op == "*" {
        Some(v)
    } else if op == "<<" && v <= 3 {
        Some(1u64 << v)
    } else {
        None
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.min(clean.len()));
    let pat = re(&format!(
        concat!(
            r"(?<=[;{{}}])(?P<lead>[ \t]*\n?[ \t]*)",
            r"(?P<stmt1>",
            r"(?:do\s*\{{\s*)?",
            r"(?P<t>{i})\s*=(?!=)\s*(?P<base>{i})\s*\+\s*\(?\s*(?P<cnt>{i})\s*(?P<op>\*|<<)\s*(?P<scale>{n})\s*\)?\s*;",
            r"(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?",
            r")",
            r"\s*(?:(?P=cnt)\s*\+=\s*1\s*;|(?P=cnt)\s*\+\+\s*;|(?P=cnt)\s*=(?!=)\s*(?P=cnt)\s*\+\s*1\s*;)",
            r"\s*(?:",
            r"\(?\s*\*\s*\(\s*(?P<ty1>[A-Za-z_][\w\s]*?)\s*\*\s*\)\s*\(\s*\(\s*(?:s8|u8|char|signed char|unsigned char)\s*\*\s*\)\s*(?P=t)\s*\+\s*(?P<off1>{n})\s*\)\s*\)?",
            r"|M2C_FIELD\s*\(\s*(?P=t)\s*,\s*(?P<ty2>[A-Za-z_][\w\s]*?)\s*\*\s*,\s*(?P<off2>{n})\s*\)",
            r")\s*=(?!=)\s*(?P<val>[^;{{}}]+?)\s*;"
        ),
        i = IDENT,
        n = NUMBER
    ));
    let names = &pat.names;
    let g = |m: &Vec<Option<usize>>, k: &str| -> Option<String> {
        let i = names[k];
        Some(clean[m[2 * i]?..m[2 * i + 1]?].iter().collect())
    };
    let mut out: Vec<Text> = vec![];
    for m in finditer(&pat, clean, lo, hi) {
        let (Some(temp), Some(base), Some(cnt), Some(op), Some(scale_s), Some(val)) = (
            g(&m, "t"),
            g(&m, "base"),
            g(&m, "cnt"),
            g(&m, "op"),
            g(&m, "scale"),
            g(&m, "val"),
        ) else {
            continue;
        };
        let (ty, off) = match (g(&m, "ty1"), g(&m, "off1"), g(&m, "ty2"), g(&m, "off2")) {
            (Some(ty), Some(off), _, _) => (ty.trim().to_string(), off),
            (_, _, Some(ty), Some(off)) => (ty.trim().to_string(), off),
            _ => continue,
        };
        let Some(scale) = parse_scale(&op, &scale_s) else { continue };
        let Some(sz) = type_size(&ty) else { continue };
        if scale != sz {
            continue;
        }
        let val = val.trim().to_string();
        let mentions = |text: &str, w: &str| words(&text.chars().collect::<Vec<_>>(), w) > 0;
        if base == temp || base == cnt || temp == cnt || mentions(&val, &temp) || mentions(&val, &cnt) {
            continue;
        }
        let end = m[1].unwrap();
        let (mut depth, mut block_end) = (0i32, hi);
        for k in end..hi {
            match clean[k] {
                '{' => depth += 1,
                '}' if depth == 0 => {
                    block_end = k;
                    break;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        let temp_dead = match re(&format!(r"(?<![\w.>]){temp}\b")).search(&clean[..block_end], end) {
            None => true,
            Some(n) => re(r"\s*=(?!=)").match_at(&clean[..hi], n[1].unwrap()).is_some(),
        };
        if !temp_dead {
            continue;
        }
        let stmt_start = m[2 * names["stmt1"]].unwrap();
        let replacement = format!("(({ty} *)((s8 *){base} + {off}))[{cnt}++] = {val};");
        let edits: Vec<Edit> = vec![(stmt_start, end, cs(&replacement))];
        out.push(edit(source, &edits));
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_offset_postinc_store.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    const PLAIN: &str = "\
void f(u8 *arg0, s32 v) {
    void *temp_t2;
    temp_t2 = arg0 + (D_8032B424 * 2);
    D_8032B424 += 1;
    (*(s16 *)((s8 *)temp_t2 + 0x402)) = v;
}
";

    #[test]
    fn rewrites_plain_scaled_offset_store() {
        let k = kids(PLAIN);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("    ((s16 *)((s8 *)arg0 + 0x402))[D_8032B424++] = v;\n"), "{k:#?}");
    }

    #[test]
    fn rewrites_fenced_and_m2c_field_forms() {
        let fenced = "\
void f(u8 *arg0, s32 v) {
    void *temp_t2;
    do
    {
        temp_t2 = arg0 + (D_8032B424 * 2);
    }
    while (0);
    D_8032B424 += 1;
    M2C_FIELD(temp_t2, s16 *, 0x402) = v;
}
";
        let k = kids(fenced);
        assert_eq!(k.len(), 1, "{k:#?}");
        assert!(k[0].contains("((s16 *)((s8 *)arg0 + 0x402))[D_8032B424++] = v;"), "{k:#?}");
    }

    #[test]
    fn skips_mismatched_scale_or_live_temp() {
        let wrong_scale = PLAIN.replace("* 2", "* 4");
        assert!(kids(&wrong_scale).is_empty(), "{:#?}", kids(&wrong_scale));

        let live_temp = PLAIN.replace("}\n", "    g(temp_t2);\n}\n");
        assert!(kids(&live_temp).is_empty(), "{:#?}", kids(&live_temp));
    }
}
