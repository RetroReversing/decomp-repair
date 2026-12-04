//! Rust-only repair: a clamped copy (or a clamped local) used once, written as the conditional expression at its use.
//!
//! ```text
//! aa = a; if (aa < 0) aa = 0;                      w0 = F6 | (((a > 0 ? a : 0) & 0x3FF) << 14)
//! bb = b; if (bb < 0) bb = 0;               ->          | (((b > 0 ? b : 0) & 0x3FF) << 2);
//! w0 = F6 | ((aa & 0x3FF) << 14)
//!         | ((bb & 0x3FF) << 2);
//! ```
//!
//! Where the game wrote `MAX(a, 0)` as a macro, the compare and the select sit inside the expression; the if-statement
//! form puts a branch (and a block boundary) between the loads of the operands, so the scheduler cannot move the
//! shifts and the `or` between the compares, and the allocator sees a separate pseudo for each clamped value. On a
//! 2,000-instruction N64 model drawer (SN GCC 2.8.1, `-O2`) the four rectangle coordinates of a fill-rectangle command,
//! clamped as locals and then written as `(a > 0 ? a : 0)` in the command word, were 850 points closer.
//!
//! Offered for `c = e; if (c < K) c = K;` (or `>`; `e` a plain name or member path, the statement on one line or two) and
//! for the in-place `if (x < K) x = K;`, when the clamped name is mentioned exactly once after it within the next
//! four lines and nothing between writes `e`: the use becomes `(e > K ? e : K)` (`(e < K ? e : K)` for `>`), the
//! clamp statement goes, and so does the copy's declaration. One child with every clamp of the function together, then
//! one for each alone.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_local_ternary_inline",
    families: &["clamp_local_ternary_inline"],
    needs: &["source", "name"],
    order: 70,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "clamp_local_ternary_inline";
const LIMIT: usize = 6;
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|[0-9]+)[uU]?";

type Text = Vec<char>;

