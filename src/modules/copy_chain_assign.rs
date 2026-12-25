//! A value assigned to one local and copied straight into another (`a = E; b = a;`), written as one chained
//! assignment (`b = a = E;`).
//!
//! GCC 2.7.2's cse rewrites `(set A expr) (set B A)` into `(set B expr) (set A B)` when B lives longer (cse.c, the
//! "(set REG0 REG1)" special case): the value is then computed in B's register and copied back. A chained assignment
//! goes through a temporary, so the swap no longer applies and the value stays computed in A, as an N64 racing
//! game's HUD function had it (three `subu $a3; move $s1, $a3` sites). m2c's two's-complement negation
//! `X + ((~(Y + K)) + 1)` in that expression also gives A extra sets that raise its allocation priority; the combined
//! child writes it as `a = X; { s32 h = Y; s32 w = h + K; b = a = a - w; }` (a separate `h` keeps the widened `Y`
//! for cse to share), which matched that function together with the chain.
use super::csource::{blank, find, unbraced_body};
use super::pattern_repairs::{close, finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "copy_chain_assign",
    families: &["copy_chain_assign", "copy_chain_negated_subtract"],
    needs: &["source", "name"],
    order: 420,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 12;
const IDENT: &str = r"[A-Za-z_]\w*";

struct Site {
    start: usize,
    end: usize,
    chain: String,
    negated: Option<String>,
}

fn word_in(text: &str, word: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after_i = at + word.len();
        let after = after_i >= b.len() || !(b[after_i].is_ascii_alphanumeric() || b[after_i] == b'_');
        if before && after {
            return true;
        }
        from = at + word.len();
    }
    false
}

fn sites(source: &[char], clean: &[char], open: usize, end: usize) -> Vec<Site> {
    let rx = re(&format!(
        r"(?P<a>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}=]+);\s*(?P<b>{IDENT})\s*=\s*(?P<a2>{IDENT})\s*;"
    ));
    let neg = re(&format!(
        r"(?P<x>{IDENT})\s*\+\s*\(\s*\(\s*~\s*\(\s*(?P<y>{IDENT})\s*\+\s*(?P<k>0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*\)\s*\+\s*1\s*\)"
    ));
    let mut out = vec![];
    for m in finditer(&rx, clean, open, end) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        // `a = e;` has to be a statement of its own. As the unbraced body of an `if` (`if (t < 0) t = -t; d = t;`) it would take
        // the copy under the test with it, and `*a = e;` or `s32 a = e;` is not an assignment to the local `a`.
        let own = match clean[..s].iter().rev().find(|c| !c.is_whitespace()) {
            Some(')') => !unbraced_body(clean, s),
            Some(c) => matches!(c, ';' | '{' | '}' | ':'),
            None => false,
        };
        if !own {
            continue;
        }
        let gi = |k: &str| rx.names[k];
        let a: String = group(clean, &m, gi("a")).iter().collect();
        let a2: String = group(clean, &m, gi("a2")).iter().collect();
        let b: String = group(clean, &m, gi("b")).iter().collect();
        let expr: String = group(source, &m, gi("e")).iter().collect::<String>().trim().to_string();
        if a != a2 || a == b || word_in(&expr, &b) || expr.contains(',') {
            continue;
        }
        let chain = format!("{b} = {a} = {expr};");
        let exprc: Vec<char> = expr.chars().collect();
        let negated = neg.match_at(&exprc, 0).filter(|n| n[1] == Some(exprc.len())).map(|n| {
            let g = |k: &str| group(&exprc, &n, neg.names[k]).iter().collect::<String>();
            format!("{a} = {}; {{ s32 h = {}; s32 w = h + {}; {b} = {a} = {a} - w; }}", g("x"), g("y"), g("k"))
        });
        out.push(Site { start: s, end: e, chain, negated });
    }
    out
}

fn apply(source: &[char], edits: &[(usize, usize, String)]) -> Vec<char> {
    let mut ordered: Vec<_> = edits.to_vec();
    ordered.sort_by_key(|e| e.0);
    let mut text = source.to_vec();
    for (s, e, t) in ordered.iter().rev() {
        text.splice(*s..*e, t.chars());
    }
    text
}

