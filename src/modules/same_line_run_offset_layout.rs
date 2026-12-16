//! Rust-only repair: a line holding several stores through one base, written in offset order and laid out again over
//! one or more lines.
//!
//! Measured (IDO 5.3 `-O1 -mips1 -G 0`, a 70-instruction quad-vertex writer in an N64 puzzle game, 25 -> 0), read from
//! the compiler's own stages, not from its source (as1 is proprietary): `cc -S` stops after ugen, and assembling that
//! `.s` with `cc -c` reproduces the compiled object exactly; deleting only its `.loc` lines changed the scheduled
//! order. So as1 reads source line numbers when it schedules: computations written on separate lines keep their line
//! order, while the ones that share a line are ordered by the scheduler's own priorities. The target stored a quad's
//! halfwords at +2, +0xA, +0xC (registers numbered in that order by ugen) but computed +0xC's value before +0xA's,
//! which only `*(p + 0xA) = ..; *(p + 0xC) = ..;` on one line gives.
//!
//! A search had left the three stores on one line in the order +0xC, +0xA, +2 (25: the right instructions, the wrong
//! registers). `same_line_store_reverse` only joins lines that hold one statement each, and no family took such a
//! line apart again, so the search could not leave it: the match was the line's stores in offset order, the first on
//! a line of its own and the other two sharing the next.
//!
//! Children: for each line of 2-5 independent `*(T *)(BASE + K) = VALUE;` stores through one base (one lvalue shape,
//! constant offsets that do not overlap, values that read neither the base nor another store's destination and call
//! nothing), the stores in ascending offset order and in their source order, each laid out over every split into
//! consecutive lines (the indent of the original line). A child only changes the order of independent stores and where
//! the line breaks fall.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "same_line_run_offset_layout",
    families: &["same_line_run_offset_layout"],
    needs: &["source", "name"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "same_line_run_offset_layout";
const MAX_RUN: usize = 5;
const MAX_CHILDREN: usize = 96;

/// One store statement: (lvalue with its offset replaced by `#`, the offset, lvalue, value, the statement's text).
struct Store {
    shape: String,
    offset: i64,
    lhs: String,
    rhs: String,
    text: String,
}

/// Split one line's text into its top-level statements (each ending with `;`); `None` when anything else is there.
fn statements(body: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in body.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' | '"' | '\'' => return None,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
        cur.push(c);
        if c == ';' && depth == 0 {
            out.push(cur.trim().to_string());
            cur.clear();
        }
    }
    if !cur.trim().is_empty() || depth != 0 {
        return None;
    }
    Some(out)
}

/// `LHS = RHS;` split at its only plain `=`.
fn assignment(stmt: &str) -> Option<(String, String)> {
    let stmt = stmt.strip_suffix(';')?;
    if stmt.contains("//") || stmt.contains("/*") || stmt.contains(',') {
        return None;
    }
    for kw in ["return", "if", "while", "for", "switch", "case", "goto", "do", "else"] {
        if stmt.starts_with(kw) && !stmt[kw.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
    }
    let chars: Vec<char> = stmt.chars().collect();
    let mut depth = 0i32;
    for i in 0..chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' if depth == 0 => {
                let prev = if i > 0 { chars[i - 1] } else { ' ' };
                let next = chars.get(i + 1).copied().unwrap_or(' ');
                if next == '=' || "=<>!+-*/%&|^".contains(prev) {
                    return None;
                }
                let lhs: String = chars[..i].iter().collect::<String>().trim().to_string();
                let rhs: String = chars[i + 1..].iter().collect::<String>().trim().to_string();
                if lhs.is_empty() || rhs.is_empty() || rhs.contains('=') || rhs.contains("++") || rhs.contains("--") {
                    return None;
                }
                return Some((lhs, rhs));
            }
            _ => {}
        }
    }
    None
}

