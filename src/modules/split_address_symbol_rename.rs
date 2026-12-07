//! split_address_symbol_rename: an automatic `D_XXXXXXXX` name that a `%hi`/`%lo` pair was decoded into wrongly.
//!
//! A `lui $at, 0x800A; sw $s1, -0x16D8($at)` pair addresses 0x8009E928: the low half is signed. Two hand decodings miss
//! that: adding the displayed magnitude (`0x800A0000 + 0x16D8`, the low half's sign dropped) and reading the low half as
//! unsigned without the high half's carry (`0x800AE928`, 0x10000 away). The first named `D_800A16D8`, and every spelling of the
//! function around it scores one wrong-address row short of a match (a 421-instruction KMC GCC 2.7.2 actor setup: 4800 ->
//! 0 by the rename alone, `docs/learnings/function/hi-carry-symbol-rename.md` in decompdecomp). The symbol may be any
//! type, an array of pointers here, so `raw_address_repairs` (literals, scalars and byte arrays with an offset) never
//! offered it. This renames the symbol everywhere in the source, declaration included, when exactly one address the
//! target's raw `%hi`/`%lo` pairs build is 0x10000 away and the name's own address is not one of them.
use super::integer_repair_support::view;
use super::mips_addresses::addresses;
use std::collections::{BTreeSet, HashMap};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "split_address_symbol_rename",
    families: &["split_address_symbol_rename"],
    needs: &["source", "name", "asm"],
    order: 175,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "split_address_symbol_rename";
const LIMIT: usize = 6;

/// Every whole-word occurrence of `old` in `source` replaced by `new`.
fn rename(source: &[char], old: &str, new: &str) -> Text {
    let pattern = re(&format!(r"\b{old}\b"));
    let mut out = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for m in finditer(&pattern, source, 0, source.len()) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&source[cursor..s]);
        out.extend(new.chars());
        cursor = e;
    }
    out.extend_from_slice(&source[cursor..]);
    out
}

/// The addresses of indexed accesses: `lui $at, HI; addu $at, $at, $index; sw $x, LO($at)` (an array indexed by a
/// register), which `mips_addresses::addresses` drops once the `addu` writes the register.
fn indexed_addresses(asm: &[char]) -> BTreeSet<i64> {
    let line = re(r"/\*\s*[0-9A-Fa-f]+\s+[0-9A-Fa-f]+\s+([0-9A-Fa-f]{8})\s*\*/");
    let mut highs: HashMap<u32, i64> = HashMap::new();
    let mut out = BTreeSet::new();
    for m in finditer(&line, asm, 0, asm.len()) {
        let digits: String = group(asm, &m, 1).iter().collect();
        let Ok(word) = u32::from_str_radix(&digits, 16) else { continue };
        let (op, rs, rt, rd) = (word >> 26, (word >> 21) & 31, (word >> 16) & 31, (word >> 11) & 31);
        let low = (word & 0xFFFF) as i16 as i64;
        if op == 15 {
            highs.insert(rt, ((word & 0xFFFF) as i64) << 16);
        } else if op == 0 && matches!(word & 63, 0x21 | 0x20) && rd != 0 {
            // addu rd, rs, rt: rd keeps a high half one operand carries, the other being the index
            let carried = highs.get(&rs).or_else(|| highs.get(&rt)).copied();
            highs.remove(&rd);
            if let Some(h) = carried {
                if rs != rt {
                    highs.insert(rd, h);
                }
            }
        } else if matches!(op, 32..=46 | 49 | 53 | 55 | 57 | 61 | 63) {
            if let Some(&h) = highs.get(&rs) {
                out.insert((h + low) & 0xFFFF_FFFF);
            }
            if matches!(op, 32..=39 | 49 | 53 | 55) {
                highs.remove(&rt);
            }
        } else if op == 9 || op == 13 {
            highs.remove(&rt);
        } else if op == 0 && word != 0 {
            highs.remove(&rd);
        } else if op != 0 {
            highs.clear();
        }
    }
    out
}

