//! ASN64 expands an indexed symbol as `addu at,at,index` and an indexed
//! literal as `addu at,index,at`. Recover a fixed scratch address only when
//! the source already names the neighboring literal base and each aligned
//! load shows that operand-order difference.
use std::collections::BTreeMap;

use super::csource::blank;
use super::integer_repair_support::{edit, view, view_cached, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "spell_fixed_indexed_scratch_address";
type Text = Vec<char>;
type Row = (Text, Text, Text);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 125,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

fn indexed_symbols(rows: &[Row]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for triple in rows.windows(3) {
        let (_, high, actual_high) = &triple[0];
        let (_, add, actual_add) = &triple[1];
        let (_, low, actual_low) = &triple[2];
        if high != actual_high || low != actual_low || add == actual_add {
            continue;
        }
        let high = spelling(high);
        let Some(symbol) = high.strip_prefix("lui $at, %hi(").and_then(|line| line.strip_suffix(')')) else {
            continue;
        };
        let Some(digits) = symbol.strip_prefix("D_") else { continue };
        if digits.len() != 8 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let add = spelling(add);
        let Some(index) = add.strip_prefix("addu $at, ").and_then(|line| line.strip_suffix(", $at")) else {
            continue;
        };
        if !index.starts_with('$') || matches!(index, "$at" | "$zero")
            || spelling(actual_add) != format!("addu $at, $at, {index}")
        {
            continue;
        }
        let low = spelling(low);
        let Some((load, operand)) = low.split_once(' ') else { continue };
        if matches!(load, "lh" | "lw") && operand.ends_with(&format!(", %lo({symbol})($at)")) {
            *counts.entry(symbol.to_string()).or_insert(0) += 1;
        }
    }
    counts
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Vec<(Text, Text)> {
    if rows.len() < 3 || !contains(source, "(u8 *)") {
        return vec![];
    }
    let symbols = indexed_symbols(rows);
    if symbols.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let declarations = [&clean[..part.opening], &blank(header)].concat();
    let anchors = view_cached(&part, "indexed_scratch.anchors", || {
        let assignment = re(r"\b[A-Za-z_]\w*\s*=\s*0[xX]([0-9a-fA-F]{8})(?:[uU])?\s*;");
        finditer(&assignment, clean, part.opening, part.end)
            .iter()
            .filter_map(|hit| u32::from_str_radix(&spelling(group(clean, hit, 1)), 16).ok())
            .collect::<Vec<_>>()
    });
    symbols.into_iter().filter_map(|(symbol, count)| {
        let address = u32::from_str_radix(&symbol[2..], 16).ok()?;
        let nearby_base = address & !0xf;
        if !(0x8000_0000..0x8080_0000).contains(&address) || address == nearby_base
            || !anchors.contains(&nearby_base)
        {
            return None;
        }
        let declaration = re(&format!(r"\bextern\s+{IDENT}\s+{symbol}\s*;"));
        let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{symbol}\b"));
        if declaration.search(&declarations, 0).is_none()
            || macro_name.search(source, 0).is_some() || macro_name.search(header, 0).is_some()
        {
            return None;
        }
        let expression = re(&format!(concat!(
            r"\(\s*(?:({ident})\s*\+\s*\(\s*u8\s*\*\s*\)\s*&\s*{symbol}",
            r"|\(\s*u8\s*\*\s*\)\s*&\s*{symbol}\s*\+\s*({ident}))\s*\)"
        ), ident=IDENT, symbol=symbol));
        let addresses = finditer(&expression, clean, part.opening, part.end);
        let references = finditer(&re(&format!(r"\b{symbol}\b")), clean, part.opening, part.end);
        if count != addresses.len() || count != references.len() {
            return None;
        }
        let edits: Vec<_> = addresses.into_iter().map(|hit| {
            let index = if hit[2].is_some() { group(clean, &hit, 1) } else { group(clean, &hit, 2) };
            let (lo, hi) = span(&hit, 0);
            (lo, hi, cs(&format!("({} + (u8 *)0x{address:08X})", spelling(index))))
        }).collect();
        Some((cs(FAMILY), edit(source, &edits)))
    }).take(4).collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "spell_fixed_indexed_scratch_address.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &decode_rows(args[2]), &text(args[3])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "extern s16 D_801085BC;\n",
        "s16 f(s32 a) { scratch = 0x801085B0; return *(s16 *)((u8 *)&D_801085BC + a); }"
    );

    fn evidence() -> Vec<Row> {
        vec![
            (cs(" "), cs("lui $at, %hi(D_801085BC)"), cs("lui $at, %hi(D_801085BC)")),
            (cs("r"), cs("addu $at, $a0, $at"), cs("addu $at, $at, $a0")),
            (cs(" "), cs("lh $v1, %lo(D_801085BC)($at)"), cs("lh $v1, %lo(D_801085BC)($at)")),
        ]
    }

    #[test]
    fn spells_the_proved_literal_without_removing_its_declaration() {
        let found = variants(&cs(SOURCE), &cs("f"), &evidence(), &[]);
        assert_eq!(found.len(), 1);
        assert_eq!(spelling(&found[0].1), SOURCE.replace("(u8 *)&D_801085BC + a", "a + (u8 *)0x801085BC"));
    }

    #[test]
    fn leaves_unproved_addresses_and_unaccounted_uses_alone() {
        for source in [
            SOURCE.replace("0x801085B0", "0x801085A0"),
            SOURCE.replace("return", "use(&D_801085BC); return"),
            SOURCE.replace("extern s16", "s16"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &evidence(), &[]).is_empty());
        }
        let mut rows = evidence();
        rows[1].1 = rows[1].2.clone();
        assert!(variants(&cs(SOURCE), &cs("f"), &rows, &[]).is_empty());
    }
}
