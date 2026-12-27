//! Rust-only repair: a local holding a constant work-RAM address, written as the record object the game declared there
//! (`extern struct R_03002AD0 D_03002AD0;`).
//!
//! m2c keeps the address in a local and reaches the object by offsets (`base = 0x03002AD0; *(u8 *)(base + 0x61)`,
//! `p = (u16 *)0x03005960; p[1]`). agbcc then folds the offset into the constant, or keeps the local in a register of
//! its own. With a named object the address is one symbol, every field an offset from it, and the bare address
//! `&D_...`. The record's layout comes from the accesses themselves: every offset, width and signedness used through
//! the local, padded in between. A JSON rule can't say it: the number of members and their padding are computed from
//! all uses of the local, and every use is rewritten.
//!
//! Children: the record alone; with the other fixed work-RAM words named too (`ram_address_symbol_inline`); and with
//! the two steps that pay off only on top of it: `s = R.a + R.b; R.b = s; ... (s << 16) >> 18` written as
//! `R.b += R.a; ... R.b >> 2` (the sign extension is the signed member's own), and a local holding one literal written
//! into the stores that read it.
//!
//! A GBA game (agbcc -O2): a 33-instruction timer step 285 -> 0 (record alone 415 with the old sum), a 28-instruction
//! two-arm store and call 460 -> 0 with the second child (record alone 370).

use std::collections::BTreeMap;

