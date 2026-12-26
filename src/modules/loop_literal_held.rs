//! A literal a loop uses, held in a local that is set before the loop or at the top of the function: `k = 0x78; ... for (..) {
//! ... g(k); }`.
//!
//! Where every register is taken the local gets none, and reload writes the constant again at its use: the instructions are the
//! same, but there is one reload more. Thumb's reload hands out r0, r1 and r2 in turn over the whole function
//! (`last_spill_reg`), so a reload added anywhere before shifts each one after it. Rows that differ by such a turn, r0 for r1
//! for r2, are what this is for. Set at the top, a local lives longer, stands lower in the allocation order and stays spilled where
//! one set at the loop would take a register from another; both places are offered.
//!
//! `-v`, with `v` set to a literal in the same run of statements, is a literal too: the compiler folds it.
use super::integer_repair_support::{edit, integer, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, Edit};
use super::scoped_locals::{read, Locals};
use super::{cs, escape, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "loop_literal_held";
const LIMIT: usize = 48;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_literal_held",
    families: &["loop_literal_held"],
    needs: &["source", "name"],
    order: 187,
    lanes: &["beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

/// (where a statement goes in before it, its end) of each loop, the ones a `goto` back to a label makes too.
fn loops(l: &Locals) -> Vec<(usize, usize)> {
    let clean = &l.part.clean;
    let mut out = vec![];
    for m in finditer(&re(r"(?<=[;{}])\s*(?:(for|while)\s*\(|do\s*\{)"), clean, l.part.opening, l.part.end) {
        let at = (m[0].unwrap()..m[1].unwrap()).find(|&k| !py_isspace(clean[k])).unwrap();
        let head = m[1].unwrap() - 1;
        let end = if m[2].is_some() {
            let Some(past) = close_paren(clean, head) else { continue };
            let next = (past..clean.len()).find(|&k| !py_isspace(clean[k])).unwrap_or(past);
            match clean.get(next) {
                Some('{') => close(clean, next, '{', '}'),
                Some(';') => None, // the tail of a `do`, or a loop with nothing in it
                _ => (next..clean.len()).find(|&k| clean[k] == ';'),
            }
        } else {
            // a one-shot loop is no loop
            close(clean, head, '{', '}').filter(|&e| re(r"\s*while\s*\(\s*0\s*\)").match_at(clean, e).is_none())
        };
        if let Some(end) = end {
            out.push((at, end));
        }
    }
    for m in finditer(&re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*:(?!:)")), clean, l.part.opening, l.part.end) {
        let word = &clean[m[2].unwrap()..m[3].unwrap()];
        if word == cs("default").as_slice() {
            continue;
        }
        let back = re(&format!(r"\bgoto\s+{}\s*;", escape(word).iter().collect::<String>()));
        if let Some(j) = finditer(&back, clean, m[1].unwrap(), l.part.end).last() {
            out.push((m[2].unwrap(), j[1].unwrap()));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(l) = read(source, name) else { return vec![] };
    let clean = &l.part.clean;
    let loops = loops(&l);
    if loops.is_empty() {
        return vec![];
    }
    let declared = |at: usize| l.vars.iter().any(|v| !v.param && v.statement.0 <= at && at < v.statement.1);
    // the first place a statement can stand
    let mut top = l.part.opening + 1;
    while let Some(v) = l.vars.iter().find(|v| !v.param && clean[top..].iter().position(|c| !py_isspace(*c)).map(|k| top + k) == Some(v.statement.0)) {
        top = v.statement.1;
    }
    let fresh = (1..).map(|k| format!("literal_{k}")).find(|n| re(&format!(r"\b{n}\b")).search(clean, 0).is_none()).unwrap();
    let mut found: Vec<(usize, usize, i128, String)> = vec![];
    for m in finditer(&re(&format!(r"(?<![\w.])(?:(?<=[=(,])\s*-\s*)?{NUMBER}(?![\w.])")), clean, l.part.opening, l.part.end) {
        let (from, to) = ((m[0].unwrap()..m[1].unwrap()).find(|&k| !py_isspace(clean[k])).unwrap(), m[1].unwrap());
        if let Some(n) = integer(&clean[from..to]) {
            found.push((from, to, n, clean[from..to].iter().filter(|c| !py_isspace(**c)).collect()));
        }
    }
    let set = re(&format!(r"({IDENT})\s*=\s*({NUMBER})\s*;"));
    for m in finditer(&re(&format!(r"(?<=[=(,])\s*-\s*({IDENT})\s*(?=[;,)])")), clean, l.part.opening, l.part.end) {
        let (at, word) = (m[0].unwrap(), &clean[m[2].unwrap()..m[3].unwrap()]);
        let Some(k) = l.known(word, at) else { continue };
        // the literal was given in this run of statements, and nothing set the local since
        let run = (l.part.opening..at).rev().find(|&k| matches!(clean[k], '{' | '}')).unwrap_or(l.part.opening);
        let given = finditer(&set, clean, run, at).into_iter().filter(|s| l.known(&clean[s[2].unwrap()..s[3].unwrap()], s[0].unwrap()) == Some(k)).last();
        let Some(given) = given else { continue };
        if l.steps.iter().any(|s| s.writes.contains(&k) && given[1].unwrap() <= s.span.0 && s.span.0 < at) || re(r":(?!:)").search(slice(clean, 0, at), given[1].unwrap()).is_some() {
            continue;
        }
        let digits: String = clean[given[4].unwrap()..given[5].unwrap()].iter().collect();
        let from = (at..m[1].unwrap()).find(|&k| clean[k] == '-').unwrap();
        found.push((from, m[3].unwrap(), -integer(&cs(&digits)).unwrap_or(0), format!("-{digits}")));
    }
    let mut out: Vec<(usize, Text)> = vec![];
    for (from, to, value, text) in found {
        // the outermost loop it is in; a head's own numbers count as in it
        let Some(&(at, _)) = loops.iter().filter(|r| r.0 <= from && from < r.1).min_by_key(|r| r.0) else { continue };
        let before = (0..from).rev().find(|&k| !py_isspace(clean[k])).map_or(' ', |k| clean[k]);
        let label = re(r"\bcase\s*\Z").search(slice(clean, 0, from), from.saturating_sub(8)).is_some();
        if declared(from) || label || before == '[' && value < 8 || !(-0x8000_0000..=0xFFFF_FFFF).contains(&value) {
            continue;
        }
        let kind = if value > 0x7FFF_FFFF { "u32" } else { "s32" };
        // a small number costs nothing to write again; the ones a reload has to make come first
        let small = 2 * matches!(value, -1..=2) as usize + (value > 255 || value < -255) as usize;
        for (rank, place) in [(small, at), (small + 1, top)] {
            if rank > small && place == at {
                continue;
            }
            let edits: Vec<Edit> = vec![
                (l.part.opening + 1, l.part.opening + 1, cs(&format!("\n    {kind} {fresh};"))),
                (place, place, cs(&format!("{}{fresh} = {text};{}", if place == top { "\n    " } else { "" }, if place == top { "" } else { "\n    " }))),
                (from, to, cs(&fresh)),
            ];
            out.push((rank, edit(source, &edits)));
        }
    }
    out.sort_by_key(|o| o.0);
    out.into_iter().take(LIMIT).map(|o| (cs(FAMILY), o.1)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_literal_held.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|t| t.1.into_iter().collect()).collect()
    }

    #[test]
    fn a_goto_loops_literal_is_set_before_the_label_or_at_the_top() {
        let out = all("void f(s32 n) {\n    s32 k;\n    g(4);\nagain:\n    k = 0x78;\n    g(k);\n    if (--n) goto again;\n}\n");
        assert!(out.iter().any(|t| t.contains("g(4);\nliteral_1 = 0x78;\n    again:\n    k = literal_1;")), "{out:#?}");
        assert!(out.iter().any(|t| t.contains("s32 k;\n    literal_1 = 0x78;\n    g(4);\nagain:")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains("g(literal_1)")), "outside the loop");
    }

    #[test]
    fn a_negated_local_with_a_known_number_is_that_number() {
        let out = all("void f(s32 n) {\n    s32 k;\n    while (n) {\n        k = 0x78;\n        g(n);\n        n = h(-k);\n        k = g(n);\n        h(-k);\n    }\n}\n");
        assert!(out.iter().any(|t| t.contains("literal_1 = -0x78;\n    while (n)") && t.contains("n = h(literal_1);")), "{out:#?}");
        assert!(!out.iter().any(|t| t.contains("h(literal_1);\n    }")), "{out:#?}");
    }

    #[test]
    fn a_function_without_a_loop_gets_nothing() {
        assert!(all("void f(void) {\n    do { g(9); } while (0);\n}\n").is_empty());
    }
}
