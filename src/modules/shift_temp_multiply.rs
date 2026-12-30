//! Rust-only repair: a store of a left-shifted value, `D = t << N` (often through a one-use temporary,
//! `{ s32 t = a - b; D = t << N; }`), written as the product `D = (a - b) * 0x2000` with the temporary inlined.
//!
//! Observed (hypothesis on the cause: the multiply reaches combine as a `mult` by a power of two, which cse and combine
//! treat as one expression with the sign extension of its operand, where the shift is expanded early and its
//! operand's `sll`/`sra` pair is not shared). An SN64 GCC 2.7.2 `-O1` grid walk over a racer's cells (241
//! instructions) stored `cellOffsetZ = (zs - (s16)wrapZ) << 13` and later compared `zs` with the row end: with the
//! shift the target's one shared `sra` of `zs` was computed twice (score 145, 760 without the temporary); with
//! `* 0x2000` and the temporary inlined it matched (145 -> 0). `t * 8192` alone kept 145: both edits only pay off
//! together, so the inlined product is one child.
//!
//! Sites, in the function: `[TYPE] t = E; D = t << N;` where `t` appears nowhere else in the function (inlined and
//! multiplied), and a plain `D = (E) << N;` (multiplied). One child per site (at most `LIMIT`), then one with all.
//! Gated on the target having an `sll`.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shift_temp_multiply",
    families: &["shift_temp_multiply"],
    needs: &["source", "name", "asm"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shift_temp_multiply";
const LIMIT: usize = 12;
const TYPES: &str = r"(?:(?:signed|unsigned|const)\s+)*(?:s8|s16|s32|u8|u16|u32|int|short|long|char)";

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn count_word(t: &[char], word: &str) -> usize {
    re(&format!(r"(?<![\w.>]){word}\b")).find_all(t).len()
}

/// The innermost `{ ... }` block around `start..end` (bounded by the function's own braces).
fn block(clean: &[char], start: usize, end: usize, lo: usize, hi: usize) -> (usize, usize) {
    let (mut open, mut depth) = (lo, 0i64);
    for i in (lo..start).rev() {
        match clean[i] {
            '}' => depth += 1,
            '{' if depth == 0 => {
                open = i;
                break;
            }
            '{' => depth -= 1,
            _ => {}
        }
    }
    let (mut close, mut depth) = (hi, 0i64);
    for (i, &c) in clean.iter().enumerate().take(hi).skip(end) {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => {
                close = i;
                break;
            }
            '}' => depth -= 1,
            _ => {}
        }
    }
    (open, close)
}

fn product(expr: &str, shift: u32) -> String {
    let e = expr.trim();
    let grouped = e.starts_with('(') && e.ends_with(')');
    let simple = e.chars().all(|c| c.is_alphanumeric() || c == '_');
    let e = if grouped || simple { e.to_string() } else { format!("({e})") };
    format!("{e} * {:#x}", 1u64 << shift)
}

