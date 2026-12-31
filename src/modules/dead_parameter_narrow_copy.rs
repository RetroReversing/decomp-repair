//! Rust-only repair: a narrow local first assigned after a parameter's last read is that parameter, retyped.
//!
//! KMC GCC 2.7.2 keeps the copy in the parameter's register. An N64 sound setter: 130 -> 120.
//! agbcc does too: a local of its own shares the shift temporary's register, a dead parameter does not (a GBA
//! distance test: 10 -> 0). On arm the parameter must have the local's type already: a word parameter made narrow is
//! truncated on entry, which changes its earlier reads and the code before them.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "dead_parameter_narrow_copy",
    families: &["dead_parameter_narrow_copy"],
    needs: &["source", "name", "arch", "asm"],
    order: 197,
    lanes: &["draft", "beam", "local"],
    archs: &["mips", "arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "dead_parameter_narrow_copy";

/// Whether the listing narrows argument register `index` to `kind` as it starts: then the earlier reads are narrow too.
fn narrowed_on_entry(asm: &[char], index: usize, kind: &str) -> bool {
    let (bits, mask) = if ["s8", "u8", "char"].iter().any(|k| kind.ends_with(k)) { (24, "FF") } else { (16, "FFFF") };
    let listing: String = asm.iter().collect();
    let first: String = listing.lines().filter(|l| l.contains("*/")).take(16).collect::<Vec<_>>().join("\n");
    let first: Vec<char> = if first.is_empty() { listing.lines().take(16).collect::<Vec<_>>().join("\n") } else { first }.chars().collect();
    index < 4 && re(&format!(r"\bsll\s+\$\w+\s*,\s*\$a{index}\s*,\s*(?:{bits}|0x{bits:x})\b|\bandi\s+\$\w+\s*,\s*\$a{index}\s*,\s*0x{mask}\b")).search(&first, 0).is_some()
}

/// Whether every read of `parameter` in `text` takes no more of it than the `bits` it keeps: a cast to that width or
/// narrower, or a mask inside it.
fn only_low_bits(text: &[char], parameter: &str, bits: u32) -> bool {
    let word = re(&format!(r"(?<![\w.>]){parameter}\b"));
    let cast = re(if bits == 16 { r"\(\s*(?:s8|u8|s16|u16)\s*\)\s*\Z" } else { r"\(\s*(?:s8|u8)\s*\)\s*\Z" });
    let mask = re(r"\s*&\s*(0[xX][0-9a-fA-F]+|\d+)[uUlL]*(?![\w.])");
    // what may stand ahead of `p & mask` without binding to `p` first
    let lead = re(r"(?:^|(?<![=!<>+\-*/%&|^])=|[(,;{}!]|&&|\|\||\breturn)\s*\Z");
    word.find_all(text).into_iter().all(|u| {
        let (start, end) = (u[0].unwrap(), u[1].unwrap());
        let (before, after) = (&text[..start], &text[end..]);
        let whole = !matches!(after.iter().find(|c| !c.is_whitespace()), Some('[' | '.' | '(' | '=')) && !after.starts_with(&['-', '>']) && !after.starts_with(&['+', '+']) && !after.starts_with(&['-', '-']);
        if whole && cast.search(before, 0).is_some() {
            return true;
        }
        let kept = mask.match_at(after, 0).and_then(|m| {
            let value: String = after[m[2].unwrap()..m[3].unwrap()].iter().collect();
            value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")).map_or_else(|| value.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok())
        });
        kept.is_some_and(|k| k < 1 << bits) && lead.search(before, 0).is_some()
    })
}

pub fn variants(source: &[char], name: &[char], arch: &str, asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let clean = &part.clean;
    let body = &clean[part.opening..end];
    let Some(open) = clean[..part.opening].iter().rposition(|&c| c == '(') else { return vec![] };
    let list: String = clean[open..part.opening].iter().collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^[ \t]+(s16|u16|s8|u8) ([A-Za-z_]\w*);[^\n]*\n").find_all(body) {
        let text = |k: usize| body[d[2 * k].unwrap()..d[2 * k + 1].unwrap()].iter().collect::<String>();
        let (kind, local) = (text(1), text(2));
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let uses: Vec<_> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= d[1].unwrap()).collect();
        let Some(first) = uses.first().and_then(|u| u[0]) else { continue };
        for piece in re(r"(s32|u32|s16|u16|s8|u8|int) ([A-Za-z_]\w*)\s*(?=[,)])").find_all(&cs(&list)) {
            let chars = cs(&list);
            let parameter: String = chars[piece[4].unwrap()..piece[5].unwrap()].iter().collect();
            if arch == "arm" && chars[piece[2].unwrap()..piece[3].unwrap()].iter().ne(cs(&kind).iter()) {
                continue;
            }
            let read = re(&format!(r"(?<![\w.>]){parameter}\b"));
            // through its address the parameter is read where its name is not
            let addressed = !re(&format!(r"(?&)\s*{parameter}\b")).find_all(&body[..first]).is_empty();
            // a parameter narrowed on entry reads differently before the copy
            let bits = if kind.ends_with("16") { 16 } else { 8 };
            let cut = chars[piece[2].unwrap()..piece[3].unwrap()].iter().ne(cs(&kind).iter()) && !only_low_bits(&body[..first], &parameter, bits)
                && !narrowed_on_entry(asm, chars[..piece[0].unwrap()].iter().filter(|&&c| c == ',').count(), &kind);
            // a local whose address is stepped from is the start of something longer than the parameter's slot
            let stepped = !re(&format!(r"(?&)\s*{local}\b\s*[+\-](?!>)|[+\-]\s*&\s*{local}\b")).find_all(body).is_empty();
            if stepped || cut || addressed || !read.find_all(&body[first..]).is_empty() || in_a_loop_with(body, first, &read) {
                continue;
            }
            let mut child = source.to_vec();
            for u in uses.iter().rev() {
                child.splice(part.opening + u[0].unwrap()..part.opening + u[1].unwrap(), parameter.chars());
            }
            child.drain(part.opening + d[0].unwrap()..part.opening + d[1].unwrap());
            child.splice(open + piece[0].unwrap()..open + piece[4].unwrap(), format!("{kind} ").chars());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(16);
    out
}

/// A loop around `at` that also reads the parameter earlier reads it again after the local is assigned.
fn in_a_loop_with(body: &[char], at: usize, read: &Regex) -> bool {
    let header = re(r"(?<!\w)(?:do|(?:for|while)\s*\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))\s*$");
    let mut open = vec![];
    for (i, &c) in body[..at].iter().enumerate() {
        match c {
            '{' => open.push(i),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    // a label ahead of `at` that a `goto` past it jumps back to
    let backward = re(r"(?<![\w.>])goto\s+([A-Za-z_]\w*)\s*;").find_all(&body[at..]).into_iter().any(|m| {
        let label: String = body[at + m[2].unwrap()..at + m[3].unwrap()].iter().collect();
        let found = re(&format!(r"(?<!\w){label}\s*:(?!:)")).search(&body[..at], 0).and_then(|l| l[0]);
        found.is_some_and(|l| !read.find_all(&body[l..at]).is_empty())
    });
    backward || open.into_iter().any(|brace| {
        let Some(found) = header.find_all(&body[..brace]).last().and_then(|m| m[0]) else { return false };
        !read.find_all(&body[found..at]).is_empty()
    })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_parameter_narrow_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &a.get(2).map_or(String::new(), |t| text(t).iter().collect()), &if a.len() > 3 { text(a[3]) } else { vec![] }), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parameter_holds_the_copy() {
        let out = variants(&cs("void f(s32 a, s32 b) {\n    s16 v;\n\n    g(a);\n    v = a;\n    h(v);\n}\n"), &cs("f"), "mips", &[]);
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>() == "void f(s32 a, s16 b) {\n\n    g(a);\n    b = a;\n    h(b);\n}\n"), "{}", out.len());
    }

    /// The GBA case the arm lane takes: the second narrowed difference is the dead `u16` parameter.
    #[test]
    fn a_dead_u16_parameter_takes_the_narrowed_difference() {
        assert!(REPAIR_META.archs.contains(&"arm"));
        let source = "s32 f(s16 *p, u16 a, u16 b) {\n    s32 d;\n    u16 x;\n    u16 y;\n\n    d = p[0] - a;\n    x = (u16) d;\n    d = p[1] - b;\n    y = (u16) d;\n    return (x * x) + (y * y);\n}\n";
        let want = "s32 f(s16 *p, u16 a, u16 b) {\n    s32 d;\n    u16 x;\n\n    d = p[0] - a;\n    x = (u16) d;\n    d = p[1] - b;\n    b = (u16) d;\n    return (x * x) + (b * b);\n}\n";
        let out = variants(&cs(source), &cs("f"), "arm", &[]);
        assert!(out.iter().any(|(_, t)| t.iter().collect::<String>() == want), "{}", out.len());
    }

    #[test]
    fn a_parameter_still_read_is_left_alone() {
        let later = "s32 f(u16 b) {\n    u16 y;\n\n    y = g();\n    return y + b;\n}\n";
        assert!(variants(&cs(later), &cs("f"), "arm", &[]).is_empty());
        let back = "void f(u16 b) {\n    u16 y;\n\nagain:\n    h(b);\n    y = g();\n    if (h(y)) goto again;\n}\n";
        assert!(variants(&cs(back), &cs("f"), "arm", &[]).is_empty());
        let address = "void f(u16 b) {\n    u16 y;\n\n    p = &b;\n    y = g();\n    h(y, *p);\n}\n";
        assert!(variants(&cs(address), &cs("f"), "arm", &[]).is_empty());
        // a word parameter would be truncated on entry
        let word = "s32 f(s32 b) {\n    u16 y;\n\n    h(b);\n    y = g();\n    return y;\n}\n";
        assert!(variants(&cs(word), &cs("f"), "arm", &[]).is_empty());
        assert!(!variants(&cs(&word.replace("s32 b", "u16 b")), &cs("f"), "arm", &[]).is_empty());
        for head in ["for (i = 0; i < n(i); i++) {", "while (g()) {", "do {"] {
            let looped = format!("void f(u16 b) {{\n    u16 y;\n\n    {head}\n        h(b);\n        y = g();\n        h(y);\n    }}\n}}\n");
            assert!(variants(&cs(&looped), &cs("f"), "arm", &[]).is_empty(), "{head}");
        }
    }
    #[test]
    fn a_word_read_before_the_copy_is_not_narrowed() {
        assert!(variants(&cs("void f(s32 a, s32 b) {\n    s16 v;\n\n    g(a + b);\n    v = a;\n    h(v);\n}\n"), &cs("f"), "mips", &[]).is_empty());
    }
    #[test]
    fn a_listing_that_narrows_on_entry_allows_it() {
        let src = cs("void f(s32 a) {\n    s16 v;\n\n    g(a);\n    v = k();\n    h(v);\n}\n");
        assert!(variants(&src, &cs("f"), "mips", &[]).is_empty());
        assert!(!variants(&src, &cs("f"), "mips", &cs("sll $v0, $a0, 16\nsra $s0, $v0, 16\n")).is_empty());
    }
    #[test]
    fn a_read_of_the_low_bits_allows_it() {
        let made = |read: &str| {
            let src = format!("void f(s32 a) {{\n    s16 v;\n    s32 n;\n\n    {read}\n    v = k();\n    h(v, n);\n}}\n");
            !variants(&cs(&src), &cs("f"), "mips", &[]).is_empty()
        };
        for read in ["n = a & 0xFFFF;", "n = (u8) a;", "n = (s16) a + 1;", "g(a & 3);", "if (!(a & 0x20)) { n = 1; }"] {
            assert!(made(read), "{read}");
        }
        let src = "void f(s32 a) {\n    s16 v;\n\n    *(&v + i) = 0;\n    h(0);\n}\n";
        assert!(variants(&cs(src), &cs("f"), "mips", &[]).is_empty());
        for read in ["n = a;", "n = a & 0x10000;", "n = a >> 8 & 0xFF;", "n = x + a & 0xFF;", "n = (u8) a[0];", "a = a & 0xFF;", "n = (s32) a;", "g(a);"] {
            assert!(!made(read), "{read}");
        }
    }
}