/// The address a negative low half names when its sign is dropped: `lui` base plus the magnitude (`0x800A0000 + 0x16D8`
/// for 0x8009E928). `None` for a non-negative low half, which has no sign to drop.
fn mirrored(address: i64) -> Option<i64> {
    if address & 0x8000 == 0 {
        return None;
    }
    let base = (address + 0x8000) & 0xFFFF_0000;
    Some(base + (base - address))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let Some(mut targets) = addresses(asm) else { return vec![] };
    targets.extend(indexed_addresses(asm));
    if targets.is_empty() {
        return vec![];
    }
    let symbol = re(r"\bD_([0-9A-Fa-f]{8})\b");
    let mut renames: Vec<(String, String)> = vec![];
    for m in finditer(&symbol, &part.clean, part.opening, part.end) {
        let old_name: String = group(&part.clean, &m, 0).iter().collect();
        if renames.iter().any(|(o, _)| *o == old_name) {
            continue;
        }
        let digits: String = group(&part.clean, &m, 1).iter().collect();
        let Ok(old) = i64::from_str_radix(&digits, 16) else { continue };
        if targets.contains(&old) || !(0x8000_0000..0xC000_0000).contains(&old) {
            continue;
        }
        let nearby: Vec<i64> = targets.iter().copied().filter(|&t| (t - old).abs() == 0x10000 || mirrored(t) == Some(old)).collect();
        if nearby.len() != 1 {
            continue;
        }
        // Keep the case the source spelled its digits in.
        let upper = digits.chars().any(|c| c.is_ascii_uppercase());
        let new = if upper { format!("D_{:08X}", nearby[0]) } else { format!("D_{:08x}", nearby[0]) };
        renames.push((old_name, new));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (old, new) in renames.iter().take(LIMIT) {
        out.push((cs(FAMILY), rename(source, old, new)));
    }
    if renames.len() > 1 {
        let mut all = source.to_vec();
        for (old, new) in renames.iter().take(LIMIT) {
            all = rename(&all, old, new);
        }
        out.push((cs(FAMILY), all));
    }
    out.retain(|(_, t)| t != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_address_symbol_rename.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `lui $at, 0x800A; addu $at, $at, $v0; sw $s1, -0x16D8($at)`: the store goes to 0x8009E928.
    const ASM: &str = "\
glabel f
    /* 000 80121F20 3C01800A */  lui        $at, %hi(D_8009E928)
    /* 004 80121F24 00220821 */  addu       $at, $at, $v0
    /* 008 80121F28 AC31E928 */  sw         $s1, %lo(D_8009E928)($at)
";

    const SOURCE: &str = "\
typedef struct Obj Obj;
extern Obj *D_800A16D8[];
void f(Obj *o, int i) {
    D_800A16D8[i] = o;
}
";

    #[test]
    fn renames_a_symbol_read_with_an_unsigned_low_half() {
        let v = variants(&cs(SOURCE), &cs("f"), &cs(ASM));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("extern Obj *D_8009E928[];"));
        assert!(t.contains("D_8009E928[i] = o;"));
        assert!(!t.contains("D_800A16D8"));
    }

    #[test]
    fn renames_a_symbol_without_the_high_half_carry() {
        let src = SOURCE.replace("D_800A16D8", "D_800AE928");
        let v = variants(&cs(&src), &cs("f"), &cs(ASM));
        assert_eq!(v.len(), 1);
        let t: String = v[0].1.iter().collect();
        assert!(t.contains("D_8009E928[i] = o;") && !t.contains("D_800AE928"));
    }

    #[test]
    fn leaves_a_symbol_the_target_builds() {
        let src = SOURCE.replace("D_800A16D8", "D_8009E928");
        assert!(variants(&cs(&src), &cs("f"), &cs(ASM)).is_empty());
    }

    #[test]
    fn needs_the_target_addresses() {
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("")).is_empty());
    }
}
