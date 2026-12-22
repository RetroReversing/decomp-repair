//! Rust-only repair: m2c's backward `goto` loop with cursors stepped beside a counter, written as a `do`/`while` over
//! row arrays indexed by the counter, all cursors in one child:
//!
//! ```c
//! p = &G;                               do {
//! L: ... M2C_FIELD(p, u8 *, 1) = v;         ... G[i][1] = v;
//!    (s8 *)p += 2; i += 1;             ->    i += 1;
//!    if (i < 4) goto L;                 } while (i < 4);
//! ```
//!
//! with `extern u8 G[][2];`: the stride is the step in bytes. A `goto` loop has no loop notes, so GCC hoists nothing
//! out of it, and each half alone scores worse (447 before; the loop alone 2454, arrays with the goto 4853; 0 with
//! everything, SN GCC 2.7.2 `-O2`, 49 instructions). A second child keeps a single-use default local in place.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 191,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stepped_cursors_record_index";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn all(text: &str, pattern: &str) -> Vec<(usize, usize, Vec<String>)> {
    let chars = cs(text);
    let pattern = re_m(pattern);
    finditer(&pattern, &chars, 0, chars.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), (1..m.len() / 2).map(|i| s(group(&chars, m, i))).collect()))
        .collect()
}

/// Replaces each match, in character positions, by what `with` makes of its groups.
fn replace(text: &str, pattern: &str, with: impl Fn(&[String]) -> String) -> String {
    let chars = cs(text);
    let mut out = String::new();
    let mut at = 0;
    for (start, end, groups) in all(text, pattern) {
        out.push_str(&s(&chars[at..start]));
        out.push_str(&with(&groups));
        at = end;
    }
    out.push_str(&s(&chars[at..]));
    out
}

fn number(t: &str) -> Option<i64> {
    t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())
}

fn size_of(ty: &str) -> i64 {
    match ty {
        "u8" | "s8" | "char" | "M2C_UNK8" => 1,
        "u16" | "s16" | "M2C_UNK16" => 2,
        "f64" | "s64" | "u64" => 8,
        _ => 4,
    }
}

