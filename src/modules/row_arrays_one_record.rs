//! row_arrays_one_record: arrays of records that start inside one another's first row and step by the same size, declared as the
//! one array of records they are.
//!
//! A draft names every address the target forms: `T[i].flags` and `T[i].obj` reach it as two symbols, and the typed
//! drafts give each a record of its own, `extern Rec_a a[]; extern Rec_b b[];`, one member and padding to the row's size. The
//! addresses lie closer than a row, so they are members of one record, at their distances from the lowest (rounded
//! down to what the members' alignment asks; the array is then named by that address, `D_80012340`).
//!
//! What it changes: GCC 2.7.2 lets a load pass a store to another symbol, and not one to a member of the same array it cannot tell
//! apart, so the scheduler keeps their order as the target has it; and two givs of one array are one. The case (KMC GCC 2.7.2
//! `-O2`, a character screen's input): 166 -> 10, four arrays of 0x30 bytes as one.
//!
//! Where a symbol lies is read from the words of the target's listing (`rules::symbol_address`). A rule can't: the
//! members and their offsets come from all the arrays together.
use super::c_tree::{each_expr, map_body, map_kids, read, rewritten, Member, Unit, E, S};
use super::rules::symbol_address;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 111,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "row_arrays_one_record";
/// The records offered, each as a child of its own.
const LIMIT: usize = 4;

type Text = Vec<char>;

/// One array of records.
#[derive(Clone)]
struct Rows {
    name: String,
    at: i64,
    size: i64,
    /// The lengths behind the first, unknown or not, one.
    inner: Vec<i64>,
    /// The members the function reads or writes.
    used: Vec<Member>,
}

/// The array and member of `T[i].m` or `T[i][j].m`, with every subscript its declaration has.
fn place<'a>(e: &'a E, depth: usize) -> Option<(&'a str, &'a str)> {
    let E::Mem(row, member, false) = e else { return None };
    let mut at = &**row;
    for _ in 0..depth {
        let E::Index(inner, _) = at else { return None };
        at = inner;
    }
    if let E::Id(name) = at { Some((name, member)) } else { None }
}

fn mentions(body: &[S], name: &str) -> usize {
    let mut n = 0;
    each_expr(body, &mut |x| n += usize::from(matches!(x, E::Id(i) if i == name)));
    n
}

fn arrays(unit: &Unit, body: &[S], asm: &[char]) -> Vec<Rows> {
    let mut out = vec![];
    for (name, ty) in &unit.globals {
        if ty.ptr > 0 || ty.func.is_some() || ty.dims.is_empty() || ty.dims[1..].iter().any(|&d| d < 1) {
            continue;
        }
        let Some(record) = unit.record(&super::c_tree::Ty { dims: vec![], ..ty.clone() }) else { continue };
        let (all, mut seen, mut used) = (mentions(body, name), 0, vec![]);
        if all == 0 {
            continue;
        }
        each_expr(body, &mut |x| {
            if let Some((_, m)) = place(x, ty.dims.len()).filter(|p| p.0 == name) {
                seen += 1;
                if let Some(m) = record.members.iter().find(|k| k.name == m && !used.contains(*k)) {
                    used.push(m.clone());
                }
            }
        });
        // a row's address, or the array's, is used as something this record isn't
        if seen < all || used.is_empty() {
            continue;
        }
        if let Some(at) = symbol_address(asm, name) {
            out.push(Rows { name: name.clone(), at, size: record.size, inner: ty.dims[1..].to_vec(), used });
        }
    }
    out.sort_by_key(|r| (r.size, r.inner.clone(), r.at));
    out
}

/// The arrays that share a row with the first of them.
fn groups(rows: Vec<Rows>) -> Vec<Vec<Rows>> {
    let mut out: Vec<Vec<Rows>> = vec![];
    for r in rows {
        match out.last_mut() {
            Some(g) if g[0].size == r.size && g[0].inner == r.inner && r.at < g[0].at + r.size => g.push(r),
            _ => out.push(vec![r]),
        }
    }
    out.retain(|g| g.len() > 1 && g.iter().any(|r| r.at != g[0].at));
    out
}

