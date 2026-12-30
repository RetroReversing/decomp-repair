//! Rust-only repair: a function's symbol used as data at constant offsets (`M2C_FIELD(&func_X_raw_slot_N, s32 *,
//! 0x150)`, `((s8 *)&func_X_raw_slot_N + 0xBC)`) written as the globals at those addresses (`D_<addr>`), each with
//! its own extern.
//!
//! N64 overlays that share one VRAM range are split per slot, and the app names a slot's data after whatever symbol
//! of another slot sits at the same address, a function. m2c then reads every state word of the overlay as an offset
//! from that one symbol. GCC 2.7.2 (SN64 2.7.2, `-O2`) relates the constant addresses of one symbol to one base
//! register (cse's related values), so the draft shares `lui`/`addiu` pairs that the target, built from separate
//! globals, does not: separate symbols are never related. `global_offset_symbol` and `offset_symbol_split` read only
//! `D_` bases, so they gave no child here.
//!
//! Evidence: a 1206-instruction N64 actor update in an overlay slot (SN64 GCC 2.7.2, `-G0 -mips3 -O2`), whose saved
//! draft read about twenty state words through a code symbol of another slot: the split took 35623 -> 25503, and the
//! function then matched with each state word its own `D_` global. A field's type comes from its `M2C_FIELD` (`s32 *`
//! gives `extern s32 D_x;`, `s32 **` gives `extern s32 *D_x;`); an address-only use with no typed read is declared
//! `s32`. A site whose address already has a declaration of another type is left alone.
//!
//! The address is also written with the cast outside the parentheses (`(unsigned char *)(&sym) + 0xD4`), and the slot
//! symbol may have been renamed since, so that its name no longer says its address. Then only the target's listing can:
//! the `lui` of `%hi(sym + K)` and the instruction with `%lo(sym + K)` carry the two halves of the address in their
//! words. Without such a pair for exactly `K`, a renamed symbol's site is left alone, and only a symbol m2c declared
//! `M2C_UNK` (no type of its own) counts, so a typed struct global's members are never pulled apart. Evidence: two N64
//! functions (KMC 2.7.2 `-O2`) whose draft addresses of a renamed symbol folded into `addiu` off one register where
//! the target loads each with its own pair (250 -> 0 and 280 -> 0).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::re;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "code_symbol_offset_split",
    families: &["code_symbol_offset_split"],
    needs: &["source", "name", "asm"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "code_symbol_offset_split";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const SYMBOL: &str = r"func_[0-9A-Fa-f]{8}\w*";
const REACH: i64 = 0x10000;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn grp(t: &[char], m: &[Option<usize>], k: usize) -> Option<Text> {
    Some(t[m.get(2 * k).copied().flatten()?..m.get(2 * k + 1).copied().flatten()?].to_vec())
}

fn number(t: &[char]) -> Option<i64> {
    let t = st(t);
    let t = t.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(h) => i64::from_str_radix(h, 16).ok(),
        None => t.parse().ok(),
    }
}

/// `T *` / `T **` from M2C_FIELD as the declared type of the object it points to: `T` / `T *`.
fn pointee(kind: &str) -> Option<String> {
    let k: String = kind.split_whitespace().collect::<Vec<_>>().join(" ");
    let k = k.strip_suffix('*')?.trim_end().to_string();
    Some(k)
}

fn declaration(kind: &str, name: &str) -> String {
    match kind.find('*') {
        Some(i) => format!("extern {} {}{name};\n", kind[..i].trim_end(), &kind[i..].replace(' ', "")),
        None => format!("extern {kind} {name};\n"),
    }
}

