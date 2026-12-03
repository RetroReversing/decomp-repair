//! Rust-only repair: `v[k] = -v[k];` written through a second pointer to the same array, so the store before it stays.
//!
//! ```text
//! rotation[2] -= 180.0f;                           rotation[1] -= 180.0f;
//! rotation[1] -= 180.0f;                           rotation[2] -= 180.0f;
//! rotation[1] = -rotation[1];             ->       { f32 *r = rotation; r[1] = -rotation[1]; }
//! ```
//!
//! An element stored and then negated in place is one value to the compiler: the first store is overwritten by the
//! negation of what it stored, so the load, the `neg.s` and the one surviving store replace both. The target keeps both
//! stores (the game's code negated through another name for the array, which the compiler cannot prove equal), with
//! the store of the neighbouring element in front of the pair. In a 2,000-instruction N64 model drawer (SN GCC 2.8.1,
//! `-O2`) the pointer write and the neighbours in the target's order were 180 points closer.
//!
//! Offered for a statement `v[k] = -v[k];` whose array (a local `T v[N];` or a parameter `T *v`) has a store to `v[k]`
//! among the three lines before it: the negation written `{ T *r = v; r[k] = -v[k]; }`; and, when the two lines
//! before it store two different elements of `v` (`v[j] op= x; v[k] op= y;`), one more child with them swapped.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "negation_store_through_alias",
    families: &["negation_store_through_alias"],
    needs: &["source", "name"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "negation_store_through_alias";
const LIMIT: usize = 6;
const INDEX: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

/// The start of the line before the one starting at `at`, no earlier than `lo`.
fn prev_line(clean: &[char], at: usize, lo: usize) -> Option<usize> {
    if at <= lo + 1 {
        return None;
    }
    let end = at - 1;
    Some(clean[lo..end].iter().rposition(|&c| c == '\n').map_or(lo, |q| lo + q + 1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let neg = re_m(&format!(r"^([ \t]*)({IDENT})\s*\[\s*({INDEX})\s*\]\s*=\s*-\s*\2\s*\[\s*\3\s*\]\s*;[ \t]*\n"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&neg, clean, lo, hi) {
        let (a, b) = span(&m, 0);
        let indent = s(group(clean, &m, 1));
        let var = s(group(clean, &m, 2));
        let k = s(group(clean, &m, 3));
        let v = esc(&var);
        // the element's type: a local array or a pointer parameter
        let local = re_m(&format!(r"^[ \t]*((?:unsigned\s+)?{IDENT})\s+{v}\s*\[[^\]]*\]\s*;"));
        let param = re(&format!(r"\(\s*[^)]*?\b((?:unsigned\s+)?{IDENT})\s*\*\s*{v}\s*[,)]|,\s*((?:unsigned\s+)?{IDENT})\s*\*\s*{v}\s*[,)]"));
        let ty = if let Some(d) = local.search(clean, part.opening) {
            s(group(clean, &d, 1))
        } else if let Some(d) = param.search(clean, 0).filter(|d| d[0].unwrap() < part.opening) {
            match (d[2].is_some(), d[4].is_some()) {
                (true, _) => s(group(clean, &d, 1)),
                (_, true) => s(group(clean, &d, 2)),
                _ => continue,
            }
        } else {
            continue;
        };
        // a store to the element in one of the three lines before
        let mut lines: Vec<(usize, usize)> = vec![];
        let mut at = a;
        while lines.len() < 3 {
            let Some(ls) = prev_line(clean, at, lo) else { break };
            lines.push((ls, at));
            at = ls;
        }
        let store_k = re_m(&format!(r"^[ \t]*{v}\s*\[\s*{}\s*\]\s*(?:[-+*/]|<<|>>|[|&^])?=(?!=)", esc(&k)));
        if !lines.iter().any(|&(x, y)| store_k.match_at(&clean[..y], x).is_some()) {
            continue;
        }
        let alias = if re(r"\br\b").search(&clean[lo..hi], 0).is_none() { "r" } else { "r_alias" };
        let block = cs(&format!(
            "{indent}{{\n{indent}    {ty} *{alias} = {var};\n{indent}    {alias}[{k}] = -{var}[{k}];\n{indent}}}\n"
        ));
        let mut edits: Vec<Edit> = vec![(a, b, block.clone())];
        let plain = edit(source, &edits);
        out.push((cs(FAMILY), plain));
        // the two stores before it in the other order
        if lines.len() >= 2 {
            let any_store = re_m(&format!(r"^([ \t]*){v}\s*\[\s*({INDEX})\s*\]\s*(?:[-+*/]|<<|>>|[|&^])?=(?!=)[^;]*;[ \t]*\n"));
            let (n1, n2) = (lines[1], lines[0]); // n1 above n2
            let first = any_store.match_at(&clean[..n1.1], n1.0);
            let second = any_store.match_at(&clean[..n2.1], n2.0);
            if let (Some(f), Some(g)) = (first, second) {
                if s(group(clean, &f, 2)) != s(group(clean, &g, 2)) && g[1] == Some(n2.1) && f[1] == Some(n1.1) {
                    let upper = s(&source[n1.0..n1.1]);
                    let lower = s(&source[n2.0..n2.1]);
                    edits.push((n1.0, n2.1, cs(&format!("{lower}{upper}"))));
                    out.push((cs(FAMILY), edit(source, &edits)));
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "negation_store_through_alias.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    f32 rotation[3];\n    if (x) {\n        rotation[0] -= 90.0f;\n        rotation[2] -= 180.0f;\n        rotation[1] -= 180.0f;\n        rotation[1] = -rotation[1];\n        g();\n    }\n}\n";

    #[test]
    fn writes_the_negation_through_a_pointer() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2);
        let t = s(&res[0].1);
        assert!(t.contains("        {\n            f32 *r = rotation;\n            r[1] = -rotation[1];\n        }\n        g();"), "{t}");
        assert!(t.contains("rotation[2] -= 180.0f;\n        rotation[1] -= 180.0f;\n"), "{t}");
    }

    #[test]
    fn also_offers_the_neighbour_store_first() {
        let res = variants(&cs(SRC), &cs("f"));
        let t = s(&res[1].1);
        assert!(t.contains("rotation[0] -= 90.0f;\n        rotation[1] -= 180.0f;\n        rotation[2] -= 180.0f;\n        {\n"), "{t}");
    }

    #[test]
    fn needs_a_store_to_the_element_before() {
        let src = SRC.replace("rotation[1] -= 180.0f;", "g(2);");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn reads_a_pointer_parameter() {
        let src = "void f(f32 *rot) {\n    rot[1] += 1.0f;\n    rot[1] = -rot[1];\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(s(&res[0].1).contains("f32 *r = rot;"));
    }
}
