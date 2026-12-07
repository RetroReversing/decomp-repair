//! Rust-only repair: a counter that drops by one more than a value, written `x += -1 - y;`.
//!
//! `count = (count - 1) - code;`, `count -= code + 1;` and `count = count - code - 1;` all fold (fold-const
//! reassociates the constant) into `count - (code + 1)`: GCC 2.7.2 builds `addiu t, code, 1` and subtracts it. The
//! target of a KMC GCC 2.7.2 texture block decoder (343 instructions) builds `addiu t, count, -1; subu count, t, code`
//! instead, which only `count += -1 - code;` gave: 2123 -> 1968, every remaining row a register.
//!
//! One child per site: a statement `X = (X - 1) - Y;`, `X = X - 1 - Y;`, `X -= Y + 1;` or `X -= 1 + Y;` with `X` a
//! plain name and `Y` a single operand (a name with member accesses or subscripts), rewritten `X += -1 - Y;`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "decrement_sum_fold",
    families: &["decrement_sum_fold"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "decrement_sum_fold";
const LIMIT: usize = 16;
const OPERAND: &str = r"[A-Za-z_]\w*(?:(?:\.|->)[A-Za-z_]\w*|\[[^\[\];]*\])*";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    // (pattern, group of X, group of the repeated X or none, group of Y)
    let shapes: [(String, usize, Option<usize>, usize); 4] = [
        (format!(r"(?:^|[^\w.>])({IDENT})[ \t]*=[ \t]*\([ \t]*({IDENT})[ \t]*-[ \t]*1[ \t]*\)[ \t]*-[ \t]*({OPERAND})[ \t]*;"), 1, Some(2), 3),
        (format!(r"(?:^|[^\w.>])({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*-[ \t]*1[ \t]*-[ \t]*({OPERAND})[ \t]*;"), 1, Some(2), 3),
        (format!(r"(?:^|[^\w.>])({IDENT})[ \t]*-=[ \t]*({OPERAND})[ \t]*\+[ \t]*1[ \t]*;"), 1, None, 2),
        (format!(r"(?:^|[^\w.>])({IDENT})[ \t]*-=[ \t]*1[ \t]*\+[ \t]*({OPERAND})[ \t]*;"), 1, None, 2),
    ];
    let mut sites: Vec<(usize, usize, String, String)> = vec![];
    for (pattern, x, again, y) in shapes.iter() {
        for m in finditer(&re(pattern), clean, from, to) {
            let g = |k: usize| (m[2 * k].unwrap(), m[2 * k + 1].unwrap());
            let word = s(&clean[g(*x).0..g(*x).1]);
            if let Some(a) = again {
                if s(&clean[g(*a).0..g(*a).1]) != word {
                    continue;
                }
            }
            let operand = s(&clean[g(*y).0..g(*y).1]);
            if operand == word {
                continue;
            }
            sites.push((g(*x).0, m[1].unwrap(), word, operand));
        }
    }
    sites.sort();
    sites.dedup_by(|a, b| a.0 == b.0);
    let mut out = vec![];
    for (start, end, word, operand) in sites.into_iter().take(LIMIT) {
        let child = edit(source, &[(start, end, cs(&format!("{word} += -1 - {operand};")))]);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "decrement_sum_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(body: &str) -> Vec<String> {
        let src = format!("void f(s32 code, s32 *t) {{\n    s32 count;\n{body}    g(count);\n}}\n");
        variants(&cs(&src), &cs("f")).into_iter().map(|(_, c)| s(&c)).collect()
    }

    #[test]
    fn rewrites_each_spelling() {
        for body in [
            "    count = (count - 1) - code;\n",
            "    count = count - 1 - code;\n",
            "    count -= code + 1;\n",
            "    count -= 1 + code;\n",
        ] {
            let res = children(body);
            assert_eq!(res.len(), 1, "{body}: {res:?}");
            assert!(res[0].contains("    count += -1 - code;\n"), "{}", res[0]);
        }
        let res = children("    count -= t[code].n + 1;\n");
        assert!(res[0].contains("    count += -1 - t[code].n;\n"), "{}", res[0]);
    }

    #[test]
    fn leaves_other_sums() {
        assert!(children("    count = (other - 1) - code;\n").is_empty());
        assert!(children("    count -= code + 2;\n").is_empty());
        assert!(children("    count -= code * 2 + 1;\n").is_empty());
        assert!(children("    count += -1 - code;\n").is_empty());
        assert!(children("    p->count -= code + 1;\n").is_empty());
    }
}