/// The addresses the listing gives each `symbol + offset`: the high half from the `lui` of `%hi`, the signed low half
/// from every instruction with `%lo`, both read from the words in the line's comment. A label the words give two
/// addresses for gets none.
fn materialised(asm: &[char]) -> BTreeMap<(String, i64), i64> {
    let text = st(asm);
    let mut high: BTreeMap<(String, i64), Option<i64>> = BTreeMap::new();
    let mut low: BTreeMap<(String, i64), Vec<i64>> = BTreeMap::new();
    for line in text.lines() {
        let Some((comment, code)) = line.split_once("*/") else { continue };
        let Some(word) = comment.split_whitespace().last().filter(|w| w.len() == 8).and_then(|w| i64::from_str_radix(w, 16).ok()) else { continue };
        let code = code.trim();
        let (kind, rest) = match (code.split_once("%hi("), code.split_once("%lo(")) {
            (Some((_, rest)), None) if code.starts_with("lui") => (true, rest),
            (None, Some((_, rest))) => (false, rest),
            _ => continue,
        };
        let Some((label, _)) = rest.split_once(')') else { continue };
        let Some((symbol, offset)) = label.split_once('+') else { continue };
        let Some(offset) = number(&offset.chars().collect::<Vec<_>>()) else { continue };
        let key = (symbol.trim().to_string(), offset);
        let half = word & 0xFFFF;
        if kind {
            let seen = high.entry(key).or_insert(Some(half));
            if *seen != Some(half) {
                *seen = None;
            }
        } else {
            low.entry(key).or_default().push(if half >= 0x8000 { half - 0x10000 } else { half });
        }
    }
    let mut out = BTreeMap::new();
    for (key, lows) in low {
        let Some(Some(h)) = high.get(&key) else { continue };
        let address = ((h << 16) + lows[0]) & 0xFFFF_FFFF;
        if lows.iter().all(|l| *l == lows[0]) && address >= 0x8000_0000 {
            out.insert(key, address);
        }
    }
    out
}

/// Whether the sum starting at `start` and ending at `end` is a whole operand: nothing before it takes the cast alone
/// (a dereference, another cast, a subtraction) and nothing after it takes the offset alone (`* 4`, `/ 2`).
fn whole_operand(clean: &[char], start: usize, end: usize) -> bool {
    let before = st(&clean[..start]);
    let before = before.trim_end();
    let opens = before.ends_with(['=', '(', ',', '{', ';', '?', ':']) || before.ends_with("return");
    let next = clean[end..].iter().find(|c| !c.is_whitespace());
    opens && matches!(next, Some(';' | ')' | ',' | ':' | '?' | '=' | '!' | '<' | '>'))
}

