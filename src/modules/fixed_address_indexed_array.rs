//! Rust-only repair: a table read at a fixed address plus a scaled index, written as an element of the array the game
//! declared there.
//!
//! A draft for a GBA function writes a table the game kept in ROM or work RAM as integer arithmetic,
//! `*(s32 *)(0x030053C0 + (kind * 0xC))`. gcc treats that address as a number: the index is built first, the constant
//! is loaded after it, and a nearby constant is derived from it by an add. The game named the table, so its address is a
//! symbol in the literal pool, loaded before the index is scaled: `extern s32 D_030053C0[][3]; D_030053C0[kind][0]`.
//! Byte arithmetic on a symbol (`*(s32 *)(D_030053C0 + kind * 0xC)`) is still a different tree and does not give the
//! target's order, so the subscript is the child that matters.
//!
//! m2c's integer spelling also loses the access width (`*(s32 *)` where the target reads a byte and the result is
//! truncated), so a narrower element type is offered when the target's assembly has that load.
//!
//! Children, per table: its accesses as array elements (two-dimensional when the stride is a multiple of the element),
//! at the written type and at each narrower type the target loads; and the symbol under the same byte arithmetic (a
//! table read at an odd offset, or at two widths). With several tables, one child with all of them in each form.
//!
//! A read of one member of a record table is drafted at the member's own address (`0x083C46C0`, where the table is at
//! `0x083C46B8`), which the target never loads: it loads the table's and adds the member's offset to that register before
//! the scaled index (`ldr r1, =0x083C46B8; adds r1, #8; adds r0, r0, r1`). The table is then named at the target's own
//! address, with the offset as the second subscript, `D_083C46B8[i][2]`, whether the draft still has the literal or an
//! earlier child already declared `D_083C46C0[][3]` (a 60-instruction function, 360 -> 0).
//!
//! Measured with a GBA game's `old_agbcc -mthumb-interwork -O2`: a 12-instruction leaf 210 -> 0, a 28-instruction
//! state change reading a 12-byte record table 220 -> 0, a 44-instruction one 220 -> 0 and a 28-instruction one reading
//! a byte through an `s32` cast 865 -> 0.

use std::collections::{BTreeMap, BTreeSet};

use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "fixed_address_indexed_array",
    families: &["fixed_address_indexed_array"],
    needs: &["source", "name", "asm"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "fixed_address_indexed_array";
const TABLES: usize = 4;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

/// The index of the `)` closing the `(` at `open`.
fn closing(s: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in s.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The characters outside every parenthesis and bracket, with their places; `->` is left out.
fn top(s: &str) -> Vec<(usize, char)> {
    let mut depth = 0i32;
    let mut out = vec![];
    let mut previous = ' ';
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '>' if previous == '-' => {
                out.pop();
            }
            _ if depth == 0 => out.push((i, c)),
            _ => {}
        }
        previous = c;
    }
    out
}

fn unwrapped(mut s: &str) -> &str {
    loop {
        s = s.trim();
        let chars: Vec<char> = s.chars().collect();
        if s.starts_with('(') && closing(&chars, 0) == Some(chars.len() - 1) {
            s = &s[1..s.len() - 1];
        } else {
            return s;
        }
    }
}

fn literal(s: &str) -> Option<u64> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => s.parse().ok(),
    }
}

fn size(kind: &str) -> u64 {
    match kind {
        "s8" | "u8" => 1,
        "s16" | "u16" => 2,
        _ => 4,
    }
}

/// A term that names a table: a ROM or RAM address, alone or behind a byte-pointer or integer cast. Gives the address
/// and the place of the part to replace (the whole term behind a byte-pointer cast, else the literal).
fn base(term: &str) -> Option<(u64, usize, usize)> {
    let hit = re(r"^[\s(]*(\(\s*(?:u8|s8|char)\s*\*\s*\)\s*|\(\s*(?:s32|u32)\s*\)\s*)?(0x0[238][0-9A-Fa-f]{6})[uU]?[\s)]*$");
    let chars: Vec<char> = term.chars().collect();
    let m = hit.search(&chars, 0)?;
    let digits = text(group(&chars, &m, 2));
    let address = u64::from_str_radix(&digits[2..], 16).ok()?;
    let literal_from = m[4].unwrap();
    let from = match m[2] {
        Some(cast) if text(&chars[cast..literal_from]).contains('*') => cast,
        _ => literal_from,
    };
    let mut to = m[5].unwrap();
    if matches!(chars.get(to), Some('u' | 'U')) {
        to += 1;
    }
    Some((address, from, to))
}

