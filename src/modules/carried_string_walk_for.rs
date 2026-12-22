//! Rust-only repair: m2c's rotated walk over a string, carrying the first test's byte and a value made from it,
//! written as the `for` it was:
//!
//! ```c
//! t = *p;                              for (; *p != 0; p++) {
//! if (t != 0) {                            use(*p & 0x1F);
//!     v = t & 0x1F;                        more();
//!     do {                     ->          tail();
//!         use(v); more();              }
//!         p += 1; tail();
//!         t2 = *p; v = t2 & 0x1F;
//!     } while (t2 != 0);
//! }
//! ```
//!
//! Only when the carried locals have no other use. A second child also writes `(u32)(x - C) < 2U` as
//! `x == C || x == C + 1`. An SN GCC 2.7.2 (`-O2`) text function of 63 instructions: 75 as the rotated loop, 0 so.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "carried_string_walk_for";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn all(clean: &[char], pattern: &str, lo: usize, hi: usize) -> Vec<(usize, usize, Vec<String>)> {
    let pattern = re_m(pattern);
    finditer(&pattern, clean, lo, hi)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(clean, m, i))).collect()))
        .collect()
}

/// `M2C_FIELD(p, u8 *, k)` as `*p` / `p[k]`, for this pointer.
fn plain_reads(body: &str, pointer: &str) -> String {
    let text = cs(body);
    let read = re(&format!(r"M2C_FIELD\(\s*{}\s*,\s*u8\s*\*\s*,\s*(\d+)\s*\)", s(&escape(&cs(pointer)))));
    let mut out = String::new();
    let mut at = 0;
    for m in finditer(&read, &text, 0, text.len()) {
        out.push_str(&s(&text[at..m[0].unwrap()]));
        let k = s(group(&text, &m, 1));
        out.push_str(&if k == "0" { format!("*{pointer}") } else { format!("{pointer}[{k}]") });
        at = m[1].unwrap();
    }
    out.push_str(&s(&text[at..]));
    out
}

