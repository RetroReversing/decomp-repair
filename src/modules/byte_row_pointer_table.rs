//! Rust-only repair: a table row reached through byte arithmetic, written as the two-dimensional array it is.
//!
//! m2c and saved bests read a row of a table as `p = (f32 *)((s8 *)T + i * 0x14) + j;` (or `(s32 *)(T + i * 0x54)`
//! over a `char T[]`) and then go through `*p` or `p[x]`. Declared `extern f32 T[][5];` and read `T[i][j]`, GCC 2.7.2
//! computes the row and the column in the target's registers (two N64 functions: 225 -> 0, and 1040 -> 410 before
//! another step finished it). The extern is retyped and every use rewritten in one child, which a rule cannot do: it
//! edits the body only. Family `byte_row_pointer_table`.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_row_pointer_table",
    families: &["byte_row_pointer_table"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn size_of(kind: &str) -> Option<u64> {
    match kind {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "f32" | "float" => Some(4),
        "f64" | "double" | "s64" | "u64" => Some(8),
        _ => None,
    }
}

fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// Whether any name in `expression` is written in `body`.
fn written(body: &[char], expression: &str) -> bool {
    expression.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_')).any(|w| {
        let rx = re(&format!(r"(?<![\w.>]){w}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{w}\b"));
        rx.search(body, 0).is_some()
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (from, to) = (part.opening + 1, part.end.saturating_sub(1));
    let assign = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*\(\s*({IDENT})\s*\*\s*\)\s*\(\s*(?:\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?({IDENT})\s*\+\s*([^;()]+?|\([^;()]+\))\s*\*\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)(?:\s*\+\s*([^;()]+?))?\s*;"
    ));
    let mut out = vec![];
    for m in finditer(&assign, clean, from, to) {
        let part_of = |g: usize| if m[2 * g].is_some() { st(group(clean, &m, g)) } else { String::new() };
        let (pointer, element, table, row, stride, column) = (part_of(1), part_of(2), part_of(3), part_of(4), part_of(5), part_of(6));
        let (Some(size), Some(stride)) = (size_of(&element), number(&stride)) else { continue };
        if stride % size != 0 || stride / size < 2 {
            continue;
        }
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        // the table: an `extern T table[];` above the function, named nowhere else in it
        let declared = re_m(&format!(r"^[ \t]*extern[ \t]+(?:const[ \t]+)?({IDENT})[ \t]+{table}[ \t]*\[[ \t]*\][ \t]*;"));
        let Some(extern_) = declared.search(slice(clean, 0, part.opening), 0) else { continue };
        let kind = st(&clean[extern_[2].unwrap()..extern_[3].unwrap()]);
        let word = re(&format!(r"(?<![\w.>]){table}(?![\w])"));
        if finditer(&word, clean, from, to).len() != 1 || (size_of(&kind) != Some(1) && kind != element) {
            continue;
        }
        // the byte cast is only dropped for a table already stepped in bytes
        if size_of(&kind) != Some(1) && !re(r"\)\s*\(\s*\(\s*(?:s8|u8|char)\s*\*").search(slice(clean, a, b), 0).is_some() {
            continue;
        }
        // the pointer: a local assigned here only, never stepped or address-taken
        let declaration = re_m(&format!(r"^[ \t]*{element}[ \t]*\*[ \t]*{pointer}[ \t]*(?:;|(?==))"));
        let Some(local) = declaration.search(slice(clean, from, to), 0) else { continue };
        let initialised = from + local[1].unwrap() > a;
        // `*p = v` stores through the pointer; the `*` of `s32 *p = ..` declares it
        let writes = re(&format!(r"(?<![\w.>]){pointer}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--)\s*{pointer}\b"));
        let stored_through = |at: usize| {
            let before = st(&clean[..at]);
            before.trim_end().strip_suffix('*').is_some_and(|b| b.trim_end().ends_with([';', '{', '}', ')']))
        };
        let assigned = finditer(&writes, clean, from, to).iter().filter(|w| !stored_through(w[0].unwrap())).count();
        if assigned != 1 || address_taken(part.body(), &cs(&pointer)) || written(slice(clean, b, to), &format!("{row} {column}")) {
            continue;
        }
        let indexed = re(&format!(r"(?<![\w.>]){pointer}\s*\[([^\[\]]+)\]"));
        let starred = re(&format!(r"(?<![\w\)\]] )(?<![\w\)\]])\*\s*{pointer}(?![\w\[.]|\s*->)"));
        let mention = re(&format!(r"(?<![\w.>]){pointer}(?![\w])"));
        let access = |extra: Option<String>| {
            let second = match (column.as_str(), extra) {
                ("", None) => "0".to_string(),
                ("", Some(x)) => x,
                (j, None) => j.to_string(),
                (j, Some(x)) => format!("{j} + {x}"),
            };
            format!("{table}[{row}][{second}]")
        };
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for u in finditer(&starred, clean, b, to) {
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(&access(None))));
        }
        for u in finditer(&indexed, clean, b, to) {
            let inner = st(&source[u[2].unwrap()..u[3].unwrap()]);
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(&access(Some(inner.trim().to_string())))));
        }
        let uses = finditer(&mention, clean, from, to).len();
        // every mention is the declaration, this assignment (the declaration itself when initialised) or a rewritten use
        if edits.is_empty() || uses != edits.len() + if initialised { 1 } else { 2 } {
            continue;
        }
        let line_start = |at: usize| clean[..at].iter().rposition(|&c| c == '\n').unwrap_or(0);
        let (decl_at, decl_end) = (from + local[0].unwrap(), from + local[1].unwrap());
        if initialised {
            edits.push((line_start(decl_at + 1), b, vec![]));
        } else {
            edits.push((line_start(decl_at + 1), decl_end, vec![]));
            edits.push((line_start(a), b, vec![]));
        }
        edits.push((extern_[0].unwrap(), extern_[1].unwrap(), cs(&format!("extern {element} {table}[][{}];", stride / size))));
        edits.sort();
        if edits.windows(2).all(|w| w[0].1 <= w[1].0) {
            out.push((cs("byte_row_pointer_table"), edit(source, &edits)));
        }
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_row_pointer_table.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| st(t)).collect()
    }

    #[test]
    fn a_row_pointer_over_a_float_table_becomes_a_two_dimensional_read() {
        let src = "extern f32 T[];\nvoid f(s32 i, s32 j, f32 x) {\n    f32 *p;\n    f32 v;\n\n    p = (f32 *)((s8 *)T + i * 0x14) + j;\n    v = *p;\n    if (x < v) {\n        *p = x * v;\n    }\n}\n";
        let got = run(src);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got[0].contains("extern f32 T[][5];") && got[0].contains("v = T[i][j];") && got[0].contains("T[i][j] = x * v;"), "{}", got[0]);
        assert!(!got[0].contains("*p"), "{}", got[0]);
    }

    #[test]
    fn an_initialised_row_over_a_char_table_is_inlined() {
        let src = "extern char T[];\ns32 f(s32 t0, s32 a1) {\n    s32 *tbl = (s32 *)(T + t0 * 0x54);\n    return tbl[a1 % 21];\n}\n";
        let got = run(src);
        assert!(got.iter().any(|t| t.contains("extern s32 T[][21];") && t.contains("return T[t0][a1 % 21];") && !t.contains("tbl")), "{got:?}");
        assert!(run(&src.replace("return tbl[a1 % 21];", "a1 = 0;\n    t0++;\n    return tbl[a1];")).is_empty(), "the row changed before the read");
    }
}
