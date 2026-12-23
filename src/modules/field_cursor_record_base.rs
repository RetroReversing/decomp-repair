//! Rust-only repair: a cursor m2c starts at the first field it reads, `p = TABLE + 4;` inside a loop's guard, started at the
//! record instead and before the guard, with every offset read through it moved by the same amount.
//!
//! ```text
//! i = 0;                                          i = 0;
//! if (G > 0) {                                    p = TABLE;
//!     p = TABLE + 4;                              if (G > 0) {
//!     do {                                 ->         do {
//!         f(*(s32 *)(p + 0), *(s16 *)(p + 0x5E));         f(*(s32 *)(p + 4), *(s16 *)(p + 0x62));
//!         p += 0x6C;                                      p += 0x6C;
//! ```
//!
//! Why (KMC GCC 2.7.2 `-O2`): `TABLE + 4` is one constant, so its low half carries the 4. The target builds the table's
//! address before the loop's entry test and adds 4 after it (loop.c's giv for the first field), as it does for a pointer to
//! records. An N64 record walk: 2567 -> 10; the pointer moved or rebased alone is 460 or worse.
//!
//! Not a rule: each offset grows by a constant read at another place, and a template has no arithmetic.
//!
//! Offered when the table is an array of bytes (or cast to a byte pointer), the cursor is a byte or `void` pointer local set only
//! there and by its steps, and everything else that names it is `(p + K)` or `M2C_FIELD(p, T *, K)` inside the guard.

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, group, re, rstrip, span};
use super::{escape, RustRepairMeta};

const FAMILY: &str = "field_cursor_record_base";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 641,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Edit = (usize, usize, Text);

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn string(x: &[char]) -> String {
    x.iter().collect()
}

fn number(x: &str) -> Option<i64> {
    match x.strip_prefix("0x").or_else(|| x.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => x.parse().ok(),
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let body = &clean[opening..end];
    let mut out = vec![];
    let start = re(&format!(r"\n[ \t]*({IDENT})\s*=\s*((?:\(\s*(?:u8|s8|char|void)\s*\*\)\s*&?\s*)?)({IDENT})\s*\+\s*({NUMBER})\s*;(?=\n)"));
    for m in start.find_all(body) {
        let at = (opening + m[0].unwrap(), opening + m[1].unwrap());
        let cursor = string(&escape(group(body, &m, 1)));
        let (cast, table) = (string(group(body, &m, 2)), string(group(body, &m, 3)));
        let Some(moved) = number(&string(group(body, &m, 4))).filter(|&k| k > 0) else { continue };
        let named = string(&escape(&t(&table)));
        let bytes = !cast.is_empty() || re(&format!(r"\bextern\s+(?:u8|s8|char|unsigned char|signed char)\s+{named}\s*\[")).search(clean, 0).is_some();
        let Some(local) = re(&format!(r"[;{{]\s*(?:u8|s8|char|void)\s*\*\s*{cursor}\s*;")).search(body, 0) else { continue };
        let owned = re(&format!(r"\bextern\b[^;(){{}}]*\b{named}\b[^;(){{}}]*;")).search(clean, 0).is_some();
        if !bytes || !owned {
            continue;
        }
        // the guard: the `if` whose block the assignment is in, with only assignments before it there
        let (mut depth, mut open) = (0i64, at.0);
        while open > opening {
            open -= 1;
            match clean[open] {
                '}' => depth += 1,
                '{' if depth == 0 => break,
                '{' => depth -= 1,
                _ => {}
            }
        }
        if open == opening || re(r"[{}]|\b(?:if|while|for|do|goto|return|case)\b").search(&clean[open + 1..at.0], 0).is_some() {
            continue;
        }
        let Some(stop) = close(clean, open, '{', '}') else { continue };
        let head = rstrip(&clean[..open]).len();
        let ifs = re(r"\bif\s*\(").find_all(&clean[opening..open]);
        let Some(guard) = ifs.iter().rev().find(|x| close_paren(clean, opening + x[1].unwrap() - 1) == Some(head)) else { continue };
        let guard = opening + guard[0].unwrap();
        let line = clean[..guard].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
        let indent = &source[line..guard];
        if indent.iter().any(|c| !c.is_whitespace()) || re(r"^\s*else\b").match_at(&clean[stop..end], 0).is_some() {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(line, line, [indent, &t(&format!("{} = {cast}{table};\n", string(group(body, &m, 1))))].concat()), (at.0, at.1, vec![])];
        let mut known = vec![span(&local, 0), (at.0 - opening, at.1 - opening)];
        let read = re(&format!(r"\(\s*{cursor}\s*\+\s*({NUMBER})\s*\)|\bM2C_FIELD\(\s*{cursor}\s*,[^,()]*,\s*({NUMBER})\s*\)|(?<![\w.>]){cursor}\s*\+=\s*{NUMBER}\s*;"));
        for x in read.find_all(&clean[open..stop]) {
            let base = open;
            known.push((base + x[0].unwrap() - opening, base + x[1].unwrap() - opening));
            let k = if x[2].is_some() { 1 } else { 2 };
            let (Some(a), Some(b)) = (x[2 * k], x[2 * k + 1]) else { continue };
            let Some(old) = number(&string(&clean[base + a..base + b])) else { return out };
            let new = old + moved;
            edits.push((base + a, base + b, t(&if new > 9 { format!("0x{new:X}") } else { new.to_string() })));
        }
        let mentions = re(&format!(r"(?<![\w.>]){cursor}\b")).find_all(body);
        if edits.len() < 3 || !mentions.iter().all(|x| known.iter().any(|&(a, b)| (a..b).contains(&x[0].unwrap()))) {
            continue;
        }
        edits.sort_by_key(|e| (e.0, e.1));
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_cursor_record_base.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(&t(f)), s(x)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALK: &str = "extern u8 T[];\nvoid walk(void) {\n    u8 *p;\n    s32 i;\n    i = 0;\n    if (G > 0) {\n        p = T + 4;\n        do {\n            f(*(s32 *)(p + 0), M2C_FIELD(p, s16 *, 0x5E));\n            i += 1;\n            p += 0x6C;\n        } while (i < G);\n    }\n}\n";

    fn children(source: &str) -> Vec<String> {
        variants(&t(source), &t("walk")).into_iter().map(|(_, x)| string(&x)).collect()
    }

    #[test]
    fn a_cursor_on_a_field_starts_at_the_record_before_the_guard() {
        let out = children(WALK);
        assert_eq!(out, ["extern u8 T[];\nvoid walk(void) {\n    u8 *p;\n    s32 i;\n    i = 0;\n    p = T;\n    if (G > 0) {\n        do {\n            f(*(s32 *)(p + 4), M2C_FIELD(p, s16 *, 0x62));\n            i += 1;\n            p += 0x6C;\n        } while (i < G);\n    }\n}\n"]);
        let cast = children(&WALK.replace("extern u8 T[]", "extern Rec T").replace("T + 4", "(u8 *) &T + 4"));
        assert!(cast[0].contains("    p = (u8 *) &T;\n    if (G > 0) {"), "{}", cast[0]);
    }

    #[test]
    fn a_cursor_used_whole_or_a_table_of_words_is_left() {
        assert!(children(&WALK.replace("i += 1;", "g(p);")).is_empty());
        assert!(children(&WALK.replace("    }\n}", "    }\n    g(p + 0);\n}")).is_empty());
        assert!(children(&WALK.replace("extern u8 T[]", "extern s32 T[]")).is_empty(), "the 4 counts words");
        assert!(children(&WALK.replace("    }\n}", "    } else {\n        none();\n    }\n}")).is_empty());
    }
}
