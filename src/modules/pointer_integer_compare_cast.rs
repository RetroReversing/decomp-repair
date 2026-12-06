//! Rust-only repair: a pointer compared with an integer written with both sides cast to `s32`.
//!
//! m2c compares an integer-typed parameter with a pointer (`arg1 == (arg0 + 0x4E3C)`, `arg1 != temp_a2`) without a
//! cast, so IDO emits a pointer comparison of the two addresses with the usual pointer/integer warning path; the game's
//! source compared them as integers, `(s32)arg1 == (s32)(arg0 + 0x4E3C)`. The mismatch is an extra `addu` ordering and
//! a different register for the sum. Case: an N64 camera-setter (IDO 7.1 -O2) where two such comparisons, together
//! with the callee's header prototype, took it from 275 to 0.
//!
//! One side must be an identifier declared `s32`/`u32`/`int` and the other a pointer-declared identifier or
//! `(pointer + number)`. The two comparisons of one function are usually cast together, so the all-at-once child is
//! offered first, then each alone.
use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "pointer_integer_compare_cast",
    families: &["pointer_integer_compare_cast"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "pointer_integer_compare_cast";
const ID: &str = r"[A-Za-z_]\w*";

fn kinds(declared: &str) -> (Vec<String>, Vec<String>) {
    let (mut ints, mut ptrs) = (vec![], vec![]);
    let int = re(&format!(r"\b(?:s32|u32|int|unsigned int)\s+({ID})\s*[,;)=]"));
    let ptr = re(&format!(r"\*\s*({ID})\s*[,;)=]"));
    let chars: Vec<char> = declared.chars().collect();
    for m in finditer(&int, &chars, 0, chars.len()) {
        ints.push(text(&chars, m[2].unwrap(), m[3].unwrap()));
    }
    for m in finditer(&ptr, &chars, 0, chars.len()) {
        ptrs.push(text(&chars, m[2].unwrap(), m[3].unwrap()));
    }
    (ints, ptrs)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // declarations: the signature line and the locals before the first statement
    let head_from = clean[..part.opening].iter().rposition(|&c| c == '\n').unwrap_or(0);
    let declared = text(clean, head_from, part.end);
    let (ints, ptrs) = kinds(&declared);
    let operand = format!(r"{ID}|\(\s*{ID}\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)");
    let pat = re(&format!(r"({operand})\s*(==|!=)\s*({operand})"));
    let is_ptr = |s: &str| {
        let inner = s.trim_start_matches('(').trim_end_matches(')');
        let base = inner.split('+').next().unwrap_or("").trim();
        ptrs.iter().any(|p| p == base) && (s.starts_with('(') || !ints.iter().any(|i| i == base))
    };
    let is_int = |s: &str| ints.iter().any(|i| i == s) && !ptrs.iter().any(|p| p == s);
    let mut sites = vec![];
    for m in finditer(&pat, clean, part.opening, part.end) {
        let (l, r) = (text(clean, m[2].unwrap(), m[3].unwrap()), text(clean, m[6].unwrap(), m[7].unwrap()));
        if (is_int(&l) && is_ptr(&r)) || (is_ptr(&l) && is_int(&r)) {
            sites.push((m[2].unwrap(), m[3].unwrap(), m[6].unwrap(), m[7].unwrap()));
        }
    }
    let mut out = vec![];
    let build = |picked: &[(usize, usize, usize, usize)], ty: &str| {
        let mut edits = vec![];
        for &(a, b, c, d) in picked {
            edits.push((a, a, cs(&format!("({ty})"))));
            edits.push((c, c, cs(&format!("({ty})"))));
            let _ = (b, d);
        }
        edit(source, &edits)
    };
    if sites.len() > 1 {
        out.push((cs(FAMILY), build(&sites, "s32")));
    }
    for s in &sites {
        out.push((cs(FAMILY), build(&[*s], "s32")));
    }
    if !sites.is_empty() {
        out.push((cs(FAMILY), build(&sites, "u32")));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_integer_compare_cast.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_are_cast() {
        let src = cs("void f(u8 *arg0, s32 arg1) {\n    void *temp_a2;\n    if (arg1 == (arg0 + 0x4E3C)) {\n        return;\n    }\n    temp_a2 = arg0 + 0x365C;\n    if (arg1 != temp_a2) {\n        g(temp_a2);\n    }\n}\n");
        let res = variants(&src, &cs("f"));
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("if ((s32)arg1 == (s32)(arg0 + 0x4E3C))") && first.contains("if ((s32)arg1 != (s32)temp_a2)"), "{first}");
        assert_eq!(res.len(), 4);
    }

    #[test]
    fn two_integers_are_left_alone() {
        let src = cs("void f(s32 a, s32 b) {\n    if (a == b) {\n        return;\n    }\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
