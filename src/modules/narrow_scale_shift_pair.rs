//! narrow_scale_shift_pair: a shift pair whose right shift is the smaller, `(s32) ((u32) x << 16) >> 14`, written as the
//! narrow value scaled: `((s16) x << 2)`. The two are the same value (the low halfword sign-extended, then times four),
//! but GCC 2.7.2 keeps the pair as two shifts of its own pseudo while the cast-and-scale reuses the sign extension
//! the function already makes of `x` and allocates like the original. `shift_pair_sign_cast` covers only the pairs
//! whose right shift is the larger. Found on a 552-instruction sprite builder's `gDPSetTileSize` word (SN GCC 2.7.2
//! `-O1`: 70 to 50, and to 0 with `block_initializer_run_inline`).

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_scale_shift_pair",
    families: &["narrow_scale_shift_pair"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_scale_shift_pair";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn num(t: &str) -> Option<u32> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u32::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// Each site: (start, end, replacement).
fn sites(source: &[char]) -> Vec<(usize, usize, String)> {
    // `(s32) ((u32) x << L) >> R` and `(s32) (x << L) >> R`, spaces optional, optionally with the cast group
    // parenthesised: `((s32) (x << L)) >> R`.
    let pair = re(
        r"\(s32\)\s*\(\s*(\(u32\)\s*)?([A-Za-z_]\w*)\s*<<\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*>>\s*(0x[0-9A-Fa-f]+|\d+)",
    );
    let mut out = vec![];
    for m in finditer(&pair, source, 0, source.len()) {
        let x = st(group(source, &m, 2));
        let (Some(left), Some(right)) = (num(&st(group(source, &m, 3))), num(&st(group(source, &m, 4)))) else {
            continue;
        };
        let cast = match left {
            16 => "s16",
            24 => "s8",
            _ => continue,
        };
        if right == 0 || right >= left {
            continue;
        }
        let (a, b) = span(&m, 0);
        out.push((a, b, format!("((({cast}) {x}) << {})", left - right)));
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = sites(source);
    let apply = |chosen: &[&(usize, usize, String)]| -> Vec<char> {
        let mut c: Vec<_> = chosen.to_vec();
        c.sort_by(|x, y| y.0.cmp(&x.0));
        let mut text = source.to_vec();
        for (a, b, new) in c {
            text.splice(*a..*b, new.chars());
        }
        text
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if found.len() > 1 {
        out.push((cs(FAMILY), apply(&found.iter().collect::<Vec<_>>())));
    }
    for s in &found {
        out.push((cs(FAMILY), apply(&[s])));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_scale_shift_pair.variants" => {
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
    fn writes_the_pair_as_a_scaled_narrow_value() {
        let src = cs("void f(s16 w, s16 h, s32 *p) {\n    *p = ((((s32)((u32)w << 16) >> 14) - 4) << 12) | (((s32) (h << 0x10) >> 0xE) - 4);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 3);
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("((((s16) w) << 2)) - 4)"), "{t}");
        assert!(t.contains("(((((s16) h) << 2)) - 4)"), "{t}");
    }

    #[test]
    fn leaves_a_pair_whose_right_shift_is_larger() {
        let src = cs("void f(u32 w, s32 *p) {\n    *p = (s32)((u32)w << 16) >> 24;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
