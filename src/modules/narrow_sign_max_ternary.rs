//! narrow_sign_max_ternary: the branch-free clamp at zero of a scaled coordinate, `(v * 4) & ((s32) ~(s16) (v * 4) >> 31)`
//! masked to fewer than 16 bits, written as the gbi macros write it (`gSPScisTextureRectangle`'s `MAX((s16) (x), 0)`):
//! `((s16) (v << 2) > 0 ? (s16) (v << 2) : 0)`. A coordinate `v` held in a local initialised once and read only by the
//! clamp is written in place (`(x + w) << 2`). Under the mask both give the same bits; the compiler only finds the
//! target's raw `addu` of the unextended parameters (no `sra` of the narrow operand) from the macro's shape: on a
//! 552-instruction sprite builder (SN GCC 2.7.2 `-O1`) the ternary alone moved nothing, the shift and the inlined sum
//! were needed together (470 to 290).

use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_sign_max_ternary",
    families: &["narrow_sign_max_ternary"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_sign_max_ternary";
const LIMIT: usize = 6;
const NUM: &str = r"(0x[0-9A-Fa-f]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn num(t: &str) -> Option<u64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

struct Site {
    start: usize,
    end: usize,
    var: String,
    shift: u32,
}

fn sites(source: &[char]) -> Vec<Site> {
    let clamp = re(&format!(
        r"\(\s*([A-Za-z_]\w*)\s*\*\s*{NUM}\s*\)\s*&\s*\(\s*\(s32\)\s*~\s*\(s16\)\s*\(\s*([A-Za-z_]\w*)\s*\*\s*{NUM}\s*\)\s*>>\s*(?:31|0x1[Ff])\s*\)\s*&\s*{NUM}"
    ));
    let mut out = vec![];
    for m in finditer(&clamp, source, 0, source.len()) {
        let (v1, v2) = (st(group(source, &m, 1)), st(group(source, &m, 3)));
        let (Some(n1), Some(n2), Some(mask)) =
            (num(&st(group(source, &m, 2))), num(&st(group(source, &m, 4))), num(&st(group(source, &m, 5))))
        else {
            continue;
        };
        // Same operand, a power-of-two scale, and a mask that keeps only bits both forms agree on.
        if v1 != v2 || n1 != n2 || n1 < 2 || !n1.is_power_of_two() || mask >= 0x8000 {
            continue;
        }
        // The rewritten span ends at the closing parenthesis of the sign mask, before `& MASK`.
        let (_, mask_end) = span(&m, 5);
        let amp = source[..mask_end].iter().rposition(|&c| c == '&').unwrap();
        let mut end = amp;
        while end > 0 && source[end - 1].is_whitespace() {
            end -= 1;
        }
        out.push(Site { start: m[0].unwrap(), end, var: v1, shift: n1.trailing_zeros() });
    }
    out
}

/// `T var = INIT;` declared once and mentioned only there and in `uses` mentions: (decl start, decl end incl. newline,
/// INIT).
fn single_init(source: &[char], var: &str, uses: usize) -> Option<(usize, usize, String)> {
    let word = re(&format!(r"\b{var}\b"));
    if finditer(&word, source, 0, source.len()).len() != uses + 1 {
        return None;
    }
    let decl = re(&format!(r"(?:u32|s32|int|unsigned int)\s+{var}\s*=\s*([^;]+);[ \t]*\n?"));
    let m = finditer(&decl, source, 0, source.len()).into_iter().next()?;
    let init = st(group(source, &m, 1)).trim().to_string();
    if init.contains('(') && finditer(&re(r"[A-Za-z_]\w*\s*\("), &cs(&init), 0, init.len()).len() > 0 {
        return None;
    }
    let (a, b) = span(&m, 0);
    Some((a, b, init))
}

fn rewrite(source: &[char], chosen: &[&Site], inline: bool) -> Option<Vec<char>> {
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for s in chosen {
        let mut operand = s.var.clone();
        if inline {
            if let Some((a, b, init)) = single_init(source, &s.var, 2) {
                operand = format!("({init})");
                if !edits.iter().any(|e| e.0 == a) {
                    edits.push((a, b, String::new()));
                }
            }
        }
        let v = format!("(s16) ({operand} << {})", s.shift);
        edits.push((s.start, s.end, format!("({v} > 0 ? {v} : 0)")));
    }
    edits.sort_by(|x, y| y.0.cmp(&x.0));
    let mut text = source.to_vec();
    for (a, b, new) in edits {
        text.splice(a..b, new.chars());
    }
    if text == source {
        return None;
    }
    Some(text)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let found = sites(source);
    if found.is_empty() {
        return vec![];
    }
    let all: Vec<&Site> = found.iter().collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for inline in [true, false] {
        if let Some(t) = rewrite(source, &all, inline) {
            if !out.iter().any(|(_, o)| *o == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    if found.len() > 1 {
        for s in &found {
            if let Some(t) = rewrite(source, &[s], true) {
                if !out.iter().any(|(_, o)| *o == t) {
                    out.push((cs(FAMILY), t));
                }
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_sign_max_ternary.variants" => {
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
    fn writes_the_sign_mask_clamp_as_the_macro_ternary_with_the_sum_in_place() {
        let src = cs("void f(s32 x, s16 w, s32 *p) {\n    { u32 endX = (u32)x + (s32)w;\n      u32 v = (((endX * 4) & ((s32) ~(s16) (endX * 4) >> 31) & 0xFFF) << 12);\n      *p = v; }\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let t: String = res[0].1.iter().collect();
        assert!(!t.contains("endX"), "{t}");
        assert!(t.contains("((s16) (((u32)x + (s32)w) << 2) > 0 ? (s16) (((u32)x + (s32)w) << 2) : 0) & 0xFFF"), "{t}");
        let kept: String = res[1].1.iter().collect();
        assert!(kept.contains("((s16) (endX << 2) > 0 ? (s16) (endX << 2) : 0) & 0xFFF"), "{kept}");
    }

    #[test]
    fn leaves_a_clamp_without_a_narrow_mask() {
        let src = cs("void f(s32 v, s32 *p) {\n    *p = (v * 4) & ((s32) ~(s16) (v * 4) >> 31) & 0xFFFFF;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
