//! goto_store_weight_ladder: a store through a pointer inside a backward-goto loop (`L: ... *(p + 9) = v; ... if (c)
//! goto L;`), wrapped in one-shot scopes one to six deep.
//!
//! GCC 2.8.1 (SN64, `-G0 -mips3 -O2`) allocates a goto loop's pseudos by `floor_log2(refs) * refs / live`, refs weighted
//! by loop depth; a goto loop adds none, so the counter (many refs) outranks the store pointer and the two swap their
//! registers (`$v1`/`$a0`). Wrapping the store alone raises only the pointer and the stored value: a 52-instruction
//! string insertion needed five scopes (40 -> 0); four were not enough, so the depth is searched, not guessed.
//! `goto_load_weight` does the same for loads in a braced label block, at depths 2 to 4.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "goto_store_weight_ladder";
const LIMIT: usize = 60;
const DEPTHS: [usize; 6] = [1, 2, 3, 4, 5, 6];

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_store_weight_ladder",
    families: &["goto_store_weight_ladder"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#").search(body, 0).is_some() || re(r"\bdo\s*\{\s*do\b").search(body, 0).is_some() {
        return vec![];
    }
    let labels = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*:[ \t]*(?:\n|[^:\n])"));
    let store = re_m(&format!(
        r"^[ \t]*(?:\*[^;=\n{{}}]*|{IDENT}[ \t]*(?:\[[^;\n{{}}]*\]|->[ \t]*{IDENT}|\.[ \t]*{IDENT}))[ \t]*=[^=][^;{{}}]*;"
    ));
    let mut result = vec![];
    for label in finditer(&labels, clean, part.opening + 1, part.end) {
        let lname = group(clean, &label, 1);
        if lname == cs("case").as_slice() || lname == cs("default").as_slice() {
            continue;
        }
        let from = label[0].unwrap() + lname.len() + 1;
        let l_esc: String = escape(lname).iter().collect();
        let Some(jump) = re(&format!(r"\bgoto\s+{l_esc}\s*;")).search(slice(clean, from, part.end), 0) else { continue };
        let until = from + jump[0].unwrap();
        for m in finditer(&store, clean, from, until) {
            let start = m[0].unwrap();
            let stop = m[1].unwrap();
            let prefix = rstrip(slice(clean, part.opening, start));
            match prefix.last() {
                Some(&c) if ";{}:".contains(c) => {}
                _ => continue,
            }
            let stmt = slice(source, start, stop);
            let indent: Text = stmt.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let text = &stmt[indent.len()..];
            for depth in DEPTHS {
                let mut out = indent.clone();
                for _ in 0..depth {
                    out.extend("do { ".chars());
                }
                out.extend_from_slice(text);
                for _ in 0..depth {
                    out.extend(" } while (0);".chars());
                }
                result.push((cs(FAMILY), edit(source, &[(start, stop, out)])));
                if result.len() >= LIMIT {
                    return result;
                }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_store_weight_ladder.variants" => {
            if a.len() < 2 {
                return Some("ni".into());
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    const SOURCE: &str = "s32 f(s32 arg0, s32 arg2) {\n    s32 n;\n    s32 p;\n    u8 v;\n    n = g();\n    p = n + arg0;\nloop:\n    v = *(u8 *)(arg0 + n + 8);\n    n -= 1;\n    *(u8 *)(p + 9) = v;\n    p = n + arg0;\n    if (n >= arg2) goto loop;\n    return 1;\n}\n";

    #[test]
    fn wraps_the_loop_store_up_to_six_deep() {
        let out = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(out.len(), 6);
        let five: String = out[4].1.iter().collect();
        assert!(five.contains("    do { do { do { do { do { *(u8 *)(p + 9) = v; } while (0); } while (0); } while (0); } while (0); } while (0);\n"));
        assert!(five.contains("    p = n + arg0;\n    if (n >= arg2) goto loop;"));
    }

    #[test]
    fn ignores_stores_outside_a_backward_goto_loop() {
        let source = "void f(u8 *p) {\n    *(u8 *)(p + 9) = 1;\n    p[2] = 3;\n}\n";
        assert!(variants(&cs(source), &cs("f")).is_empty());
    }

    #[test]
    fn skips_a_source_already_laddered() {
        let source = SOURCE.replace("*(u8 *)(p + 9) = v;", "do { do { *(u8 *)(p + 9) = v; } while (0); } while (0);");
        assert!(variants(&cs(&source), &cs("f")).is_empty());
    }
}
