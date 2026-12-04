//! Rust-only repair: GBA work-RAM words m2c wrote as fixed addresses (`*(s32 *)0x03000A50`), written as the globals the
//! game declared there (`extern s32 D_03000A50;`), and a copy m2c staged for one of those stores written into it.
//!
//! agbcc reaches a fixed address through a register it loads from the literal pool. When the address is an integer
//! constant, `reload_cse_move2add` (reload1.c, after allocation) sees a register already holding a nearby constant and
//! turns the next address load into `adds rN, #delta`; the game named its globals, the pool holds symbols, and each
//! address is its own load. m2c's draft also splits `G = p->f;` into `temp = p->f; G = temp;`: the plain store is
//! expanded destination first (expr.c `expand_assignment` expands `to` before `from`), so the target loads the address
//! before the field, while the staged copy loads the field first. A search that starts from the copy learns to keep it,
//! because without symbols the plain store is folded into an add and scores far worse (550 against 25): the two edits
//! only pay off together.
//!
//! Children: every work-RAM address (`0x02xxxxxx`, `0x03xxxxxx`) read or written through `*(T *)` as its symbol; and the
//! same with each single-use copy stored to one of them written into the store.
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a 32-instruction leaf setting two work-RAM words before
//! six calls went 25 -> 0 with the second child (symbols alone 25; the copy inlined alone 550).

use std::collections::BTreeMap;

