//! absolute_address_symbol: a store or load through a numeric address, `*(s32 *)0x40080270`, written as the game's
//! own data symbol, `D_40080270`, declared `extern`.
//!
//! Why: a machine draft spells every fixed RAM address as a cast of a literal. SN GCC 2.8.1 and KMC GCC 2.7.2 build that
//! through the assembler's temporary (`lui $at; sw $a0, lo($at)`), while the same access written as an `extern` object
//! uses a real register for the high half (`lui $v0; sw $a0, lo($v0)`), which is what a game's one-store setters
//! and one-load getters look like. Six such accessors of an N64 game judged exact only after this rewrite.
//!
//! The library only proposes C: the judge decides. The symbol is the one decompdecomp already names for an address
//! (`D_` and eight hex digits), so the link resolves it to the same value the literal had.
use std::collections::BTreeMap;

use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "absolute_address_symbol";
const FAMILY_ONE: &str = "absolute_address_symbol_one";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, FAMILY_ONE],
    needs: &["source", "name", "header"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const SITE: &str = r"\*[ \t]*\([ \t]*(volatile[ \t]+)?(s8|u8|s16|u16|s32|u32|f32)[ \t]*\*[ \t]*\)[ \t]*0[xX]([0-9A-Fa-f]{7,8})\b";
/// Several distinct addresses make one child per address as well as the child with all of them, up to this many.
const MAX_EACH: usize = 4;

struct Site {
    start: usize,
    end: usize,
    volatile: bool,
    ty: String,
    address: String,
}

fn text_of(t: &[char], (a, b): (usize, usize)) -> String {
    t[a..b].iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    if part.body().contains(&'#') {
        return vec![];
    }
    let mut sites = Vec::new();
    for hit in finditer(&re_m(SITE), clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        // `x[*(T *)0x...]` and `f *(T *)0x...` are not the plain load or store this rewrite is about.
        let next = clean[end..].iter().copied().find(|c| !c.is_whitespace());
        if matches!(next, Some('[') | Some('(')) {
            continue;
        }
        let volatile = hit[2].is_some();
        let address = text_of(clean, span(&hit, 3)).to_uppercase();
        // A literal with 7 digits is padded: the data symbols the app names always have eight.
        let address = format!("{address:0>8}");
        sites.push(Site { start, end, volatile, ty: text_of(clean, span(&hit, 2)), address });
    }
    if sites.is_empty() {
        return vec![];
    }
    // One declared type per address; two spellings of one address would need two incompatible declarations.
    let mut types: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for site in &sites {
        let entry = types.entry(site.address.clone()).or_insert((site.ty.clone(), site.volatile));
        if entry.0 != site.ty || entry.1 != site.volatile {
            return vec![];
        }
    }
    // The symbol must be free: a name the function or the shared header already declares keeps its own type.
    let context: String = [&super::csource::blank(header)[..], &['\n'], &clean[..part.opening]].concat().iter().collect();
    let taken = |address: &str| re(&format!(r"\bD_{address}\b")).search(&cs(&context), 0).is_some();
    let Some((function_start, _)) = find(source, name) else { return vec![] };
    let build = |only: Option<&str>| -> Option<Text> {
        let mut edits: Vec<Edit> = Vec::new();
        let mut declared = String::new();
        for (address, (ty, volatile)) in &types {
            if only.is_some_and(|o| o != address) || taken(address) {
                continue;
            }
            declared += &format!("extern {}{} D_{};\n", if *volatile { "volatile " } else { "" }, ty, address);
        }
        if declared.is_empty() {
            return None;
        }
        for site in &sites {
            if only.is_some_and(|o| o != site.address) || taken(&site.address) {
                continue;
            }
            edits.push((site.start, site.end, cs(&format!("D_{}", site.address))));
        }
        edits.push((function_start, function_start, cs(&declared)));
        Some(edit(source, &edits))
    };
    let mut out = Vec::new();
    if let Some(all) = build(None) {
        out.push((cs(FAMILY), all));
    }
    if types.len() > 1 {
        for address in types.keys().take(MAX_EACH) {
            if let Some(one) = build(Some(address)) {
                out.push((cs(FAMILY_ONE), one));
            }
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "absolute_address_symbol.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, header: &str) -> Vec<(String, String)> {
        variants(&cs(source), &cs("f"), &cs(header)).into_iter().map(|(a, b)| (a.iter().collect(), b.iter().collect())).collect()
    }

    #[test]
    fn a_stored_literal_address_becomes_an_extern_symbol() {
        let got = run("void f(s32 a) {\n    *(s32 *)0x40080270 = a;\n}\n", "typedef int s32;\n");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, FAMILY);
        assert_eq!(got[0].1, "extern s32 D_40080270;\nvoid f(s32 a) {\n    D_40080270 = a;\n}\n");
    }

    #[test]
    fn a_loaded_address_keeps_volatile_and_the_surrounding_expression() {
        let got = run("s32 f(void) {\n    return *(volatile s32 *)0x4007DA34 * 0x108;\n}\n", "");
        assert_eq!(got[0].1, "extern volatile s32 D_4007DA34;\ns32 f(void) {\n    return D_4007DA34 * 0x108;\n}\n");
    }

    #[test]
    fn two_addresses_give_one_child_with_both_and_one_for_each() {
        let got = run("s32 f(void) {\n    return *(s32 *)0x400759F8 - *(s32 *)0x40075A00;\n}\n", "");
        assert_eq!(got.len(), 3);
        assert!(got[0].1.contains("D_400759F8 - D_40075A00") && got[0].1.starts_with("extern s32 D_400759F8;\nextern s32 D_40075A00;\n"));
        assert!(got[1].1.contains("D_400759F8 - *(s32 *)0x40075A00"));
        assert!(got[2].1.contains("*(s32 *)0x400759F8 - D_40075A00"));
    }

    #[test]
    fn a_name_the_header_already_declares_is_left_alone() {
        assert!(run("void f(s32 a) {\n    *(s32 *)0x40080270 = a;\n}\n", "extern u8 D_40080270;\n").is_empty());
    }

    #[test]
    fn indexed_calls_and_conflicting_types_are_not_touched() {
        assert!(run("void f(void) {\n    g(*(s32 *)0x40080270);\n}\n", "").len() == 1);
        assert!(run("s32 f(void) {\n    return *(s32 *)0x40080270 + *(u8 *)0x40080270;\n}\n", "").is_empty());
        assert!(run("void f(void) {\n    int x = 1;\n}\n", "").is_empty());
    }
}
