//! absolute_address_symbol: a store or load through a numeric address, `*(s32 *)0x40080270`, written as the game's
//! own data symbol, `D_40080270`, declared `extern`.
//!
//! Why: a machine draft spells every fixed RAM address as a cast of a literal. SN GCC 2.8.1 and KMC GCC 2.7.2 build that
//! through the assembler's temporary (`lui $at; sw $a0, lo($at)`), while the same access written as an `extern` object
//! uses a real register for the high half (`lui $v0; sw $a0, lo($v0)`), which is what a game's one-store setters
//! and one-load getters look like. Six such accessors of an N64 game judged exact only after this rewrite.
//!
//! A struct pointer local set to a literal base (`g = (Snd *)0x80040000;`) and used only as `g->member` is the same
//! thing spelled through a register: GCC builds the base once and shares its `lui`, where the target built each member
//! as its own symbol, with a `lui` of its own. Each `g->member` becomes `D_<base + offsetof(member)>`, declared with the
//! member's type, and the local and its assignments go (a sound-update leaf of an N64 game, SN GCC 2.7.2). A
//! `((Snd *)0x80040000)->member` at the site is rewritten the same way. The offsets come from the struct's own
//! declaration (`compiler_shape_repairs::fields`: scalars, pointers and arrays of them); anything it can't lay out,
//! another use of the local, or a second base keeps the code as it is.
//!
//! The library only proposes C: the judge decides. The symbol is the one decompdecomp already names for an address
//! (`D_` and eight hex digits), so the link resolves it to the same value the literal had.
use std::collections::BTreeMap;

use super::compiler_shape_repairs::fields;
use super::csource::find;
use super::integer_repair_support::{edit, view, View, IDENT};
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
/// A pointer table read through its raw address: `(void **)0x..` is the table itself (a cursor's start),
/// `*(void **)0x..` its first element. Declared `extern void *D_..[];`, so GCC keeps the symbol's address.
const TABLE_SITE: &str = r"(\*[ \t]*)?\([ \t]*void[ \t]*\*[ \t]*\*[ \t]*\)[ \t]*0[xX]([0-9A-Fa-f]{7,8})\b";
const TABLE: &str = "void *[]";
/// Several distinct addresses make one child per address as well as the child with all of them, up to this many.
const MAX_EACH: usize = 4;

struct Site {
    start: usize,
    end: usize,
    volatile: bool,
    ty: String,
    address: String,
    /// A pointer table's element (`*D_..`) rather than the table.
    element: bool,
}

fn text_of(t: &[char], (a, b): (usize, usize)) -> String {
    t[a..b].iter().collect()
}

/// A member reached through a literal struct base: `(start, end)` of `g->m` or `((T *)0x..)->m`, its address, its type.
struct Member {
    start: usize,
    end: usize,
    address: String,
    ty: String,
}

/// The scalar members of each `typedef struct {...} T;` in `context`: `T -> member -> (offset, type)`. A record laid out
/// twice with different answers is left out.
fn records(context: &[char]) -> BTreeMap<String, BTreeMap<String, (i128, String)>> {
    let mut out: BTreeMap<String, BTreeMap<String, (i128, String)>> = BTreeMap::new();
    let mut broken: Vec<String> = Vec::new();
    for (record, ty, member, offset) in fields(context).unwrap_or_default() {
        let (record, ty, member): (String, String, String) = (record.iter().collect(), ty.iter().collect(), member.iter().collect());
        let entry = out.entry(record.clone()).or_default();
        if let Some(old) = entry.get(&member) {
            if *old != (offset, ty.clone()) {
                broken.push(record);
            }
            continue;
        }
        entry.insert(member, (offset, ty));
    }
    for record in broken {
        out.remove(&record);
    }
    out
}

/// The address of `base + offset` in eight hex digits, `None` past 32 bits.
fn member_address(base: &[char], offset: i128) -> Option<String> {
    let base = i128::from_str_radix(&base.iter().collect::<String>(), 16).ok()?;
    let address = base + offset;
    (address <= 0xFFFF_FFFF).then(|| format!("{address:08X}"))
}

/// The previous character in `clean` before `at` that is not whitespace.
fn before(clean: &[char], at: usize) -> Option<char> {
    clean[..at].iter().rev().copied().find(|c| !c.is_whitespace())
}