struct Cursor {
    name: String,
    symbol: String,
    stride: i64,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let body = s(&source[lo..hi]);
    let gotos = all(&body, r"^[ \t]*if\s*\(\s*(([A-Za-z_]\w*)\s*(?:<|<=|!=)\s*(?:0x[0-9A-Fa-f]+|\d+))\s*\)\s*goto\s+([A-Za-z_]\w*)\s*;");
    let [(goto_start, goto_end, g)] = gotos.as_slice() else { return vec![] };
    let (condition, counter, label) = (&g[0], &g[1], &g[2]);
    let labels = all(&body, &format!(r"^[ \t]*{label}\s*:"));
    let Some(&(label_start, label_end, _)) = labels.first().filter(|l| l.0 < *goto_start) else { return vec![] };
    if all(&body, &format!(r"\bgoto\s+{label}\b")).len() != 1 {
        return vec![];
    }
    let chars = cs(&body);
    let mut inner = s(&chars[label_end..*goto_start]).trim().to_string();
    // `L: { ... }` alone: its braces are the loop's.
    let inner_chars = cs(&inner);
    if inner.starts_with('{') && close(&inner_chars, 0, '{', '}') == Some(inner_chars.len()) {
        inner = s(&inner_chars[1..inner_chars.len() - 1]);
    }
    let before = s(&chars[..label_start]);
    if all(&inner, &format!(r"(?<![\w.>]){counter}\s*(?:\+=\s*1\b|\+\+)")).len() != 1 {
        return vec![];
    }
    // Declarations of the pointer locals, for their element size.
    let mut cursors: Vec<Cursor> = vec![];
    let mut head = before.clone();
    for (_, _, init) in all(&before, r"^[ \t]*([A-Za-z_]\w*)\s*=\s*&\s*([A-Za-z_]\w*)\s*;[ \t]*\r?\n") {
        let (cursor, symbol) = (init[0].clone(), init[1].clone());
        let declared = all(&body, &format!(r"^[ \t]*([A-Za-z_]\w*)\s*\*\s*{cursor}\s*;[ \t]*\r?\n"));
        let Some(element) = declared.first().map(|d| size_of(&d.2[0])) else { continue };
        let step = format!(r"^[ \t]*(\(\s*(?:s8|u8|char)\s*\*\s*\)\s*)?{cursor}\s*\+=\s*(0x[0-9A-Fa-f]+|\d+)\s*;[ \t]*\r?\n?");
        let steps = all(&inner, &step);
        let [(_, _, found)] = steps.as_slice() else { continue };
        let Some(amount) = number(&found[1]) else { continue };
        let stride = if found[0].is_empty() { amount * element } else { amount };
        inner = replace(&inner, &step, |_| String::new());
        head = replace(&head, &format!(r"^[ \t]*{cursor}\s*=\s*&\s*{symbol}\s*;[ \t]*\r?\n"), |_| String::new());
        head = replace(&head, &format!(r"^[ \t]*[A-Za-z_]\w*\s*\*\s*{cursor}\s*;[ \t]*\r?\n"), |_| String::new());
        cursors.push(Cursor { name: cursor, symbol, stride });
    }
    if cursors.is_empty() {
        return vec![];
    }
    for c in &cursors {
        let (cursor, symbol) = (&c.name, &c.symbol);
        let row = format!("{symbol}[{counter}]");
        let access = |ty: &str, offset: &str, store: bool| -> String {
            if ty == "u8" || (ty == "s8" && store) {
                format!("{row}[{offset}]")
            } else if ty == "s8" {
                format!("((s8 *){row})[{offset}]")
            } else {
                format!("(*({ty} *)({row} + {offset}))")
            }
        };
        let field = format!(r"M2C_FIELD\(\s*{cursor}\s*,\s*([A-Za-z_]\w*)\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)");
        inner = replace(&inner, &format!(r"{field}(?=\s*=(?!=))"), |g| access(&g[0], &g[1], true));
        inner = replace(&inner, &field, |g| access(&g[0], &g[1], false));
        inner = replace(&inner, &format!(r"(?<![\w.>]){cursor}\b"), |_| row.clone());
        // The cursor lived only in this loop.
        if all(&s(&chars[*goto_end..]), &format!(r"(?<![\w.>]){cursor}\b")).len() > 0 {
            return vec![];
        }
    }
    let indent: String = chars[label_start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
    let mut bodies = vec![(head.clone(), inner.clone())];
    // `v = K;` with one later use: the constant written where it is used.
    for (_, _, g) in all(&inner, r"^[ \t]*([A-Za-z_]\w*)\s*=\s*(0x[0-9A-Fa-f]+|\d+)\s*;[ \t]*\r?\n") {
        let (local, value) = (&g[0], &g[1]);
        let word = format!(r"(?<![\w.>]){local}\b");
        if all(&inner, &word).len() == 2 && all(&body, &word).len() == 3 {
            let mut folded = replace(&inner, &format!(r"^[ \t]*{local}\s*=\s*{value}\s*;[ \t]*\r?\n"), |_| String::new());
            folded = replace(&folded, &word, |_| value.clone());
            let head = replace(&head, &format!(r"^[ \t]*[A-Za-z_]\w*\s+{local}\s*;[ \t]*\r?\n"), |_| String::new());
            bodies.insert(0, (head, folded));
        }
    }
    let mut out = vec![];
    for (head, inner) in bodies {
        let loop_text = format!("{indent}do {{\n{}\n{indent}}} while ({condition});", inner.trim_end().trim_start_matches('\n'));
        let new_body = format!("{head}{loop_text}{}", s(&chars[*goto_end..]));
        let mut edits: Vec<Edit> = vec![(lo, hi, cs(&new_body))];
        let mut declared = true;
        for c in &cursors {
            let pattern = re_m(&format!(r"^extern[ \t]+[A-Za-z_]\w*[ \t]+{}[ \t]*(?:\[[ \t]*\])?[ \t]*;", c.symbol));
            match finditer(&pattern, clean, 0, part.opening).first() {
                Some(m) => edits.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("extern u8 {}[][{:#X}];", c.symbol, c.stride)))),
                None => declared = false,
            }
        }
        if declared {
            out.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_cursors_record_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goto_loop_of_cursors_indexes_row_arrays() {
        let src = "extern M2C_UNK D_1;\nextern M2C_UNK D_2;\nvoid f(void) {\n    M2C_UNK *a;\n    M2C_UNK *b;\n    s32 i;\n    s8 v;\n\n    i = 0;\n    a = &D_1;\n    b = &D_2;\n    top: {\n        v = 0x16;\n        M2C_FIELD(a, s8 *, 1) = (s8) (v);\n        g(M2C_FIELD(a, u8 *, 0), b);\n        (s8 *)a += 2;\n        b += 26;\n        i += 1;\n    }\nif (i < 4) goto top;\n}\n";
        let out = variants(&cs(src), &cs("f"));
        assert_eq!(out.len(), 2);
        let txt = s(&out[0].1);
        assert!(txt.contains("extern u8 D_1[][0x2];\nextern u8 D_2[][0x68];"), "{txt}");
        assert!(txt.contains("D_1[i][1] = (s8) (0x16);") && txt.contains("g(D_1[i][0], D_2[i]);"), "{txt}");
        assert!(s(&out[1].1).contains("s8 v;"));
        assert!(txt.contains("do {") && txt.contains("} while (i < 4);") && !txt.contains("goto") && !txt.contains("*a;"), "{txt}");
    }
}
