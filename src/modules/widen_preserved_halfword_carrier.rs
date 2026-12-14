//! Choose a carrier width when each assignment already computes an unsigned halfword.
use super::case_temporary_repairs::{depth_at, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, integer, locals_for, refs, view, View, IDENT, NUMBER};
use super::paired_case_shade_lifetimes::{arms, independent};
use super::pattern_repairs::{close, close_paren, contains, group, re, re_m};
use super::wave3_m_util::strip;
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "widen_preserved_halfword_carrier";
const NARROW: &str = "narrow_case_halfword_carrier";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, NARROW],
    needs: &["source", "name", "header"],
    order: 113,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn halfword(rhs: &[char]) -> bool {
    let rhs = strip(rhs);
    if re(&format!(r"\A{NUMBER}\Z")).match_at(rhs, 0).is_some() {
        return integer(rhs).is_some_and(|n| (0..=65535).contains(&n));
    }
    let Some(cast) = re(r"\A\(\s*u16\s*\)\s*").match_at(rhs, 0) else {
        return false;
    };
    let operand = &rhs[cast[1].unwrap()..];
    re(&format!(r"\A{IDENT}\Z")).match_at(operand, 0).is_some()
        || (operand.first() == Some(&'(') && close_paren(operand, 0) == Some(operand.len()))
}

