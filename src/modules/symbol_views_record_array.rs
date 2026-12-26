//! Rust-only repair: one global read at the same fields a constant distance apart, as an array of records.
//!
//! ```text
//! ((Fld_s16_250 *) G)->m  ((Fld_s16_258 *) G)->m         ((SymRecord *) G)[0].m250  ((SymRecord *) G)[0].m258
//! ((Fld_s16_600 *) G)->m  ((Fld_s16_608 *) G)->m   ->    ((SymRecord *) G)[1].m250  ((SymRecord *) G)[1].m258
//! ```
//!
//! With no loop over it, an array read at constant indices comes out as one view per offset (`((Fld_T_K *) G)->m`, or
//! m2c's `M2C_FIELD(&G, T *, K)`). When the offsets are one set of fields repeated a constant distance apart, that distance
//! is the record's size. IDO -O1 addresses an element of an array through a base register and a view through `%lo(G + K)`.
//!
//! Faithfulness: the same bytes at the same widths. Every offset read must belong to the pattern: at least two fields of one
//! type each, at least two records, all of them whole and in a row, no field across a record's end; otherwise no child.
//! Offsets that are one dense run of equal words (a matrix, a copied block) are left alone.
//!
//! Case: an N64 racer-in-zone test (IDO 5.3 -O1), fields 0x250/0x258 and 0x600/0x608 of one symbol: 0x3B0-byte records.
//!
//! Rule capability considered: a template can divide one offset by a stride, but the stride comes from comparing all the
//! offsets of the body, which no site sees.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "symbol_views_record_array",
    families: &["symbol_views_record_array"],
    needs: &["source", "name"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "symbol_views_record_array";

type Text = Vec<char>;

fn text(x: &[char]) -> String {
    x.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

fn width(ty: &str) -> Option<i64> {
    match ty {
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "s64" | "u64" | "f64" => Some(8),
        _ => None,
    }
}

struct Read {
    span: (usize, usize),
    at: i64,
}

/// The record size and its fields, when the offsets are one set of fields repeated in consecutive records.
fn stride(offsets: &BTreeMap<i64, String>) -> Option<(i64, BTreeMap<i64, String>)> {
    let first = *offsets.keys().next()?;
    // words side by side are a matrix or a block, and say nothing about a record
    if offsets.iter().zip(offsets.iter().skip(1)).all(|(a, b)| a.1 == b.1 && width(a.1).is_some_and(|w| a.0 + w == *b.0)) {
        return None;
    }
    for size in offsets.keys().skip(1).map(|o| o - first).filter(|s| s % 4 == 0) {
        let mut records: BTreeMap<i64, BTreeMap<i64, String>> = BTreeMap::new();
        for (o, t) in offsets {
            records.entry(o / size).or_default().insert(o % size, t.clone());
        }
        let fields = records.values().next()?.clone();
        let (lo, hi) = (*records.keys().next()?, *records.keys().last()?);
        let whole = fields.iter().zip(fields.iter().skip(1)).all(|(a, b)| a.0 + width(a.1).unwrap_or(99) <= *b.0)
            && fields.iter().all(|(o, t)| width(t).is_some_and(|w| o % w == 0 && size % w == 0 && o + w <= size));
        if fields.len() >= 2 && records.len() >= 2 && records.len() as i64 == hi - lo + 1 && whole && records.values().all(|r| *r == fields) {
            return Some((size, fields));
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end.min(clean.len()));
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    // the view types of the file: `typedef struct { u8 pad[K]; T m; } Name;`
    let mut views: BTreeMap<String, (i64, String, String)> = BTreeMap::new();
    let typedef = format!(r"\btypedef struct \{{ u8 \w+\[(?P<k>0x[0-9A-Fa-f]+|\d+)\]; (?P<t>[suf]\d+) (?P<m>\w+); \}} (?P<n>{IDENT});");
    for m in finditer(&re(&typedef), clean, 0, part.opening) {
        let g = |k: usize| text(group(clean, &m, k));
        if let Some(k) = number(&g(1)) {
            views.insert(g(4), (k, g(2), g(3)));
        }
    }
    let mut symbols: BTreeMap<String, (Vec<Read>, BTreeMap<i64, String>, bool)> = BTreeMap::new();
    let mut add = |symbol: String, span: (usize, usize), at: i64, ty: String| {
        let e = symbols.entry(symbol).or_insert((vec![], BTreeMap::new(), true));
        e.2 &= e.1.insert(at, ty.clone()).is_none_or(|t| t == ty);
        e.0.push(Read { span, at });
    };
    for m in all(&format!(r"\(\((?P<v>{IDENT}) \*\) ?(?P<s>&?{IDENT})\)->(?P<m>\w+)\b")) {
        let g = |k: usize| text(group(clean, &m, k));
        if let (Some((k, t, member)), Some(s), Some(e)) = (views.get(&g(1)), m[0], m[1]) {
            if *member == g(3) {
                add(g(2), (s, e), *k, t.clone());
            }
        }
    }
    for m in all(&format!(r"M2C_FIELD\((?P<s>&{IDENT}), (?P<t>[suf]\d+) \*, (?P<k>0x[0-9A-Fa-f]+|\d+)\)")) {
        let g = |k: usize| text(group(clean, &m, k));
        if let (Some(k), Some(s), Some(e)) = (number(&g(3)), m[0], m[1]) {
            add(g(1), (s, e), k, g(2));
        }
    }
    let mut out = vec![];
    for (symbol, (reads, offsets, one_type)) in &symbols {
        let Some((size, fields)) = stride(offsets).filter(|_| *one_type) else { continue };
        let mut record = String::from("typedef struct {");
        let mut at = 0;
        for (&o, t) in &fields {
            if o > at {
                record.push_str(&format!(" u8 gap{at:X}[{:#x}];", o - at));
            }
            record.push_str(&format!(" {t} m{o:X};"));
            at = o + width(t).unwrap_or(4);
        }
        if size > at {
            record.push_str(&format!(" u8 gap{at:X}[{:#x}];", size - at));
        }
        let mut fresh = String::from("SymRecord");
        while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
            fresh.push('_');
        }
        record.push_str(&format!(" }} {fresh};\n"));
        let mut edits: Vec<(usize, usize, Text)> = reads.iter().map(|r| (r.span.0, r.span.1, cs(&format!("(({fresh} *) {symbol})[{}].m{:X}", r.at / size, r.at % size)))).collect();
        let head = (0..part.opening).rev().find(|&i| matches!(clean[i], ';' | '}' | '#')).map_or(0, |i| i + 1);
        let line = (head..part.opening).find(|&i| clean[i] == '\n' && slice(clean, i, part.opening).iter().any(|c| c.is_alphanumeric())).map_or(0, |i| i + 1);
        edits.push((line, line, cs(&record)));
        edits.sort_by_key(|e| (e.0, e.1));
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function] = a else {
        return None;
    };
    match name {
        "symbol_views_record_array.variants" => Some(list(&variants(&arg(source), &arg(function)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWS: &str = "typedef struct { u8 pad[0x14]; s16 m; } Fld_14;
typedef struct { u8 pad[0x18]; s32 m; } Fld_18;
typedef struct { u8 pad[0x34]; s16 m; } Fld_34;
typedef struct { u8 pad[0x38]; s32 m; } Fld_38;
extern u8 G[];

s32 f(void) {
    return ((Fld_14 *) G)->m + ((Fld_18 *) G)->m + ((Fld_34 *) G)->m + ((Fld_38 *) G)->m;
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|c| c.1.iter().collect()).collect()
    }

    #[test]
    fn repeated_fields_are_records() {
        let c = &children(VIEWS)[0];
        assert!(c.contains("typedef struct { u8 gap0[0x14]; s16 m14; u8 gap16[0x2]; s32 m18; u8 gap1C[0x4]; } SymRecord;"), "{c}");
        assert!(c.contains("((SymRecord *) G)[0].m14 + ((SymRecord *) G)[0].m18 + ((SymRecord *) G)[1].m14 + ((SymRecord *) G)[1].m18;"), "{c}");
        let field = "void f(void) {\n    M2C_FIELD(&G, s32 *, 0) = 1;\n    M2C_FIELD(&G, f32 *, 4) = 2.0f;\n    M2C_FIELD(&G, s32 *, 0xC) = 1;\n    M2C_FIELD(&G, f32 *, 0x10) = 2.0f;\n}\n";
        assert!(children(field)[0].contains("((SymRecord *) &G)[1].m4 = 2.0f;"));
    }

    #[test]
    fn nothing_where_a_record_is_not_whole() {
        assert!(children(&VIEWS.replace("[0x38]", "[0x3C]")).is_empty());
        assert!(children(&VIEWS.replace("[0x34]; s16", "[0x34]; u16")).is_empty());
        let dense = "void f(void) {\n    g(M2C_FIELD(&G, f32 *, 0), M2C_FIELD(&G, f32 *, 4), M2C_FIELD(&G, f32 *, 8), M2C_FIELD(&G, f32 *, 0xC));\n}\n";
        assert!(children(dense).is_empty());
    }
}
