//! Rust-only repair: a memory value cached in a local and stored back, written as reads of the memory and a compound store.
//!
//! m2c (and a hand draft) keeps `cur = *p;` and ends `*p = cur + n;`. The game wrote `*p += n` and read `*p` where the
//! local stood: agbcc's CSE still loads once and keeps it in a saved register, but the final add takes the memory value
//! as its first operand (`adds r0, r4, r3`, not `adds r0, r3, r4`), which no spelling of `cur + n` gives. A
//! 21-instruction capped-gauge function of a GBA game (agbcc's old compiler, `-mthumb-interwork -O2`) went 5 to 0.
//!
//! Only when the two programs read the same values: nothing between the load and the store writes memory, calls, or
//! assigns the pointer or the local, and the local is not read after the store.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, span};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "cached_load_compound_store";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn literal(text: &str) -> String {
    escape(&cs(text)).into_iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    if source.iter().collect::<String>().contains("volatile") {
        return vec![];
    }
    let body: Text = part.body().to_vec();
    let decl = re(r"\b(u8|u16|u32|s8|s16|s32|int)\s+([A-Za-z_]\w*)\s*=\s*(\*\s*[A-Za-z_]\w*|[A-Za-z_]\w*\s*->\s*[A-Za-z_]\w*)\s*;");
    let base = part.opening + 1;
    let mut out = vec![];
    for found in decl.find_all(&body) {
        if out.len() == LIMIT {
            break;
        }
        let kind: String = group(&body, &found, 1).iter().collect();
        let local: String = group(&body, &found, 2).iter().collect();
        let memory: String = group(&body, &found, 3).iter().collect();
        let pointer: String = memory.trim_start_matches('*').trim().split("->").next().unwrap_or("").trim().to_string();
        let (decl_start, decl_end) = span(&found, 0);
        // A narrower local of another type than the pointee would change the value read back.
        if memory.starts_with('*') && !matches!(kind.as_str(), "u32" | "s32" | "int") {
            let pointee = re(&format!(r"\b{}\s*\*\s*{}\b", literal(&kind), literal(&pointer)));
            if pointee.find_all(source).is_empty() {
                continue;
            }
        }
        let store = re(&format!(
            r"(?<![\w.>\]]){}\s*=\s*{}\s*(\+|-|\||&|\^)(?![&|=])\s*([A-Za-z_]\w*|0[xX][0-9a-fA-F]+|\d+)\s*;",
            literal(&memory),
            literal(&local)
        ));
        let rest: Text = body[decl_end..].to_vec();
        let Some(write) = store.find_all(&rest).into_iter().next() else {
            continue;
        };
        let (write_start, write_end) = span(&write, 0);
        let between: Text = rest[..write_start].to_vec();
        if !reads_only(&between, &local, &pointer) {
            continue;
        }
        let word = re(&format!(r"(?<![\w.>]){}\b", literal(&local)));
        if !word.find_all(&rest[write_end..].to_vec()).is_empty() {
            continue;
        }
        let operator: String = group(&rest, &write, 1).iter().collect();
        let operand: String = group(&rest, &write, 2).iter().collect();
        if operand == local {
            continue;
        }
        let mut edits = vec![(base + decl_start, base + decl_end, vec![])];
        for read in word.find_all(&between) {
            let (a, b) = span(&read, 0);
            edits.push((base + decl_end + a, base + decl_end + b, cs(&memory)));
        }
        edits.push((
            base + decl_end + write_start,
            base + decl_end + write_end,
            cs(&format!("{memory} {operator}= {operand};")),
        ));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

/// Nothing in `between` can change what `*pointer` or the local holds: no call, store through memory, step or
/// address of the local, and no assignment to the pointer or the local.
fn reads_only(between: &[char], local: &str, pointer: &str) -> bool {
    let text: String = between.iter().collect();
    if text.contains("++") || text.contains("--") || text.contains('"') {
        return false;
    }
    let call = re(r"\b([A-Za-z_]\w*)\s*\(");
    if call.find_all(between).iter().any(|m| {
        let word: String = group(between, m, 1).iter().collect();
        !matches!(word.as_str(), "if" | "while" | "switch" | "sizeof" | "return")
    }) {
        return false;
    }
    if !re(&format!(r"(?&)\s*{}\b|\)\s*\(", literal(&local))).find_all(between).is_empty() {
        return false;
    }
    // Every assignment's left side must be a plain local (with or without its declaration).
    let assign = re(r"(?<![=!<>+\-*/%&|^])(?:<<|>>|[+\-*/%&|^])?=(?!=)");
    let plain = re(r"(?:^|[;{}])\s*(?:(?:u8|u16|u32|s8|s16|s32|int)\s+)?([A-Za-z_]\w*)\s*$");
    assign.find_all(between).iter().all(|m| {
        let left: Text = between[..span(m, 0).0].to_vec();
        plain.find_all(&left).last().is_some_and(|target| {
            let word: String = group(&left, target, 1).iter().collect();
            word != local && word != pointer
        })
    })
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else {
        return None;
    };
    if name != "cached_load_compound_store.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn reads_the_memory_and_stores_compound() {
        let out = run("void f(u8 *p, u8 a) { u32 cur = *p; u8 room = 100 - cur; u8 n = a > room ? room : a; *p = cur + n; g(*p); }");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("u8 room = 100 - *p;") && out[0].contains("*p += n;") && !out[0].contains("cur"));
    }

    #[test]
    fn distinguishes_a_bitwise_read_from_taking_the_cached_value_address() {
        let safe = run("void f(u8 *p, u32 mask) { u32 cur = *p; u32 bits = mask & cur; *p = cur + bits; }");
        assert_eq!(safe.len(), 1);
        let escaped = run("void f(u8 *p) { u32 cur = *p; u32 *ptr = &cur; *p = cur + 1; }");
        assert!(escaped.is_empty());
    }

    #[test]
    fn declines_when_the_values_could_differ() {
        for source in [
            "void f(u8 *p) { u32 cur = *p; g(); *p = cur + 1; }",
            "void f(u8 *p, u8 *q) { u32 cur = *p; *q = 0; *p = cur + 1; }",
            "void f(u8 *p) { u32 cur = *p; p = p + 1; *p = cur + 1; }",
            "void f(u8 *p) { u32 cur = *p; cur = cur >> 1; *p = cur + 1; }",
            "void f(u8 *p) { u32 cur = *p; *p = cur + 1; g(cur); }",
            "void f(u8 *p) { u8 *q = p; u16 cur = *q; *q = cur + 1; }",
            "void f(volatile u8 *p) { u32 cur = *p; *p = cur + 1; }",
        ] {
            assert!(run(source).is_empty(), "{source}");
        }
    }
}
