//! Rust-only repair: scalar symbols that are the members of records, told by `&S - n`.
//!
//! ```text
//! extern s32 A; extern s32 D_8027E16C; ..            typedef struct { s32 m0; .. s32 mC; .. } SymRecord;
//! if (D_8027E16C == 1) {                      ->      extern SymRecord A; ..
//!     p = &D_8027E16C - 0xC;                          if (A.mC == 1) {
//!     q = &B;                                             p = &A; q = &B;
//! ```
//!
//! m2c names each absolute address a symbol of its own. Where GCC already holds a member's address it makes the record's
//! from it (`addiu $v0, $a0, -0xC`), which m2c writes `&D_8027E16C - 0xC`: only two addresses in one object are formed
//! that way, so that address is a record and the symbol a member at 0xC. Two such bases a distance apart are two records of
//! that size; every scalar symbol between a base and its end is a member. Written as direct scalars instead, GCC forms each
//! address from its own `%hi`/`%lo`.
//!
//! Faithfulness: the same addresses at the same widths. Every use of each symbol in the function must be plain (`S`, `&S`, or
//! the `&S - n` that gives its base), the members must not overlap, and the base must be a symbol the file declares. With one
//! base alone the record ends at the last member an `&S - n` proves.
//!
//! Case: an N64 collision resolver over a pair of contact records (KMC GCC 2.7.2 -O2 -g).
//!
//! Rule capability considered: which record a symbol belongs to, and its offset there, come from the addresses of all the
//! symbols together; a rule sees one name at a time.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "member_address_base_records",
    families: &["member_address_base_records"],
    needs: &["source", "name", "asm"],
    order: 65,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "member_address_base_records";
const LARGEST: i64 = 0x400;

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
        _ if ty.ends_with('*') => Some(4),
        "s8" | "u8" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        "f64" => Some(8),
        _ => None,
    }
}

/// Where each symbol is linked, as the listing's `%hi`/`%lo` instruction words say.
fn addresses(asm: &[char]) -> BTreeMap<String, i64> {
    let mut high: BTreeMap<String, i64> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for m in finditer(&re(r"(?m)^[ \t]*/\*[^*\n]*\b(?P<w>[0-9A-Fa-f]{8}) ?\*/[^\n%]*%(?P<k>hi|lo)\((?P<s>\w+)\)"), asm, 0, asm.len()) {
        let Ok(word) = i64::from_str_radix(&text(group(asm, &m, 1)), 16) else { continue };
        let (low, symbol) = (word & 0xFFFF, text(group(asm, &m, 3)));
        if text(group(asm, &m, 2)) == "hi" {
            high.insert(symbol, low << 16);
        } else if let Some(h) = high.get(&symbol) {
            out.insert(symbol, h + if low >= 0x8000 { low - 0x10000 } else { low });
        }
    }
    out
}

struct Extern {
    span: (usize, usize),
    ty: String,
    address: i64,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    build(source, name, asm).map(|c| vec![(cs(FAMILY), c)]).unwrap_or_default()
}

