//! Rust-only repair: `(i * K) + D` then `+ j * 4` then a read, as `D[i].b[j]` of the record the table really starts.
//!
//! m2c names the first member's address. An N64 lookup on KMC GCC 2.7.2: 60 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "split_record_table_read",
    families: &["split_record_table_read"],
    needs: &["source", "name"],
    order: 233,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "split_record_table_read";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let shape = re_m(r"^[ \t]*([A-Za-z_]\w*) = \(([A-Za-z_]\w*) \* (0x[0-9A-Fa-f]+|\d+)\) \+ D_([0-9A-F]{8});[ \t]*\n[ \t]*([A-Za-z_]\w*) = \(s32 \*\)\(\(([A-Za-z_]\w*) \* 4\) \+ \(s32\)\1\);[ \t]*\n");
    let Some(m) = shape.search(body, 0) else { return vec![] };
    let group = |k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
    let (first, row, stride, address, second, column) = (group(1), group(2), group(3), group(4), group(5), group(6));
    let number = |s: &str| s.strip_prefix("0x").map_or_else(|| s.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok());
    let (Some(stride), Ok(address)) = (number(&stride), u64::from_str_radix(&address, 16)) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    // how many bytes of the record come before the member m2c named
    for lead in [4u64, 0, 8] {
        if stride < lead + 4 || (stride - lead) % 4 != 0 {
            continue;
        }
        let symbol = format!("D_{:08X}", address - lead);
        let read = re(&format!(r"(?:\(s32\) )?\*{second}\b"));
        let mut edits: Vec<(usize, usize, String)> = read.find_all(body).into_iter().filter(|u| u[0].unwrap() >= m[1].unwrap()).map(|u| (u[0].unwrap(), u[1].unwrap(), format!("{symbol}[{row}].b[{column}]"))).collect();
        if edits.is_empty() {
            continue;
        }
        edits.push((m[0].unwrap(), m[1].unwrap(), String::new()));
        for local in [&first, &second] {
            let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* \*\s*{local};[ \t]*\n"));
            edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
        }
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = source.to_vec();
        for (a, b, new) in edits {
            child.splice(part.opening + a..part.opening + b, new.chars());
        }
        let Some(header) = re_m(r"^[A-Za-z_][^\n;=]*\([^;{]*\)\s*\{").find_all(&part.clean[..=part.opening]).last().and_then(|h| h[0]) else { continue };
        let ahead = if lead > 0 { format!("s32 a[{}]; ", lead / 4) } else { String::new() };
        child.splice(header..header, format!("typedef struct {{ {ahead}s32 b[{}]; }} Row_{symbol};\nextern Row_{symbol} {symbol}[];\n", (stride - lead) / 4).chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_record_table_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_is_a_member_of_a_row() {
        let src = "void f(s32 i, s32 j) {\n    s32 *t;\n    char *u;\n\n    u = (i * 0xE8) + D_800E8784;\n    t = (s32 *)((j * 4) + (s32)u);\n    g((s32) *t);\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("typedef struct { s32 a[1]; s32 b[57]; } Row_D_800E8780;") && text.contains("g(D_800E8780[i].b[j]);"), "{text}");
    }
}