struct Site {
    start: usize,
    end: usize,
    /// The replacement text, with `@` standing for the new symbol.
    text: String,
    name: String,
    kind: Option<String>,
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let before = &clean[..part.opening];
    // The code symbols declared as data: `extern T func_X;` (no parameter list).
    let data = re(&format!(r"(?m)^[ \t]*extern\s+{IDENT}[\s*]*({SYMBOL})\s*;"));
    let mut symbols: Vec<String> = data.find_all(before).iter().filter_map(|m| grp(before, m, 1).map(|t| st(&t))).collect();
    let listed = materialised(asm);
    let unknown = re(&format!(r"(?m)^[ \t]*extern\s+M2C_UNK\s+({IDENT})\s*;"));
    for m in unknown.find_all(before) {
        let Some(symbol) = grp(before, &m, 1).map(|t| st(&t)) else { continue };
        if !symbol.starts_with("func_") && !symbol.starts_with("D_") && listed.keys().any(|(s, _)| *s == symbol) {
            symbols.push(symbol);
        }
    }
    if symbols.is_empty() {
        return vec![];
    }
    // What `D_` names are already declared, and as what.
    let declared_rx = re(&format!(r"(?m)^[ \t]*extern\s+((?:(?:unsigned|signed|const|volatile|struct)\s+)*{IDENT}[\s*]*?)\s*\b(D_[0-9A-Fa-f]{{8}})\s*(\[)?"));
    let mut declared: BTreeMap<String, String> = BTreeMap::new();
    for m in declared_rx.find_all(clean) {
        let kind = st(&grp(clean, &m, 1).unwrap());
        let kind = if m[6].is_some() { format!("{}[]", kind.trim()) } else { kind.split_whitespace().collect::<Vec<_>>().join(" ").replace(" *", " *") };
        declared.insert(st(&grp(clean, &m, 2).unwrap()).to_uppercase(), kind);
    }
    let mut sites: Vec<Site> = vec![];
    for symbol in &symbols {
        let coded = symbol.strip_prefix("func_").and_then(|rest| rest.get(..8)).and_then(|h| i64::from_str_radix(h, 16).ok());
        let address = |off: i64| match coded {
            Some(base) => (0..REACH).contains(&off).then_some(base + off),
            None => listed.get(&(symbol.clone(), off)).copied(),
        };
        let esc = symbol.to_string();
        let field = re(&format!(r"M2C_FIELD\(\s*&\s*{esc}\s*,\s*([^,()]+?)\s*,\s*({NUM})\s*\)"));
        let bytes = re(&format!(r"\(\s*\(\s*(?:s8|u8|char|unsigned\s+char|signed\s+char)\s*\*\s*\)\s*&\s*{esc}\s*\+\s*({NUM})\s*\)"));
        for m in field.find_all(&clean[..part.end]) {
            if m[0].unwrap() < part.opening {
                continue;
            }
            let (Some(kind), Some(off)) = (grp(clean, &m, 1).and_then(|k| pointee(&st(&k))), grp(clean, &m, 2).and_then(|t| number(&t))) else { continue };
            let Some(at) = address(off) else { continue };
            let name = format!("D_{at:08X}");
            sites.push(Site { start: m[0].unwrap(), end: m[1].unwrap(), text: "@".into(), name, kind: Some(kind) });
        }
        for m in bytes.find_all(&clean[..part.end]) {
            if m[0].unwrap() < part.opening {
                continue;
            }
            let Some(off) = grp(clean, &m, 1).and_then(|t| number(&t)) else { continue };
            let Some(at) = address(off) else { continue };
            let name = format!("D_{at:08X}");
            sites.push(Site { start: m[0].unwrap(), end: m[1].unwrap(), text: "((s8 *)&@)".into(), name, kind: None });
        }
        // `(u8 *)(&sym) + K`, without parentheses around the whole sum.
        let loose = re(&format!(r"\(\s*((?:s8|u8|char|unsigned\s+char|signed\s+char)\s*\*)\s*\)\s*(?:\(\s*(?&)\s*{esc}\s*\)|(?&)\s*{esc}\b)\s*\+\s*({NUM})\b"));
        for m in loose.find_all(&clean[..part.end]) {
            let (start, end) = (m[0].unwrap(), m[1].unwrap());
            if start < part.opening || !whole_operand(clean, start, end) || sites.iter().any(|s| s.start < end && start < s.end) {
                continue;
            }
            let (Some(cast), Some(off)) = (grp(clean, &m, 1), grp(clean, &m, 2).and_then(|t| number(&t))) else { continue };
            let Some(at) = address(off) else { continue };
            let name = format!("D_{at:08X}");
            sites.push(Site { start, end, text: format!("(({})&@)", st(&cast)), name, kind: None });
        }
    }
    // One type per new symbol: its typed reads must agree, and with an existing declaration.
    let mut kinds: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut bad: Vec<String> = vec![];
    for s in &sites {
        if let Some(k) = &s.kind {
            match kinds.get(&s.name) {
                Some(Some(prev)) if prev != k => bad.push(s.name.clone()),
                _ => {
                    kinds.insert(s.name.clone(), Some(k.clone()));
                }
            }
        } else {
            kinds.entry(s.name.clone()).or_insert(None);
        }
    }
    for (n, k) in &kinds {
        if let (Some(d), Some(k)) = (declared.get(n), k) {
            if d.replace(' ', "") != k.replace(' ', "") {
                bad.push(n.clone());
            }
        }
    }
    sites.retain(|s| !bad.contains(&s.name));
    if sites.is_empty() {
        return vec![];
    }
    // The new externs go before the function's line.
    let head = re(&format!(r"\b{}\s*\(", st(&super::escape(name)))).find_all(before);
    let Some(last) = head.last() else { return vec![] };
    let point = before[..last[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let build = |chosen: &[&Site]| -> Text {
        let mut edits: Vec<(usize, usize, Text)> = chosen.iter().map(|s| (s.start, s.end, cs(&s.text.replace('@', &s.name)))).collect();
        let mut externs = String::new();
        let mut names: Vec<&String> = chosen.iter().map(|s| &s.name).collect();
        names.sort();
        names.dedup();
        for n in names {
            if declared.contains_key(n) {
                continue;
            }
            let kind = kinds.get(n).cloned().flatten().unwrap_or_else(|| "s32".into());
            externs.push_str(&declaration(&kind, n));
        }
        edits.push((point, point, cs(&externs)));
        edit(source, &edits)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let all: Vec<&Site> = sites.iter().collect();
    out.push((cs(FAMILY), build(&all)));
    let typed: Vec<&Site> = sites.iter().filter(|s| s.kind.is_some()).collect();
    if !typed.is_empty() && typed.len() < all.len() {
        out.push((cs(FAMILY), build(&typed)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "code_symbol_offset_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80000C3C_raw_slot_07"), &[]).into_iter().map(|(_, t)| st(&t)).collect()
    }

    const RENAMED: &str = "extern M2C_UNK stepFollower;\n\nvoid f(void) {\n    a = (unsigned char *)(&stepFollower) + 0xD4;\n    b = (unsigned char *)(&stepFollower) + 0xA8;\n}\n";
    const LISTING: &str = "/* 0 80160000 3C028017 */  lui        $v0, %hi(stepFollower + 0xD4)\n/* 4 80160004 24428824 */  addiu      $v0, $v0, %lo(stepFollower + 0xD4)\n/* 8 80160008 3C028017 */  lui        $v0, %hi(stepFollower+0xA8)\n/* C 8016000C 244287F8 */  addiu      $v0, $v0, %lo(stepFollower+0xA8)\n";

    #[test]
    fn a_renamed_symbol_takes_its_addresses_from_the_listing() {
        let got: Vec<String> = variants(&cs(RENAMED), &cs("f"), &cs(LISTING)).into_iter().map(|(_, t)| st(&t)).collect();
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].contains("a = ((unsigned char *)&D_80168824);\n    b = ((unsigned char *)&D_801687F8);\n"), "{}", got[0]);
        assert!(got[0].contains("extern s32 D_801687F8;\nextern s32 D_80168824;\n"), "{}", got[0]);
    }

    #[test]
    fn a_renamed_symbol_needs_its_pair_and_an_unknown_type() {
        let none = |src: &str, asm: &str| assert!(variants(&cs(src), &cs("f"), &cs(asm)).is_empty(), "{src}");
        none(RENAMED, "");
        none(&RENAMED.replace("M2C_UNK", "s32"), LISTING);
        // A sum the offset or the cast does not end or start.
        none(&RENAMED.replace("+ 0xD4;", "+ 0xD4 * n;").replace("b = ", "b = *"), LISTING);
        none(&RENAMED.replace("a = ", "a = n - ").replace("+ 0xA8;", "+ 0xA8 / 2;"), LISTING);
        // No `lui` for the offset.
        none(RENAMED, &LISTING.lines().filter(|l| !l.contains("lui")).collect::<Vec<_>>().join("\n"));
    }

    #[test]
    fn splits_fields_and_addresses_into_globals() {
        let src = "extern s32 func_800024CC_raw_slot_20;\nvoid f(s32 *);\n\nvoid func_80000C3C_raw_slot_07(void) {\n    M2C_FIELD(&func_800024CC_raw_slot_20, s32 *, 0x150) += 1;\n    *M2C_FIELD(&func_800024CC_raw_slot_20, s32 **, 0x148) = 0;\n    f((s32 *)((s8 *)&func_800024CC_raw_slot_20 + 0xBC));\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 2, "{got:#?}");
        let all = &got[0];
        assert!(all.contains("extern s32 D_8000261C;\nextern s32 *D_80002614;\nextern s32 D_80002588;\nvoid func_80000C3C") || all.contains("extern s32 D_80002588;\nextern s32 *D_80002614;\nextern s32 D_8000261C;\nvoid func_80000C3C"), "{all}");
        assert!(all.contains("    D_8000261C += 1;\n    *D_80002614 = 0;\n    f((s32 *)((s8 *)&D_80002588));\n"), "{all}");
        // The typed reads alone.
        assert!(got[1].contains("f((s32 *)((s8 *)&func_800024CC_raw_slot_20 + 0xBC));"));
    }

    #[test]
    fn keeps_an_existing_declaration_and_skips_a_conflicting_one() {
        let src = "extern s32 func_800024CC_raw_slot_20;\nextern s32 D_8000261C;\nextern s16 D_80002600;\n\nvoid func_80000C3C_raw_slot_07(void) {\n    M2C_FIELD(&func_800024CC_raw_slot_20, s32 *, 0x150) = 1;\n    M2C_FIELD(&func_800024CC_raw_slot_20, s32 *, 0x134) = 2;\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("    D_8000261C = 1;\n    M2C_FIELD(&func_800024CC_raw_slot_20, s32 *, 0x134) = 2;\n"), "{}", got[0]);
        assert_eq!(got[0].matches("extern s32 D_8000261C;").count(), 1);
    }

    #[test]
    fn leaves_called_functions_alone() {
        let src = "void func_800024CC_raw_slot_20(void);\n\nvoid func_80000C3C_raw_slot_07(void) {\n    func_800024CC_raw_slot_20();\n}\n";
        assert!(run(src).is_empty());
    }
}
