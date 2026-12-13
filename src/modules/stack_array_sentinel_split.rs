//! Rust-only repair: split a stack array whose pointer loop compares against `arr + K`
//! into two adjacent stack arrays `T arr_hi[N - K]; T arr[K];` (high-offset first for IDO
//! top-down stack layout) and compare directly against `arr_hi`.
//!
//! Under IDO 7.1 `-O2`, comparing a walking pointer against `arr + K` computes an address
//! offset expression that consumes an extra round-robin temporary register (`$t7` instead of
//! `$t6`), whereas comparing against the adjacent array symbol `arr_hi` directly emits
//! `addiu $t6, $sp, <off>; bne $s0, $t6`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeSet, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_array_sentinel_split",
    families: &["stack_array_sentinel_split"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_array_sentinel_split";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_uint(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<usize>().ok()
    }
}

fn fresh_name(base: &str, clean: &[char]) -> String {
    let body = to_string(clean);
    let cand = format!("{base}_hi");
    if !re(&format!(r"\b{cand}\b")).search(clean, 0).is_some() {
        return cand;
    }
    for idx in 2..=32 {
        let c = format!("{base}_hi{idx}");
        if !body.contains(&c) {
            return c;
        }
    }
    format!("{base}_hi_split")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let decl_re = re_m(&format!(
        r"^([ \t]*)((?:(?:const|volatile|unsigned|signed)\s+)*{IDENT})\s+({IDENT})\s*\[\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\]\s*;"
    ));

    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&decl_re, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let ty = to_string(group(clean, &m, 2));
        let arr = to_string(group(clean, &m, 3));
        let Some(total) = parse_uint(&to_string(group(clean, &m, 4))) else {
            continue;
        };
        if total < 2 || total > 64 {
            continue;
        }
        let decl_start = m[0].unwrap();
        let decl_end = m[1].unwrap();

        // Find candidate split points K from `(arr + K)`, `arr + K`, or `&arr[K]`.
        let sent_re = re(&format!(
            r"\(\s*\b{arr}\s*\+\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)|\b{arr}\s*\+\s*(0x[0-9A-Fa-f]+|[0-9]+)\b|(?&)\s*\b{arr}\s*\[\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\]"
        ));
        let mut splits = BTreeSet::new();
        for sm in finditer(&sent_re, clean, decl_end, part.end) {
            let k_str = [1, 2, 3]
                .into_iter()
                .filter_map(|g| {
                    if sm.get(2 * g).and_then(|x| *x).is_some() {
                        Some(to_string(group(clean, &sm, g)))
                    } else {
                        None
                    }
                })
                .next();
            if let Some(ks) = k_str {
                if let Some(k) = parse_uint(&ks) {
                    if k > 0 && k < total {
                        splits.insert(k);
                    }
                }
            }
        }

        if splits.is_empty() {
            continue;
        }

        let hi = fresh_name(&arr, clean);
        let idx_re = re(&format!(r"\b{arr}\s*\[\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\]"));

        for k in splits {
            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(
                decl_start,
                decl_end,
                cs(&format!("{indent}{ty} {hi}[{}];\n{indent}{ty} {arr}[{k}];", total - k)),
            )];

            // Replace sentinel expressions `(arr + k)` / `arr + k` / `&arr[k]` with `hi`.
            let mut covered: Vec<(usize, usize)> = vec![(decl_start, decl_end)];
            let mut sentinel_hits = 0usize;
            for sm in finditer(&sent_re, clean, decl_end, part.end) {
                let k_str = [1, 2, 3]
                    .into_iter()
                    .filter_map(|g| {
                        if sm.get(2 * g).and_then(|x| *x).is_some() {
                            Some(to_string(group(clean, &sm, g)))
                        } else {
                            None
                        }
                    })
                    .next();
                if k_str.as_deref().and_then(parse_uint) == Some(k) {
                    let s0 = sm[0].unwrap();
                    let s1 = sm[1].unwrap();
                    edits.push((s0, s1, cs(&hi)));
                    covered.push((s0, s1));
                    sentinel_hits += 1;
                }
            }
            if sentinel_hits == 0 {
                continue;
            }

            // Rewrite constant subscripts `arr[m]` for `k <= m < total` to `hi[m - k]`.
            for im in finditer(&idx_re, clean, decl_end, part.end) {
                let s0 = im[0].unwrap();
                let s1 = im[1].unwrap();
                if covered.iter().any(|&(a, b)| s0 < b && a < s1) {
                    continue;
                }
                if let Some(idx) = parse_uint(&to_string(group(clean, &im, 1))) {
                    if idx >= k && idx < total {
                        edits.push((s0, s1, cs(&format!("{hi}[{}]", idx - k))));
                        covered.push((s0, s1));
                    }
                }
            }

            edits.sort_by_key(|(s0, _, _)| *s0);
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_array_sentinel_split.variants" => {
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
    fn splits_stack_array_at_pointer_sentinel() {
        let src = cs(r#"void func(s32 *arg0) {
  s32 sp54[6];
  s32 *p;
  sp54[0] = arg0[0];
  sp54[3] = arg0[3];
  p = sp54;
  do {
    use(p[0]);
    use(p[3]);
    p += 1;
  } while (p != (sp54 + 3));
}
"#);
        let res = variants(&src, &cs("func"));
        assert!(!res.is_empty(), "expected a split variant");
        let got = to_string(&res[0].1);
        assert!(got.contains("  s32 sp54_hi[3];\n  s32 sp54[3];"), "got:\n{got}");
        assert!(got.contains("sp54_hi[0] = arg0[3];"), "got:\n{got}");
        assert!(got.contains("while (p != sp54_hi);"), "got:\n{got}");
    }
}