fn shift_of(t: &[char]) -> Option<u32> {
    let s = st(t);
    let n = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) { u32::from_str_radix(h, 16).ok()? } else { s.parse().ok()? };
    (1..31).contains(&n).then_some(n)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bsll\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let body = &clean[part.opening..part.end];
    let num = r"(0[xX][0-9A-Fa-f]+|\d+)";
    let id = r"([A-Za-z_]\w*)";
    let lvalue = r"([A-Za-z_][\w.\[\]>-]*?)";
    let temp = re(&format!(r"(?<![\w.>])(?:{TYPES}\s+)?{id}\s*=(?!=)\s*([^;{{}}=]+);\s*{lvalue}\s*=(?!=)\s*(\w+)\s*<<\s*{num}\s*;"));
    let plain = re(&format!(r"(?<![\w.>\]]){lvalue}\s*=(?!=)\s*(\([^;{{}}]*\))\s*<<\s*{num}\s*;"));
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&temp, &clean, part.opening, part.end) {
        let (t, e, d, used, n) = (group(&clean, &hit, 1), group(&clean, &hit, 2), group(&clean, &hit, 3), group(&clean, &hit, 4), group(&clean, &hit, 5));
        let (bs, be) = block(&clean, span(&hit, 0).0, span(&hit, 0).1, part.opening, part.end);
        let scoped = &clean[bs..be];
        // A declaration with the assignment keeps `t` in its block; otherwise it must be the function's only use.
        // (a type ahead of the name is that declaration; without one the name may be read anywhere in the function)
        let declared = !st(&clean[span(&hit, 0).0..span(&hit, 1).0]).trim().is_empty();
        let top = if declared { 0 } else { usize::from(re(&format!(r"\{{[^=(]*?(?<![\w.>]){TYPES}\s+{n}\s*;", n = st(t))).match_at(body, 0).is_some()) };
        if t != used || count_word(if declared { scoped } else { body }, &st(t)) != 2 + top || count_word(e, &st(t)) != 0 {
            continue;
        }
        let Some(shift) = shift_of(n) else { continue };
        let (start, end) = span(&hit, 0);
        if source[start..end] != clean[start..end] {
            continue;
        }
        sites.push((start, end, cs(&format!("{} = {};", st(d), product(&st(e), shift)))));
    }
    for hit in finditer(&plain, &clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        if sites.iter().any(|&(s, e, _)| start < e && s < end) || source[start..end] != clean[start..end] {
            continue;
        }
        let Some(shift) = shift_of(group(&clean, &hit, 3)) else { continue };
        let (d, e) = (group(&clean, &hit, 1), group(&clean, &hit, 2));
        sites.push((start, end, cs(&format!("{} = {};", st(d), product(&st(e), shift)))));
    }
    sites.sort_by_key(|s| s.0);
    sites.truncate(LIMIT);
    let mut out: Vec<(Text, Text)> = sites.iter().map(|s| (cs(FAMILY), edit(source, std::slice::from_ref(s)))).collect();
    if sites.len() > 1 {
        out.push((cs(FAMILY), edit(source, &sites)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shift_temp_multiply.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, c)| st(&c)).collect()
    }

    const ASM: &str = "sll $v1, $v1, 0xd\n";

    #[test]
    fn inlines_the_temporary_and_multiplies() {
        let src = "void f(s16 zs) {\n    { s32 t = zs - (s16)wrapZ; cellOffsetZ = t << 13; }\n    g(zs);\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 1, "{res:?}");
        assert!(res[0].contains("{ cellOffsetZ = (zs - (s16)wrapZ) * 0x2000; }"), "{}", res[0]);
        // The same temporary name declared in two blocks: each is its own site.
        let two = "void f(s16 zs, s16 xs) {\n    { s32 t = zs - w; a = t << 13; }\n    { s32 t = xs - v; b = t << 13; }\n}\n";
        assert_eq!(children(two, ASM).len(), 3);
    }

    #[test]
    fn multiplies_a_plain_shift_and_combines() {
        let src = "void f(s16 a, s16 b) {\n    x = (a - b) << 13;\n    s32 t;\n    t = a + 1;\n    y = t << 2;\n    z = (a) << 3;\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].contains("x = (a - b) * 0x2000;"), "{}", res[0]);
        assert!(res[1].contains("z = (a) * 8;") || res[1].contains("z = (a) * 0x8;"), "{}", res[1]);
        // `t` is declared on its own line too (three uses): left alone.
        assert!(res[2].contains("y = t << 2;") && res[2].contains("x = (a - b) * 0x2000;"), "{}", res[2]);
    }

    #[test]
    fn leaves_other_shapes() {
        let none = |src: &str| assert!(children(src, ASM).is_empty(), "{src}");
        none("void f(s16 a) {\n    s32 t = a - 1; x = t << 13; h(t);\n}\n");
        none("void f(s16 a) {\n    { s32 t = a - 1; x = t << 13; h(t); }\n}\n");
        none("void f(s16 a) {\n    x = (a - 1) << n;\n}\n");
        none("void f(s16 a) {\n    x = a >> 3;\n}\n");
        assert!(children("void f(s16 a) {\n    x = (a - 1) << 3;\n}\n", "sra $v0, $v0, 1\n").is_empty());
    }
    #[test]
    fn a_local_read_elsewhere_keeps_its_assignment() {
        let src = |more: &str| format!("void f(s32 a) {{\n    s32 t;\n\n    do {{\n        t = a;\n        v = t << 16;\n{more}    }} while (v);\n}}\n");
        assert!(children(&src("        a = t - 1;\n"), ASM).is_empty());
        assert_eq!(children(&src(""), ASM).len(), 1);
    }
}
