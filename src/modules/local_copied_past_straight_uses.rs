//! local_copied_past_straight_uses: after its last use in a straight run, a local is copied and the later blocks read
//! the copy (`use(p); if (x) { a(p); }` -> `use(p); q = p; if (x) { a(q); }`).
//!
//! In GCC 2.x a value live in one basic block is placed by local-alloc, before global.c, in the lowest free saved
//! register. A pointer used through a long run of calls and again inside later `if`s is one global pseudo and can lose
//! that register to another; cut at the block boundary, its first part is local and the copy coalesces, so no `move`
//! appears. A collision response scored 700 in register rows only and 0 with the copy (SN GCC 2.8.1).
//!
//! What keeps the meaning: the local is declared in the function, its address is never taken, and nothing writes it from
//! the copy on, so the copy holds the same value wherever it is read.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_copied_past_straight_uses",
    families: &["local_copied_past_straight_uses"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "local_copied_past_straight_uses";
const LIMIT: usize = 16;
/// Fewer straight statements with a call between the value's first mention and the cut leave nothing to gain.
const CALLS: usize = 2;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn hit(pattern: &str, text: &str) -> bool {
    re(pattern).search(&cs(text), 0).is_some()
}

/// A statement with no block, branch, label or jump.
fn straight(text: &str) -> bool {
    !text.contains('{') && !hit(r"\b(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|asm|__asm__)\b|&&|\|\||\?", text)
}

/// `variants(source, name)`: one child per local and block where it can be cut.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    let Some(Some(mut blocks)) = brace_pairs(clean, part.opening as isize, part.end as isize) else { return vec![] };
    blocks.sort();
    let declaration = re(&format!(
        r"(?<![\w.>])(?P<type>(?:(?:unsigned|signed)\s+)?{IDENT})(?P<gap>[ \t]+|[ \t]*(?P<stars>\*+)[ \t]*)(?P<name>{IDENT})[ \t]*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for found in finditer(&declaration, clean, part.opening, part.end) {
        let span = |g: usize| super::pattern_repairs::span(&found, g);
        let (ts, te) = span(1);
        let kind = st(&clean[ts..te]);
        let (ns, ne) = span(4);
        let local = st(&clean[ns..ne]);
        let stars = st(super::pattern_repairs::group(clean, &found, 3));
        if matches!(kind.as_str(), "return" | "goto" | "f32" | "f64" | "float" | "double")
            || (stars.is_empty() && !matches!(kind.as_str(), "s32" | "u32" | "int" | "unsigned int"))
            || address_taken(body, &cs(&local))
        {
            continue;
        }
        let word = format!(r"(?<![\w.>]){}\b", st(&escape(&cs(&local))));
        // Declared once: a second declaration would be another variable.
        let declared = format!(r"(?:\b(?!return\b){IDENT}[\s*]+){}\s*(?:;|=(?!=)|,|\[)", st(&escape(&cs(&local))));
        if finditer(&re(&declared), clean, part.opening, part.end).len() != 1 {
            continue;
        }
        let written = format!(r"{word}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{word}");
        let mut fresh = format!("{local}_c");
        while hit(&format!(r"\b{fresh}\b"), &st(clean)) {
            fresh.push('c');
        }
        // The smallest block that holds the declaration.
        let Some(&(open, close)) = blocks.iter().filter(|b| b.0 < ns && ns < b.1).max_by_key(|b| b.0) else { continue };
        let Some(spans) = statements(clean, open as isize + 1, close as isize) else { continue };
        let texts: Vec<String> = spans.iter().map(|&(a, b)| st(&clean[a..b])).collect();
        let uses: Vec<usize> = (0..texts.len()).filter(|&n| hit(&word, &texts[n]) && !(spans[n].0 <= ns && ne <= spans[n].1)).collect();
        // The first statement with a block or branch that reads it, after a straight one that did.
        let Some(at) = uses.iter().position(|&n| !straight(&texts[n])) else { continue };
        if at == 0 {
            continue;
        }
        let last = uses[at - 1];
        let first = uses[0];
        let later = &uses[at..];
        if (first..=last).filter(|&n| hit(r"[\w\]]\s*\(", &texts[n])).count() < CALLS || (first..=last).any(|n| !straight(&texts[n])) {
            continue;
        }
        if texts[last + 1..].iter().any(|t| hit(&written, t)) {
            continue;
        }
        let end = spans[last].1;
        // entered past the copy, the later blocks would read a variable nothing set
        let labelled = r"(?:^|[;{}:)]|\belse\b)\s*(?!(?:case|default)\b)[A-Za-z_]\w*\s*:(?!:)";
        let switched = hit(r"\bswitch\s*\([^{};]*\)\s*$", &st(&clean[..open]));
        let rest = st(&clean[end..close]);
        // a label there is fine when every `goto` to it stands past the copy too
        let entered = re(labelled).find_all(&cs(&rest)).iter().any(|m| {
            let found: String = cs(&rest)[m[0].unwrap()..m[1].unwrap()].iter().collect();
            let label = found.trim_end_matches(':').trim_end().rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("").to_string();
            let jump = re(&format!(r"\bgoto\s+{label}\b"));
            let all = jump.find_all(clean).len();
            all != jump.find_all(&cs(&rest)).len()
        });
        if entered || switched && hit(r"\b(?:case|default)\b", &rest) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![];
        edits.push((found[1].unwrap(), found[1].unwrap(), cs(&format!(" {kind} {stars}{fresh};"))));
        edits.push((end, end, cs(&format!(" {fresh} = {local};"))));
        for &n in later {
            for m in finditer(&re(&word), clean, spans[n].0, spans[n].1) {
                let (a, b) = super::pattern_repairs::span(&m, 0);
                edits.push((a, b, cs(&fresh)));
            }
        }
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_copied_past_straight_uses.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(u8 *a) {\n    u8 *p;\n    p = next(a);\n    one(p);\n    two(p);\n    if (a) {\n        three(p);\n    }\n}\n";

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn later_blocks_read_the_copy() {
        let k = kids(SRC);
        assert_eq!(k, vec!["void f(u8 *a) {\n    u8 *p; u8 *p_c;\n    p = next(a);\n    one(p);\n    two(p); p_c = p;\n    if (a) {\n        three(p_c);\n    }\n}\n".to_string()]);
    }

    #[test]
    fn left_alone() {
        assert!(kids(&SRC.replace("three(p);", "p = next(p);")).is_empty());
        assert!(kids(&SRC.replace("one(p);", "one(&p);")).is_empty());
        assert!(kids(&SRC.replace("    one(p);\n    two(p);\n", "")).is_empty());
        assert!(kids(&SRC.replace("    if (a) {\n        three(p);\n    }\n", "    three(p);\n")).is_empty());
    }


    #[test]
    fn a_way_in_past_the_copy_declines() {
        let run = |src: &str| variants(&super::super::cs(src), &super::super::cs("f")).len();
        let plain = "void f(s32 x) {\n    s32 p;\n    if (x) goto L;\n    p = h();\n    use(p);\n    use(p);\n    if (x) {\n        a(p);\n    }\nL:\n    return;\n}\n";
        assert_eq!(run(&plain.replace("L:\n    return;\n", "")), 1);
        assert_eq!(run(&plain.replace("    if (x) {\n        a(p);\n    }\nL:\n", "L:\n    if (x) {\n        a(p);\n    }\n")), 0);
        let case = "void f(s32 x) {\n    s32 p;\n    switch (x) {\n    case 0:;\n        p = h();\n        use(p);\n        use(p);\n    case 1:\n        if (x) {\n            a(p);\n        }\n    }\n}\n";
        assert_eq!(run(case), 0);
        // a loop wholly past the copy is no way round it
        let looped = plain.replace("    if (x) goto L;\n", "").replace("    if (x) {\n        a(p);\n    }\nL:\n", "L:\n    if (x) {\n        a(p);\n        goto L;\n    }\n");
        assert_eq!(run(&looped), 1, "{looped}");
    }
}
