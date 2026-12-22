//! Rust-only repair: a local reset to a global table before each read that adds an offset to it.
//!
//! The target takes the table's address at every read instead of folding the offset into the symbol. An N64 save-slot
//! menu.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "table_base_per_site",
    families: &["table_base_per_site"],
    needs: &["source", "name"],
    order: 208,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "table_base_per_site";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let mut out: Vec<(Text, Text)> = vec![];
    let site = re_m(r"^([ \t]*)[^\n]*?\(([A-Za-z_]\w*) \+ \([A-Za-z_]\w* << \d\)\)[^\n]*;[ \t]*\n");
    let found = site.find_all(body);
    let mut tables: Vec<String> = vec![];
    for m in &found {
        let table: String = body[m[4].unwrap()..m[5].unwrap()].iter().collect();
        let global = !re(&format!(r"extern [^\n;]*\b{table}\b")).find_all(&part.clean[..part.opening]).is_empty();
        if global && !tables.contains(&table) {
            tables.push(table);
        }
    }
    for table in tables.into_iter().take(3) {
        let mut child = source.to_vec();
        for m in found.iter().rev() {
            let text = |k: usize| body[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
            if text(2) != table {
                continue;
            }
            let (start, at) = (part.opening + m[0].unwrap(), part.opening + m[4].unwrap());
            child.splice(at..part.opening + m[5].unwrap(), "table_base".chars());
            child.splice(start..start, format!("{}table_base = {table};\n", text(1)).chars());
        }
        let at = part.opening + declarations[0].unwrap();
        child.splice(at..at, "    char *table_base;\n".chars());
        out.push((cs(FAMILY), child));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_base_per_site.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_read_takes_the_base_again() {
        let out = variants(&cs("extern char T[];\nvoid f(void) {\n    s32 v;\n\n    v = ((s32 *)(T + (i << 2)))[1];\n}\n"), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "extern char T[];\nvoid f(void) {\n    s32 v;\n    char *table_base;\n\n    table_base = T;\n    v = ((s32 *)(table_base + (i << 2)))[1];\n}\n");
    }
}
