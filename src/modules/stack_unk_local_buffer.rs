//! Rust-only repair: a four-byte `M2C_UNK spXX;` whose address goes to calls, declared as the buffer the frame holds.
//!
//! m2c names a stack slot after its offset (`sp58`) and gives it `M2C_UNK` (four bytes) when it only sees its address
//! passed on. The target reserves the whole gap up to the next named slot (`sp58` .. `sp88` is 48 bytes), and an
//! 8-aligned one when the callee writes doubles or a matrix. The game declared `f64 sp58[6]` and passed `sp58`.
//! Case: an N64 camera-ray function (IDO 7.1 -O2): the frame was 0x68 against the target's 0x98 and the score 38; the
//! buffer made it 33 and the frame exact.
//!
//! The room is the distance to the nearest other `spYY` local above it. The local must be used only as `&spXX`
//! (every use is turned into `spXX`), and offset and room must be 8-aligned for the `f64` child; a 4-aligned one gets
//! an `s32` array child.
use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_unk_local_buffer",
    families: &["stack_unk_local_buffer"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_unk_local_buffer";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // every `spHEX` local declared in the body: (offset, declaration span, type text)
    let decl = re(r"([A-Za-z_][\w \t]*?)\s+sp([0-9A-Fa-f]+)\s*(\[[^\]]*\])?\s*;");
    let mut slots = vec![];
    for m in finditer(&decl, clean, part.opening, part.end) {
        if let Ok(off) = i64::from_str_radix(&text(clean, m[4].unwrap(), m[5].unwrap()), 16) {
            slots.push((off, m));
        }
    }
    let mut out = vec![];
    for (off, m) in &slots {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap());
        if ty.trim() != "M2C_UNK" || m[6].is_some() {
            continue;
        }
        let Some(next) = slots.iter().map(|(o, _)| *o).filter(|o| o > off).min() else { continue };
        let room = next - off;
        let name_s = format!("sp{:X}", off);
        let hex = text(clean, m[4].unwrap(), m[5].unwrap());
        let name_s = if name_s.eq_ignore_ascii_case(&format!("sp{hex}")) { format!("sp{hex}") } else { name_s };
        // every use must be `&spXX`
        let uses = finditer(&re(&format!(r"\b{name_s}\b")), clean, part.opening, part.end);
        let mut edits = vec![];
        let mut only_addresses = true;
        for u in &uses {
            let (a, b) = (u[0].unwrap(), u[1].unwrap());
            if a >= m[0].unwrap() && b <= m[1].unwrap() {
                continue;
            }
            let before = clean[..a].iter().rposition(|c| !c.is_whitespace());
            match before {
                Some(p) if clean[p] == '&' && (p == 0 || clean[p - 1] != '&') => edits.push((p, b, cs(&name_s))),
                _ => {
                    only_addresses = false;
                    break;
                }
            }
        }
        if !only_addresses || edits.is_empty() {
            continue;
        }
        let ty_span = (m[2].unwrap(), m[3].unwrap());
        let decl_end = m[1].unwrap();
        let mut push = |elem: &str, n: i64| {
            let mut all = edits.clone();
            all.push((ty_span.0, decl_end, cs(&format!("{elem} {name_s}[{n}];"))));
            out.push((cs(FAMILY), edit(source, &all)));
        };
        if off % 8 == 0 && room % 8 == 0 && room > 4 {
            push("f64", room / 8);
        } else if off % 4 == 0 && room % 4 == 0 && room > 4 {
            push("s32", room / 4);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_unk_local_buffer.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_taken_slot_becomes_f64_array() {
        let src = cs("void f(u8 *arg0) {\n    f32 sp88[3];\n    M2C_UNK sp58;\n    f32 sp54;\n    g(&sp58, &sp54);\n    h(arg0, &sp58);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1, "{res:?}");
        let t: String = res[0].1.iter().collect();
        assert!(t.contains("f64 sp58[6];") && t.contains("g(sp58, &sp54);") && t.contains("h(arg0, sp58);"), "{t}");
    }

    #[test]
    fn value_use_is_left_alone() {
        let src = cs("void f(void) {\n    f32 sp88[3];\n    M2C_UNK sp58;\n    sp58 = 1;\n    g(&sp58);\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
