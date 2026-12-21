//! Stage a halfword pack's shift and masks before writing its left-associated OR chain.
//!
//! SN GCC 2.8.1 scheduled the shift, the independent low mask, then the two remaining masks
//! when given separate statements. With all three masks in the store expression it used a
//! different schedule. Keeping each value in a local also exposes the load/low-mask reuse.
use super::expression_terms::{bare, chain, parse, Types};
use super::integer_repair_support::{edit, plain_repair_view, IDENT};
use super::pattern_repairs::{group, py_int, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "staged_mask_or_store";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[1-9][0-9]*|0)";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn string(text: &[char]) -> String {
    text.iter().collect()
}

fn literal(text: &[char]) -> Option<i128> {
    match text {
        ['0', 'x' | 'X', rest @ ..] => py_int(rest, 16),
        _ => py_int(text, 10),
    }
}

/// Move only calls whose exact definition establishes an unobservable mask operation.
fn helper(clean: &[char]) -> Option<String> {
    let definition = re(&format!(
        r"(?P<qual>\b(?:static\s+inline|inline\s+static))\s+int\s+(?P<name>{IDENT})\s*\(\s*u32\s+(?P<value>{IDENT})\s*,\s*int\s+(?P<mask>{IDENT})\s*\)\s*\{{\s*return\s+(?P=value)\s*&\s*(?P=mask)\s*;\s*\}}"
    ));
    let hit = definition.search(clean, 0)?;
    Some(string(group(clean, &hit, 2)))
}