fn range_pairs(body: &str) -> String {
    let text = cs(body);
    let test = re(r"\(\s*u32\s*\)\s*\(\s*([^()]*(?:\([^()]*\))?[^()]*?)\s*-\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*<\s*2U?\b");
    let mut out = String::new();
    let mut at = 0;
    for m in finditer(&test, &text, 0, text.len()) {
        let value = s(group(&text, &m, 1)).trim().to_string();
        let low = s(group(&text, &m, 2));
        let Some(low) = low.strip_prefix("0x").map_or_else(|| low.parse::<i64>().ok(), |h| i64::from_str_radix(h, 16).ok()) else { continue };
        out.push_str(&s(&text[at..m[0].unwrap()]));
        out.push_str(&format!("{value} == {low:#X} || {value} == {:#X}", low + 1));
        at = m[1].unwrap();
    }
    out.push_str(&s(&text[at..]));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let mut out: Vec<(Text, Text)> = vec![];
    for (guard, guard_end, g) in all(clean, r"^[ \t]*if\s*\(\s*([A-Za-z_]\w*)\s*!=\s*0\s*\)\s*\{", lo, hi) {
        let first = g[0].clone();
        let Some(after) = close(clean, guard_end - 1, '{', '}').filter(|&e| e != 0) else { continue };
        // `close` answers one past the brace.
        let block_end = after - 1;
        let head = all(
            clean,
            r"\A\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*&\s*(0x[0-9A-Fa-f]+|\d+)\s*;\s*do\s*\{",
            guard_end,
            block_end,
        );
        let head = head.into_iter().next().or_else(|| {
            let cut: Text = clean[guard_end..block_end].to_vec();
            all(&cut, r"^\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*&\s*(0x[0-9A-Fa-f]+|\d+)\s*;\s*do\s*\{", 0, cut.len())
                .into_iter()
                .next()
                .filter(|h| h.0 == 0)
                .map(|h| (h.0 + guard_end, h.1 + guard_end, h.2))
        });
        let Some((_, body_start, h)) = head else { continue };
        let (value, mask) = (h[0].clone(), h[2].clone());
        if h[1] != first {
            continue;
        }
        let Some(do_after) = close(clean, body_start - 1, '{', '}').filter(|&e| e != 0) else { continue };
        let body_end = do_after - 1;
        let tail = all(clean, r"\}\s*while\s*\(\s*([A-Za-z_]\w*)\s*!=\s*0\s*\)\s*;", body_end, block_end);
        let Some(tail) = tail.first().filter(|t| t.0 == body_end) else { continue };
        if !clean[tail.1..block_end].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let next = tail.2[0].clone();
        let reload = all(
            clean,
            &format!(r"^[ \t]*{next}\s*=\s*\*\s*([A-Za-z_]\w*)\s*;\s*{value}\s*=\s*{next}\s*&\s*{mask}\s*;"),
            body_start,
            body_end,
        );
        let Some(reload) = reload.first() else { continue };
        if !clean[reload.1..body_end].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let pointer = reload.2[0].clone();
        let step = all(clean, &format!(r"^[ \t]*(?:{pointer}\s*\+=\s*1|{pointer}\+\+)\s*;[ \t]*\r?\n"), body_start, reload.0);
        let load = all(clean, &format!(r"^[ \t]*{first}\s*=\s*\*\s*{pointer}\s*;[ \t]*\r?\n"), lo, guard);
        let (Some(step), Some(load)) = (step.first(), load.first()) else { continue };
        // The first byte, the value and the next byte are used nowhere but here.
        let uses = |word: &str| all(clean, &format!(r"(?<![\w.>]){word}\b"), lo, hi);
        let value_uses = uses(&value);
        let declared = |word: &str| all(clean, &format!(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+{word}[ \t]*;[ \t]*\r?\n"), lo, guard).into_iter().next();
        let (Some(d_first), Some(d_value), Some(d_next)) = (declared(&first), declared(&value), declared(&next)) else { continue };
        if uses(&first).len() != 4
            || uses(&next).len() != 4
            || value_uses.iter().any(|u| !(d_value.0 <= u.0 && u.0 < d_value.1) && !(guard <= u.0 && u.0 < block_end))
        {
            continue;
        }
        // Everything but the step and the reload, with the value written from the byte.
        let mut body = s(&source[body_start..step.0]) + &s(&source[step.1..reload.0]);
        body = body.trim_end().to_string();
        let value_word = cs(&body);
        let word = re(&format!(r"(?<![\w.>]){value}\b"));
        let mut replaced = String::new();
        let mut at = 0;
        for m in finditer(&word, &value_word, 0, value_word.len()) {
            replaced.push_str(&s(&value_word[at..m[0].unwrap()]));
            replaced.push_str(&format!("(*{pointer} & {mask})"));
            at = m[1].unwrap();
        }
        replaced.push_str(&s(&value_word[at..]));
        let body = plain_reads(&replaced, &pointer);
        let indent: String = clean[guard..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
        for body in [range_pairs(&body), body] {
            let loop_text = format!("{indent}for (; *{pointer} != 0; {pointer}++) {{{body}\n{indent}}}");
            let edits: Vec<Edit> = vec![
                (d_first.0, d_first.1, vec![]),
                (d_value.0, d_value.1, vec![]),
                (d_next.0, d_next.1, vec![]),
                (load.0, load.1, vec![]),
                (guard, after, cs(&loop_text)),
            ];
            let item = (cs(FAMILY), edit(source, &edits));
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "carried_string_walk_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rotated_walk_becomes_a_for() {
        let src = "void f(u8 *p) {\n    s32 v;\n    u8 t;\n    u8 n;\n    t = *p;\n    if (t != 0) {\n        v = t & 0x1F;\n        do {\n            g(v, M2C_FIELD(p, u8 *, 1));\n            if ((u32) (M2C_FIELD(p, u8 *, 0) - 0x61) < 2U) h();\n            p += 1;\n            k();\n            n = *p;\n            v = n & 0x1F;\n        } while (n != 0);\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 2);
        let txt = s(&out[0].1);
        assert!(txt.contains("for (; *p != 0; p++) {"), "{txt}");
        assert!(txt.contains("g((*p & 0x1F), p[1]);") && txt.contains("*p == 0x61 || *p == 0x62"), "{txt}");
        assert!(txt.contains("k();\n    }") && !txt.contains("u8 t;") && !txt.contains("s32 v;"), "{txt}");
    }
}
