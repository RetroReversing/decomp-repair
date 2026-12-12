//! Rust-only repair: a counter's step staged through a temporary, written as the post-increment it came from.
//!
//! ```text
//! D_801DDC38 = D_80092358 + 0x72;           D_801DDC38 = D_80092358++ + 0x72;
//! t = D_80092358 + 1;                 ->    if (D_80092358 == 5) {
//! D_80092358 = t;
//! if (t == 5) {
//! ```
//!
//! m2c writes the step through the temporary that held `G + 1`, and the compare then reads the temporary. GCC 2.7.2
//! keeps the incremented value in one register for the store and the compare either way, but the order of the three
//! insns differs: with the post-increment the old value is loaded once, the use `G + K` is computed from it before the
//! `addiu`, and the store of the use comes before the counter's store, as in the target. On a 686-instruction N64
//! collision loop (SN GCC 2.7.2, `-O2`) the post-increment took 105 to 65 (the two stores and the `lui`s swapped), and
//! 475 to 65 after `do_while_goto_loop`.
//! The flag form a search leaves behind (`f = t != N; if (!f)`) and a `do { G = t; } while (0);` fence around the store
//! are read too.
//!
//! Offered when the temporary (and the flag) is dead after the site (its next mention writes it), and the use's destination and its
//! addend do not mention the counter. The counter step alone (`G++;` after the use) is offered second.

use super::integer_repair_support::{edit, view_with_defines, IDENT, NUMBER};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "counter_post_increment_store",
    families: &["counter_post_increment_store"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: true,
    sdk: false,
};

const FAMILY: &str = "counter_post_increment_store";
const LIMIT: usize = 16;

type Text = Vec<char>;

fn words(t: &[char], w: &str) -> usize {
    re(&format!(r"(?<![\w.>]){w}\b")).find_all(t).len()
}