/// The next character in `clean` from `at` that is not whitespace.
fn after(clean: &[char], at: usize) -> Option<char> {
    clean[at..].iter().copied().find(|c| !c.is_whitespace())
}

/// `((T *)0xBASE)->member` at the site.
fn cast_members(part: &View, layout: &BTreeMap<String, BTreeMap<String, (i128, String)>>) -> Vec<Member> {
    let clean = &part.clean;
    let site = re(&format!(r"\(\s*\(\s*({IDENT})\s*\*\s*\)\s*0[xX]([0-9A-Fa-f]{{7,8}})[uU]?\s*\)\s*->\s*({IDENT})\b"));
    let mut out = Vec::new();
    for hit in finditer(&site, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let Some(members) = layout.get(&text_of(clean, span(&hit, 1))) else { continue };
        let Some((offset, ty)) = members.get(&text_of(clean, span(&hit, 3))) else { continue };
        if matches!(after(clean, end), Some('[') | Some('(') | Some('.')) || matches!(before(clean, start), Some('.') | Some('>')) {
            continue;
        }
        let Some(address) = member_address(&clean[span(&hit, 2).0..span(&hit, 2).1], *offset) else { continue };
        out.push(Member { start, end, address, ty: ty.clone() });
    }
    out
}

/// A pointer local `T *g;` whose every assignment is the statement `g = (T *)0xBASE;` with one BASE and whose every
/// other use is `g->member`: the member sites, and the spans to delete (the declaration and the assignments, each with
/// its line when the line holds nothing else). Several such locals are all taken.
fn local_members(part: &View, layout: &BTreeMap<String, BTreeMap<String, (i128, String)>>) -> (Vec<Member>, Vec<(usize, usize)>) {
    let clean = &part.clean;
    let declaration = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*\*[ \t]*({IDENT})[ \t]*(?:=[ \t]*\([ \t]*({IDENT})[ \t]*\*[ \t]*\)[ \t]*0[xX]([0-9A-Fa-f]{{7,8}})[uU]?[ \t]*)?;"
    ));
    let (mut members, mut removed) = (Vec::new(), Vec::new());
    'local: for decl in finditer(&declaration, clean, part.opening + 1, part.end) {
        let record = text_of(clean, span(&decl, 1));
        let Some(layout) = layout.get(&record) else { continue };
        let local = text_of(clean, span(&decl, 2));
        let mut bases: Vec<String> = Vec::new();
        if decl[6].is_some() {
            if text_of(clean, span(&decl, 3)) != record {
                continue;
            }
            bases.push(text_of(clean, span(&decl, 4)).to_uppercase());
        }
        let (decl_start, decl_end) = span(&decl, 0);
        let mut drop = vec![(decl_start, decl_end)];
        let assignment = re(&format!(
            r"\b{local}\s*=\s*\(\s*{record}\s*\*\s*\)\s*0[xX]([0-9A-Fa-f]{{7,8}})[uU]?\s*;"
        ));
        for hit in finditer(&assignment, clean, decl_end, part.end) {
            let (start, end) = span(&hit, 0);
            // Only a statement of its own goes: `if (c) g = ...;` or `case 1: g = ...;` would lose or break a statement.
            if !matches!(before(clean, start), Some('{') | Some('}') | Some(';')) {
                continue 'local;
            }
            bases.push(text_of(clean, span(&hit, 1)).to_uppercase());
            drop.push((start, end));
        }
        bases.sort();
        bases.dedup();
        let [base] = &bases[..] else { continue };
        let base: Vec<char> = base.chars().collect();
        let arrow = re(&format!(r"\b{local}\s*->\s*({IDENT})\b"));
        let mut uses = Vec::new();
        for hit in finditer(&arrow, clean, decl_end, part.end) {
            let (start, end) = span(&hit, 0);
            let Some((offset, ty)) = layout.get(&text_of(clean, span(&hit, 1))) else { continue 'local };
            if matches!(after(clean, end), Some('[') | Some('(') | Some('.')) || matches!(before(clean, start), Some('.') | Some('>')) {
                continue 'local;
            }
            let Some(address) = member_address(&base, *offset) else { continue 'local };
            uses.push(Member { start, end, address, ty: ty.clone() });
        }
        // Every mention of the name is the declaration, an assignment or a member use: anything else (`g + 1`,
        // `f(g)`, a second declaration in an inner block, `x.g`) needs the pointer itself.
        let mentions = finditer(&re(&format!(r"\b{local}\b")), clean, part.opening, part.end).len();
        if uses.is_empty() || mentions != drop.len() + uses.len() {
            continue;
        }
        for (start, end) in drop {
            removed.push(whole_line(clean, start, end));
        }
        members.extend(uses);
    }
    (members, removed)
}