use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{carried_store_arms_repairs, cs, ram_address_symbol_inline, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ram_local_record",
    families: &["ram_local_record"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ram_local_record";
const INTEGER: &str = r"(?:unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|[su](?:8|16|32)|char|short|int)";

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// (width, signed) of an integer type spelling; `char` is unsigned on ARM.
fn integer(kind: &str) -> Option<(u32, bool)> {
    let kind = kind.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(match kind.as_str() {
        "u8" | "unsigned char" | "char" => (1, false),
        "s8" | "signed char" => (1, true),
        "u16" | "unsigned short" => (2, false),
        "s16" | "signed short" | "short" => (2, true),
        "u32" | "unsigned int" => (4, false),
        "s32" | "signed int" | "int" => (4, true),
        _ => return None,
    })
}

/// Every place `name` occurs in `s[from..to]` as a whole identifier that is not a member.
fn occurrences(s: &[char], name: &str, from: usize, to: usize) -> Vec<usize> {
    let n: Vec<char> = name.chars().collect();
    (from..(to + 1).saturating_sub(n.len()))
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

fn literal(word: &str) -> Option<u32> {
    let word = word.trim_end_matches(['u', 'U', 'l', 'L']);
    match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

/// A local that holds one work-RAM address, with the accesses through it.
struct Held {
    address: u32,
    members: BTreeMap<u32, (u32, bool)>,
    edits: Vec<(usize, usize, Option<u32>)>,
    remove: [(usize, usize); 2],
    cast: String,
}

/// The first local of the function that holds a work-RAM address and whose every access has a known offset and width.
fn held(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Held> {
    let assign = re(r"\b([A-Za-z_]\w*)\s*=\s*(?:\(\s*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?\s*\**\s*\)\s*)*(0x0[23][0-9A-Fa-f]{6})[uUlL]*\s*;");
    'local: for m in finditer(&assign, clean, opening, end) {
        let local = text(group(clean, &m, 1));
        let Some(address) = literal(&text(group(clean, &m, 2))) else { continue };
        let name_at = m[2].unwrap();
        let declare = re(&format!(r"(?:[;{{])\s*((?:{INTEGER}|void)\b)\s*(\*?)\s*{local}\s*;"));
        let Some(d) = finditer(&declare, clean, opening, end).into_iter().next() else { continue };
        let kind = text(group(clean, &d, 1));
        let pointer = !group(clean, &d, 2).is_empty();
        let decl_from = d[2].unwrap();
        let decl_to = d[1].unwrap();
        // The unit a pointer local's `[k]` and `+ k` count in.
        let element = if pointer { integer(&kind) } else { None };
        let unit = element.map_or(1, |e| e.0);
        let mut members: BTreeMap<u32, (u32, bool)> = BTreeMap::new();
        let mut edits = vec![];
        for at in occurrences(clean, &local, opening, end) {
            if at == name_at || (decl_from..decl_to).contains(&at) {
                continue;
            }
            let after = at + local.len();
            let head = text(&clean[opening..at]);
            let tail = text(&clean[after..end]);
            let next = tail.trim_start();
            // Written again, stepped or its address taken: not one constant.
            if next.starts_with("++") || next.starts_with("--") || head.trim_end().ends_with("++") || head.trim_end().ends_with("--")
                || (next.starts_with('=') && !next.starts_with("==") && !head.trim_end().ends_with('*'))
                || re(r"(?:^|[(,=;{]|return)\s*&\s*$").search(&clean[opening..at], 0).is_some()
                || (!head.trim_end().ends_with('*') && re(r"^\s*(?:[-+*/%&|^]|<<|>>)=").search(&clean[after..end], 0).is_some())
            {
                continue 'local;
            }
            let cast_offset = re(&format!(r"\*\s*\(\s*({INTEGER})\s*\*\s*\)\s*\(\s*(\(\s*[us]8\s*\*\s*\)\s*)?$"));
            let cast_direct = re(&format!(r"\*\s*\(\s*({INTEGER})\s*\*\s*\)\s*$"));
            let before = &clean[opening..at];
            let plus = re(r"^\s*(?:\+\s*(0x[0-9A-Fa-f]+|\d+)\s*)?\)");
            let index = re(r"^\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\]");
            let (from, to, offset, kind) = if let (Some(c), Some(p)) =
                (cast_offset.search(before, 0), plus.search(&clean[after..end], 0))
            {
                let bytes = !group(before, &c, 2).is_empty();
                let k = if p[2].is_some() { literal(&text(group(&clean[after..end], &p, 1)))? } else { 0 };
                let Some(access) = integer(&text(group(before, &c, 1))) else { continue 'local };
                (opening + c[0]?, after + p[1]?, k * if bytes { 1 } else { unit }, access)
            } else if let Some(c) = cast_direct.search(before, 0) {
                if next.starts_with('[') || next.starts_with("->") {
                    continue 'local;
                }
                let Some(access) = integer(&text(group(before, &c, 1))) else { continue 'local };
                (opening + c[0]?, after, 0, access)
            } else if let Some(k) = index.search(&clean[after..end], 0) {
                let Some(access) = element else { continue 'local };
                (at, after + k[1]?, literal(&text(group(&clean[after..end], &k, 1)))? * unit, access)
            } else if next.starts_with('[') || next.starts_with("->") || next.starts_with('.') {
                continue 'local;
            } else if let Some(star) = re(r"(?:^|[(,=;{?:!&|+\-*/<>~^]|return)\s*(\*)\s*$").search(before, 0) {
                let Some(access) = element else { continue 'local };
                (opening + star[2]?, after, 0, access)
            } else {
                edits.push((at, after, None));
                continue;
            };
            if offset % kind.0 != 0 || offset > 0x10000 {
                continue 'local;
            }
            let member = members.entry(offset).or_insert(kind);
            if member.0 != kind.0 {
                continue 'local;
            }
            member.1 |= kind.1;
            edits.push((from, to, Some(offset)));
        }
        let mut reach = 0;
        for (&offset, &(width, _)) in &members {
            if offset < reach {
                continue 'local;
            }
            reach = offset + width;
        }
        if members.is_empty() {
            continue;
        }
        let set_from = m[0]?;
        let set_to = (set_from..end).find(|&i| clean[i] == ';')? + 1;
        let cast = if pointer { format!("({kind} *)") } else { format!("({kind})") };
        return Some(Held {
            address,
            members,
            edits,
            remove: [removal(source, decl_from, decl_to), removal(source, set_from, set_to)],
            cast,
        });
    }
    None
}

fn declaration(address: u32, members: &BTreeMap<u32, (u32, bool)>) -> String {
    let mut body = String::new();
    let mut reach = 0;
    for (&offset, &(width, signed)) in members {
        if offset > reach {
            body.push_str(&format!(" u8 pad{reach:X}[0x{:X}];", offset - reach));
        }
        body.push_str(&format!(" {}{} unk{offset:X};", if signed { "s" } else { "u" }, width * 8));
        reach = offset + width;
    }
    format!("struct R_{address:08X} {{{body} }};\nextern struct R_{address:08X} D_{address:08X};\n")
}

/// One record per held local, up to four.
fn records(source: &[char], name: &[char]) -> Option<(Vec<char>, BTreeMap<u32, BTreeMap<u32, (u32, bool)>>)> {
    let mut current = source.to_vec();
    let mut made = BTreeMap::new();
    for _ in 0..4 {
        let part = view(&current, name)?;
        let Some(found) = held(&current, &part.clean, part.opening, part.end) else { break };
        let symbol = format!("D_{:08X}", found.address);
        // An address the source already names is not this repair's to declare.
        if !occurrences(&part.clean, &symbol, 0, part.clean.len()).is_empty() {
            break;
        }
        let (start, _) = find(&current, name)?;
        let mut line = start;
        while line > 0 && current[line - 1] != '\n' {
            line -= 1;
        }
        let mut edits: Vec<Edit> = found
            .edits
            .iter()
            .map(|&(from, to, offset)| {
                let new = match offset {
                    Some(offset) => format!("{symbol}.unk{offset:X}"),
                    None => format!("{}&{symbol}", found.cast),
                };
                (from, to, cs(&new))
            })
            .collect();
        edits.extend(found.remove.iter().map(|&(from, to)| (from, to, vec![])));
        edits.push((line, line, cs(&format!("{}\n", declaration(found.address, &found.members)))));
        edits.sort_by_key(|e| e.0);
        current = edit(&current, &edits);
        made.insert(found.address, found.members);
    }
    (!made.is_empty()).then_some((current, made))
}

/// `T local;` removed, with its span; `None` when the local is declared any other way.
fn declared(source: &[char], clean: &[char], opening: usize, end: usize, local: &str) -> Option<(usize, usize)> {
    let declare = re(&format!(r"(?:[;{{])\s*({INTEGER}\s+{local}\s*;)"));
    let d = finditer(&declare, clean, opening, end).into_iter().next()?;
    Some(removal(source, d[2]?, d[3]?))
}

/// `s = R.a + R.b; R.b = s;` whose only other reads are `(s << 16) >> n`: the compound store and the member's shift.
/// Also returns the address and offset of the stored member, which must then be signed.
fn folded(source: &[char], name: &[char]) -> Option<(Vec<char>, u32, u32)> {
    let part = view(source, name)?;
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let member = r"(D_(0[23][0-9A-F]{6})\.unk([0-9A-F]+))";
    let sum = re(&format!(r"\b([A-Za-z_]\w*)\s*=\s*{member}\s*\+\s*{member}\s*;(\s*){member}\s*=\s*([A-Za-z_]\w*)\s*;"));
    for m in finditer(&sum, clean, opening, end) {
        let g = |k: usize| text(group(clean, &m, k));
        let (local, left, right, stored) = (g(1), g(2), g(5), g(9));
        if g(12) != local || (stored != left && stored != right) {
            continue;
        }
        let (other, base) = if stored == right { (left, 5) } else { (right, 2) };
        let Ok(address) = u32::from_str_radix(&g(base + 1), 16) else { continue };
        let Ok(offset) = u32::from_str_radix(&g(base + 2), 16) else { continue };
        let shift = re(&format!(
            r"(?:\(\s*u16\s*\)\s*)?\(\s*(?:\(\s*\(\s*s32\s*\)\s*\(\s*{local}\s*<<\s*16\s*\)\s*\)|\(\s*s32\s*\)\s*\(\s*{local}\s*<<\s*16\s*\))\s*>>\s*(\d+)\s*\)"
        ));
        let shifts = finditer(&shift, clean, opening, end);
        // The declaration, the sum, the store, and each shift: nothing else reads it.
        if shifts.is_empty() || occurrences(clean, &local, opening, end).len() != 3 + shifts.len() {
            continue;
        }
        let Some(gone) = declared(source, clean, opening, end, &local) else { continue };
        let from = m[0]?;
        let to = m[1]?;
        let mut edits: Vec<Edit> = vec![(from, to, cs(&format!("{stored} += {other};"))), (gone.0, gone.1, vec![])];
        for s in &shifts {
            let n: u32 = text(group(clean, s, 1)).parse().ok()?;
            if !(16..32).contains(&n) {
                return None;
            }
            let new = if n == 16 { stored.clone() } else { format!("{stored} >> {}", n - 16) };
            edits.push((s[0]?, s[1]?, cs(&new)));
        }
        edits.sort_by_key(|e| e.0);
        return Some((edit(source, &edits), address, offset));
    }
    None
}

/// A local set once to a literal and only stored from, written into those stores.
fn literal_inlined(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let set = re(r"[;{]\s*(([A-Za-z_]\w*)\s*=\s*(0x[0-9A-Fa-f]+|\d+)\s*;)");
    for m in finditer(&set, clean, opening, end) {
        let local = text(group(clean, &m, 2));
        let value = text(group(clean, &m, 3));
        let at = m[4]?;
        let Some(gone) = declared(source, clean, opening, end, &local) else { continue };
        let reads: Vec<usize> = occurrences(clean, &local, opening, end)
            .into_iter()
            .filter(|&i| i != at && !(gone.0..gone.1).contains(&i))
            .collect();
        let stored = |&i: &usize| {
            let head = text(&clean[opening..i]);
            let head = head.trim_end();
            head.ends_with('=') && !head.ends_with("==") && !head.ends_with("!=") && !head.ends_with("<=") && !head.ends_with(">=")
                && text(&clean[i + local.len()..end]).trim_start().starts_with(';')
        };
        if reads.is_empty() || !reads.iter().all(stored) {
            continue;
        }
        let set_at = removal(source, m[2]?, m[3]?);
        let mut edits: Vec<Edit> = vec![(gone.0, gone.1, vec![]), (set_at.0, set_at.1, vec![])];
        edits.extend(reads.iter().map(|&i| (i, i + local.len(), cs(&value))));
        edits.sort_by_key(|e| e.0);
        return Some(edit(source, &edits));
    }
    None
}

/// Records whose only member is at offset 0, written as plain words (`extern u16 D_03000D1C;`); with `volatile`, the
/// ones an `if` tests are declared so: the game re-read them after its compare.
fn scalars(source: &[char], made: &BTreeMap<u32, BTreeMap<u32, (u32, bool)>>, volatile: bool) -> Option<Vec<char>> {
    let mut out = text(source);
    for (&address, members) in made {
        let (&offset, &(width, signed)) = members.iter().next()?;
        if members.len() != 1 || offset != 0 {
            return None;
        }
        let symbol = format!("D_{address:08X}");
        let tested = re(&format!(r"\bif\s*\(\s*{symbol}\.unk0\b")).search(&cs(&out), 0).is_some();
        let kind = format!("{}{}{}", if volatile && tested { "volatile " } else { "" }, if signed { "s" } else { "u" }, width * 8);
        out = out.replace(&declaration(address, members), &format!("extern {kind} {symbol};\n"));
        out = out.replace(&format!("{symbol}.unk0"), &symbol);
    }
    Some(cs(&out))
}

/// The game of pointer locals that are plain words: the words, the ones an `if` tests volatile, and each of those with a
/// value both arms store carried into the arms (`D = D - 1; ... else D = 3;`), which pays off only on the volatile one.
fn words(source: &[char], name: &[char], made: &BTreeMap<u32, BTreeMap<u32, (u32, bool)>>) -> Vec<Vec<char>> {
    let Some(plain) = scalars(source, made, false) else {
        return vec![];
    };
    let mut out = vec![plain];
    if let Some(volatile) = scalars(source, made, true) {
        out.extend(carried_store_arms_repairs::variants(&volatile, name).unwrap_or_default().into_iter().take(2).map(|(_, t)| t));
        out.push(volatile);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((record, made)) = records(source, name) else {
        return vec![];
    };
    let word_children = words(&record, name, &made);
    let named = ram_address_symbol_inline::variants(&record, name).into_iter().next().map(|(_, t)| t);
    let mut out = vec![record.clone()];
    out.extend(named.clone());
    let mut full = named.unwrap_or(record);
    if let Some((mut next, address, offset)) = folded(&full, name) {
        // The shift moved onto the member is arithmetic: declare the member signed.
        if let Some(members) = made.get(&address) {
            let mut signed = members.clone();
            if let Some(member) = signed.get_mut(&offset) {
                member.1 = true;
            }
            let (old, new) = (declaration(address, members), declaration(address, &signed));
            next = cs(&text(&next).replace(&old, &new));
        }
        full = next;
    }
    while let Some(next) = literal_inlined(&full, name) {
        full = next;
    }
    out.push(full);
    out.extend(word_children);
    let mut seen: Vec<Vec<char>> = vec![];
    for child in out {
        if !seen.contains(&child) {
            seen.push(child);
        }
    }
    seen.into_iter().map(|child| (cs(FAMILY), child)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ram_local_record.variants" => {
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
    fn names_the_record_behind_an_integer_base() {
        let out = children("void g(s32, s16);\n\nvoid f(void) {\n    s32 base;\n\n    base = 0x03002AD0;\n    if (*(u8 *)(base + 0x61) == 0) {\n        *(s16 *)0x030019EC = 0x16;\n    }\n    g(base, *(s16 *)0x030019EC);\n}\n");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("struct R_03002AD0 { u8 pad0[0x61]; u8 unk61; };\nextern struct R_03002AD0 D_03002AD0;\n"), "{}", out[0]);
        assert!(out[0].contains("if (D_03002AD0.unk61 == 0)") && out[0].contains("g((s32)&D_03002AD0, "), "{}", out[0]);
        assert!(!out[0].contains("base"), "{}", out[0]);
        assert!(out[1].contains("D_030019EC = 0x16;") && out[1].contains("extern s16 D_030019EC;"), "{}", out[1]);
    }

    #[test]
    fn folds_the_staged_sum_and_the_stored_zero() {
        let out = children("void f(void) {\n    u16 *p;\n    u32 sum;\n    u16 t;\n    u16 z;\n\n    p = (u16 *)0x03005960;\n    z = 0;\n    if (*(s16 *)p != 0) {\n        sum = p[0] + p[1];\n        p[1] = sum;\n        t = (u16)(((s32)(sum << 16)) >> 18);\n        if (t <= 0x1E) {\n            return;\n        }\n        p[0] = z;\n    }\n}\n");
        let full = out.last().unwrap();
        assert!(full.contains("struct R_03005960 { s16 unk0; s16 unk2; };"), "{full}");
        assert!(full.contains("D_03005960.unk2 += D_03005960.unk0;") && full.contains("t = D_03005960.unk2 >> 2;"), "{full}");
        assert!(full.contains("D_03005960.unk0 = 0;"), "{full}");
        assert!(!full.contains("sum") && !full.contains(" z"), "{full}");
    }

    #[test]
    fn opens_word_pointers_and_marks_the_tested_one_volatile() {
        let out = children("void f(u16 k) {\n    u16 *p;\n    u16 *q;\n    u16 v;\n\n    p = (u16 *)0x03000D20;\n    q = (u16 *)0x03000D24;\n    *q = ~*p;\n    if (*p != 0) {\n        v = *p - 1;\n    } else {\n        *q = k;\n        v = 3;\n    }\n    *p = v;\n}\n");
        assert!(out.iter().any(|c| c.contains("extern volatile u16 D_03000D20;") && c.contains("extern u16 D_03000D24;") && c.contains("D_03000D20 = D_03000D20 - 1;")), "{out:#?}");
    }

    #[test]
    fn leaves_locals_that_are_not_one_record() {
        // Reassigned, stepped, indexed by a variable, two widths at one offset, or no access at all.
        for body in [
            "p = (u16 *)0x03000000;\n    p[0] = 1;\n    p = (u16 *)0x03000004;",
            "p = (u16 *)0x03000000;\n    *p++ = 1;",
            "p = (u16 *)0x03000000;\n    p[i] = 1;",
            "p = (u16 *)0x03000000;\n    p[0] = *(u8 *)p;",
            "p = (u16 *)0x03000000;\n    g(p);",
            "p = (u16 *)0x04000000;\n    p[0] = 1;",
        ] {
            let source = format!("void f(int i) {{\n    u16 *p;\n    {body}\n}}\n");
            assert!(children(&source).is_empty(), "{body}");
        }
    }
}
