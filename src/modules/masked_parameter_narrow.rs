//! Rust-only repair, two things IDO `-O1` drafts get wrong.
//!
//! `masked_parameter_narrow`: an `s32` parameter only ever read under `& 0xFFFF` (or `& 0xFF`) was declared `u16`
//! (`u8`). The type changes and its masks, `argN &= 0xFFFF;` included, go in the same child: one child with every
//! such parameter, then one each. An IDO 7.1 `-O1` function with three of them: 645 with mixed forms, 0 with all.
//!
//! `offset_symbol_address`: m2c's `&func_X + K + C`, where the target forms `func_X + K` with `lui/addiu` and adds
//! `C` on its own: the source named the data at `X + K`. Written as `extern s8 D_<X+K>[];` and `D_<X+K> + C`
//! (450 with one folded constant, 0 so).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ADDRESS],
    needs: &["source", "name"],
    order: 190,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "masked_parameter_narrow";
const ADDRESS: &str = "offset_symbol_address";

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

fn number(t: &str) -> Option<u64> {
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| u64::from_str_radix(h, 16).ok())
}

/// The edits that narrow one parameter, or `None` when it is also read unmasked.
fn narrow(clean: &[char], name: &str, parameter: &str, at: (usize, usize), body: (usize, usize)) -> Option<Vec<Edit>> {
    for (mask, ty) in [("(?:0xFFFF|0xffff|65535)", "u16"), ("(?:0xFF|0xff|255)", "u8")] {
        let p = parameter;
        let statements = all(clean, &format!(r"^[ \t]*{p}\s*&=\s*{mask}\s*;[ \t]*\r?\n"), body.0, body.1);
        let wrapped = all(clean, &format!(r"(?<![\w)\]])\(\s*{p}\s*&\s*{mask}\s*\)"), body.0, body.1);
        let bare = all(clean, &format!(r"(?<![\w.>&])\b{p}\s*&\s*{mask}(?![\w])"), body.0, body.1);
        let inside = |x: usize| statements.iter().chain(&wrapped).any(|m| m.0 <= x && x < m.1);
        let bare: Vec<_> = bare.into_iter().filter(|b| !inside(b.0)).collect();
        let covered = |x: usize| inside(x) || bare.iter().any(|m| m.0 <= x && x < m.1);
        let uses = all(clean, &format!(r"(?<![\w.>]){p}\b"), body.0, body.1);
        if uses.is_empty() || uses.iter().any(|u| !covered(u.0)) {
            continue;
        }
        let mut edits: Vec<Edit> = statements.iter().map(|m| (m.0, m.1, vec![])).collect();
        // `f(x)` keeps its parentheses: only a `(p & M)` that is not a call's or a cast's own pair is replaced whole.
        edits.extend(wrapped.iter().map(|m| {
            let before = clean[..m.0].iter().rev().find(|c| !c.is_whitespace());
            let text = if before.is_some_and(|&c| c.is_alphanumeric() || c == '_') { format!("({p})") } else { p.to_string() };
            (m.0, m.1, cs(&text))
        }));
        edits.extend(bare.iter().map(|m| (m.0, m.1, cs(p))));
        edits.push((at.0, at.1, cs(&format!("{ty} {p}"))));
        // The definition's own prototype follows.
        for proto in all(clean, &format!(r"^[^\n;{{}}=]*\b{name}\s*\(([^(){{}};]*)\)\s*;"), 0, body.0) {
            for m in all(clean, &format!(r"\b(?:s32|u32|int|M2C_UNK)\s+{p}\b"), proto.0, proto.1) {
                edits.push((m.0, m.1, cs(&format!("{ty} {p}"))));
            }
        }
        return Some(edits);
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = (part.opening + 1, part.end);
    let function = s(name);
    let mut out = vec![];
    let head = all(clean, &format!(r"\b{function}\s*\(([^(){{}};]*)\)\s*(?=\{{)"), 0, part.opening + 1);
    if let Some(head) = head.last() {
        let mut found: Vec<Vec<Edit>> = vec![];
        for parameter in all(clean, r"\b(?:s32|u32|int|M2C_UNK)\s+([A-Za-z_]\w*)(?=\s*[,)])", head.0, head.1) {
            found.extend(narrow(clean, &function, &parameter.2[0], (parameter.0, parameter.1), body));
        }
        if found.len() > 1 {
            out.push((cs(FAMILY), edit(source, &found.concat())));
        }
        out.extend(found.iter().map(|e| (cs(FAMILY), edit(source, e))));
    }
    // `&func_X + K + C`
    let sum = r"(?&)\s*func_([0-9A-F]{8})\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)";
    let sums = all(clean, sum, body.0, body.1);
    if !sums.is_empty() {
        let mut declarations: Vec<String> = vec![];
        let mut edits: Vec<Edit> = vec![];
        for m in &sums {
            let (Ok(address), Some(k)) = (u64::from_str_radix(&m.2[0], 16), number(&m.2[1])) else { continue };
            let symbol = format!("D_{:08X}", address + k);
            let declaration = format!("extern s8 {symbol}[];\n");
            if !s(clean).contains(&format!(" {symbol}")) && !declarations.contains(&declaration) {
                declarations.push(declaration);
            }
            edits.push((m.0, m.1, cs(&format!("{symbol} + {}", m.2[2]))));
        }
        let line = clean[..part.opening].iter().rposition(|&c| c == ')').unwrap_or(0);
        let start = clean[..line].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        edits.push((start, start, cs(&declarations.concat())));
        out.push((cs(ADDRESS), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_parameter_narrow.variants" => {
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
    fn every_masked_parameter_narrows_with_its_masks() {
        let src = "void f(s32 a, s32 b, s32 c) {\n    a &= 0xFFFF;\n    g(a & 0xFFFF, (b & 0xFF), c);\n    h(b & 0xFF);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(s(&out[0].1), "void f(u16 a, u8 b, s32 c) {\n    g(a, b, c);\n    h(b);\n}\n");
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn a_function_plus_two_constants_names_the_data() {
        let out = variants(&cs("void f(void) {\n    g(&func_80001000 + 0x810 + 0x1C0);\n}\n"), &cs("f"));
        assert_eq!(s(&out[0].1), "extern s8 D_80001810[];\nvoid f(void) {\n    g(D_80001810 + 0x1C0);\n}\n");
    }
}
