//! Rust-only repair: halve a doubled `M2C_FIELD(..., idx * 2S)` stride when a parallel pointer advances by `S`.
//!
//! When m2c types a loop cursor as `u16 *` instead of `char *` and scales `idx` by `0x20` while a
//! parallel cursor advances by `0x10`, halving `idx * 0x20` -> `idx * 0x10` (and widening
//! `*(u16 *)ptr <<` -> `*(s32 *)ptr <<` when present) fixes the loop stride (exact 0-score match
//! on A Bug's Life `func_80036AB0`, 80 instructions).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_field_stride_halve",
    families: &["m2c_field_stride_halve"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "m2c_field_stride_halve";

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

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let step_re = re(&format!(r"\b{IDENT}\s*\+=\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*;"));
    let mut steps = std::collections::HashSet::new();
    for m in finditer(&step_re, clean, part.opening, part.end) {
        if let Some(v) = parse_int(&to_string(group(clean, &m, 1))) {
            if v >= 4 {
                steps.insert(v);
            }
        }
    }
    if steps.is_empty() {
        return vec![];
    }

    let mul_re = re(&format!(r"\b({IDENT})\s*\*\s*(0x[0-9A-Fa-f]+|[0-9]+)\b"));
    let mut by_key: std::collections::BTreeMap<(String, usize), Vec<(usize, usize)>> =
        std::collections::BTreeMap::new();
    for m in finditer(&mul_re, clean, part.opening, part.end) {
        let idx = to_string(group(clean, &m, 1));
        let Some(stride) = parse_int(&to_string(group(clean, &m, 2))) else {
            continue;
        };
        if stride >= 8 && stride % 2 == 0 && steps.contains(&(stride / 2)) {
            by_key
                .entry((idx, stride))
                .or_default()
                .push((m[0].unwrap(), m[1].unwrap()));
        }
    }

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let u16_re = re(&format!(r"\*\s*\(\s*u16\s*\*\s*\)\s*({IDENT})\s*<<"));
    for ((idx, stride), spans) in by_key {
        // only a counter's stride: any other index multiplies what it multiplies
        if re(&format!(r"\b{idx}\s*(?:\+=\s*1\b|\+\+|=\s*{idx}\s*\+\s*1\b)|\+\+\s*{idx}\b")).search(clean, 0).is_none() {
            continue;
        }
        let half = stride / 2;
        let repl = if half >= 16 {
            format!("{idx} * 0x{half:X}")
        } else {
            format!("{idx} * {half}")
        };
        let mut edits: Vec<_> = spans.iter().map(|&(s, e)| (s, e, cs(&repl))).collect();
        let cand1 = edit(source, &edits);
        if cand1 != source && seen.insert(cand1.clone()) {
            out.push((cs(FAMILY), cand1));
        }
        // Also try widening `*(u16 *)ptr <<` -> `*(s32 *)ptr <<`
        let u16s = finditer(&u16_re, clean, part.opening, part.end);
        if !u16s.is_empty() {
            for um in u16s {
                let ptr = to_string(group(clean, &um, 1));
                edits.push((um[0].unwrap(), um[1].unwrap(), cs(&format!("*(s32 *){ptr} <<"))));
            }
            let cand2 = edit(source, &edits);
            if cand2 != source && seen.insert(cand2.clone()) {
                out.push((cs(FAMILY), cand2));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_stride_halve.variants" => {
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
    fn halves_doubled_m2c_field_stride() {
        let src = cs(
            "void func(char *s0, char *s2, s32 n) {\n    s32 i = 0;\n    do {\n        s32 x = *(u16 *)s2 << 5;\n        M2C_FIELD(s0, s32 *, i * 0x20 + 4) = x;\n        i += 1;\n        s2 += 0x10;\n    } while (i < n);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("*(s32 *)s2 << 5") && s.contains("i * 0x10 + 4")
        }));
    }
}
