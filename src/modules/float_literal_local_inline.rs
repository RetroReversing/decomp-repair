//! Rust-only repair: a float local that only ever holds one literal, set by several whole statements on different paths
//! (`if (c) { var = 0.02; ... } else { ...; var = 0.02; }`), written as that literal wherever it is read, its
//! declaration and every store gone.
//!
//! m2c reads a `.rodata` double the target loads in each arm (`ldc1 $f2, %lo(D_8033F0B0)`, `%lo(D_8033F0C8)`, both
//! 0.02) as one local set on both paths; once `double_literal_global` has put the literal back, the local still takes
//! an 8-byte home in IDO 7.1's frame (`0x110` for the target's `0x108`), though it lives in `$f2`. Written as the
//! literal at each read, the frame is the target's. `constant_local_restore` does this for integer locals set once in a
//! straight run; a float local set on several paths needs every write to be the same literal, which is what this
//! checks. Case: an N64 flight game's part-tilt smoother (IDO 7.1 NCC -O2 -mips2, 153 instructions): with
//! `array_element_relay_fold` and `commuted_factor_sites`, 11 -> 0 (each alone 31, 8; the three are needed together).
//!
//! Rule capability considered: a rule site can rewrite one store or one read, but the literal is known only from the
//! stores, the reads come after them (a rule has no variable-length lookbehind to carry the value forward), and every
//! write must be checked to be the same literal before any read is touched: a count over the whole body, not a shape.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_literal_local_inline",
    families: &["float_literal_local_inline"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_literal_local_inline";
const LITERAL: &str = r"-?(?:\d+\.\d*|\.\d+|\d+)(?:[eE][-+]?\d+)?[fF]?";

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let body = &clean[from..to];
    let decl = re_m(&format!(r"^[ \t]*(?:f32|f64|float|double)[ \t]+({IDENT})[ \t]*;[ \t]*\r?\n"));
    let mut edits: Vec<Edit> = Vec::new();
    for d in decl.find_all(body) {
        let local = s(group(body, &d, 1));
        let (da, db) = span(&d, 0);
        let store = re_m(&format!(r"^[ \t]*{local}[ \t]*=(?!=)[ \t]*({LITERAL})[ \t]*;[ \t]*\r?\n"));
        let stores = store.find_all(body);
        if stores.is_empty() {
            continue;
        }
        let literal = s(group(body, &stores[0], 1));
        if stores.iter().any(|h| s(group(body, h, 1)) != literal) {
            continue;
        }
        let inside = |p: usize, spans: &[(usize, usize)]| spans.iter().any(|&(a, b)| a <= p && p < b);
        let store_spans: Vec<(usize, usize)> = stores.iter().map(|h| span(h, 0)).collect();
        // Every other mention is a plain read: no other write, no address, no member access.
        let mention = re(&format!(r"(?<![\w.>]){local}\b"));
        let write = re(r"^\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--|\[|\.|->)");
        let mut reads: Vec<(usize, usize)> = Vec::new();
        let mut ok = true;
        for h in mention.find_all(body) {
            let (a, b) = span(&h, 0);
            if (da..db).contains(&a) || inside(a, &store_spans) {
                continue;
            }
            let before: String = body[..a].iter().rev().take_while(|c| c.is_whitespace() || **c == '&' || **c == '+' || **c == '-').collect();
            if write.search(&body[b..], 0).is_some() || before.trim_start().starts_with('&') || before.contains("++") || before.contains("--") {
                ok = false;
                break;
            }
            reads.push((a, b));
        }
        if !ok || reads.is_empty() {
            continue;
        }
        edits.push((from + da, from + db, vec![]));
        for (a, b) in store_spans {
            edits.push((from + a, from + b, vec![]));
        }
        for (a, b) in reads {
            edits.push((from + a, from + b, cs(&literal)));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(cs(FAMILY), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_local_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn a_float_local_set_to_one_literal_on_both_paths_is_the_literal() {
        let src = "void f(f32 *a, s32 c) {\n    f64 var;\n    f32 x;\n\n    if (c) {\n        var = 0.02;\n        a[0] = a[0] * var;\n    } else {\n        a[1] = 1.0f;\n        var = 0.02;\n    }\n    x = a[2] + var;\n    a[3] = x - var;\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(f32 *a, s32 c) {\n    f32 x;\n\n    if (c) {\n        a[0] = a[0] * 0.02;\n    } else {\n        a[1] = 1.0f;\n    }\n    x = a[2] + 0.02;\n    a[3] = x - 0.02;\n}\n".to_string()]
        );
    }

    #[test]
    fn keeps_a_local_with_two_literals_or_another_write() {
        let two = "void f(f32 *a, s32 c) {\n    f64 var;\n    if (c) {\n        var = 0.02;\n    } else {\n        var = 0.5;\n    }\n    a[0] = var;\n}\n";
        assert!(run(two).is_empty());
        let other = "void f(f32 *a, s32 c) {\n    f64 var;\n    var = 0.02;\n    if (c) {\n        var += a[1];\n    }\n    a[0] = var;\n}\n";
        assert!(run(other).is_empty());
        let address = "void f(f32 *a) {\n    f32 var;\n    var = 2.0f;\n    g(&var);\n    a[0] = var;\n}\n";
        assert!(run(address).is_empty());
    }
}
