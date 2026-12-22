//! Rust-only repair: `&func_X + K` read at an offset is an element of an array symbol declared at that address.
//!
//! IDO -O1 m2c names data after the function before it. An N64 flag clear.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "function_offset_array_symbol",
    families: &["function_offset_array_symbol"],
    needs: &["source", "name"],
    order: 232,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "function_offset_array_symbol";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let Some(load) = re_m(r"^[ \t]*([A-Za-z_]\w*) = M2C_FIELD\(\(&func_([0-9A-F]{8})\w* \+ (0x[0-9A-Fa-f]+|\d+)\), ([su](?:8|16|32)) (\*+), (0x[0-9A-Fa-f]+|\d+)\);[ \t]*\n").search(body, 0) else { return vec![] };
    let group = |k: usize| text(load[2 * k].unwrap(), load[2 * k + 1].unwrap());
    let number = |s: &str| s.strip_prefix("0x").map_or_else(|| s.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok());
    let (local, kind, stars) = (group(1), group(4), group(5));
    let (Some(address), Some(add), Some(offset)) = (u64::from_str_radix(&group(2), 16).ok(), number(&group(3)), number(&group(6))) else { return vec![] };
    // the element the load reads: its type is what the pointer type points at
    let element = format!("{kind} {}", &stars[1..]);
    let size = if stars.len() > 1 { 4 } else if kind.ends_with("32") { 4 } else if kind.ends_with("16") { 2 } else { 1 };
    if offset % size != 0 {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    // the address as bytes past the function, or as words (an `M2C_UNK` function address)
    for scale in [1u64, 4] {
        let symbol = format!("D_{:08X}", address + add * scale);
        let read = format!("{symbol}[{}]", offset / size);
        let word = re(&format!(r"(?<![\w.>]){local}\b"));
        let mut edits: Vec<(usize, usize, String)> = word.find_all(body).into_iter().filter(|u| u[0].unwrap() >= load[1].unwrap()).map(|u| (u[0].unwrap(), u[1].unwrap(), read.clone())).collect();
        edits.push((load[0].unwrap(), load[1].unwrap(), String::new()));
        let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* \*+\s*{local};[ \t]*\n"));
        edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        let Some(header) = re_m(r"^[A-Za-z_][^\n;=]*\([^;{]*\)\s*\{").find_all(&part.clean[..=part.opening]).last().and_then(|h| h[0]) else { continue };
        child.splice(header..header, format!("extern {element}{symbol}[];\n").chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "function_offset_array_symbol.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_is_an_array_element() {
        let out = variants(&cs("void f(void) {\n    u8 *t;\n\n    t = M2C_FIELD((&func_8014A990_x + 0x70), u8 **, 0xC);\n    *t &= 1;\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "extern u8 *D_8014AA00[];\nvoid f(void) {\n\n    *D_8014AA00[3] &= 1;\n}\n");
    }
}