fn word_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The last integer literal of an lvalue, as (start, end, value).
fn last_literal(lhs: &str) -> Option<(usize, usize, i64)> {
    let b = lhs.as_bytes();
    let mut found = None;
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !word_byte(b[i - 1])) {
            let start = i;
            while i < b.len() && word_byte(b[i]) {
                i += 1;
            }
            let tok = lhs[start..i].trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
            let value = if let Some(hex) = tok.strip_prefix("0x").or_else(|| tok.strip_prefix("0X")) {
                i64::from_str_radix(hex, 16).ok()
            } else {
                tok.parse::<i64>().ok()
            };
            if let Some(v) = value {
                found = Some((start, i, v));
            }
            continue;
        }
        i += 1;
    }
    found
}

/// The identifiers of an expression, cast type names included.
fn identifiers(expr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = expr.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if (b[i].is_ascii_alphabetic() || b[i] == b'_') && (i == 0 || !word_byte(b[i - 1])) {
            let start = i;
            while i < b.len() && word_byte(b[i]) {
                i += 1;
            }
            out.push(expr[start..i].to_string());
            continue;
        }
        i += 1;
    }
    out
}

const TYPE_WORDS: &[&str] = &[
    "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "char", "short", "int", "long", "float",
    "double", "signed", "unsigned", "void", "const", "volatile",
];

/// The width of the stored type when the lvalue's shape names one, else a word.
fn width(shape: &str) -> i64 {
    let ids = identifiers(shape);
    let has = |w: &str| ids.iter().any(|i| i == w);
    if has("s8") || has("u8") || has("char") {
        1
    } else if has("s16") || has("u16") || has("short") {
        2
    } else if has("s64") || has("u64") || has("f64") || has("double") || has("long") {
        8
    } else {
        4
    }
}

fn looks_like_call(r: &str) -> bool {
    let c: Vec<char> = r.chars().collect();
    (1..c.len()).any(|i| c[i] == '(' && (c[i - 1].is_ascii_alphanumeric() || c[i - 1] == '_'))
}

/// The line's stores, when it holds 2..=MAX_RUN independent stores through one base at distinct offsets.
fn store_run(body: &str) -> Option<Vec<Store>> {
    let stmts = statements(body)?;
    if stmts.len() < 2 || stmts.len() > MAX_RUN {
        return None;
    }
    let mut run = Vec::new();
    for text in stmts {
        let (lhs, rhs) = assignment(&text)?;
        let (start, end, offset) = last_literal(&lhs)?;
        let shape = format!("{}#{}", &lhs[..start], &lhs[end..]).chars().filter(|c| !c.is_whitespace()).collect();
        run.push(Store { shape, offset, lhs, rhs, text });
    }
    if run.iter().any(|s| s.shape != run[0].shape) {
        return None;
    }
    // the base and any index the lvalue reads: no value may read them or call anything
    let base: Vec<String> =
        identifiers(&run[0].lhs).into_iter().filter(|w| !TYPE_WORDS.contains(&w.as_str())).collect();
    if base.is_empty() {
        return None;
    }
    for s in &run {
        if looks_like_call(&s.rhs) || identifiers(&s.rhs).iter().any(|w| base.contains(w)) {
            return None;
        }
    }
    let w = width(&run[0].shape);
    let mut offsets: Vec<i64> = run.iter().map(|s| s.offset).collect();
    offsets.sort();
    if offsets.windows(2).any(|p| p[1] - p[0] < w) {
        return None;
    }
    Some(run)
}

