//! Rust-only repair: a function-scope temporary that every block assigns first, declared in each block instead.
//!
//! ```text
//! GfxCmd *_g;                                       (gone)
//! s32 __repair_temp_v1_11_arm;                      (gone: mentioned nowhere)
//! { _g = DL++; _g->w0 = A; _g->w1 = B; }       ->   { GfxCmd *_g = DL++; _g->w0 = A; _g->w1 = B; }
//! { GfxCmd *_g = DL++; _g->w0 = C; }                { GfxCmd *_g = DL++; _g->w0 = C; }
//! ```
//!
//! One name declared at the top of the function and set at the head of several blocks is one pseudo for the allocator,
//! live across the function (its references are summed and its live range is the whole function), so it competes for a
//! saved register with the loop counters around it. The game's display-list macros declared the cursor inside each
//! command block (`{ Gfx *_g = gfx++; ... }`): a short-lived pseudo of its own per block, which gets a temporary
//! register. A 2,000-instruction N64 model drawer (SN GCC 2.8.1, `-O2`) with two blocks that still shared the
//! function-scope cursor of an earlier rewrite (the other forty declared their own) scored 940 points worse than
//! with all of them local; the same step dropped the declaration of a temporary nothing used.
//!
//! This is the other direction of `block_local_function_scope`. Offered for a function-scope `T name;` or `T *name;`
//! whose every mention is inside a block that starts `{ name = value;` (or inside a block that declares its own
//! `name`, which is left as it is), with no such block inside another one: each `{ name =` becomes `{ T *name =`, and
//! the function-scope declaration goes, together with any `__repair_` scaffolding local no statement mentions.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "function_local_block_decl",
    families: &["function_local_block_decl"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "function_local_block_decl";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    // function-scope declarations: lines at the top level of the body
    let decl_re = re_m(&format!(r"^([ \t]*)((?:(?:struct|union|const|volatile|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*({IDENT})\s*;[ \t]*\n"));
    let mut tops: Vec<(usize, usize, String, String, String)> = vec![]; // start, end, type, stars, name
    for m in finditer(&decl_re, clean, lo, hi) {
        let (a, b) = span(&m, 0);
        // top level: no unclosed `{` between the body's opening and the line
        let mut depth = 0i64;
        for &c in &clean[lo..a] {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
            }
        }
        if depth != 0 {
            continue;
        }
        let ty = s(group(clean, &m, 2));
        if matches!(ty.as_str(), "return" | "goto" | "else" | "case" | "break" | "continue") {
            continue;
        }
        tops.push((a, b, ty, s(group(clean, &m, 3)), s(group(clean, &m, 4))));
    }
    let mut found: Vec<(usize, Text)> = vec![];
    for (d_start, d_end, ty, stars, var) in &tops {
        let v = esc(var);
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        let hits: Vec<(usize, usize)> = finditer(&mention, clean, lo, hi).iter().map(|m| span(m, 0)).filter(|&(a, _)| a < *d_start || a >= *d_end).collect();
        if hits.is_empty() {
            continue;
        }
        // blocks that start by setting it, and the scopes of other declarations of the name (from the declaration to the
        // end of its innermost block: left as they are)
        let head = re(&format!(r"\{{\s*({v})\s*=(?!=)"));
        let own = re(&format!(r"(?<=[;{{}}])\s*(?:(?:struct|union|const|volatile|unsigned|signed)\s+)*{IDENT}\s*\**\s*{v}\s*(?:=(?!=)|;|,)"));
        let mut blocks: Vec<(usize, usize, bool)> = vec![]; // (open, past close, converts)
        for m in finditer(&head, clean, lo, hi) {
            let open = m[0].unwrap();
            let Some(end) = close(clean, open, '{', '}') else { continue };
            blocks.push((open, end, true));
        }
        for m in finditer(&own, clean, lo, hi) {
            let at = m[0].unwrap();
            if at >= *d_start && at < *d_end {
                continue;
            }
            let ty_word = s(&clean[at..m[1].unwrap()]);
            if ["return", "else", "case", "goto", "sizeof"].iter().any(|k| ty_word.trim_start().starts_with(k)) {
                continue;
            }
            let mut depth = 0i64;
            let mut open = None;
            for k in (lo..at).rev() {
                match clean[k] {
                    '}' => depth += 1,
                    '{' if depth == 0 => {
                        open = Some(k);
                        break;
                    }
                    '{' => depth -= 1,
                    _ => {}
                }
            }
            let Some(open) = open else { continue };
            if open < lo {
                continue;
            }
            let Some(end) = close(clean, open, '{', '}') else { continue };
            blocks.push((open, end, false));
        }
        let inside = |p: usize| blocks.iter().any(|&(o, e, _)| o < p && p < e);
        if hits.iter().any(|&(a, _)| !inside(a)) {
            continue;
        }
        let converting: Vec<&(usize, usize, bool)> = blocks.iter().filter(|b| b.2).collect();
        if converting.is_empty() {
            continue;
        }
        // a converting block inside any other block that mentions the name would hide the outer value
        let nested = converting.iter().any(|&&(o, e, _)| blocks.iter().any(|&(o2, e2, _)| (o2, e2) != (o, e) && o2 < o && e < e2));
        if nested {
            continue;
        }
        // a `goto` from outside to a label inside a converting block skips its declaration's value: the block would
        // read its own unset copy where it read the other block's (`var_v0 = ...; goto block_7;` into a second block)
        let entered = converting.iter().any(|&&(o, e, _)| {
            finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)\s*;"), clean, lo, hi).iter().any(|g| {
                let at = g[0].unwrap();
                let label = esc(&s(group(clean, g, 1)));
                !(o < at && at < e) && !finditer(&re(&format!(r"(?<![\w.>]){label}\s*:(?!:)")), clean, o, e).is_empty()
            })
        });
        if entered {
            continue;
        }
        let star = if stars.is_empty() { String::new() } else { format!("{stars}") };
        let declared = if star.is_empty() { format!("{ty} {var}") } else { format!("{ty} {star}{var}") };
        let mut edits: Vec<Edit> = vec![(*d_start, *d_end, vec![])];
        for &&(open, _, _) in &converting {
            let m = head.match_at(clean, open).unwrap();
            let (a, b) = span(&m, 1);
            let _ = b;
            // `{ name =` -> `{ T *name =`: only the name is replaced
            edits.push((a, a + var.chars().count(), cs(&declared)));
        }
        // other declared locals that no statement mentions
        for (o_start, o_end, _, _, other) in &tops {
            if other == var || !other.starts_with("__repair_") || (o_start, o_end) == (d_start, d_end) {
                continue;
            }
            let w = esc(other);
            let any = finditer(&re(&format!(r"(?<![\w.>]){w}\b")), clean, lo, hi).iter().any(|m| m[0].unwrap() < *o_start || m[0].unwrap() >= *o_end);
            if !any {
                edits.push((*o_start, *o_end, vec![]));
            }
        }
        let t = edit(source, &edits);
        if t != source {
            found.push((converting.len(), t));
        }
    }
    // the name set in the most blocks first
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(LIMIT).map(|(_, t)| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "function_local_block_decl.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    GfxCmd *_g;\n    s32 __repair_temp_arm;\n    s32 x;\n    x = 1;\n    { _g = DL++; _g->w0 = 1; _g->w1 = x; }\n    if (x) {\n        { GfxCmd *_g = DL++; _g->w0 = 2; }\n        { _g = DL++; _g->w0 = 3; }\n    }\n}\n";

    #[test]
    fn declares_the_cursor_in_each_block_and_drops_the___repair_temp_arm() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(!t.contains("GfxCmd *_g;\n") && !t.contains("__repair_temp_arm"), "{t}");
        assert!(t.contains("{ GfxCmd *_g = DL++; _g->w0 = 1; _g->w1 = x; }"), "{t}");
        assert!(t.contains("{ GfxCmd *_g = DL++; _g->w0 = 3; }"), "{t}");
        assert!(t.contains("    s32 x;\n"), "{t}");
    }

    #[test]
    fn leaves_a_name_read_outside_its_blocks() {
        let src = SRC.replace("    x = 1;\n", "    x = 1;\n    _g = 0;\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_block_inside_a_block_that_mentions_the_name() {
        let src = "void f(void) {\n    s32 t;\n    { t = 1; if (t) { t = 2; g(t); } h(t); }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn leaves_a_block_a_goto_enters() {
        let src = "void f(s32 a) {\n    s32 t;\n    if (a == 0) {\n        t = g();\n        goto join;\n    }\n    if (a == 1) {\n        t = g();\njoin:\n        h(t);\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        assert_eq!(variants(&cs(&src.replace("        goto join;\n", "        h(t);\n")), &cs("f")).len(), 1);
    }

    #[test]
    fn keeps_a_scalar_type_without_a_star() {
        let src = "void f(void) {\n    s32 t;\n    { t = a(); b(t); }\n    { t = c(); d(t); }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("{ s32 t = a(); b(t); }") && t.contains("{ s32 t = c(); d(t); }"), "{t}");
    }
}