/// The record of a group: its declaration, the array's name, and each old member's new name.
fn record(unit: &Unit, group: &[Rows], source: &str) -> Option<(String, String, BTreeMap<(String, String), String>)> {
    let mut members: Vec<(i64, i64, String, String)> = vec![]; // address, size, type and dims spelled, old owner and name
    let mut align = 1;
    for r in group {
        for m in &r.used {
            let size = unit.size(&m.ty)?;
            let mut element = m.ty.clone();
            element.dims.clear();
            let step = match unit.record(&element) {
                Some(k) if element.ptr == 0 => k.align,
                _ => unit.size(&element)?,
            };
            align = align.max(step);
            members.push((r.at + m.at, size, m.ty.declare("@"), format!("{}.{}", r.name, m.name)));
            if (r.at + m.at) % step != 0 {
                return None;
            }
        }
    }
    let base = group[0].at - group[0].at.rem_euclid(align);
    let size = group[0].size;
    if size % align != 0 {
        return None;
    }
    members.sort();
    let (mut text, mut at, mut names) = (String::from("typedef struct {\n"), 0, BTreeMap::new());
    let mut last: Option<(i64, String)> = None;
    for (from, long, ty, old) in &members {
        let off = from - base;
        let name = format!("m{off:X}");
        if last.as_ref() != Some(&(off, ty.clone())) {
            // two members over each other are not one record
            if off < at {
                return None;
            }
            if off > at {
                text.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", off - at));
            }
            text.push_str(&format!("    {};\n", ty.replace('@', &name)));
            at = off + long;
            last = Some((off, ty.clone()));
        }
        let (owner, member) = old.split_once('.')?;
        names.insert((owner.to_string(), member.to_string()), name);
    }
    if at > size {
        return None;
    }
    if at < size {
        text.push_str(&format!("    u8 pad{at:X}[0x{:X}];\n", size - at));
    }
    let name = format!("D_{base:08X}");
    let ty = format!("Row_{name}");
    if source.contains(&ty) {
        return None;
    }
    let inner: String = group[0].inner.iter().map(|d| format!("[{d}]")).collect();
    Some((format!("{text}}} {ty};\nextern {ty} {name}[]{inner};\n"), name, names))
}

