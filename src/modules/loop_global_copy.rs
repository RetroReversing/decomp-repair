//! A scalar global read inside a loop that also stores through a plain `*p`: GCC 2.7.2 can't move the load out (the
//! store may alias it), so a target that loads it before the loop had it copied to a local first (1315 -> 0). Only the
//! loop with the pointer store gets the local; other loops reload the global. A rule can't rename the reads inside one
//! loop: it needs the loop's braces matched.

use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_global_copy",
    families: &["loop_global_copy"],
    needs: &["source", "name"],
    order: 2003,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_global_copy";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let region = slice(clean, lo, hi);
    let mut result = vec![];
    let head = re(r"\b(?:for\s*\([^;{}]*;[^;{}]*;[^{}]*?\)|while\s*\([^{};]*\)|do)\s*\{");
    // A scalar extern: no `[`, no `(`.
    let externs = re_m(&format!(r"^[ \t]*extern\s+(?:volatile\s+)?(?:s8|u8|s16|u16|s32|u32|int|short|char|f32)\s+({IDENT})\s*;"));
    let scalars: Vec<String> = finditer(&externs, clean, 0, clean.len()).iter().map(|m| st(group(clean, m, 1))).collect();
    let store = re(&format!(r"(?:[;{{}}]|\belse\b|\))\s*\*\s*{IDENT}\s*(?:[-+|&^]?=(?!=))"));
    for m in finditer(&head, region, 0, region.len()) {
        let (Some(start), Some(open)) = (m[0].map(|a| lo + a), m[1].map(|b| lo + b - 1)) else { continue };
        let Some(end) = close(clean, open, '{', '}') else { continue };
        let body = slice(clean, open, end);
        if store.search(body, 0).is_none() {
            continue;
        }
        // The copy goes on its own line before a loop that starts its own line.
        let line = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        if !clean[line..start].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let indent = st(&clean[line..start]);
        for global in &scalars {
            let word = re(&format!(r"(?<![\w.>&]){global}\b"));
            let written = re(&format!(r"(?<![\w.>*]){global}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?&)\s*{global}\b"));
            let loop_text = slice(clean, start, end);
            let uses = finditer(&word, loop_text, 0, loop_text.len());
            if uses.is_empty() || written.search(loop_text, 0).is_some() {
                continue;
            }
            let local = format!("{global}_value");
            let mut text = source[..lo].to_vec();
            text.extend(cs(&format!("\n{indent_top}__typeof__({global}) {local};", indent_top = "    ")));
            text.extend_from_slice(&source[lo..line]);
            text.extend(cs(&format!("{indent}{local} = {global};\n")));
            let mut at = line;
            for u in uses {
                let (a, b) = (start + u[0].unwrap(), start + u[1].unwrap());
                text.extend_from_slice(&source[at..a]);
                text.extend(cs(&local));
                at = b;
            }
            text.extend_from_slice(&source[at..]);
            result.push((cs(FAMILY), text));
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_global_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_loop_with_a_pointer_store_reads_a_copy() {
        let out = variants(&cs("extern s16 mode;\nvoid f(s32 *kp) {\n    s32 i;\n    for (i = 0; i < 8; i++) {\n        if (mode == 3) {\n            *kp = i;\n        }\n    }\n    for (i = 0; i < 8; i++) {\n        a[i] = mode;\n    }\n}\n"), &cs("f"));
        assert_eq!(out.len(), 1);
        let text = st(&out[0].1);
        assert!(text.contains("__typeof__(mode) mode_value;") && text.contains("    mode_value = mode;\n    for") && text.contains("if (mode_value == 3)") && text.contains("a[i] = mode;"), "{text}");
    }
}
