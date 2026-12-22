//! Rust-only repair: `G.rows[i].arr[c]` in a counted loop read as `col[i * N]` from `col = G.rows[0].arr + c`.
//!
//! loop.c will not reduce an address with two invariants; the source indexed a column. `N` is a stride the listing steps.
//! An N64 track search on KMC GCC 2.7.2.
use super::integer_repair_support::view;
use super::pattern_repairs::{re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "invariant_column_row_pointer",
    families: &["invariant_column_row_pointer"],
    needs: &["source", "name", "asm"],
    order: 226,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "invariant_column_row_pointer";

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..end];
    let Some(declarations) = re_m(r"^[ \t]*\n").search(body, 0) else { return vec![] };
    let text = |a: usize, b: usize| body[a..b].iter().collect::<String>();
    let Some(element) = re(r"([A-Za-z_]\w*)\.(\w+)\[([A-Za-z_]\w*)\]\.(\w+)\[([A-Za-z_]\w*)\]").search(body, 0) else { return vec![] };
    let group = |k: usize| text(element[2 * k].unwrap(), element[2 * k + 1].unwrap());
    let (global, rows, counter, field, column) = (group(1), group(2), group(3), group(4), group(5));
    if re_m(&format!(r"^[ \t]*for \({counter} = ")).search(body, 0).is_none() {
        return vec![];
    }
    let whole = group(0);
    let listing: String = asm.iter().collect();
    let mut strides: Vec<u64> = vec![];
    for m in re(r"addiu\s+(\$\w+), \1, 0x([0-9A-Fa-f]+)").find_all(&cs(&listing)) {
        let chars = cs(&listing);
        let step = u64::from_str_radix(&chars[m[4].unwrap()..m[5].unwrap()].iter().collect::<String>(), 16).unwrap_or(0);
        if step > 8 && !strides.contains(&step) {
            strides.push(step);
        }
    }
    // the line the first read is on
    let line = body[..element[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: String = body[line..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (kind, size) in [("s16", 2u64), ("s32", 4), ("u8", 1)] {
        for &stride in strides.iter().take(3).filter(|s| *s % size == 0) {
            let mut inside: String = source[part.opening + line..end].iter().collect();
            inside = inside.replace(&whole, &format!("col[{counter} * {}]", stride / size));
            let mut child = source.to_vec();
            child.splice(part.opening + line..end, format!("{indent}row = {global}.{rows}[0].{field};\n{indent}col = row + {column};\n{inside}").chars());
            let at = part.opening + declarations[0].unwrap();
            child.splice(at..at, format!("    {kind} *col;\n    {kind} *row;\n").chars());
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "invariant_column_row_pointer.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_is_indexed() {
        let out = variants(&cs("void f(s32 c) {\n    s32 i;\n\n    for (i = 0; i < n; i++) {\n        g(G.rows[i].arr[c]);\n    }\n}\n"), &cs("f"), &cs("addiu $v1, $v1, 0x50\n"));
        let text: String = out[0].1.iter().collect();
        assert!(text.contains("row = G.rows[0].arr;\n        col = row + c;\n        g(col[i * 40]);"), "{text}");
    }
}
