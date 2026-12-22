//! Rust-only repair: `temp = G * K + col; ... T[temp]` of a byte table is `extern u8 T[][K]` read at `T[G][col]`.
//!
//! Also through a local holding the table. An N64 lookup on KMC GCC 2.7.2: 130 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "staged_byte_table_row",
    families: &["staged_byte_table_row"],
    needs: &["source", "name"],
    order: 204,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "staged_byte_table_row";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let head = &part.clean[..part.opening];
    let text = |s: &[char], a: usize, b: usize| s[a..b].iter().collect::<String>();
    let mut out: Vec<(Text, Text)> = vec![];
    for d in re_m(r"^[ \t]*extern (?:char|u8) ([A-Za-z_]\w*)\[\];").find_all(head) {
        let table = text(head, d[2].unwrap(), d[3].unwrap());
        let held = re_m(&format!(r"^[ \t]*([A-Za-z_]\w*) = {table};[ \t]*\n")).search(body, 0);
        let base = held.as_ref().map(|h| text(body, h[2].unwrap(), h[3].unwrap()));
        let names: Vec<&str> = base.as_deref().into_iter().chain([table.as_str()]).collect();
        let staged = re_m(r"^[ \t]*([A-Za-z_]\w*) = \(?\(?([A-Za-z_]\w*) \* (0x[0-9A-Fa-f]+|\d+)\)? \+ ([A-Za-z_]\w*)\)?;[ \t]*\n");
        for s in staged.find_all(body) {
            let (temp, row, size, column) = (text(body, s[2].unwrap(), s[3].unwrap()), text(body, s[4].unwrap(), s[5].unwrap()), text(body, s[6].unwrap(), s[7].unwrap()), text(body, s[8].unwrap(), s[9].unwrap()));
            let mut edits: Vec<(usize, usize, String)> = vec![];
            for base_name in &names {
                let read = re(&format!(r"\*\(u8 \*\)(?:\(\((?:{temp} \+ {base_name}|{base_name} \+ {temp})\)\)|\((?:{temp} \+ {base_name}|{base_name} \+ {temp})\))|(?<![\w.>]){base_name}\[{temp}\]"));
                edits.extend(read.find_all(body).iter().map(|r| (r[0].unwrap(), r[1].unwrap(), format!("{table}[{row}][{column}]"))));
            }
            if edits.is_empty() || re(&format!(r"(?<![\w.>]){temp}\b")).find_all(body).len() != edits.len() + 2 {
                continue;
            }
            edits.push((s[0].unwrap(), s[1].unwrap(), String::new()));
            // the locals that only carried the read go
            let mut gone = vec![temp.clone()];
            if let (Some(h), Some(b)) = (&held, &base) {
                edits.push((h[0].unwrap(), h[1].unwrap(), String::new()));
                gone.push(b.clone());
            }
            for local in &gone {
                let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*(?: \*)?\s*\*?{local};[^\n]*\n"));
                edits.extend(declaration.search(body, 0).map(|m| (m[0].unwrap(), m[1].unwrap(), String::new())));
            }
            edits.sort_by_key(|e| std::cmp::Reverse(e.0));
            let mut child = source.to_vec();
            for (a, b, new) in edits {
                child.splice(part.opening + a..part.opening + b, new.chars());
            }
            child.splice(d[0].unwrap()..d[1].unwrap(), format!("extern u8 {table}[][{size}];").chars());
            out.push((cs(FAMILY), child));
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "staged_byte_table_row.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_read_takes_two_subscripts() {
        let src = "extern char T[];\nvoid f(s32 c) {\n    int temp;\n    char *b;\n\n    b = T;\n    temp = (G * 0xA) + c;\n    g(*(u8 *)(temp + b));\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "extern u8 T[][0xA];\nvoid f(s32 c) {\n\n    g(T[G][c]);\n}\n");
    }
}
