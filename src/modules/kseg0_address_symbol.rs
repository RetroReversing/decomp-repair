//! Rust-only repair: MIPS data words a source reads through a literal KSEG0 address (`*(s32 *)0x802508D0`), written as
//! the globals the game declared there (`extern s32 D_802508D0;`), with the record offset of an index sum moved next
//! to the global.
//!
//! IDO materialises a literal address and a symbol the same way (`lui; lw off(reg)`), but it allocates them apart
//! (hypothesis, from the register rows): with the literal, the loaded word took a register of its own beside the
//! `lui`'s, one temporary higher than the target, which reuses the `lui`'s register. With the symbol the load reuses
//! it, but `D + i * 0x78 + 0x30` then schedules the index before the `lui`; `(D + 0x30) + i * 0x78` (the offset
//! folded to the base first, as a record field `D[i].m` gives it) brings the target's order back. Each edit alone
//! scores worse than the literal form (10 -> 510 with the symbol only), so the second child makes both.
//!
//! Children: every literal KSEG0 address read through `*(T *)` (also `*((T *) 0x...)`) as its symbol, a `(0, X)` comma
//! wrapper around it unwrapped; and the same with each `SYM + E + K` sum (`K` a literal) written `(SYM + K) + E`. An
//! address read at two types, or declared at another type, stays as it was.
//!
//! Measured with an N64 game's IDO 7.1 `-O2 -mips2 -G 0`: a 26-instruction bounds-checked record call went 10 -> 0 with
//! the second child (the symbol alone 510).

use std::collections::BTreeMap;

use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "kseg0_address_symbol",
    families: &["kseg0_address_symbol"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "kseg0_address_symbol";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn tight(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

const TYPE: &str = concat!(
    r"((?:volatile\s+)?(?:(?:s32|u32|s16|u16|s8|u8|int|short|char|f32|void|M2C_UNK(?:8|16|32)?)\b",
    r"|(?:(?:struct|union|unsigned|signed|const)\s+)?[A-Za-z_]\w*\b(?=\s*(?:(?:volatile|const)\s*)?\*\s*(?:(?:volatile|const)\s*)?\*))",
    r"(?:\s*\*(?:\s*(?:volatile|const)\b)?)*?)",
);

/// `(start, end, symbol, type)` of every literal KSEG0 read in `clean[from..to]`.
fn reads(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, String, String)> {
    let plain = re(&format!(r"\*\s*\(\s*{TYPE}\s*\*\s*\)\s*0x(80[0-9A-Fa-f]{{6}})\b"));
    let wrapped = re(&format!(r"\*\s*\(\s*\(\s*{TYPE}\s*\*\s*\)\s*0x(80[0-9A-Fa-f]{{6}})\s*\)"));
    let mut out = vec![];
    for pattern in [&plain, &wrapped] {
        for m in finditer(pattern, clean, from, to) {
            let kind = text(group(clean, &m, 1)).trim().to_string();
            let sym = format!("D_{}", text(group(clean, &m, 2)).to_uppercase());
            out.push((m[0].unwrap(), m[1].unwrap(), sym, kind));
        }
    }
    out.sort();
    out.dedup_by(|b, a| b.0 < a.1);
    out
}

/// `(0, SYM)` unwrapped.
fn unwrap(source: &[char], from: usize, to: usize, sym: &str) -> Vec<Edit> {
    let comma = re(&format!(r"\(\s*0\s*,\s*({sym})\s*\)"));
    finditer(&comma, source, from, to).into_iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(sym))).collect()
}

/// `(SYM)` collapsed, unless the parentheses are a call's or a cast's.
fn parens(source: &[char], from: usize, to: usize, sym: &str) -> Vec<Edit> {
    let single = re(&format!(r"(?<![\w\])])\(\s*({sym})\s*\)"));
    finditer(&single, source, from, to).into_iter().map(|m| (m[0].unwrap(), m[1].unwrap(), cs(sym))).collect()
}