/// `E * K`, `K * E` or `E << n` as (index, stride in bytes); anything else is a byte offset.
fn scaled(term: &str) -> (String, u64) {
    let t = unwrapped(term);
    let marks = top(t);
    let loose = |upto: &[(usize, char)]| upto.iter().any(|&(_, c)| "+-<>&|^?=,!".contains(c));
    if let Some(at) = t.rfind("<<") {
        let before: Vec<_> = marks.iter().copied().filter(|&(i, _)| i < at).collect();
        if marks.iter().any(|&(i, _)| i == at) && !loose(&before) {
            if let Some(n) = literal(&t[at + 2..]).filter(|&n| n < 12) {
                return (unwrapped(&t[..at]).to_string(), 1 << n);
            }
        }
    }
    if let Some(&(at, _)) = marks.iter().rev().find(|&&(_, c)| c == '*') {
        let (left, right) = (t[..at].trim(), t[at + 1..].trim());
        let before: Vec<_> = marks.iter().copied().filter(|&(i, _)| i < at).collect();
        if !left.is_empty() && !loose(&before) && !left.ends_with('*') {
            if let Some(k) = literal(right).filter(|&k| k > 0) {
                return (unwrapped(left).to_string(), k);
            }
            if let Some(k) = literal(left).filter(|&k| k > 0) {
                return (unwrapped(right).to_string(), k);
            }
        }
    }
    (t.to_string(), 1)
}

struct Access {
    from: usize,
    to: usize,
    kind: String,
    index: String,
    stride: u64,
    /// The base literal's own span, for the byte-arithmetic form.
    base_from: usize,
    base_to: usize,
}

fn accesses(clean: &[char], from: usize, to: usize) -> BTreeMap<u64, Vec<Access>> {
    let cast = re(r"\*\s*\(\s*(s8|u8|s16|u16|s32|u32)\s*\*\s*\)\s*(?:\(\s*(?:s32|u32|s16|u16|s8|u8|void)\s*\*+\s*\)\s*)?\(");
    let mut tables: BTreeMap<u64, Vec<Access>> = BTreeMap::new();
    for m in finditer(&cast, clean, from, to) {
        let open = m[1].unwrap() - 1;
        let Some(close) = closing(clean, open) else { continue };
        let inner: String = clean[open + 1..close].iter().collect();
        if !inner.is_ascii() {
            continue;
        }
        let marks = top(&inner);
        let plus: Vec<usize> = marks.iter().filter(|&&(_, c)| c == '+').map(|&(i, _)| i).collect();
        if plus.len() != 1 || marks.iter().any(|&(_, c)| "-<>&|^?=,".contains(c)) {
            continue;
        }
        let terms = [(0, &inner[..plus[0]]), (plus[0] + 1, &inner[plus[0] + 1..])];
        let Some(which) = (0..2).find(|&i| base(terms[i].1).is_some()) else { continue };
        let (offset, term) = terms[which];
        let (address, a, b) = base(term).unwrap();
        let other = terms[1 - which].1;
        if base(other).is_some() || literal(unwrapped(other)).is_some() {
            continue;
        }
        let (index, stride) = scaled(other);
        tables.entry(address).or_default().push(Access {
            from: m[0].unwrap(),
            to: close + 1,
            kind: text(group(clean, &m, 1)),
            index,
            stride,
            base_from: open + 1 + offset + a,
            base_to: open + 1 + offset + b,
        });
    }
    tables
}