fn negated(op: &str) -> &'static str {
    if op == "==" { "!=" } else { "==" }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((part, _defines)) = view_with_defines(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.min(clean.len()));
    let pattern = re(&format!(
        concat!(
            r"(?<=[;{{}}])(?P<lead>[ \t]*\n?[ \t]*)(?P<x>[^;{{}}=]+?)\s*=(?!=)\s*(?P<g>{i})\s*\+\s*(?P<k>[^;{{}}]+?)\s*;",
            r"\s*(?P<t>{i})\s*=(?!=)\s*(?P=g)\s*\+\s*1\s*;",
            r"\s*(?:do\s*\{{\s*(?P=g)\s*=(?!=)\s*(?P=t)\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;|(?P=g)\s*=(?!=)\s*(?P=t)\s*;)",
            r"\s*(?:(?P<f>{i})\s*=(?!=)\s*(?P=t)\s*(?P<op1>==|!=)\s*(?P<n1>{n})\s*;\s*if\s*\(\s*(?P<neg>!?)\s*(?P=f)\s*\)",
            r"|if\s*\(\s*(?P=t)\s*(?P<op2>==|!=)\s*(?P<n2>{n})\s*\))"
        ),
        i = IDENT,
        n = NUMBER
    ));
    let names = &pattern.names;
    let g = |m: &Vec<Option<usize>>, k: &str| -> Option<String> {
        let i = names[k];
        Some(clean[m[2 * i]?..m[2 * i + 1]?].iter().collect())
    };
    let mut out: Vec<Text> = vec![];
    for m in finditer(&pattern, clean, lo, hi) {
        let (Some(x), Some(counter), Some(k), Some(t)) = (g(&m, "x"), g(&m, "g"), g(&m, "k"), g(&m, "t")) else { continue };
        let x = x.trim().to_string();
        let mentions = |text: &str, w: &str| words(&text.chars().collect::<Vec<_>>(), w) > 0;
        if mentions(&x, &counter) || mentions(&k, &counter) || mentions(&x, &t) || mentions(&k, &t) {
            continue;
        }
        let matched: Vec<char> = clean[m[0].unwrap()..m[1].unwrap()].to_vec();
        let (op, n) = match (g(&m, "op2"), g(&m, "n2"), g(&m, "op1"), g(&m, "n1")) {
            (Some(op), Some(n), _, _) => (op, n),
            (_, _, Some(op), Some(n)) => {
                let negate = g(&m, "neg").is_some_and(|s| s == "!");
                (if negate { negated(&op).to_string() } else { op }, n)
            }
            _ => continue,
        };
        // The temporary and the flag must be dead after the site: their next mention (a search reuses one local for
        // several webs, as m2c's `temp_s3` was here) is a plain write, or there is none.
        // A read past the end of the block holding the site is taken to be another arm's (the case that motivated
        // this read `temp_s3` again in the `else` of an enclosing test); the judge decides.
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
        let dead = |w: &str| match re(&format!(r"(?<![\w.>]){w}\b")).search(&clean[..block_end], end) {
            None => true,
            Some(n) => re(r"\s*=(?!=)").match_at(&clean[..hi], n[1].unwrap()).is_some(),
        };
        if !dead(&t) || g(&m, "f").is_some_and(|f| !dead(&f)) {
            continue;
        }
        let mut x_start = m[2 * names["x"]].unwrap();
        while clean[x_start].is_whitespace() {
            x_start += 1;
        }
        let line_start = clean[..x_start].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
        let indent: String = clean[line_start..x_start].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        let end = m[1].unwrap();
        let condition = format!("if ({counter} {op} {n})");
        let fused = format!("{x} = {counter}++ + {k};\n{indent}{condition}");
        let stepped = format!("{x} = {counter} + {k};\n{indent}{counter}++;\n{indent}{condition}");
        for text in [fused, stepped] {
            let edits: Vec<Edit> = vec![(x_start, end, cs(&text))];
            out.push(edit(source, &edits));
        }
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
        "counter_post_increment_store.variants" => {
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

    const PLAIN: &str = "void f(void) {\n    s32 t;\n\n    if (D_801E1E88 == 0) {\n        D_801DDC38 = D_80092358 + 0x72;\n        t = D_80092358 + 1;\n        D_80092358 = t;\n        if (t == 5) {\n            D_80092358 = 0;\n        }\n    }\n}\n";

    #[test]
    fn writes_the_step_as_a_post_increment() {
        let k = kids(PLAIN);
        assert!(k[0].contains("        D_801DDC38 = D_80092358++ + 0x72;\n        if (D_80092358 == 5) {\n"), "{k:#?}");
        assert!(k[1].contains("        D_801DDC38 = D_80092358 + 0x72;\n        D_80092358++;\n        if (D_80092358 == 5) {\n"), "{k:#?}");
    }

    #[test]
    fn reads_the_flag_and_fence_a_search_left() {
        let staged = PLAIN.replace(
            "        D_80092358 = t;\n        if (t == 5) {\n",
            "        do { D_80092358 = t; } while (0);c = t != 5; \n        if (!c) {\n",
        ).replace("    s32 t;\n", "    s32 t;\n    s32 c;\n");
        let k = kids(&staged);
        assert!(k.iter().any(|t| t.contains("D_801DDC38 = D_80092358++ + 0x72;\n        if (D_80092358 == 5) {")), "{k:#?}");
    }

    #[test]
    fn leaves_a_temporary_read_later() {
        let later = PLAIN.replace("            D_80092358 = 0;\n", "            D_80092358 = 0;\n            g(t);\n");
        assert!(kids(&later).is_empty(), "{:#?}", kids(&later));
        // a local reused for a later web is dead at the site
        let reused = PLAIN.replace("            D_80092358 = 0;\n", "            D_80092358 = 0;\n            t = g(0);\n            g(t);\n");
        assert_eq!(kids(&reused).len(), 2, "{:#?}", kids(&reused));
    }
}
