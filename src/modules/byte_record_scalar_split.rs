//! Rust-only repair: an address-named record of `u8` members split into one `u8` symbol per address.
//!
//! The target names each byte by its own `%hi`, so the source declared scalars. An N64 function: 1065 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_record_scalar_split",
    families: &["byte_record_scalar_split"],
    needs: &["source", "name"],
    order: 210,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_record_scalar_split";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = &part.clean[..part.opening];
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^extern ([A-Za-z_]\w*) (D_([0-9A-F]{8}));").find_all(head) {
        let text = |k: usize| head[d[2 * k].unwrap()..d[2 * k + 1].unwrap()].iter().collect::<String>();
        let (kind, symbol) = (text(1), text(2));
        let Ok(address) = u64::from_str_radix(&text(3), 16) else { continue };
        let Some(record) = re_m(&format!(r"^typedef struct \{{[ \t]*\n((?:[ \t]+u8 \w+;[ \t]*\n)+)\}} {kind};")).search(head, 0) else { continue };
        let members: Vec<String> = re(r"u8 (\w+);")
            .find_all(&head[record[2].unwrap()..record[3].unwrap()])
            .iter()
            .map(|m| head[record[2].unwrap() + m[2].unwrap()..record[2].unwrap() + m[3].unwrap()].iter().collect())
            .collect();
        let named = |i: usize| format!("D_{:08X}", address + i as u64);
        let end = part.end.min(part.clean.len());
        let body = &part.clean[part.opening..end];
        let mut child = source.to_vec();
        let uses = re(&format!(r"(?<![\w.>]){symbol}\.(\w+)")).find_all(body);
        let mut known = !uses.is_empty();
        for u in uses.iter().rev() {
            let member: String = body[u[2].unwrap()..u[3].unwrap()].iter().collect();
            let Some(i) = members.iter().position(|m| *m == member) else {
                known = false;
                break;
            };
            child.splice(part.opening + u[0].unwrap()..part.opening + u[1].unwrap(), named(i).chars());
        }
        if !known || re(&format!(r"(?<![\w.>]){symbol}\b(?!\.)")).find_all(body).len() > 0 {
            continue;
        }
        let externs: Vec<String> = (0..members.len()).map(|i| format!("extern u8 {};", named(i))).collect();
        child.splice(d[0].unwrap()..d[1].unwrap(), externs.join(" ").chars());
        out.push((cs(FAMILY), child));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_record_scalar_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_byte_is_its_own_symbol() {
        let out = variants(&cs("typedef struct {\n    u8 m0;\n    u8 m1;\n} R;\nextern R D_800E5390;\nvoid f(void) {\n    D_800E5390.m1 = D_800E5390.m0;\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("extern u8 D_800E5390; extern u8 D_800E5391;") && text.contains("D_800E5391 = D_800E5390;"), "{text}");
    }
}