/// The kinds of load the target makes through the table's address: from each literal-pool load of `address`, the
/// registers derived from it, up to the first load through one of them. A read the target makes as a word (a pointer
/// table) must not become a byte read because the function loads a byte somewhere else.
fn loaded(address: u64, asm: &str) -> BTreeSet<&'static str> {
    let pool = re(&format!(r"=\s*0[xX]0*{address:X}\b|=\s*D_{address:08X}\b"));
    let instruction = re(r"^\s*([a-z]+)\s+(.*)$");
    let register = re(r"\b(?:r\d+|ip|sl|sb|fp|lr)\b");
    let lines: Vec<Vec<char>> = asm.lines().map(|l| l.to_ascii_lowercase().chars().collect()).collect();
    let originals: Vec<Vec<char>> = asm.lines().map(|l| l.chars().collect()).collect();
    let names = |t: &[char]| -> Vec<String> { finditer(&register, t, 0, t.len()).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect() };
    let mut found = BTreeSet::new();
    for (at, original) in originals.iter().enumerate() {
        if pool.search(original, 0).is_none() {
            continue;
        }
        let Some(first) = names(&lines[at]).first().cloned() else { continue };
        let mut tainted: BTreeSet<String> = BTreeSet::from([first]);
        for line in lines.iter().skip(at + 1).take(40) {
            let Some(m) = instruction.search(line, 0) else { continue };
            let op = text(group(line, &m, 1));
            let operands = text(group(line, &m, 2));
            let code: Vec<char> = operands.split('@').next().unwrap_or("").chars().collect();
            let used = names(&code);
            if op.starts_with("ldr") || op.starts_with("lds") {
                if used.len() > 1 && used[1..].iter().any(|r| tainted.contains(r)) {
                    found.insert(match op.as_str() {
                        "ldrb" => "u8",
                        "ldrsb" | "ldsb" => "s8",
                        "ldrh" => "u16",
                        "ldrsh" | "ldsh" => "s16",
                        _ => "s32",
                    });
                    break;
                }
                if let Some(rd) = used.first() {
                    tainted.remove(rd);
                }
            } else if op == "bl" {
                for r in ["r0", "r1", "r2", "r3"] {
                    tainted.remove(r);
                }
            } else if !(op.starts_with("str") || op.starts_with("cmp") || op.starts_with("push")) {
                let Some(rd) = used.first().cloned() else { continue };
                // `adds r1, r2` and `adds r1, #4` read their destination too; `movs` and three operands do not.
                let reads_first = !op.starts_with("mov") && code.iter().filter(|&&c| c == ',').count() == 1;
                if used.iter().skip(usize::from(!reads_first)).any(|r| tainted.contains(r)) {
                    tainted.insert(rd);
                } else {
                    tainted.remove(&rd);
                }
            }
            if tainted.is_empty() {
                break;
            }
        }
    }
    found
}

