//! Rust-only repair: an absolute value m2c negates in place before one comparison, written as a conditional
//! expression inside that comparison.
//!
//! ```c
//! d = (s32)((u32)y - (u32)playerY);
//! if (d < 0) { d = (s32)(0u - (u32)d); }
//! if (d > 0xFFFF) { ... }
//! ```
//!
//! becomes `if ((d < 0 ? -d : d) > 0xFFFF)`. Both compile to the same negation, but the in-place form makes the
//! negated value a new definition of `d` in its own block, and GCC 2.7.2 then loads the comparison's constant after the
//! join; as one expression the constant is loaded before the branch, where the target has it (`ori $v0,$zero,0xffff`
//! above `bltzl`; a 1,000-instruction N64 actor function, SN GCC 2.7.2: 302 -> 232). `abs_idiom` writes `abs(d)`,
//! which GCC expands the same way as the in-place form and which scored worse there (312). The value must not be read
//! again after the comparison: the rewrite leaves it un-negated.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "abs_ternary_compare";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "abs_ternary_compare",
    families: &["abs_ternary_compare"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}


/// The in-place negations followed by the comparison that reads them, as (removed statement, condition edits) pairs.
fn sites(source: &[char], name: &[char]) -> Vec<(Edit, (usize, usize))> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let negation = r"(?:-\s*\2|0u?\s*-\s*\2|\(s32\)\s*\(\s*0u?\s*-\s*\(u32\)\s*\2\s*\))";
    let pattern = re_m(&format!(
        r"^[ \t]*if\s*\(\s*({IDENT})\s*<\s*0\s*\)\s*\{{\s*\1\s*=\s*{}\s*;\s*\}}(?!\s*else\b)[ \t]*\n([ \t]*)if\s*\((.*)\)\s*\{{[ \t]*$",
        negation.replace(r"\2", r"\1")
    ));
    let mut out = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let var = group(clean, &hit, 1);
        let (c0, c1) = (hit[6].unwrap(), hit[7].unwrap());
        let finder = re(&format!(r"(?<![\w.>]){}(?!\w)", st(&escape(var))));
        let uses: Vec<usize> = finder.find_all(&clean[c0..c1]).iter().map(|m| c0 + m[0].unwrap()).collect();
        // One read, in a comparison, and none after it: the negated value has no other reader.
        if uses.len() != 1 || finder.search(&clean[c1..part.end], 0).is_some() {
            continue;
        }
        let cond = st(&clean[c0..c1]);
        if !["<", ">", "<=", ">="].iter().any(|op| cond.contains(op)) {
            continue;
        }
        let start = hit[0].unwrap();
        // The negation's own `if` ends at its first `}`; take the rest of that line with it.
        let close = start + clean[start..].iter().position(|&c| c == '}').unwrap_or(0);
        let line_end = clean[close..].iter().position(|&c| c == '\n').map_or(part.end, |p| close + p + 1);
        out.push(((start, line_end, vec![]), (uses[0], uses[0] + var.len())));
    }
    out
}

/// `variants(source, name)`: each in-place absolute value moved into the comparison that reads it.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for (removed, (a, b)) in sites(source, name).into_iter().take(LIMIT) {
        let v = st(&source[a..b]);
        for (family, form) in [
            (FAMILY.to_string(), format!("({v} < 0 ? -{v} : {v})")),
            (format!("{FAMILY}_nonnegative_first"), format!("({v} >= 0 ? {v} : -{v})")),
        ] {
            let next = edit(source, &[removed.clone(), (a, b, cs(&form))]);
            if !out.iter().any(|(_, t)| *t == next) {
                out.push((cs(&family), next));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "abs_ternary_compare.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(s32 *obj, s32 y) {
    s32 d;

    d = (s32)((u32)obj[2] - (u32)y);
    if (d < 0) {
        d = (s32)(0u - (u32)d);
    }
    if (d > 0xFFFF) {
        obj[3] = 1;
    } else {
        obj[3] = y - 0x800;
    }
}
";

    fn texts(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn negation_moves_into_the_comparison() {
        let out = texts(DRAFT);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, FAMILY);
        assert!(out[0].1.contains("d = (s32)((u32)obj[2] - (u32)y);\n    if ((d < 0 ? -d : d) > 0xFFFF) {"));
        assert!(!out[0].1.contains("0u - (u32)d"));
        assert!(out[1].1.contains("if ((d >= 0 ? d : -d) > 0xFFFF) {"));
    }

    #[test]
    fn plain_negation_spelling() {
        let src = DRAFT.replace("d = (s32)(0u - (u32)d);", "d = -d;");
        assert_eq!(texts(&src).len(), 2);
    }

    #[test]
    fn later_reader_or_no_comparison_is_left() {
        let later = DRAFT.replace("obj[3] = 1;", "obj[3] = d;");
        assert!(texts(&later).is_empty());
        let equality = DRAFT.replace("if (d > 0xFFFF)", "if (d == 0xFFFF)");
        assert!(texts(&equality).is_empty());
    }
}