/// Every way to cut `items` into consecutive non-empty lines.
fn layouts(items: &[String]) -> Vec<Vec<String>> {
    let n = items.len();
    let mut out = Vec::new();
    for mask in 0..(1u32 << (n - 1)) {
        let mut lines = vec![items[0].clone()];
        for i in 1..n {
            if mask & (1 << (i - 1)) != 0 {
                lines.push(items[i].clone());
            } else {
                let last = lines.last_mut().unwrap();
                last.push(' ');
                last.push_str(&items[i]);
            }
        }
        out.push(lines);
    }
    out
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let body = line.trim_end();
        let stmt = body.trim_start();
        let indent = &body[..body.len() - stmt.len()];
        if indent.is_empty() {
            continue;
        }
        let Some(run) = store_run(stmt) else { continue };
        let source_order: Vec<String> = run.iter().map(|s| s.text.clone()).collect();
        let mut sorted: Vec<&Store> = run.iter().collect();
        sorted.sort_by_key(|s| s.offset);
        let offset_order: Vec<String> = sorted.iter().map(|s| s.text.clone()).collect();
        let mut orders = vec![offset_order.clone()];
        if source_order != offset_order {
            orders.push(source_order);
        }
        for order in orders {
            for layout in layouts(&order) {
                if out.len() >= MAX_CHILDREN {
                    return out;
                }
                let mut new_lines: Vec<String> = lines[..i].iter().map(|s| s.to_string()).collect();
                new_lines.extend(layout.iter().map(|l| format!("{indent}{l}")));
                new_lines.extend(lines[i + 1..].iter().map(|s| s.to_string()));
                let candidate: Vec<char> = new_lines.join("\n").chars().collect();
                if candidate != source && !out.iter().any(|(_, c)| c == &candidate) {
                    out.push((cs(FAMILY), candidate));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_line_run_offset_layout.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&src.chars().collect::<Vec<_>>(), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn quad_vertex_line_in_offset_order_split_after_the_first() {
        // the quad writer (IDO 5.3 -O1): +0xC, +0xA, +2 on one line scored 25; +2 alone, then +0xA and +0xC on one
        // line, was exact
        let src = "void f(void *arg0)\n{\n  *((s16 *) (p18 + 0)) = (s16) (a2 - t1);\n  *((s16 *) (p18 + 0xC)) = (s16) (a3 - t1); *((s16 *) (p18 + 0xA)) = (s16) (a2 + t1); *((s16 *) (p18 + 2)) = (s16) (a3 - t1);\n  *((s16 *) (p18 + 0x14)) = (s16) (a2 - t1);\n}\n";
        let out = kids(src);
        let want = "  *((s16 *) (p18 + 0)) = (s16) (a2 - t1);\n  *((s16 *) (p18 + 2)) = (s16) (a3 - t1);\n  *((s16 *) (p18 + 0xA)) = (s16) (a2 + t1); *((s16 *) (p18 + 0xC)) = (s16) (a3 - t1);\n  *((s16 *) (p18 + 0x14)) = (s16) (a2 - t1);\n";
        assert!(out.iter().any(|c| c.contains(want)), "{out:#?}");
        // source order, split one per line, is offered too
        assert!(out.iter().any(|c| c.contains(
            "\n  *((s16 *) (p18 + 0xC)) = (s16) (a3 - t1);\n  *((s16 *) (p18 + 0xA)) = (s16) (a2 + t1);\n  *((s16 *) (p18 + 2)) = (s16) (a3 - t1);\n"
        )));
        // 4 layouts of the offset order (one is not the source) + 3 new layouts of the source order
        assert_eq!(out.len(), 7);
    }

    #[test]
    fn values_that_read_the_base_stay_put() {
        let src = "void f(u8 *p)\n{\n  *(s16 *)(p + 4) = 1; *(s16 *)(p + 2) = *(s16 *)(p + 8);\n}\n";
        assert!(kids(src).is_empty());
    }

    #[test]
    fn overlapping_or_mixed_stores_stay_put() {
        // a word and a halfword through one base: two shapes
        assert!(kids("void f(u8 *p)\n{\n  *(s32 *)(p + 4) = 1; *(s16 *)(p + 0) = 2;\n}\n").is_empty());
        // two words two bytes apart overlap
        assert!(kids("void f(u8 *p)\n{\n  *(s32 *)(p + 4) = 1; *(s32 *)(p + 2) = 2;\n}\n").is_empty());
        // a call in a value
        assert!(kids("void f(u8 *p)\n{\n  *(s16 *)(p + 4) = g(); *(s16 *)(p + 2) = 2;\n}\n").is_empty());
    }

    #[test]
    fn struct_fields_and_arrays_are_not_offsets() {
        // no literal offset in the lvalue: nothing to order
        assert!(kids("void f(S *p)\n{\n  p->b = 1; p->a = 2;\n}\n").is_empty());
    }

    #[test]
    fn single_statement_lines_are_left_to_same_line_store_reverse() {
        assert!(kids("void f(u8 *p)\n{\n  *(s16 *)(p + 4) = 1;\n  *(s16 *)(p + 2) = 2;\n}\n").is_empty());
    }
}