fn is_integer(types: &Types, name: &str, unsigned_bits: &[u32]) -> bool {
    types.locals.contains(name)
        && !types.volatile.contains(name)
        && types
            .table
            .get(name)
            .and_then(Option::as_ref)
            .is_some_and(|ty| ty.kind == "int" && !ty.signed && unsigned_bits.contains(&ty.bits))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Vec<char>)> {
    if !source.contains(&'|') {
        return vec![];
    }
    let Some(part) = plain_repair_view(source, name, header) else {
        return vec![];
    };
    let clean = &part.clean;
    let Some(helper) = helper(&clean[..part.opening]) else {
        return vec![];
    };
    // These names also serve as anchors for subsequent lifetime repairs.
    let reserved = re(r"\b(?:repair_or_high|repair_or_middle|repair_or_low)\b");
    if reserved.search(clean, 0).is_some() || reserved.search(header, 0).is_some() {
        return vec![];
    }

    let store = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<dest>\*\s*\(\s*\(\s*u16\s*\*\s*\)\s*{IDENT}\s*\))\s*=\s*(?P<rhs>[^;{{}}]+);"
    ));
    let shift_mask = re(&format!(
        r"{helper}\s*\(\s*({IDENT})\s*<<\s*({NUMBER})\s*,\s*({NUMBER})\s*\)\Z"
    ));
    let mask = re(&format!(
        r"{helper}\s*\(\s*({IDENT})\s*,\s*({NUMBER})\s*\)\Z"
    ));
    let multiply = re(&format!(r"({IDENT})\s*\*\s*{NUMBER}\Z"));
    let types = Types::new(source, name, header);
    let typedefs: BTreeSet<_> = types.typedefs.keys().cloned().collect();
    if !["u16", "u32"].iter().zip([16, 32]).all(|(name, bits)| {
        types
            .typedefs
            .get(*name)
            .is_some_and(|ty| ty.kind == "int" && !ty.signed && ty.bits == bits)
    }) {
        return vec![];
    }

    let mut out = Vec::new();
    for hit in store.find_all(part.body()).into_iter().take(8) {
        let offset = part.opening + 1;
        let pos = |index: usize| offset + hit[index].unwrap();
        // Inserting statements is safe only in a braced statement list, not in an unbraced arm.
        if !matches!(
            clean[..pos(0)].iter().rev().find(|c| !c.is_whitespace()),
            Some(';' | '{' | '}')
        ) {
            continue;
        }
        let (start, end) = (pos(6), pos(7));
        let Ok(Some(root)) = parse(clean, start, end, &typedefs) else {
            continue;
        };
        let Some((op, operands, _)) = chain(&root) else {
            continue;
        };
        let ["|", ..] = [op.as_str()] else { continue };
        let [high, middle, product, low] = operands.as_slice() else {
            continue;
        };
        let operand = |node| {
            let node = bare(node);
            &clean[node.start..node.end]
        };
        let (high, middle, product, low) = (
            operand(high),
            operand(middle),
            operand(product),
            operand(low),
        );
        let Some(h) = shift_mask.match_at(high, 0) else {
            continue;
        };
        let Some(m) = mask.match_at(middle, 0) else {
            continue;
        };
        let Some(p) = multiply.match_at(product, 0) else {
            continue;
        };
        let Some(l) = mask.match_at(low, 0) else {
            continue;
        };
        let shared = group(high, &h, 1);
        let bit_shift = group(high, &h, 2);
        let high_mask = group(high, &h, 3);
        let checked_masks = [high_mask, group(middle, &m, 2), group(low, &l, 2)];
        if shared != group(middle, &m, 1)
            || !literal(bit_shift).is_some_and(|n| (1..32).contains(&n))
            || !checked_masks
                .iter()
                .all(|text| literal(text).is_some_and(|n| (1..=0xffff).contains(&n)))
            || !is_integer(&types, &string(shared), &[32])
            || !is_integer(&types, &string(group(low, &l, 1)), &[16, 32])
            || !is_integer(&types, &string(group(product, &p, 1)), &[32])
        {
            continue;
        }

        let indent = string(group(part.body(), &hit, 1));
        let dest = string(group(part.body(), &hit, 2));
        let staged = format!(
            "{indent}repair_or_high = {} << {};\n\
             {indent}repair_or_low = {};\n\
             {indent}repair_or_high = {helper}(repair_or_high, {});\n\
             {indent}repair_or_middle = {};\n\
             {indent}{dest} = (((repair_or_high | repair_or_middle) | ({})) | repair_or_low);",
            string(shared),
            string(bit_shift),
            string(low),
            string(high_mask),
            string(middle),
            string(product),
        );
        let decl = "\n    u32 repair_or_high;\n    u32 repair_or_middle;\n    u32 repair_or_low;";
        out.push((
            FAMILY.to_string(),
            edit(
                source,
                &[(offset, offset, cs(decl)), (pos(0), pos(1), cs(&staged))],
            ),
        ));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match (name, args) {
        ("staged_mask_or_store.variants", [source, name, header]) => Some(list(
            &variants(&text(source), &text(name), &text(header)),
            |(family, code)| tuple(&[s(&cs(family)), s(code)]),
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "
static inline int extract(u32 word, int mask) { return word & mask; }
void pack(char *out, u16 input, u32 middle, u32 scaled) {
    *((u16 *)out) = ((extract(middle << 9, 0xE000) | extract(middle, 0x380))
                   | (scaled * 4)) | extract(input, 3);
}
";

    fn run(source: &str) -> Vec<(String, Vec<char>)> {
        variants(&cs(source), &cs("pack"), &[])
    }

    #[test]
    fn stages_pure_masks_and_keeps_the_store_in_the_same_block() {
        let out = run(SOURCE);
        assert_eq!(out.len(), 1);
        assert!(string(&out[0].1).contains(
            "repair_or_high = middle << 9;\n    repair_or_low = extract(input, 3);\n    repair_or_high = extract(repair_or_high, 0xE000);\n    repair_or_middle = extract(middle, 0x380);\n    *((u16 *)out) = (((repair_or_high | repair_or_middle) | (scaled * 4)) | repair_or_low);"
        ));
    }

    #[test]
    fn declines_unknown_side_effects_shadowed_names_and_unbraced_arms() {
        for (from, to) in [
            ("return word & mask;", "return tick(word) & mask;"),
            ("u16 input", "volatile u16 input"),
            ("scaled * 4", "scaled++ * 4"),
            ("0xE000", "0x80000000"),
            (
                "    *((u16 *)out)",
                "    if (middle)\n        *((u16 *)out)",
            ),
        ] {
            assert!(run(&SOURCE.replace(from, to)).is_empty(), "{to}");
        }
    }
}
