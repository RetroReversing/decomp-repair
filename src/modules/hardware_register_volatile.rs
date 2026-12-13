//! Rust-only repair: casts of I/O register addresses made `volatile`.
//!
//! m2c writes a hardware register as a plain cast of its address (`*(u16 *)0x04000208 = 0;`). On the GBA (and DS) those
//! registers are at 0x040000xx, and the game declares them `volatile`: without it agbcc merges or drops the accesses,
//! reuses a loaded value and schedules other stores across them. A GBA game's saved bests improved in one step with it
//! (815 -> 440, 1530 -> 1085, 1815 -> 1415).
//!
//! The first child makes every such cast volatile; with several addresses, each address alone and all but each one
//! follow, since a draft can spell one register through a pointer the game really held as plain.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "hardware_register_volatile";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["arm", "thumb"],
    directives: false,
    sdk: false,
};

/// The I/O registers of the GBA and the DS.
fn io_register(literal: &str) -> Option<u32> {
    u32::from_str_radix(&literal[2..], 16).ok().filter(|a| (0x0400_0000..0x0400_1100).contains(a))
}

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// (register address, the edits that make one cast of it volatile)
fn casts(body: &[char]) -> Vec<(u32, Vec<Edit>)> {
    let cast = re(concat!(
        r"\(\s*(?P<t>(?:(?:const|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)\s*\*\s*\)",
        r"\s*(?:\(\s*)*(?P<a>0[xX][0-9a-fA-F]+)[uUlL]*(?![\w.])"
    ));
    let field = re(concat!(
        r"\bM2C_FIELD\(\s*(?:\(\s*void\s*\*\s*\)\s*)?(?P<a>0[xX][0-9a-fA-F]+)[uUlL]*\s*,\s*",
        r"(?P<t>(?:(?:const|unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)\s*\*"
    ));
    let assigned = re(r"(?<![\w.>\]])(?P<n>[A-Za-z_]\w*)\s*=\s*\Z");
    let qualified = |kind: &str| kind == "void" || kind.starts_with("vu") || kind.starts_with("vs") || kind == "volatile";
    let mut out: Vec<(u32, Vec<Edit>)> = vec![];
    for (pattern, kind_group, address_group, pointer_cast) in [(&cast, 1, 2, true), (&field, 2, 1, false)] {
        for hit in pattern.find_all(body) {
            let (start, end) = span(&hit, kind_group);
            let (a, b) = span(&hit, address_group);
            let Some(address) = io_register(&text(&body[a..b])) else {
                continue;
            };
            if qualified(&text(&body[start..end])) {
                continue;
            }
            let mut edits = vec![(start, start, cs("volatile "))];
            // `p = (u16 *)0x04000208;` only stays volatile when the local's declaration is too
            if pointer_cast {
                if let Some(held) = assigned.search(&body[..span(&hit, 0).0], 0) {
                    let (from, to) = span(&held, 1);
                    let declaration = re(&format!(
                        r"(?:^|[{{}};])\s*(?P<t>(?:(?:unsigned|signed|struct|union)\s+)*[A-Za-z_]\w*)\s*\*\s*{}\s*[;=]",
                        text(&body[from..to])
                    ));
                    if let Some(found) = declaration.search(body, 0) {
                        let (at, stop) = span(&found, 1);
                        if at != start && !qualified(&text(&body[at..stop])) {
                            edits.push((at, at, cs("volatile ")));
                        }
                    }
                }
            }
            out.push((address, edits));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let found = casts(part.body());
    let mut addresses: Vec<u32> = vec![];
    for (address, _) in &found {
        if !addresses.contains(address) {
            addresses.push(*address);
        }
    }
    if addresses.is_empty() {
        return vec![];
    }
    let offset = part.opening + 1;
    let child = |wanted: &dyn Fn(u32) -> bool| {
        let mut edits: Vec<Edit> = found
            .iter()
            .filter(|(address, _)| wanted(*address))
            .flat_map(|(_, edits)| edits.iter().map(|(a, b, t)| (offset + a, offset + b, t.clone())))
            .collect();
        edits.sort_by_key(|e| e.0);
        edits.dedup_by_key(|e| e.0);
        edit(source, &edits)
    };
    let mut children = vec![child(&|_| true)];
    if addresses.len() > 1 {
        children.extend(addresses.iter().take(6).map(|&one| child(&|address| address == one)));
    }
    if addresses.len() > 2 {
        children.extend(addresses.iter().take(6).map(|&one| child(&|address| address != one)));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for text in children {
        if out.len() < LIMIT && !out.iter().any(|(_, t)| *t == text) {
            out.push((cs(FAMILY), text));
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function] = args else {
        return None;
    };
    if name != "hardware_register_volatile.variants" {
        return None;
    }
    Some(list(&variants(&text(source), &text(function)), |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| text(&t)).collect()
    }

    #[test]
    fn makes_every_register_cast_volatile_then_one_at_a_time() {
        let source = "void f(void) {\n    *(u16 *)0x04000208 = 0;\n    *(u16 *)0x04000200 &= 1;\n    *(u16 *) (0x04000208) = D_1;\n}\n";
        let out = children(source);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], source.replace("(u16 *)", "(volatile u16 *)"));
        assert_eq!(out[1].matches("volatile").count(), 2);
        assert!(out[2].contains("*(volatile u16 *)0x04000200 &= 1;"));
        assert_eq!(out[2].matches("volatile").count(), 1);
    }

    #[test]
    fn follows_a_local_pointer_and_an_m2c_field() {
        let source = "void f(void) {\n    u16 *p;\n    p = (u16 *)0x04000208;\n    *p = 0;\n    M2C_FIELD((void *)0x04000000, u16 *, 0xA) = 0;\n}\n";
        let out = children(source);
        assert!(out[0].contains("volatile u16 *p;"));
        assert!(out[0].contains("p = (volatile u16 *)0x04000208;"));
        assert!(out[0].contains("M2C_FIELD((void *)0x04000000, volatile u16 *, 0xA)"));
    }

    #[test]
    fn leaves_other_addresses_and_volatile_casts() {
        for body in [
            "*(volatile u16 *)0x04000208 = 0;",
            "*(vu16 *)0x04000208 = 0;",
            "*(u16 *)0x03000208 = 0;",
            "*(u16 *)0x05000000 = 0;",
            "x = 0x04000208;",
            "p = (void *)0x040000D4;",
        ] {
            assert!(children(&format!("void f(void) {{\n    {body}\n}}\n")).is_empty(), "{body}");
        }
    }
}
