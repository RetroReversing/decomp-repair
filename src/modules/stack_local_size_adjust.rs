//! Rust-only repair: adjust an m2c stack-buffer size (`char spXX[N]` by `-8`/`-16`/`+8`) or
//! expand a 4-byte `M2C_UNK spXX;` scalar whose address is taken (`&spXX`) into a 60/64-byte
//! matrix array (`s32 spXX[15]` / `s32 spXX[16]`). A function's one byte array under any other name, passed bare to
//! calls and never indexed, is shortened by 8, 16 and 24.
//!
//! Matched 8 Deep-Permuter-exhausted functions of an N64 game (IDO 7.1) to score 0. The named buffer, KMC GCC 2.7.2:
//! `char buf[48]` -> `char buf[24]` in a settings menu whose frame was 0x18 too large (3167 -> 3145, every stack row
//! right), and `u8 patch[0x30]` -> `u8 patch[0x28]` (75 -> 55).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_local_size_adjust",
    families: &["stack_local_size_adjust"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_local_size_adjust";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_int(s: &str) -> Option<i64> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);

    let mut out = vec![];
    let mut seen = HashSet::new();

    // 1. Adjust `char spXX[N];` by -8 or -16
    let arr_re = re(r"\b(char|u8|s8)\s+(sp[0-9A-Fa-f]+)\[(0x[0-9A-Fa-f]+|[0-9]+)\]\s*;");
    for m in finditer(&arr_re, clean, part.opening, part.end) {
        let ty = to_string(group(clean, &m, 1));
        let sp = to_string(group(clean, &m, 2));
        let Some(old_n) = parse_int(&to_string(group(clean, &m, 3))) else {
            continue;
        };
        for delta in [-8i64, -16i64, 8i64] {
            let new_n = old_n + delta;
            if new_n <= 0 {
                continue;
            }
            let repl = format!("{ty} {sp}[0x{new_n:X}];");
            let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }

    // 1b. The function's one byte array under a name of its own, shortened
    let any = finditer(&re(r"(?<![\w.>])(\w+)\s*\[[^\]]*\]\s*;"), clean, part.opening, part.end);
    let named = re(r"(?<=[;{}])\s*(?:unsigned\s+)?(?:char|u8|s8)\s+(?!sp[0-9A-Fa-f]+\b)([A-Za-z_]\w*)\[(0x[0-9A-Fa-f]+|[0-9]+)\]\s*;");
    if let [m] = &finditer(&named, clean, part.opening, part.end)[..] {
        let (array, size) = (to_string(group(clean, m, 1)), to_string(group(clean, m, 2)));
        let uses = finditer(&re(&format!(r"\b{array}\b")), clean, m[1].unwrap(), part.end);
        let bare = uses.iter().all(|u| {
            let before = clean[..u[0].unwrap()].iter().rev().find(|c| !c.is_whitespace());
            let after = clean[u[1].unwrap()..].iter().find(|c| !c.is_whitespace());
            before.is_some_and(|c| "(,".contains(*c)) && after.is_some_and(|c| "),".contains(*c))
        });
        if let Some(old) = parse_int(&size).filter(|_| bare && !uses.is_empty() && any.iter().filter(|a| group(clean, a, 1) != group(clean, m, 1)).count() == 0) {
            for new in [old - 8, old - 16, old - 24].into_iter().filter(|n| *n > 0) {
                let text = if size.starts_with("0x") { format!("0x{new:X}") } else { new.to_string() };
                let cand = edit(source, &[(m[4].unwrap(), m[5].unwrap(), cs(&text))]);
                if seen.insert(cand.clone()) {
                    out.push((cs(FAMILY), cand));
                }
            }
        }
    }

    // 2. Expand `M2C_UNK spXX;` whose address `&spXX` is taken into `s32 spXX[15]` or `s32 spXX[16]`
    let sc_re = re(r"\b(?:M2C_UNK|s32|u32|f32)\s+(sp[0-9A-Fa-f]+)\s*;");
    let src_str = to_string(source);
    for m in finditer(&sc_re, clean, part.opening, part.end) {
        let sp = to_string(group(clean, &m, 1));
        if !body_str.contains(&format!("&{sp}")) {
            continue;
        }
        for count in [15usize, 16usize, 17usize] {
            let decl = format!("s32 {sp}[{count}];");
            let c1 = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&decl))]);
                let text = to_string(&c1);
                let (head, tail) = text.split_at(text.find(&decl).map_or(0, |p| p + decl.len()));
                let word = re(&format!(r"(?<![\w.>])((?&)\s*)?{sp}\b"));
                let chars = cs(tail);
                let mut edits = vec![];
                for u in finditer(&word, &chars, 0, chars.len()) {
                    // `&sp` is the array itself; `sp` alone read or wrote the word at its start
                    let new = if u[2].is_some() { sp.clone() } else { format!("{sp}[0]") };
                    edits.push((u[0].unwrap(), u[1].unwrap(), cs(&new)));
                }
                let c2 = cs(&format!("{head}{}", to_string(&edit(&chars, &edits))));
            if c2 != source && seen.insert(c2.clone()) {
                out.push((cs(FAMILY), c2));
            }
        }
    }

    let _ = src_str;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_local_size_adjust.variants" => {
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
    fn shrinks_char_stack_array_and_expands_matrix_scalar() {
        let src1 = cs("void f(void) {\n    char sp54[0x4C];\n    g(sp54);\n}\n");
        let r1 = variants(&src1, &cs("f"));
        assert!(r1.iter().any(|(_, t)| to_string(t).contains("char sp54[0x44];")));

        let src2 = cs("void f(void) {\n    M2C_UNK sp38;\n    g(&sp38);\n}\n");
        let r2 = variants(&src2, &cs("f"));
        assert!(r2.iter().any(|(_, t)| to_string(t).contains("s32 sp38[15];") && to_string(t).contains("g(sp38)")));
    }

    #[test]
    fn a_lone_named_buffer_is_shortened_when_only_calls_take_it() {
        let texts = |src: &str| variants(&cs(src), &cs("f")).iter().map(|(_, t)| to_string(t)).collect::<Vec<_>>();
        let menu = "void f(void) {\n    s32 i;\n    char buf[48];\n    print(buf, \"%d\", i);\n}\n";
        let out = texts(menu);
        assert_eq!(out.len(), 3);
        assert!(out[2].contains("char buf[24];") && out[2].contains("\"%d\""));
        assert!(texts(&menu.replace("48", "0x30"))[0].contains("char buf[0x28];"));
        // an element read, or a second array, says its length is not a guess
        assert!(texts(&menu.replace("i);", "buf[40]);")).is_empty());
        assert!(texts(&menu.replace("s32 i;", "s32 i;\n    s32 other[4];")).is_empty());
    }
    #[test]
    fn a_read_of_the_grown_scalar_is_its_first_word() {
        let src = cs("s32 f(void) {\n    M2C_UNK sp38;\n    g(&sp38);\n    return sp38;\n}\n");
        let out = variants(&src, &cs("f"));
        assert!(out.iter().any(|(_, t)| to_string(t).contains("g(sp38);\n    return sp38[0];")), "{}", out.len());
    }

}