/// `(start, end)` widened to its whole line, newline included, when the line holds nothing else.
fn whole_line(clean: &[char], start: usize, end: usize) -> (usize, usize) {
    let line_start = clean[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let line_end = clean[end..].iter().position(|&c| c == '\n').map_or(clean.len(), |p| end + p + 1);
    let blank_around = clean[line_start..start].iter().all(|c| c.is_whitespace()) && clean[end..line_end].iter().all(|c| c.is_whitespace());
    if blank_around { (line_start, line_end) } else { (start, end) }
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
        sites.push(Site { start, end, volatile, ty: text_of(clean, span(&hit, 2)), address, element: false });
    }
    for hit in finditer(&re_m(TABLE_SITE), clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let address = text_of(clean, span(&hit, 2)).to_uppercase();
        let address = format!("{address:0>8}");
        sites.push(Site { start, end, volatile: false, ty: TABLE.to_string(), address, element: hit[2].is_some() });
    }
    let Some((function_start, _)) = find(source, name) else { return vec![] };
    let layout = if clean[part.opening..part.end].contains(&'>') {
        records(&[header, &['\n'], &source[..function_start]].concat())
    } else {
        BTreeMap::new()
    };
    let (mut local, removed) = local_members(&part, &layout);
    let cast = cast_members(&part, &layout);
    for member in cast {
        sites.push(Site { start: member.start, end: member.end, volatile: false, ty: member.ty, address: member.address, element: false });
    }
    // One declared type per address; two spellings of one address would need two incompatible declarations.
    let mut types: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for site in &sites {
        let entry = types.entry(site.address.clone()).or_insert((site.ty.clone(), site.volatile));
        if entry.0 != site.ty || entry.1 != site.volatile {
            return vec![];
        }
    }
    // The locals' members join the all-sites child only; alone, an address would still leave the shared base.
    let mut all_types = types.clone();
    for member in &local {
        let entry = all_types.entry(member.address.clone()).or_insert((member.ty.clone(), false));
        if entry.0 != member.ty || entry.1 {
            local.clear();
            all_types = types.clone();
            break;
        }
    }
    if sites.is_empty() && local.is_empty() {
        return vec![];
    }
    // The symbol must be free: a name the function or the shared header already declares keeps its own type.
    let context: String = [&super::csource::blank(header)[..], &['\n'], &clean[..part.opening]].concat().iter().collect();
    let taken = |address: &str| re(&format!(r"\bD_{address}\b")).search(&cs(&context), 0).is_some();
    // A local's member whose name is taken keeps the local: dropping it needs every member rewritten.
    let local_free = local.iter().all(|m| !taken(&m.address));
    let build = |only: Option<&str>| -> Option<Text> {
        let mut edits: Vec<Edit> = Vec::new();
        let mut declared = String::new();
        let with_local = only.is_none() && local_free && !local.is_empty();
        let types = if with_local { &all_types } else { &types };
        for (address, (ty, volatile)) in types {
            if only.is_some_and(|o| o != address) || taken(address) {
                continue;
            }
            declared += &if ty == TABLE {
                format!("extern void *D_{address}[];\n")
            } else {
                format!("extern {}{} D_{};\n", if *volatile { "volatile " } else { "" }, ty, address)
            };
        }
        if declared.is_empty() {
            return None;
        }
        for site in &sites {
            if only.is_some_and(|o| o != site.address) || taken(&site.address) {
                continue;
            }
            let star = if site.element { "*" } else { "" };
            edits.push((site.start, site.end, cs(&format!("{star}D_{}", site.address))));
        }
        if with_local {
            for member in &local {
                edits.push((member.start, member.end, cs(&format!("D_{}", member.address))));
            }
            for &(start, end) in &removed {
                edits.push((start, end, vec![]));
            }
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
    fn a_pointer_tables_raw_address_becomes_an_extern_array() {
        let got = run("void f(void **p) {\n    p = (void **)0x8014B7B0;\n    g(*(void **)0x8014B7B0);\n}\n", "");
        assert_eq!(got[0].1, "extern void *D_8014B7B0[];\nvoid f(void **p) {\n    p = D_8014B7B0;\n    g(*D_8014B7B0);\n}\n");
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

    const SND: &str = "typedef struct {\n    u8 pad[0x158];\n    u16 cnt;\n    u16 idx;\n} Snd;\n\n";

    #[test]
    fn a_struct_pointer_local_at_a_literal_base_becomes_one_symbol_per_member() {
        let source = format!(
            "{SND}void f(void) {{\n    u16 c;\n    Snd *g;\n\n    if (a) {{\n        g = (Snd *)0x80040000;\n        c = g->cnt;\n        g->idx = g->idx + 1;\n        g->cnt = c + 1;\n        return;\n    }}\n    g = (Snd *)0x80040000;\n    g->cnt = g->cnt - 1;\n}}\n"
        );
        let got = run(&source, "");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, FAMILY);
        assert_eq!(
            got[0].1,
            format!(
                "{SND}extern u16 D_80040158;\nextern u16 D_8004015A;\nvoid f(void) {{\n    u16 c;\n\n    if (a) {{\n        c = D_80040158;\n        D_8004015A = D_8004015A + 1;\n        D_80040158 = c + 1;\n        return;\n    }}\n    D_80040158 = D_80040158 - 1;\n}}\n"
            )
        );
    }

    #[test]
    fn a_cast_base_at_the_site_and_an_initialised_local_are_rewritten_too() {
        let got = run(&format!("{SND}u16 f(void) {{\n    return ((Snd *)0x80040000)->idx;\n}}\n"), "");
        assert_eq!(got[0].1, format!("{SND}extern u16 D_8004015A;\nu16 f(void) {{\n    return D_8004015A;\n}}\n"));
        let got = run(&format!("{SND}void f(void) {{\n    Snd *g = (Snd *)0x80040000;\n    g->cnt = 0;\n}}\n"), "");
        assert_eq!(got[0].1, format!("{SND}extern u16 D_80040158;\nvoid f(void) {{\n    D_80040158 = 0;\n}}\n"));
    }

    #[test]
    fn a_struct_pointer_local_with_any_other_use_is_kept() {
        let none = |body: &str| assert!(run(&format!("{SND}void f(void) {{\n    Snd *g;\n{body}}}\n"), "").is_empty(), "{body}");
        // two bases, the pointer itself read, an assignment under an `if`, a member the layout lacks, a second declaration
        none("    g = (Snd *)0x80040000;\n    g->cnt = 1;\n    g = (Snd *)0x80050000;\n    g->cnt = 2;\n");
        none("    g = (Snd *)0x80040000;\n    g->cnt = 1;\n    h(g);\n");
        none("    if (a) g = (Snd *)0x80040000;\n    g->cnt = 1;\n");
        none("    g = (Snd *)0x80040000;\n    g->pad[3] = 1;\n");
        none("    g = (Snd *)0x80040000;\n    g->other = 1;\n");
        none("    g = (Snd *)0x80040000;\n    g->cnt = 1;\n    {\n        Snd *g = p;\n        g->cnt = 2;\n    }\n");
        none("    g = q;\n    g->cnt = 1;\n");
        // a record it cannot lay out (a nested struct) makes no child
        let nested = "typedef struct { Snd s; u16 n; } Outer;\n";
        assert!(run(&format!("{SND}{nested}void f(void) {{\n    Outer *g;\n    g = (Outer *)0x80040000;\n    g->n = 1;\n}}\n"), "").is_empty());
        // a member name the header already declares keeps the local
        assert!(run(&format!("{SND}void f(void) {{\n    Snd *g;\n    g = (Snd *)0x80040000;\n    g->cnt = 1;\n}}\n"), "extern s16 D_80040158;\n").is_empty());
    }
}