use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ram_address_symbol_inline",
    families: &["ram_address_symbol_inline"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ram_address_symbol_inline";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn tight(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Every place `name` occurs in `s` between `from` and `to` as a whole identifier (not a member).
fn occurrences(s: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    (from..to.saturating_sub(n.len() - 1))
        .filter(|&i| {
            s[i..].starts_with(&n)
                && (i == 0 || (!word(s[i - 1]) && s[i - 1] != '.' && !(s[i - 1] == '>' && i > 1 && s[i - 2] == '-')))
                && !s.get(i + n.len()).is_some_and(|&c| word(c))
        })
        .collect()
}

/// The span to delete for the statement `from..to` (its `;` included): its whole line when it stands alone on one.
fn removal(source: &[char], from: usize, to: usize) -> (usize, usize) {
    let mut line = from;
    while line > 0 && matches!(source[line - 1], ' ' | '\t') {
        line -= 1;
    }
    let mut stop = to;
    while stop < source.len() && matches!(source[stop], ' ' | '\t') {
        stop += 1;
    }
    if (line == 0 || source[line - 1] == '\n') && source.get(stop) == Some(&'\n') {
        (line, stop + 1)
    } else {
        (from, to)
    }
}

/// The copies `t = E; SYM = t;` where `t` is a plain local used nowhere else: `(declaration, copy, store value)` edits.
fn inlined(source: &[char], clean: &[char], opening: usize, end: usize, symbols: &BTreeMap<String, String>) -> Vec<Edit> {
    let store = re(r"\b(D_0[23][0-9A-F]{6})\s*=\s*([A-Za-z_]\w*)\s*;");
    let mut edits = vec![];
    for m in finditer(&store, clean, opening, end) {
        let sym = text(group(clean, &m, 1));
        let local = text(group(clean, &m, 2));
        let Some(kind) = symbols.get(&sym) else { continue };
        let uses = occurrences(clean, &local, opening, end);
        if uses.len() != 3 {
            continue;
        }
        let (decl, set, read) = (uses[0], uses[1], uses[2]);
        // The declaration: `T local;` of the symbol's own type.
        let decl_from = (opening + 1..decl).rev().find(|&i| matches!(clean[i], ';' | '{' | '}')).map_or(opening + 1, |i| i + 1);
        let decl_end = (decl..end).find(|&i| clean[i] == ';');
        let Some(decl_end) = decl_end else { continue };
        let declared = text(&clean[decl_from..decl]);
        if tight(&declared) != tight(kind) || tight(&text(&clean[decl + local.len()..decl_end])) != "" {
            continue;
        }
        // The copy is the statement just before the store.
        let set_from = (opening + 1..set).rev().find(|&i| matches!(clean[i], ';' | '{' | '}')).map_or(opening + 1, |i| i + 1);
        if !text(&clean[set_from..set]).trim().is_empty() {
            continue;
        }
        let Some(set_end) = (set..end).find(|&i| clean[i] == ';') else { continue };
        let assigned = text(&clean[set + local.len()..set_end]);
        let Some(value) = assigned.trim_start().strip_prefix('=') else { continue };
        if value.starts_with('=') || text(&clean[set_end + 1..m[0].unwrap()]).trim() != "" || Some(read) != m[4] {
            continue;
        }
        let value_from = set + local.len() + assigned.find('=').unwrap() + 1;
        let (a, b) = removal(source, decl_from + (decl_from..decl).take_while(|&i| clean[i].is_whitespace()).count(), decl_end + 1);
        edits.push((a, b, vec![]));
        let (a, b) = removal(source, set_from + (set_from..set).take_while(|&i| clean[i].is_whitespace()).count(), set_end + 1);
        edits.push((a, b, vec![]));
        let value = text(&source[value_from..set_end]);
        edits.push((read, read + local.len(), cs(value.trim())));
    }
    edits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((start, _)) = find(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let pattern = re(r"\*\s*\(\s*((?:volatile\s+)?(?:s32|u32|s16|u16|s8|u8|int|short|char|f32))\s*\*\s*\)\s*0x(0[23][0-9A-Fa-f]{6})\b");
    let mut symbols: BTreeMap<String, String> = BTreeMap::new();
    let mut clash = vec![];
    let mut swaps: Vec<Edit> = vec![];
    for m in finditer(&pattern, clean, part.opening, part.end) {
        let kind = text(group(clean, &m, 1));
        let sym = format!("D_{}", text(group(clean, &m, 2)).to_uppercase());
        if let Some(seen) = symbols.get(&sym) {
            if tight(seen) != tight(&kind) {
                clash.push(sym.clone());
            }
        }
        symbols.entry(sym.clone()).or_insert(kind);
        swaps.push((m[0].unwrap(), m[1].unwrap(), cs(&sym)));
    }
    // An address read at two types is not one declared global.
    if swaps.is_empty() || !clash.is_empty() {
        return vec![];
    }
    let mut line = start;
    while line > 0 && source[line - 1] != '\n' {
        line -= 1;
    }
    let whole = text(source);
    let declarations: String = symbols
        .iter()
        .filter(|(sym, _)| !whole.contains(&format!(" {sym};")) && !whole.contains(&format!("*{sym};")))
        .map(|(sym, kind)| format!("extern {kind} {sym};\n"))
        .collect();
    let mut first = swaps.clone();
    if !declarations.is_empty() {
        first.push((line, line, cs(&format!("{declarations}\n"))));
    }
    let mut out = vec![(cs(FAMILY), edit(source, &first))];
    // The copies are found in the symbol form, then mapped back: the swaps only shorten what they replace.
    let named = edit(source, &swaps);
    if let Some(named_part) = view(&named, name) {
        let copies = inlined(&named, &named_part.clean, named_part.opening, named_part.end, &symbols);
        if !copies.is_empty() {
            let mut second = edit(&named, &copies);
            if !declarations.is_empty() {
                second.splice(line..line, format!("{declarations}\n").chars());
            }
            out.push((cs(FAMILY), second));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ram_address_symbol_inline.variants" => {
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

    const SETUP: &str = "void g();\n\nvoid f(void *arg0) {\n    s32 temp;\n    temp = M2C_FIELD(arg0, s32 *, 0x10);\n    *(s32 *)0x03000A50 = temp;\n    *(s32 *)0x03000a9c = -1;\n    g();\n}\n";

    #[test]
    fn names_the_words_and_writes_the_copy_into_its_store() {
        let out = children(SETUP);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            "void g();\n\nextern s32 D_03000A50;\nextern s32 D_03000A9C;\n\nvoid f(void *arg0) {\n    s32 temp;\n    temp = M2C_FIELD(arg0, s32 *, 0x10);\n    D_03000A50 = temp;\n    D_03000A9C = -1;\n    g();\n}\n"
        );
        assert_eq!(
            out[1],
            "void g();\n\nextern s32 D_03000A50;\nextern s32 D_03000A9C;\n\nvoid f(void *arg0) {\n    D_03000A50 = M2C_FIELD(arg0, s32 *, 0x10);\n    D_03000A9C = -1;\n    g();\n}\n"
        );
    }

    #[test]
    fn keeps_declared_symbols_and_copies_read_again() {
        let out = children("extern u16 D_02001234;\nvoid f(u16 *p) {\n    u16 t;\n    t = *p;\n    *(u16 *)0x02001234 = t;\n    p[1] = t;\n}\n");
        assert_eq!(out, vec!["extern u16 D_02001234;\nvoid f(u16 *p) {\n    u16 t;\n    t = *p;\n    D_02001234 = t;\n    p[1] = t;\n}\n"]);
    }

    #[test]
    fn leaves_other_addresses_and_mixed_types() {
        // I/O registers stay addresses, as the game's macros wrote them.
        assert!(children("void f(void) {\n    *(u16 *)0x04000000 = 0x403;\n}\n").is_empty());
        // One address at two widths.
        assert!(children("void f(void) {\n    *(u16 *)0x03000000 = 1;\n    *(u8 *)0x03000000 = 2;\n}\n").is_empty());
        // A copy of another type is a conversion, not a copy.
        let out = children("void f(s32 *p) {\n    u8 t;\n    t = *p;\n    *(s32 *)0x03000010 = t;\n}\n");
        assert_eq!(out.len(), 1);
    }
}