/// The element types the target's loads of this table allow in place of the written one.
fn narrower(written: &str, loads: &BTreeSet<&'static str>) -> Vec<&'static str> {
    ["u8", "s8", "u16", "s16"].into_iter().filter(|kind| size(kind) < size(written) && loads.contains(kind)).collect()
}

/// (declaration, edits) writing one table's accesses as array elements of `element` (None: each at its written type,
/// which must be one type).
fn subscripts(address: u64, found: &[Access], element: Option<&str>) -> Option<(String, Vec<Edit>)> {
    member_subscripts(address, 0, found, element)
}

/// `subscripts` for a member `offset` bytes into the rows of the table at `address`.
fn member_subscripts(address: u64, offset: u64, found: &[Access], element: Option<&str>) -> Option<(String, Vec<Edit>)> {
    let kind = element.unwrap_or(&found[0].kind);
    let stride = found[0].stride;
    if found.iter().any(|a| a.stride != stride || (element.is_none() && a.kind != kind)) || stride % size(kind) != 0 {
        return None;
    }
    if offset % size(kind) != 0 || offset >= stride {
        return None;
    }
    let row = stride / size(kind);
    let symbol = format!("D_{address:08X}");
    let declaration = if row == 1 { format!("extern {kind} {symbol}[];\n") } else { format!("extern {kind} {symbol}[][{row}];\n") };
    let inner = if row == 1 { String::new() } else { format!("[{}]", offset / size(kind)) };
    let edits = found.iter().map(|a| (a.from, a.to, cs(&format!("{symbol}[{}]{inner}", a.index)))).collect();
    Some((declaration, edits))
}

/// The `(table, offset)` pairs of the target: a literal-pool address with a constant added to its register before any
/// other use, and no pool word of their sum (that one would be the table's own address).
fn member_bases(asm: &str) -> Vec<(u64, u64)> {
    let lower = asm.to_ascii_lowercase();
    let word = re(r"(?:=|\.4byte\s+)(?:0x|d_)(0[238][0-9a-f]{6})\b");
    let all: Vec<char> = lower.chars().collect();
    let hex = |digits: &[char]| u64::from_str_radix(&text(digits), 16).ok();
    let pool: BTreeSet<u64> = finditer(&word, &all, 0, all.len()).iter().filter_map(|m| hex(group(&all, m, 1))).collect();
    let load = re(r"^\s*ldr\s+(r\d+)\s*,.*=(?:0x|d_)(0[238][0-9a-f]{6})\b");
    let mut out = vec![];
    let lines: Vec<Vec<char>> = lower.lines().map(|l| l.chars().collect()).collect();
    for (at, line) in lines.iter().enumerate() {
        let Some(m) = load.search(line, 0) else { continue };
        let register = text(group(line, &m, 1));
        let Some(address) = hex(group(line, &m, 2)) else { continue };
        let add = re(&format!(r"^\s*adds?\s+{register}\s*,\s*(?:{register}\s*,\s*)?#\s*(0x[0-9a-f]+|\d+)\s*$"));
        let named = re(&format!(r"\b{register}\b"));
        // the first instruction that names the register says how it is used
        let Some(first) = lines[at + 1..].iter().take(12).take_while(|l| !l.contains(&':')).find(|l| named.search(l, 0).is_some()) else { continue };
        let Some(offset) = add.search(first, 0).and_then(|m| literal(&text(group(first, &m, 1)))) else { continue };
        if offset > 0 && !pool.contains(&(address + offset)) && !out.contains(&(address, offset)) {
            out.push((address, offset));
        }
    }
    out
}

/// The table declared at a member's address (`extern s32 D_083C46C0[][3];`, `offset` bytes past `address`) declared at
/// its own, every `D_083C46C0[i][n]` moved on by the member's place. None unless each mention is such an element.
fn redeclared(source: &[char], clean: &[char], end: usize, address: u64, offset: u64) -> Option<Vec<char>> {
    let (old, new) = (format!("D_{:08X}", address + offset), format!("D_{address:08X}"));
    let whole = text(clean);
    if whole.contains(&new) {
        return None;
    }
    let declaration = re(&format!(r"\bextern\s+(?:const\s+)?(s8|u8|s16|u16|s32|u32)\s+({old})\s*\[\s*\]\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]\s*;"));
    let m = declaration.search(clean, 0)?;
    let width = size(&text(group(clean, &m, 1)));
    let row = literal(&text(group(clean, &m, 3)))?;
    if offset % width != 0 {
        return None;
    }
    let mut edits: Vec<Edit> = vec![(m[4]?, m[5]?, cs(&new))];
    let mention = re(&format!(r"\b{old}\b"));
    let second = re(r"\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]");
    for hit in finditer(&mention, clean, 0, clean.len()) {
        let (from, to) = (hit[0]?, hit[1]?);
        if from == m[4]? {
            continue;
        }
        // another function's use, or the bare address: leave the table where it is
        let open = to + clean[to..].iter().position(|c| !c.is_whitespace())?;
        if from >= end || clean[open] != '[' {
            return None;
        }
        let mut depth = 0i32;
        let close = open + clean[open..].iter().position(|&c| {
            depth += i32::from(c == '[') - i32::from(c == ']');
            depth == 0
        })?;
        let n = second.match_at(clean, close + 1)?;
        let place = literal(&text(group(clean, &n, 1)))? + offset / width;
        if place >= row {
            return None;
        }
        edits.push((from, to, cs(&new)));
        edits.push((n[2]?, n[3]?, cs(&place.to_string())));
    }
    (edits.len() > 1).then(|| edit(source, &edits))
}

/// (declaration, edits) putting the table's symbol where its address stood.
fn bytes(address: u64, found: &[Access]) -> (String, Vec<Edit>) {
    let symbol = format!("D_{address:08X}");
    let edits = found.iter().map(|a| (a.base_from, a.base_to, cs(&symbol))).collect();
    (format!("extern u8 {symbol}[];\n"), edits)
}

fn widest(found: &[Access]) -> &str {
    found.iter().max_by_key(|a| size(&a.kind)).map_or("s32", |a| a.kind.as_str())
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some((start, _)) = find(source, name) else { return vec![] };
    let mut tables = accesses(&part.clean, part.opening, part.end);
    let whole = text(&part.clean);
    let mut moved: Vec<(Vec<char>, Vec<char>)> = vec![];
    let members = member_bases(&text(asm));
    for &(base, offset) in &members {
        if let Some(child) = redeclared(source, &part.clean, part.end, base, offset) {
            moved.push((cs(FAMILY), child));
        }
    }
    // A table the source already declares is left to the families that read declarations.
    tables.retain(|address, _| !whole.contains(&format!("D_{address:08X}")));
    if tables.is_empty() {
        return moved;
    }
    let mut line = start;
    while line > 0 && source[line - 1] != '\n' {
        line -= 1;
    }
    let asm = text(asm);
    let child = |parts: &[(String, Vec<Edit>)]| {
        let declarations: String = parts.iter().map(|p| p.0.as_str()).collect();
        let mut edits: Vec<Edit> = parts.iter().flat_map(|p| p.1.iter().cloned()).collect();
        edits.push((line, line, cs(&format!("{declarations}\n"))));
        (cs(FAMILY), edit(source, &edits))
    };
    let mut out = moved;
    for &(base, offset) in &members {
        if let Some(found) = tables.get(&(base + offset)).filter(|_| !whole.contains(&format!("D_{base:08X}"))) {
            if let Some(typed) = member_subscripts(base, offset, found, None) {
                out.push(child(std::slice::from_ref(&typed)));
            }
        }
    }
    if tables.len() > 1 {
        let typed: Vec<_> = tables.iter().filter_map(|(&a, f)| subscripts(a, f, None)).collect();
        if typed.len() > 1 {
            out.push(child(&typed));
        }
        let own: Vec<_> = tables
            .iter()
            .filter_map(|(&a, f)| {
                let loads = loaded(a, &asm);
                narrower(widest(f), &loads).first().map_or_else(|| subscripts(a, f, None), |kind| subscripts(a, f, Some(kind)))
            })
            .collect();
        if own.len() > 1 && own != typed {
            out.push(child(&own));
        }
        let raw: Vec<_> = tables.iter().map(|(&a, f)| bytes(a, f)).collect();
        out.push(child(&raw));
    }
    for (&address, found) in tables.iter().take(TABLES) {
        if let Some(typed) = subscripts(address, found, None) {
            out.push(child(std::slice::from_ref(&typed)));
        }
        for kind in narrower(widest(found), &loaded(address, &asm)) {
            if let Some(narrow) = subscripts(address, found, Some(kind)) {
                out.push(child(std::slice::from_ref(&narrow)));
            }
        }
        out.push(child(&[bytes(address, found)]));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fixed_address_indexed_array.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]), &super::fmt::text(a.get(2).copied().unwrap_or("")));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).iter().map(|(_, t)| text(t)).collect()
    }

    const RECORDS: &str = "void f(u8 *p) {\n    p[8] = (s8) (*(s32 *)(0x030053C0 + (p[5] * 0xC)) + 7);\n}\n";

    #[test]
    fn a_strided_read_is_a_row_of_the_table() {
        let out = children(RECORDS, "");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], "extern s32 D_030053C0[][3];\n\nvoid f(u8 *p) {\n    p[8] = (s8) (D_030053C0[p[5]][0] + 7);\n}\n");
        assert_eq!(out[1], "extern u8 D_030053C0[];\n\nvoid f(u8 *p) {\n    p[8] = (s8) (*(s32 *)(D_030053C0 + (p[5] * 0xC)) + 7);\n}\n");
    }

    const BYTE_LOAD: &str = "ldr r2, _08000048 @ =0x030053C0\nldrb r3, [r0, #0x05]\nlsls r1, r3, #0x01\nadds r1, r1, r3\nlsls r1, r1, #0x02\nadds r1, r1, r2\nldrb r3, [r1, #0x00]\n";

    #[test]
    fn a_word_read_of_the_table_is_not_narrowed_by_another_load() {
        let asm = "ldr r2, _08000048 @ =0x030053C0\nldrb r3, [r0, #0x05]\nlsls r1, r3, #0x01\nadds r1, r1, r2\nldr r3, [r1, #0x00]\nldrb r0, [r3, #0x16]\n";
        assert_eq!(children(RECORDS, asm).len(), 2);
    }

    #[test]
    fn a_narrower_element_needs_the_targets_load() {
        let out = children(RECORDS, BYTE_LOAD);
        assert!(out.iter().any(|t| t.contains("extern u8 D_030053C0[][12];") && t.contains("D_030053C0[p[5]][0] + 7")));
        assert!(!out.iter().any(|t| t.contains("extern u16") || t.contains("extern s16")));
    }

    #[test]
    fn a_byte_offset_is_a_byte_table_only_at_byte_width() {
        let source = "void f(u8 *p) {\n    g(*(s32 *)(0x083C5293 + *(u8 *)0x03003C88));\n}\n";
        assert_eq!(children(source, "").len(), 1);
        let out = children(source, "ldr r0, _08000020 @ =0x083C5293\nldrb r1, [r2, #0x00]\nadds r0, r1, r0\nldrb r2, [r0, #0x00]\n");
        assert!(out[0].contains("extern u8 D_083C5293[];") && out[0].contains("g(D_083C5293[*(u8 *)0x03003C88]);"));
    }

    #[test]
    fn an_element_sized_stride_and_a_shift_are_plain_subscripts() {
        let source = "void f(s32 i) {\n    g(*(s32 *)*(s32 *)(0x03003880 + (i * 4)), *(u16 *)((i << 1) + 0x08022712));\n}\n";
        let out = children(source, "");
        assert!(out[0].contains("extern s32 D_03003880[];") && out[0].contains("extern u16 D_08022712[];"));
        assert!(out[0].contains("g(*(s32 *)D_03003880[i], D_08022712[i]);"));
    }

    #[test]
    fn two_reads_of_one_table_share_its_declaration() {
        let source = "void f(s32 i, s32 j) {\n    *(s32 *)(0x02000100 + (i * 8)) = *(s32 *)(0x02000100 + (j * 8));\n}\n";
        let out = children(source, "");
        assert_eq!(out[0], "extern s32 D_02000100[][2];\n\nvoid f(s32 i, s32 j) {\n    D_02000100[i][0] = D_02000100[j][0];\n}\n");
    }

    const MEMBER: &str = "ldr r1, _08009428 @ =0x083C46B8\nldrb r2, [r4, #0x0C]\nlsls r0, r2, #0x01\nadds r0, r0, r2\nlsls r0, r0, #0x02\nadds r1, #0x08\nadds r0, r0, r1\nldr r0, [r0, #0x00]\n_08009428: .4byte 0x083C46B8\n";

    #[test]
    fn a_members_address_is_the_tables_with_the_offset_as_a_subscript() {
        let named = "extern s32 D_083C46C0[][3];\nvoid f(u8 *p) {\n    g(D_083C46C0[p[12]][0]);\n}\n";
        assert_eq!(children(named, MEMBER), ["extern s32 D_083C46B8[][3];\nvoid f(u8 *p) {\n    g(D_083C46B8[p[12]][2]);\n}\n"]);
        let drafted = "void f(u8 *p) {\n    g(*(s32 *)(0x083C46C0 + (p[12] * 0xC)));\n}\n";
        assert_eq!(children(drafted, MEMBER)[0], "extern s32 D_083C46B8[][3];\n\nvoid f(u8 *p) {\n    g(D_083C46B8[p[12]][2]);\n}\n");
        // past the row, the bare address, the pool holding the sum itself, or no such add: the table stays
        assert!(children(&named.replace("][0]", "][1]"), MEMBER).is_empty());
        assert!(children(&named.replace("g(", "h(D_083C46C0); g("), MEMBER).is_empty());
        assert!(children(named, &format!("{MEMBER}_0800942C: .4byte 0x083C46C0\n")).is_empty());
        assert!(children(named, &MEMBER.replace("adds r1, #0x08", "adds r1, #0x04")).is_empty());
        assert!(children(named, &MEMBER.replace("adds r1, #0x08\n", "ldr r3, [r1, #0x00]\nadds r1, #0x08\n")).is_empty());
    }

    #[test]
    fn leaves_registers_constants_and_declared_tables() {
        assert!(children("void f(s32 i) {\n    *(u16 *)(0x04000000 + (i * 2)) = 0;\n}\n", "").is_empty());
        assert!(children("void f(void) {\n    g(*(s32 *)(0x03000000 + 4));\n}\n", "").is_empty());
        assert!(children("extern u8 D_03000000[];\nvoid f(s32 i) {\n    g(D_03000000[0], *(s32 *)(0x03000000 + i));\n}\n", "").is_empty());
        assert!(children("void f(s32 i) {\n    g(*(s32 *)(0x03000000 + i - 1));\n}\n", "").is_empty());
    }
}