fn renamed(e: E, depth: usize, to: &str, names: &BTreeMap<(String, String), String>) -> E {
    let new = place(&e, depth).and_then(|(a, m)| names.get(&(a.to_string(), m.to_string()))).cloned();
    let mut e = map_kids(e, &mut |k| renamed(k, depth, to, names));
    if let (Some(new), E::Mem(row, member, _)) = (new, &mut e) {
        *member = new;
        let mut at = &mut **row;
        while let E::Index(inner, _) = at {
            at = inner;
        }
        *at = E::Id(to.to_string());
    }
    e
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if asm.is_empty() {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &name.iter().collect::<String>()) else { return vec![] };
    let plain: String = source.iter().collect();
    let made: Vec<_> = groups(arrays(&unit, &func.body, asm))
        .into_iter()
        .filter_map(|g| {
            let (text, to, names) = record(&unit, &g, &plain)?;
            // the lowest array may have that name already: its own declaration makes way
            let old = match unit.tops.iter().find(|t| t.vars.iter().any(|v| v.name == to)) {
                Some(t) if t.is_extern && t.vars.len() == 1 && g.iter().any(|r| r.name == to) => Some((t.start, t.end)),
                None if !unit.given.contains_key(&to) => None,
                _ => return None,
            };
            Some((text, to, names, old, g[0].inner.len() + 1))
        })
        .take(LIMIT)
        .collect();
    let child = |picked: &[usize]| {
        let mut body = func.body.clone();
        let mut above = String::new();
        let mut gone = vec![];
        for &k in picked {
            let (text, to, names, old, depth) = &made[k];
            map_body(&mut body, &mut |e| renamed(e, *depth, to, names));
            above.push_str(text);
            gone.extend(*old);
        }
        let mut out = rewritten(source, &unit, &func, &body);
        out.splice(func.start..func.start, above.chars());
        gone.sort();
        for (from, to) in gone.into_iter().rev() {
            out.drain(from..to);
        }
        (cs(FAMILY), out)
    };
    let mut out: Vec<(Text, Text)> = vec![];
    if made.len() > 1 {
        out.push(child(&(0..made.len()).collect::<Vec<_>>()));
    }
    out.extend((0..made.len()).map(|k| child(&[k])));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "row_arrays_one_record.variants" => {
            let asm = if a[3] == "none" { vec![] } else { text(a[3]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORDS: &str = "typedef struct {\n    u16 unk0;\n    u8 pad2[0x2E];\n} Rec_keys;\ntypedef struct {\n    u16 unk0;\n    u16 unk2;\n    u8 pad4[0x2C];\n} Rec_held;\ntypedef struct {\n    s32 unk0;\n    u8 pad4[0x2C];\n} Rec_slot;\nextern Rec_keys keys[];\nextern Rec_held held[];\nextern Rec_slot slot[];\n";
    const BODY: &str = "void f(s32 i) {\n    if (keys[i].unk0 & 0x800) {\n        held[i + 1].unk2 = 1;\n        g(slot[held[i].unk0].unk0);\n    }\n}\n";

    fn listing(rows: &[(&str, u32)]) -> String {
        rows.iter().map(|(n, at)| format!("/* 0 80001000 3C02{:04X} */ lui $v0, %hi({n})\n/* 4 80001004 9442{:04X} */ lhu $v0, %lo({n})($v0)\n", (at + 0x8000) >> 16, at & 0xFFFF)).collect()
    }

    fn made(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs(asm)).iter().map(|v| v.1.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")).collect()
    }

    #[test]
    fn three_arrays_a_row_apart_are_one() {
        let source = format!("{RECORDS}{BODY}");
        let asm = listing(&[("keys", 0x800954D2), ("held", 0x800954D4), ("slot", 0x800954EC)]);
        let out = made(&source, &asm);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("typedef struct { u8 pad0[0x2]; u16 m2; u16 m4; u16 m6; u8 pad8[0x14]; s32 m1C; u8 pad20[0x10]; } Row_D_800954D0; extern Row_D_800954D0 D_800954D0[];"), "{}", out[0]);
        assert!(out[0].ends_with("{ if (D_800954D0[i].m2 & 0x800) { D_800954D0[i + 1].m6 = 1; g(D_800954D0[D_800954D0[i].m4].m1C); } }"), "{}", out[0]);
    }

    #[test]
    fn arrays_that_are_not_one_record_stay() {
        let source = format!("{RECORDS}{BODY}");
        // a row or more apart, or over one another
        assert!(made(&source, &listing(&[("keys", 0x800954D0), ("held", 0x80095500), ("slot", 0x80095600)])).is_empty());
        assert!(made(&source, &listing(&[("keys", 0x800954EC), ("held", 0x80095600), ("slot", 0x800954EC)])).is_empty());
        // no words to read an address from
        assert!(made(&source, "").is_empty());
        // an array whose row's address is passed on keeps its record; the others may still be one
        let asm = listing(&[("keys", 0x800954D2), ("held", 0x800954D4), ("slot", 0x800954EC)]);
        let out = made(&source.replace("held[i + 1].unk2 = 1;", "h(&held[i]);"), &asm);
        assert!(out[0].contains("h(&held[i]);") && out[0].contains("D_800954D0[held[i].unk0].m1C"), "{}", out[0]);
    }

    #[test]
    fn the_lowest_arrays_own_declaration_makes_way() {
        let source = format!("{RECORDS}{BODY}").replace("keys", "D_800954D0");
        let out = made(&source, &listing(&[("held", 0x800954D4), ("slot", 0x800954EC)]));
        assert!(!out[0].contains("extern Rec_D_800954D0 D_800954D0[]") && out[0].contains("extern Row_D_800954D0 D_800954D0[];"), "{}", out[0]);
    }

    #[test]
    fn rows_of_two_subscripts() {
        let source = "typedef struct {\n    s32 unk0;\n    u8 pad4[0x40];\n} Rec;\nextern Rec tint[][4];\nextern Rec timer[][4];\nvoid f(s32 i, s32 j) {\n    timer[i][j].unk0 = tint[i][j].unk0;\n}\n";
        let out = made(source, &listing(&[("tint", 0x800E4FF0), ("timer", 0x800E4FF8)]));
        assert!(out[0].contains("extern Row_D_800E4FF0 D_800E4FF0[][4]; void f(s32 i, s32 j) { D_800E4FF0[i][j].m8 = D_800E4FF0[i][j].m0; }"), "{}", out[0]);
    }
}