/// `SYM + E + K` (or `(SYM + E) + K`) written `(SYM + K) + E`.
fn offsets(source: &[char], from: usize, to: usize, sym: &str) -> Vec<Edit> {
    let term = r"(?:[A-Za-z_]\w*|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))";
    let literal = r"(0[xX][0-9A-Fa-f]+|\d+)\b";
    let grouped = re(&format!(r"\(\s*{sym}\s*\+\s*({term})\s*\)\s*\+\s*{literal}"));
    let flat = re(&format!(r"([(,=]\s*){sym}\s*\+\s*({term})\s*\+\s*{literal}(?=\s*[),;])"));
    let mut out: Vec<Edit> = vec![];
    for (pattern, skip) in [(&grouped, 0), (&flat, 1)] {
        for m in finditer(pattern, source, from, to) {
            // The flat form's match starts at its prefix (`(`, `,` or `=`), which stays.
            let (a, b) = (if skip == 1 { m[3].unwrap() } else { m[0].unwrap() }, m[1].unwrap());
            if out.iter().any(|(x, y, _)| a < *y && *x < b) {
                continue;
            }
            let e = text(group(source, &m, 1 + skip));
            let k = text(group(source, &m, 2 + skip));
            out.push((a, b, cs(&format!("({sym} + {k}) + {e}"))));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let found = reads(clean, part.opening, part.end);
    let mut symbols: BTreeMap<String, String> = BTreeMap::new();
    let mut clash = vec![];
    for (_, _, sym, kind) in &found {
        if let Some(seen) = symbols.get(sym) {
            if tight(seen) != tight(kind) {
                clash.push(sym.clone());
            }
        }
        symbols.entry(sym.clone()).or_insert(kind.clone());
    }
    let all: Vec<char> = source.to_vec();
    let mut declared = vec![];
    for (sym, kind) in &symbols {
        let existing = re(&format!(r"\bextern\s+([^;(){{}}]*?)\b{sym}\b\s*([^;]*);"));
        for m in finditer(&existing, &all, 0, all.len()) {
            if tight(&text(group(&all, &m, 1))) == tight(kind) && text(group(&all, &m, 2)).trim().is_empty() {
                declared.push(sym.clone());
            } else {
                clash.push(sym.clone());
            }
        }
    }
    symbols.retain(|sym, _| !clash.contains(sym));
    let swaps: Vec<Edit> = found.into_iter().filter(|f| symbols.contains_key(&f.2)).map(|(a, b, sym, _)| (a, b, cs(&sym))).collect();
    if swaps.is_empty() {
        return vec![];
    }
    let mut line = start;
    while line > 0 && source[line - 1] != '\n' {
        line -= 1;
    }
    let declarations: String = symbols
        .iter()
        .filter(|(sym, _)| !declared.contains(sym))
        .map(|(sym, kind)| format!("extern {kind}{}{sym};\n", if kind.ends_with('*') { "" } else { " " }))
        .collect();
    // Name the words, then tidy what the names leave inside the function only (its text moves, so re-view each time).
    let mut named = edit(source, &swaps);
    for sym in symbols.keys() {
        for pass in [unwrap as fn(&[char], usize, usize, &str) -> Vec<Edit>, parens, parens] {
            let Some(v) = view(&named, name) else { return vec![] };
            let edits = pass(&named, v.opening, v.end, sym);
            if !edits.is_empty() {
                named = edit(&named, &edits);
            }
        }
    }
    let declare = |t: &[char]| -> Vec<char> {
        let mut t = t.to_vec();
        if !declarations.is_empty() {
            t.splice(line..line, format!("{declarations}\n").chars());
        }
        t
    };
    let mut out = vec![(cs(FAMILY), declare(&named))];
    let Some(v) = view(&named, name) else { return out };
    let moved: Vec<Edit> = symbols.keys().flat_map(|sym| offsets(&named, v.opening, v.end, sym)).collect();
    if !moved.is_empty() {
        out.push((cs(FAMILY), declare(&edit(&named, &moved))));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kseg0_address_symbol.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).iter().map(|(_, t)| text(t)).collect()
    }

    #[test]
    fn names_the_word_and_moves_the_record_offset_beside_it() {
        let out = children("s32 g();\nvoid f(s32 arg0, s32 arg1)\n{\n  g((((0, *((s32 *) 0x802508D0))) + (arg0 * 0x78)) + 0x30, arg1);\n}\n");
        assert_eq!(
            out,
            vec![
                "s32 g();\nextern s32 D_802508D0;\n\nvoid f(s32 arg0, s32 arg1)\n{\n  g((D_802508D0 + (arg0 * 0x78)) + 0x30, arg1);\n}\n",
                "s32 g();\nextern s32 D_802508D0;\n\nvoid f(s32 arg0, s32 arg1)\n{\n  g((D_802508D0 + 0x30) + (arg0 * 0x78), arg1);\n}\n",
            ]
        );
    }

    #[test]
    fn flat_sums_and_declared_words() {
        let out = children("extern s32 D_802508D0;\nvoid f(s32 i) {\n    g(*(s32 *)0x802508D0 + i * 0x78 + 0x30);\n}\n");
        assert_eq!(out.len(), 1, "{out:?}");
        let out = children("extern s32 D_802508D0;\nvoid f(s32 i) {\n    g(*(s32 *)0x802508D0 + (i * 0x78) + 0x30);\n}\n");
        assert_eq!(
            out,
            vec![
                "extern s32 D_802508D0;\nvoid f(s32 i) {\n    g(D_802508D0 + (i * 0x78) + 0x30);\n}\n",
                "extern s32 D_802508D0;\nvoid f(s32 i) {\n    g((D_802508D0 + 0x30) + (i * 0x78));\n}\n",
            ]
        );
    }

    #[test]
    fn leaves_other_addresses_and_mixed_types() {
        assert!(children("void f(void) {\n    *(u32 *)0xA4600010 = 3;\n}\n").is_empty());
        assert!(children("void f(void) {\n    *(u16 *)0x80200000 = 1;\n    *(u8 *)0x80200000 = 2;\n}\n").is_empty());
        assert!(children("extern u8 D_80200000[];\nvoid f(void) {\n    *(u16 *)0x80200000 = 1;\n}\n").is_empty());
        // A call's own argument in parentheses is not a wrapper.
        let out = children("void f(void) {\n    g(*(s32 *)0x80200000);\n}\n");
        assert_eq!(out, vec!["extern s32 D_80200000;\n\nvoid f(void) {\n    g(D_80200000);\n}\n"]);
    }
}