/// `variants(source, name)`: (family, child) pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(open) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, open, '{', '}') else { return vec![] };
    let found = sites(source, &clean, open, end);
    if found.is_empty() {
        return vec![];
    }
    let mut out: Vec<(&str, Vec<char>)> = vec![];
    if found.iter().any(|s| s.negated.is_some()) {
        let all: Vec<_> = found.iter().map(|s| (s.start, s.end, s.negated.clone().unwrap_or_else(|| s.chain.clone()))).collect();
        out.push(("copy_chain_negated_subtract", apply(source, &all)));
    }
    let all: Vec<_> = found.iter().map(|s| (s.start, s.end, s.chain.clone())).collect();
    out.push(("copy_chain_assign", apply(source, &all)));
    for s in &found {
        if let Some(n) = &s.negated {
            out.push(("copy_chain_negated_subtract", apply(source, &[(s.start, s.end, n.clone())])));
        }
        out.push(("copy_chain_assign", apply(source, &[(s.start, s.end, s.chain.clone())])));
    }
    let mut seen: Vec<Vec<char>> = vec![];
    let mut res = vec![];
    for (f, t) in out {
        if t != source && !seen.contains(&t) {
            seen.push(t.clone());
            res.push((cs(f), t));
        }
    }
    res.truncate(LIMIT);
    res
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_chain_assign.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (f.iter().collect(), t.iter().collect())).collect()
    }

    #[test]
    fn chains_a_copy_and_splits_a_negated_sum() {
        let src = "void f(void) {\n  s32 a; s32 b;\n  a = G + ((~(t + 0x20)) + 1);\n  b = a;\n  use(a, b);\n}\n";
        let out = kids(src);
        assert!(out.iter().any(|(f, t)| f == "copy_chain_negated_subtract"
            && t.contains("a = G; { s32 h = t; s32 w = h + 0x20; b = a = a - w; }")));
        assert!(out.iter().any(|(f, t)| f == "copy_chain_assign" && t.contains("b = a = G + ((~(t + 0x20)) + 1);")));
    }

    #[test]
    fn plain_copy_after_blank_lines_is_chained() {
        let out = kids("void f(void) {\n  x = G - 0x20;\n\n\n  y = x;\n  use(x, y);\n}\n");
        assert!(out.iter().any(|(_, t)| t.contains("y = x = G - 0x20;")));
    }

    #[test]
    fn an_unbraced_controlled_assignment_is_not_joined_to_the_copy_after_it() {
        for head in ["if (t < 0)", "if (g(t, (s32) p))", "if (t < 0) t = 1; else", "for (i = 0; i < 3; i++)", "while (g())"] {
            for value in ["-t", "G + ((~(k + 0x20)) + 1)"] {
                let line = format!("void f(void) {{\n    {head} t = {value};\n    d = t;\n    use(d);\n}}\n");
                assert!(kids(&line).is_empty(), "{line}");
                assert!(kids(&line.replace(&format!("{head} "), &format!("{head}\n        "))).is_empty(), "{line}");
            }
        }
        // in a block of its own, or after the whole `if`, both statements run together
        assert!(kids("void f(void) {\n    if (t < 0) { t = -t; d = t; }\n}\n").iter().any(|(_, t)| t.contains("{ d = t = -t; }")));
        assert!(kids("void f(void) {\n    if (t < 0) t = 1;\n    t = -t;\n    d = t;\n}\n").iter().any(|(_, t)| t.contains("\n    d = t = -t;\n")));
        assert!(kids("void f(void) {\n    TRACE(1)\n    t = -t;\n    d = t;\n}\n").iter().any(|(_, t)| t.contains("\n    d = t = -t;\n")));
    }

    #[test]
    fn only_an_assignment_to_the_local_itself_is_a_link() {
        assert!(kids("void f(s32 *t) {\n    *t = 3;\n    d = t;\n}\n").is_empty());
        assert!(kids("void f(void) {\n    s32 t = 3;\n    d = t;\n}\n").is_empty());
    }

    #[test]
    fn leaves_copies_that_read_the_destination() {
        assert!(kids("void f(void) {\n  x = y + 1;\n  y = x;\n}\n").is_empty());
        assert!(kids("void f(void) {\n  x = 1;\n  x = x;\n}\n").is_empty());
    }
}
