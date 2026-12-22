//! Rust-only repair: a word table read only at even indices becomes an array of 8-byte records.
//!
//! `extern s32 T[]; f(T[i * 2])` was `T[i].a`: the declaration decides which saved register each hoisted table takes.
//! An N64 function on SN GCC 2.7.2: 55 -> 0.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "even_index_record_table",
    families: &["even_index_record_table"],
    needs: &["source", "name"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "even_index_record_table";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let mut out: Vec<(Text, Text)> = vec![];
    let head = &part.clean[..part.opening];
    for d in re_m(r"^[ \t]*extern (s32|u32|int) ([A-Za-z_]\w*)\[\];").find_all(head).iter() {
        let group = |k: usize| head[d[2 * k].unwrap()..d[2 * k + 1].unwrap()].iter().collect::<String>();
        let (word, table) = (group(1), group(2));
        let body = &part.clean[part.opening..end];
        let mentions = re(&format!(r"(?<![\w.>]){table}\b")).find_all(body).len();
        let even = re(&format!(r"(?<![\w.>&]){table}\[((?:[^\[\]\n]|\[[^\[\]\n]*\])+?) \* 2( \+ 1)?\]"));
        let reads = even.find_all(body);
        if reads.is_empty() || reads.len() != mentions {
            continue;
        }
        let mut child = source.to_vec();
        for r in reads.iter().rev() {
            let index: String = body[r[2].unwrap()..r[3].unwrap()].iter().collect();
            let field = if r[4].is_some() { "b" } else { "a" };
            child.splice(part.opening + r[0].unwrap()..part.opening + r[1].unwrap(), format!("{table}[{index}].{field}").chars());
        }
        let record = format!("typedef struct {{ {word} a, b; }} {table}_pair;\nextern {table}_pair {table}[];");
        child.splice(d[0].unwrap()..d[1].unwrap(), record.chars());
        out.push((cs(FAMILY), child));
        if out.len() == 4 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "even_index_record_table.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_holds_pairs() {
        let out = variants(&cs("extern s32 T[];\nvoid f(void) {\n    g(T[I[i] * 2]);\n}\n"), &cs("f"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("extern T_pair T[];") && text.contains("g(T[I[i]].a);"), "{text}");
    }
}
