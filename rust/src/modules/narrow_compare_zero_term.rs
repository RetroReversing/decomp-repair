//! Rust-only repair: two source shapes that decide a long KMC GCC 2.7.2 function's registers, found by hand on an
//! N64 CPU car-steering update (1,384 instructions, `-O1 -fexpensive-optimizations -fforce-mem`, 120 -> 0).
//!
//! `narrow_compare_zero_term`: a branch-free `a == x || a == v` test where `v` is a `u16` (or `u8`) local that the
//! switch arms above load from a halfword field. The target kept `andi $a0, $s5, 0xffff` on `v` right before the
//! `xor`; ours dropped it because combine knows every set of `v` is a zero-extending load. GCC keeps the zero
//! extension when its result has a second use in the same block (combine cannot fold an insn whose result is still
//! needed), and a term that is always zero for the type, `|| (v >> 16)`, is such a use: CSE shares the extension, and
//! combine later folds the shift to zero and drops it, leaving the `andi` alone. Every other way of losing combine's
//! knowledge (a set the arms do not have, a value live at entry) also lets combine merge the arms' `lhu`/`lh` pair
//! into one load and a `move`, which the target does not have. The term never changes the test's value. It is
//! scaffolding the report must name (like `+ (t & 3)`), but no other spelling reaches the target's code.
//!
//! `negated_sum_split`: `x = -(A) + B;` written as `x = -(A); x += B;`. The two statements give `x` a second set, so
//! its reference count (and with it the global allocator's priority) rises: in the same function the opponent's
//! position (`opos = -(other->x594 * 100) + ...`) then took `$s2` before the opponent pointer took `$s3`, as the
//! target has them.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_compare_zero_term",
    families: &["narrow_compare_zero_term", "negated_sum_split"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const ZERO_TERM: &str = "narrow_compare_zero_term";
const SUM_SPLIT: &str = "negated_sum_split";
const MAX_OFFERS: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The shift that is always zero for a local of this narrow unsigned type, or `None` for any other type.
fn zero_shift(type_: &str) -> Option<u32> {
    let t: String = type_.split_whitespace().collect::<Vec<_>>().join(" ");
    match t.as_str() {
        "u16" | "unsigned short" | "unsigned short int" => Some(16),
        "u8" | "unsigned char" => Some(8),
        _ => None,
    }
}

/// The narrow unsigned locals declared once in the body, with the shift that zeroes each.
fn narrow_locals(body: &str) -> Vec<(String, u32)> {
    let decl = re(&format!(r"(?m)^[ \t]*((?:unsigned\s+(?:short(?:\s+int)?|char)|u16|u8))\s+({IDENT})\s*;"));
    let mut out: Vec<(String, u32)> = vec![];
    let body_chars = cs(body);
    for m in decl.find_all(&body_chars) {
        let type_ = s(&body_chars[m[2].unwrap()..m[3].unwrap()]);
        let name = s(&body_chars[m[4].unwrap()..m[5].unwrap()]);
        let Some(shift) = zero_shift(&type_) else { continue };
        let again = re(&format!(r"\b(?:{IDENT})\s+\**\s*{name}\s*[;=,\[]"));
        if again.find_all(&body_chars).len() != 1 {
            continue;
        }
        if !out.iter().any(|(n, _)| *n == name) {
            out.push((name, shift));
        }
    }
    out
}

/// The `||` operands at the top level of a condition (`None` when it has no top-level `||`).
fn or_operands(cond: &[char]) -> Option<Vec<String>> {
    let (mut depth, mut start, mut parts) = (0i64, 0usize, vec![]);
    let mut i = 0;
    while i < cond.len() {
        match cond[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '&' if depth == 0 && cond.get(i + 1) == Some(&'&') => return None,
            '?' if depth == 0 => return None,
            '|' if depth == 0 && cond.get(i + 1) == Some(&'|') => {
                parts.push(s(&cond[start..i]));
                start = i + 2;
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if parts.is_empty() {
        return None;
    }
    parts.push(s(&cond[start..]));
    Some(parts)
}

fn zero_terms(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let locals = narrow_locals(&s(part.body()));
    if locals.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for m in finditer(&re(r"\b(?:if|while)\s*\("), clean, part.opening, part.end) {
        let open = m[1].unwrap() - 1;
        // `close_paren` answers the position just past the `)`
        let Some(after) = close_paren(clean, open) else { continue };
        let close = after - 1;
        let cond = &clean[open + 1..close];
        let Some(parts) = or_operands(cond) else { continue };
        for (local, shift) in &locals {
            let already = re(&format!(r"\b{local}\s*>>"));
            if already.search(&cs(&s(cond)), 0).is_some() {
                continue;
            }
            let compared = re(&format!(r"\A\s*(?:{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*\s*==\s*{local}|{local}\s*==\s*{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*)\s*\Z"));
            if !parts.iter().any(|p| compared.search(&cs(p), 0).is_some()) {
                continue;
            }
            let term = cs(&format!(" || ({local} >> {shift})"));
            let cand = edit(source, &[(close, close, term)]);
            if cand != source {
                out.push(cand);
            }
            if out.len() >= MAX_OFFERS {
                return out;
            }
        }
    }
    out
}

fn sum_splits(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let stmt = re(&format!(r"(?m)^([ \t]*)({IDENT})[ \t]*=[ \t]*-[ \t]*\("));
    let mut out = vec![];
    for m in finditer(&stmt, clean, part.opening + 1, part.end) {
        let indent = s(&clean[m[2].unwrap()..m[3].unwrap()]);
        let var = s(&clean[m[4].unwrap()..m[5].unwrap()]);
        let open = m[1].unwrap() - 1;
        let Some(rest_from) = close_paren(clean, open) else { continue };
        let Some(semi) = (rest_from..part.end).find(|&i| clean[i] == ';') else { continue };
        let rest = s(&clean[rest_from..semi]);
        let trimmed = rest.trim_start();
        let Some(added) = trimmed.strip_prefix('+') else { continue };
        let added = added.trim();
        if added.is_empty() || re(&format!(r"\b{var}\b")).search(&cs(added), 0).is_some() {
            continue;
        }
        // one top-level term: no other `+`, `-`, `?`, `,` or comparison outside brackets
        let mut depth = 0i64;
        let mut simple = true;
        for c in added.chars() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '+' | '-' | '?' | ',' | '<' | '>' | '=' | '|' | '&' if depth == 0 => simple = false,
                _ => {}
            }
        }
        if !simple || depth != 0 {
            continue;
        }
        let negated = s(&source[open..rest_from]);
        let replacement = cs(&format!("{var} = -{negated};\n{indent}{var} += {added};"));
        let start = m[3].unwrap();
        let cand = edit(source, &[(start, semi + 1, replacement)]);
        if cand != source {
            out.push(cand);
        }
        if out.len() >= MAX_OFFERS {
            break;
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    for cand in zero_terms(source, name) {
        out.push((cs(ZERO_TERM), cand));
    }
    for cand in sum_splits(source, name) {
        out.push((cs(SUM_SPLIT), cand));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_compare_zero_term.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(Car *car, s32 lane) {\n    u16 cur;\n    u16 nextId;\n    s32 opos;\n    cur = car->x8E6;\n    switch (lane) {\n    case 1:\n        nextId = car->n1;\n        break;\n    default:\n        nextId = car->n0;\n        break;\n    }\n    if (cur == car->x8E4 || cur == nextId) {\n        g(1);\n    }\n    opos = -(car->x594 * 100) + ((u16 *)&car->x59C)[1];\n    g(opos);\n}\n";

    fn of(family: &str, src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().filter(|(f, _)| s(f) == family).map(|(_, t)| s(&t)).collect()
    }

    #[test]
    fn adds_the_zero_term_to_a_narrow_compare() {
        let res = of(ZERO_TERM, SRC);
        assert_eq!(res.len(), 2, "{res:?}");
        assert!(res.iter().any(|t| t.contains("if (cur == car->x8E4 || cur == nextId || (nextId >> 16)) {")), "{res:?}");
        assert!(res.iter().any(|t| t.contains("|| (cur >> 16)) {")), "{res:?}");
    }

    #[test]
    fn leaves_wide_locals_and_and_chains() {
        let wide = SRC.replace("u16 nextId;", "s32 nextId;").replace("u16 cur;", "s32 cur;");
        assert!(of(ZERO_TERM, &wide).is_empty());
        let anded = SRC.replace("cur == car->x8E4 || cur == nextId", "cur == car->x8E4 && cur == nextId");
        assert!(of(ZERO_TERM, &anded).is_empty());
        let done = SRC.replace("cur == nextId)", "cur == nextId || (nextId >> 16) || (cur >> 16))");
        assert!(of(ZERO_TERM, &done).is_empty());
    }

    #[test]
    fn uses_eight_for_a_byte_local() {
        let byte = SRC.replace("u16 nextId;", "u8 nextId;").replace("u16 cur;", "s32 cur;");
        let res = of(ZERO_TERM, &byte);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("|| (nextId >> 8)) {"), "{res:?}");
    }

    #[test]
    fn splits_a_negated_sum() {
        let res = of(SUM_SPLIT, SRC);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("    opos = -(car->x594 * 100);\n    opos += ((u16 *)&car->x59C)[1];\n"), "{res:?}");
    }

    #[test]
    fn leaves_sums_that_read_the_target_or_have_more_terms() {
        let reads = SRC.replace("+ ((u16 *)&car->x59C)[1];", "+ opos;");
        assert!(of(SUM_SPLIT, &reads).is_empty());
        let more = SRC.replace("+ ((u16 *)&car->x59C)[1];", "+ a - b;");
        assert!(of(SUM_SPLIT, &more).is_empty());
    }
}