struct Plan {
    name: String,
    edits: Vec<Edit>,
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

fn root(path: &str) -> String {
    path.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let path = r"[A-Za-z_][\w]*(?:(?:\.|->)[A-Za-z_]\w*|\[[\w]+\])*";
    let copy = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=\s*({path})\s*;[ \t]*(?:\n[ \t]*)?if\s*\(\s*\2\s*(<|>)\s*({NUMBER})\s*\)\s*(?:\{{\s*)?\2\s*=\s*\5\s*;\s*(?:\}}\s*)?\n"
    ));
    let place = re_m(&format!(
        r"^([ \t]*)if\s*\(\s*({IDENT})\s*(<|>)\s*({NUMBER})\s*\)\s*(?:\{{\s*)?\2\s*=\s*\4\s*;\s*(?:\}}\s*)?\n"
    ));
    let mut plans: Vec<Plan> = vec![];
    let mut taken: Vec<(usize, usize)> = vec![];
    // (statement span, clamped name, expression, op, bound)
    let mut found: Vec<((usize, usize), String, String, String, String)> = vec![];
    for m in finditer(&copy, clean, lo, hi) {
        found.push((span(&m, 0), s(group(clean, &m, 2)), s(group(clean, &m, 3)), s(group(clean, &m, 4)), s(group(clean, &m, 5))));
    }
    for m in finditer(&place, clean, lo, hi) {
        let var = s(group(clean, &m, 2));
        found.push((span(&m, 0), var.clone(), var, s(group(clean, &m, 3)), s(group(clean, &m, 4))));
    }
    found.sort_by_key(|f| f.0);
    for ((a, b), var, expr, op, bound) in found {
        let v = esc(&var);
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        let after: Vec<(usize, usize)> = finditer(&mention, clean, b, hi).iter().map(|m| span(m, 0)).collect();
        if after.len() != 1 {
            continue;
        }
        let use_at = after[0];
        // within the next four lines, and `expr` not written on the way
        let reach = clean[b..use_at.0].iter().filter(|&&c| c == '\n').count();
        if reach > 4 {
            continue;
        }
        let between = &clean[b..use_at.0];
        let r = esc(&root(&expr));
        let writes = re(&format!(r"(?<![\w.>]){r}\b[^;=]*?(?:=(?!=)|\+=|-=|\+\+|--)"));
        if writes.search(between, 0).is_some() {
            continue;
        }
        let before = finditer(&mention, clean, lo, a).len();
        let decl_ok = if var == expr { true } else { before <= 1 };
        if !decl_ok {
            continue;
        }
        let cmp = if op == "<" { ">" } else { "<" };
        let text = format!("({expr} {cmp} {bound} ? {expr} : {bound})");
        let mut edits: Vec<Edit> = vec![(a, b, vec![]), (use_at.0, use_at.1, cs(&text))];
        if var != expr {
            // the copy's declaration (`s32 aa, bb;` or `s32 aa;`) stays unless it is the only mention before
            edits.push((usize::MAX, usize::MAX, cs(&var)));
        }
        let spans = [(a, b), use_at];
        if taken.iter().any(|&(x, y)| spans.iter().any(|&(p, q)| p < y && x < q)) {
            continue;
        }
        taken.extend(spans);
        plans.push(Plan { name: var, edits });
    }
    let build = |chosen: &[&Plan]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        let mut dropped: Vec<&str> = vec![];
        for p in chosen {
            for e in &p.edits {
                if e.0 == usize::MAX {
                    dropped.push(&p.name);
                } else {
                    edits.push(e.clone());
                }
            }
        }
        // declarations `T a, b, c;` lose the dropped names
        let list = re(&format!(r"(?<=[;{{}}])([ \t]*\n?[ \t]*)((?:(?:unsigned|signed)\s+)?{IDENT}\s+)({IDENT}(?:\s*,\s*{IDENT})*)\s*;([ \t]?)"));
        for m in finditer(&list, clean, lo, hi) {
            let names: Vec<String> = s(group(clean, &m, 3)).split(',').map(|n| n.trim().to_string()).collect();
            if !names.iter().any(|n| dropped.contains(&n.as_str())) {
                continue;
            }
            let ty = s(group(clean, &m, 2));
            if matches!(ty.trim(), "return" | "goto" | "else" | "case") {
                continue;
            }
            let keep: Vec<&String> = names.iter().filter(|n| !dropped.contains(&n.as_str())).collect();
            let (x, y) = span(&m, 0);
            let lead = s(group(clean, &m, 1));
            let text = if keep.is_empty() {
                // the whole declaration; keep one space or newline of the lead so the neighbours stay apart
                if lead.contains('\n') { lead.clone() } else { String::new() }
            } else {
                format!("{lead}{ty}{};{}", keep.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(", "), s(group(clean, &m, 4)))
            };
            edits.push((x, y, cs(&text)));
        }
        edit(source, &edits)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    if plans.len() > 1 {
        let all: Vec<&Plan> = plans.iter().collect();
        out.push((cs(FAMILY), build(&all)));
    }
    for p in &plans {
        out.push((cs(FAMILY), build(&[p])));
    }
    out.retain(|(_, t)| t != source);
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_local_ternary_inline.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 a, s32 b) {\n    { s32 aa, bb; GfxCmd *_g = DL++;\n    aa = a; if (aa < 0) aa = 0;\n    bb = b; if (bb < 0) bb = 0;\n    _g->w0 = 0xF6000000 | ((aa & 0x3FF) << 14) | ((bb & 0x3FF) << 2); }\n}\n";

    #[test]
    fn writes_the_clamps_as_conditional_expressions() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3);
        let t = s(&res[0].1);
        assert!(t.contains("_g->w0 = 0xF6000000 | (((a > 0 ? a : 0) & 0x3FF) << 14) | (((b > 0 ? b : 0) & 0x3FF) << 2);"), "{t}");
        assert!(!t.contains("aa") && !t.contains("bb"), "{t}");
        assert!(t.contains("GfxCmd *_g = DL++;"), "{t}");
        let one = s(&res[1].1);
        assert!(one.contains("s32 bb;") && one.contains("bb = b; if (bb < 0) bb = 0;") && one.contains("(a > 0 ? a : 0)"), "{one}");
    }

    #[test]
    fn takes_the_in_place_clamp_and_an_upper_bound() {
        let src = "void f(s32 x) {\n    if (x > 255) {\n        x = 255;\n    }\n    g(x);\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        assert!(s(&res[0].1).contains("g((x < 255 ? x : 255));"), "{}", s(&res[0].1));
    }

    #[test]
    fn leaves_a_clamped_name_used_twice() {
        let src = SRC.replace("| ((bb & 0x3FF) << 2)", "| ((bb & 0x3FF) << 2) | bb");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| s(t).contains("bb = b;")));
    }

    #[test]
    fn leaves_an_operand_written_between() {
        let src = SRC.replace("    bb = b; if (bb < 0) bb = 0;\n", "    bb = b; if (bb < 0) bb = 0;\n    b = 5;\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| s(t).contains("bb = b;")));
    }
}