/// A shadow is valid only when each arm defines its own value and the
/// value is never consumed outside the switch.
fn narrow_cases(
    source: &[char],
    part: &View,
    name: &[char],
    uses: &[(usize, usize)],
    out: &mut Vec<(Text, Text)>,
) {
    let clean = &part.clean;
    if re(r"\bgoto\s*\*").search(part.body(), 0).is_some() {
        return;
    }
    for (start, end) in switches(clean, part.opening, part.end) {
        if uses.iter().any(|&(a, _)| a <= start || a >= end) {
            continue;
        }
        let Some(arms) = arms(clean, start, end) else {
            continue;
        };
        let active: Vec<_> = arms
            .into_iter()
            .filter(|&(begin, stop)| uses.iter().any(|&(a, _)| begin <= a && a < stop))
            .collect();
        if active.len() < 2 || active.iter().any(|&arm| !independent(part, arm, &[name])) {
            continue;
        }
        for (begin, stop) in active {
            if clean[begin] != '{' || out.len() >= 12 {
                continue;
            }
            let Some(close) = close(clean, begin, '{', '}') else {
                continue;
            };
            if uses.iter().any(|&(a, _)| close <= a && a < stop) {
                continue;
            }
            let insert = begin + 1;
            let mut decl = cs("\nu16 ");
            decl.extend_from_slice(name);
            decl.push(';');
            out.push((cs(NARROW), edit(source, &[(insert, insert, decl)])));
        }
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "(u16)") || !contains(source, "<<") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let mut context = super::csource::blank(header);
    context.push('\n');
    context.extend_from_slice(&part.clean[..part.opening]);
    let arch = cs("mips");
    if scalar(&cs("u16"), &context, Some(&arch), &[]) != Some((16, false))
        || scalar(&cs("s32"), &context, Some(&arch), &[]) != Some((32, true))
        || contains(&context, "##")
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u16|s32)\s*;")
            .search(&context, 0)
            .is_some()
    {
        return vec![];
    }

    let assignment = re(r"\A\s*=(?!=)([^;{}]+);");
    let pack_use = re(r"\A[ \t]*<<[ \t]*(?:0[xX]10|16)\b");
    let signed_use = re(r"\(\s*s16\s*\)[ \t]*\Z");
    let update = re(r"\A[ \t]*(?:\+\+|--|[+*/%&|^<>-]=)");
    let definitions =
        re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*").find_all(&context);
    let mut out = Vec::new();
    for decl in locals_for(&part) {
        let width = strip(decl.type_(&part));
        if (width != cs("u16") && width != cs("s32"))
            || depth_at(&part.clean, part.opening + 1, decl.start) != 0
        {
            continue;
        }
        let name = decl.name(&part);
        let escaped: String = escape(name).iter().collect();
        let token = re(&format!(r"\b{escaped}\b"));
        if definitions
            .iter()
            .any(|m| token.search(group(&context, m, 0), 0).is_some())
        {
            continue;
        }

        let (mut writes, mut packs) = (0, 0);
        let uses = refs(&part, &decl);
        let safe = uses.iter().all(|&(a, b)| {
            let tail = &part.clean[b..part.end];
            if let Some(value) = assignment.match_at(tail, 0) {
                writes += 1;
                return halfword(group(tail, &value, 1));
            }
            if pack_use.match_at(tail, 0).is_some() {
                packs += 1;
                return true;
            }
            let before = a.saturating_sub(48).max(part.opening);
            signed_use.search(&part.clean[before..a], 0).is_some()
                && update.match_at(tail, 0).is_none()
        });
        if safe && writes >= 2 && packs >= 1 {
            if width == cs("u16") {
                let (start, end) = decl.type_span;
                out.push((cs(FAMILY), edit(source, &[(start, end, cs("s32"))])));
            } else {
                narrow_cases(source, &part, name, &uses, &mut out);
            }
            if out.len() >= 12 {
                break;
            }
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "widen_preserved_halfword_carrier.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, src)| tuple(&[s(family), s(src)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str =
        "typedef unsigned short u16;\ntypedef signed short s16;\ntypedef signed int s32;\n";
    const SOURCE: &str = r#"void f(s32 v, s32 scale) {
    u16 color;
    color = (u16) (v >> 8);
    v = (s16) color * scale;
    color = (u16) v;
    if (v > 255) {
        color = 0xFF;
    }
    output = (s32) (color << 0x10) >> 8;
}
"#;

    #[test]
    fn widens_when_each_definition_keeps_the_same_value() {
        let result = variants(&cs(SOURCE), &cs("f"), &cs(HEADER));
        assert_eq!(
            result,
            vec![(cs(FAMILY), cs(&SOURCE.replace("u16 color;", "s32 color;")))]
        );
    }

    #[test]
    fn skips_an_unbounded_write_even_when_it_starts_with_a_cast() {
        for replacement in ["v", "(u16) v + 0x10000", "65536"] {
            let source = SOURCE.replace("(u16) v;", &format!("{replacement};"));
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn skips_when_the_size_or_address_is_observed() {
        for statement in ["inspect(sizeof(color));", "inspect(&color);"] {
            let source = SOURCE.replace("    output =", &format!("    {statement}\n    output ="));
            assert!(variants(&cs(&source), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

    const CASES: &str = r#"void f(s32 v, s32 select) {
    s32 color;
    switch (select) {
    case 1: {
        color = (u16) (v >> 8);
        output = (color << 16);
        break_here();
    } break;
    case 2: {
        color = (u16) v;
        output = (color << 16);
    } break;
    }
}
"#;

    #[test]
    fn narrows_an_initialized_carrier_inside_each_independent_arm() {
        let result = variants(&cs(CASES), &cs("f"), &cs(HEADER));
        assert_eq!(result.len(), 2);
        assert_eq!(result[0], (cs(NARROW), cs(&CASES.replace("case 1: {", "case 1: {\nu16 color;"))));
    }

    #[test]
    fn keeps_shared_or_unbounded_carriers() {
        for text in [
            CASES.replace("    }\n}", "    }\n    output = (color << 16);\n}"),
            CASES.replace("        color = (u16) v;\n", ""),
            CASES.replace("        color = (u16) v;", "        color = v;"),
            CASES.replace("} break;\n    case 2:", "}\n    case 2:"),
        ] {
            assert!(variants(&cs(&text), &cs("f"), &cs(HEADER)).is_empty());
        }
    }

}
