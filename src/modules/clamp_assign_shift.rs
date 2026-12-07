//! Rust-only repair: a clamp that assigns a doubled value and then tests the same product, `r = E * 2; if (E * 2 >= 0x100)
//! r = 0xFF;`, with the assignment written as a shift, `r = E << 1;`.
//!
//! Observed (KMC GCC 2.7.2 `-O2 -g`, an N64 backdrop draw task of 815 instructions, `r` a `u8`): the target computes the
//! doubled byte twice, `sll $a2,$v0,1; sll $v0,$v0,1; slti $v0,$v0,0x100`, once for the kept value and once for the
//! test. With the same product on both sides cse shares one `sll` and the kept value becomes a `move` (or the narrow
//! local takes the test's register); with `<< 1` on the assignment and `* 2` in the test the two expressions are not
//! the same rtl when cse runs, so both shifts stay and the test's own register is free for the slti. Eight such clamps
//! in the function: 21795 -> 20155 with all of them, and the function matched with this spelling kept (to 0).
//!
//! Sites, in the function: `D = E * K; if (E * K >= N)` or `> N` (the same `E` and power-of-two `K` on both sides,
//! the `if` directly after). One child per site (at most `LIMIT`), then one with every site: a function's clamps
//! usually come in a run and pay off together. Gated on the target having an `sll`.
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, span, whole_group};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "clamp_assign_shift",
    families: &["clamp_assign_shift"],
    needs: &["source", "name", "asm"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "clamp_assign_shift";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn squash(t: &[char]) -> String {
    t.iter().filter(|c| !c.is_whitespace()).collect()
}

fn power(t: &[char]) -> Option<u32> {
    let s = st(t);
    let n: u64 = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) { u64::from_str_radix(h, 16).ok()? } else { s.parse().ok()? };
    (n >= 2 && n.is_power_of_two() && n < (1 << 31)).then(|| n.trailing_zeros())
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if re(r"\bsll\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let num = r"(0[xX][0-9A-Fa-f]+|\d+)";
    let lvalue = r"([A-Za-z_][\w.\[\]>-]*?)";
    let operand = r"((?:->|[^;{}=<>!?:])+?)";
    let site = re(&format!(
        r"(?<![\w.>\]]){lvalue}\s*=(?!=)\s*{operand}\s*\*\s*{num}\s*;(\s*if\s*\(\s*){operand}\s*\*\s*{num}\s*(?:>=|>)"
    ));
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&site, &clean, part.opening, part.end) {
        let (e, k, e2, k2) = (group(&clean, &hit, 2), group(&clean, &hit, 3), group(&clean, &hit, 5), group(&clean, &hit, 6));
        if squash(e) != squash(e2) || squash(e).is_empty() {
            continue;
        }
        let (Some(shift), Some(shift2)) = (power(k), power(k2)) else { continue };
        if shift != shift2 {
            continue;
        }
        let (start, end) = (span(&hit, 0).0, span(&hit, 4).0);
        if source[start..end] != clean[start..end] {
            continue;
        }
        let e = st(e);
        let e = e.trim();
        let simple = e.chars().all(|c| c.is_alphanumeric() || "_.[]->".contains(c));
        let operand = if simple || whole_group(&cs(e)) { e.to_string() } else { format!("({e})") };
        sites.push((start, end, cs(&format!("{} = {operand} << {shift};", st(group(&clean, &hit, 1))))));
    }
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
        "clamp_assign_shift.variants" => {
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

    const ASM: &str = "sll $a2, $v0, 1\nsll $v0, $v0, 1\n";

    #[test]
    fn shifts_each_clamp_and_all_of_them() {
        let src = "void f(Node *n, s32 i) {\n    u8 r, g;\n    r = n->col[i].r * 2; if (n->col[i].r * 2 >= 0x100) r = 0xFF;\n    g = (n->g + 1) * 4;\n    if ((n->g + 1) * 4 > 255) g = 0xFF;\n    h(r, g);\n}\n";
        let res = children(src, ASM);
        assert_eq!(res.len(), 3, "{res:?}");
        assert!(res[0].contains("r = n->col[i].r << 1; if (n->col[i].r * 2 >= 0x100)"), "{}", res[0]);
        assert!(res[1].contains("g = (n->g + 1) << 2;\n    if ((n->g + 1) * 4 > 255)"), "{}", res[1]);
        assert!(res[2].contains("r = n->col[i].r << 1;") && res[2].contains("<< 2;"), "{}", res[2]);
    }

    #[test]
    fn leaves_other_shapes() {
        let none = |src: &str| assert!(children(src, ASM).is_empty(), "{src}");
        // Different operands, different factors, a factor that is no power of two, a test of the kept value.
        none("void f(u8 a, u8 b) {\n    u8 r;\n    r = a * 2; if (b * 2 >= 0x100) r = 0xFF;\n}\n");
        none("void f(u8 a) {\n    u8 r;\n    r = a * 2; if (a * 4 >= 0x100) r = 0xFF;\n}\n");
        none("void f(u8 a) {\n    u8 r;\n    r = a * 3; if (a * 3 >= 0x100) r = 0xFF;\n}\n");
        none("void f(u8 a) {\n    s32 r;\n    r = a * 2; if (r >= 0x100) r = 0xFF;\n}\n");
        assert!(children("void f(u8 a) {\n    u8 r;\n    r = a * 2; if (a * 2 >= 0x100) r = 0xFF;\n}\n", "srl $v0, $v0, 1\n").is_empty());
    }
}
