//! Rust-only repair: `T + F * A` then `+ G * 4 + C` read as `u16` is `T[F][G * 2 + 1]` of `u16 T[][K]`.
//!
//! An N64 menu loader on SN GCC 2.7.2: 35 -> 15.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "halfword_row_table_read",
    families: &["halfword_row_table_read"],
    needs: &["source", "name"],
    order: 234,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "halfword_row_table_read";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let head = &part.clean[..part.opening];
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let shape = re_m(r"^[ \t]*([A-Za-z_]\w*) = ([A-Za-z_]\w*);[ \t]*\n[ \t]*([A-Za-z_]\w*) = \1 \+ ([A-Za-z_]\w*) \* (\d+);[ \t]*\n([ \t]*)([A-Za-z_]\w*) = \*\(u16 \*\)\(\(\(char \*\)\(\(\3 \+ ([A-Za-z_]\w*) \* (\d+)\) \+ (\d+)\)\)\);[ \t]*\n");
    let Some(m) = shape.search(body, 0) else { return vec![] };
    let group = |k: usize| text(m[2 * k].unwrap(), m[2 * k + 1].unwrap());
    let number = |k: usize| group(k).parse::<u64>().unwrap_or(0);
    let (base, table, temp, row, indent, target, column) = (group(1), group(2), group(3), group(4), group(6), group(7), group(8));
    let (stride, scale, offset) = (number(5), number(9), number(10));
    if stride % 2 != 0 || scale % 2 != 0 || offset % 2 != 0 {
        return vec![];
    }
    let Some(d) = re_m(&format!(r"^extern (?:char|u8) {table}\[\];")).search(head, 0) else { return vec![] };
    let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), format!("{indent}{target} = {table}[{row}][{column} * {} + {}];\n", scale / 2, offset / 2))];
    for local in [&base, &temp] {
        let declaration = re_m(&format!(r"^[ \t]*[A-Za-z_]\w* \*\s*{local};[ \t]*\n"));
        edits.extend(declaration.search(body, 0).map(|d| (d[0].unwrap(), d[1].unwrap(), String::new())));
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut child = source.to_vec();
    for (a, b, new) in edits {
        child.splice(part.opening + a..part.opening + b, new.chars());
    }
    child.splice(d[0].unwrap()..d[1].unwrap(), format!("extern u16 {table}[][{}];", stride / 2).chars());
    vec![(cs(FAMILY), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_row_table_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_takes_two_subscripts() {
        let src = "extern char T[];\nvoid f(void) {\n    char *b;\n    char *t;\n\n    b = T;\n    t = b + F * 12;\n    H = *(u16 *)(((char *)((t + G * 4) + 2)));\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out[0].1.iter().collect::<String>(), "extern u16 T[][6];\nvoid f(void) {\n\n    H = T[F][G * 2 + 1];\n}\n");
    }
}