fn build(source: &[char], name: &[char], asm: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end.min(clean.len()));
    let all = |rx: &str| finditer(&re(rx), clean, start, end);
    let linked = addresses(asm);
    let mut declared: BTreeMap<String, Extern> = BTreeMap::new();
    for m in finditer(&re(&format!(r"(?m)^extern (?P<t>{IDENT}(?: \*+)?) ?(?P<s>{IDENT});")), clean, 0, part.opening) {
        let symbol = text(group(clean, &m, 2));
        let own = symbol.strip_prefix("D_").filter(|h| h.len() == 8).and_then(|h| i64::from_str_radix(h, 16).ok());
        if let Some(address) = own.or_else(|| linked.get(&symbol).copied()) {
            declared.insert(symbol, Extern { span: (m[0]?, m[1]?), ty: text(group(clean, &m, 1)), address });
        }
    }
    // the bases, each with the furthest member an `&S - n` proves
    let mut bases: BTreeMap<i64, i64> = BTreeMap::new();
    for m in all(&format!(r"&(?P<s>{IDENT}) - (?P<n>0x[0-9A-Fa-f]+|\d+)\b")) {
        let (Some(s), Some(n)) = (declared.get(&text(group(clean, &m, 1))), number(&text(group(clean, &m, 2)))) else { continue };
        let far = bases.entry(s.address - n).or_insert(0);
        *far = (*far).max(n + width(&s.ty).unwrap_or(4));
    }
    let named = |at: i64| declared.iter().find(|(_, e)| e.address == at).map(|(s, _)| s.clone());
    bases.retain(|at, far| *far > 0 && *far <= LARGEST && named(*at).is_some());
    let apart = bases.keys().zip(bases.keys().skip(1)).map(|(a, b)| b - a).min();
    let size = match apart.filter(|d| *d <= LARGEST && bases.values().all(|far| far <= d)) {
        Some(d) => d,
        None if bases.len() == 1 => *bases.values().next()?,
        None => return None,
    };
    let home = |at: i64| bases.keys().copied().find(|b| *b <= at && at < b + size);
    let mut fields: BTreeMap<i64, String> = BTreeMap::new();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (symbol, e) in &declared {
        let Some(base) = home(e.address) else { continue };
        let uses = all(&format!(r"(?P<a>&)?(?<![\w.>])\b{symbol}\b(?P<n> - (?:0x[0-9A-Fa-f]+|\d+)\b)?"));
        if uses.is_empty() && base != e.address {
            continue;
        }
        let at = e.address - base;
        let w = width(&e.ty)?;
        if at % w != 0 {
            return None;
        }
        let old = fields.entry(at).or_insert_with(|| e.ty.clone());
        if *old != e.ty {
            if width(old) != Some(w) {
                return None;
            }
            // the same word an integer in one record's symbols and a pointer in the other's
            if e.ty.ends_with('*') {
                *old = e.ty.clone();
            }
        }
        let owner = named(base)?;
        for m in &uses {
            let (from, mut to) = (m[0]?, m[1]?);
            let address = m[2].is_some();
            let mut whole = false;
            if let (true, Some(a), Some(b)) = (address, m[4], m[5]) {
                if number(text(slice(clean, a, b)).trim_start_matches(" - ")) != Some(at) {
                    return None;
                }
                whole = true;
            } else if let Some(a) = m[4] {
                to = a;
            }
            whole |= address && at == 0;
            let next = text(slice(clean, to, (to + 3).min(end)));
            if next.starts_with(['[', '.', '(']) || next.starts_with("->") || (address && (next.starts_with(" + ") || next.starts_with(" - "))) {
                return None;
            }
            let member = if whole { format!("&{owner}") } else { format!("{}{owner}.m{at:X}", if address { "&" } else { "" }) };
            edits.push((from, to, cs(&member)));
        }
    }
    let mut record = String::from("typedef struct {");
    let mut at = 0;
    for (&o, t) in &fields {
        if o < at {
            return None;
        }
        if o > at {
            record.push_str(&format!(" u8 gap{at:X}[{:#x}];", o - at));
        }
        record.push_str(&format!(" {t}{}m{o:X};", if t.ends_with('*') { "" } else { " " }));
        at = o + width(t)?;
    }
    if at > size || fields.len() < 2 {
        return None;
    }
    if size > at {
        record.push_str(&format!(" u8 gap{at:X}[{:#x}];", size - at));
    }
    let mut fresh = String::from("SymRecord");
    while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
        fresh.push('_');
    }
    let mut places: Vec<(usize, usize, String)> = vec![];
    for b in bases.keys() {
        let symbol = named(*b)?;
        let span = declared[&symbol].span;
        // no other function of the file may read the symbol by its old type
        let known = |p: usize| (span.0 <= p && p < span.1) || (start <= p && p < end);
        if finditer(&re(&format!(r"\b{symbol}\b")), clean, 0, clean.len()).iter().any(|m| !known(m[0].unwrap_or(0))) {
            return None;
        }
        places.push((span.0, span.1, format!("extern {fresh} {symbol};")));
    }
    places.sort();
    places.first_mut()?.2.insert_str(0, &format!("{record} }} {fresh};\n"));
    edits.extend(places.into_iter().map(|(a, b, t)| (a, b, cs(&t))));
    edits.sort_by_key(|e| (e.0, e.1));
    Some(edit(source, &edits))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text as arg, tuple};
    let [source, function, asm] = a else {
        return None;
    };
    match name {
        "member_address_base_records.variants" => Some(list(&variants(&arg(source), &arg(function), &arg(asm)), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "extern s32 D_80001000;
extern s32 D_80001004;
extern s32 D_8000100C;
extern s32 D_80001020;
extern void *D_80001024;
extern s32 D_8000102C;
extern s32 D_80001040;

void f(void) {
    if (D_8000100C == 1) {
        g(&D_8000100C - 0xC, &D_80001020);
    }
    g(&D_8000102C - 0xC, &D_80001000);
    h(D_80001004, D_80001024, D_80001000, D_80001040);
}
";

    fn child(source: &str) -> Option<String> {
        variants(&cs(source), &cs("f"), &cs("")).first().map(|c| c.1.iter().collect())
    }

    #[test]
    fn two_proved_bases_are_two_records() {
        let c = child(DRAFT).unwrap();
        assert!(c.contains("typedef struct { s32 m0; void *m4; u8 gap8[0x4]; s32 mC; u8 gap10[0x10]; } SymRecord;\nextern SymRecord D_80001000;"), "{c}");
        assert!(c.contains("if (D_80001000.mC == 1) {\n        g(&D_80001000, &D_80001020);"), "{c}");
        assert!(c.contains("    g(&D_80001020, &D_80001000);\n    h(D_80001000.m4, D_80001020.m4, D_80001000.m0, D_80001040);"), "{c}");
    }

    #[test]
    fn one_base_ends_at_the_member_that_proves_it() {
        let c = child(&DRAFT.replace("&D_8000102C - 0xC", "&D_80001020")).unwrap();
        assert!(c.contains("s32 mC; } SymRecord;") && c.contains("h(D_80001000.m4, D_80001024, D_80001000.m0, D_80001040);"), "{c}");
    }

    #[test]
    fn nothing_without_a_proved_base_or_with_a_use_that_is_not_plain() {
        assert!(child(&DRAFT.replace(" - 0xC", "")).is_none());
        assert!(child(&DRAFT.replace("&D_80001020)", "&D_80001020 + 4)")).is_none());
        assert!(child(&format!("{DRAFT}\ns32 other(void) {{\n    return D_80001000;\n}}\n")).is_none());
    }
}
