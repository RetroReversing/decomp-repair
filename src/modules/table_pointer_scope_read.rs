//! Rust-only repair: one read through a block's row pointer (`p[1]` with `const u8 *p = TABLE.bytes + row;`)
//! written through a pointer to the table declared at the top of the function (`(tbl + row)[1]` with
//! `const u8 *tbl = TABLE.bytes;`).
//!
//! cse works inside extended basic blocks, so a pointer set in the function's entry block reaches the loop's block as
//! a pseudo, not as the table's address: the read keeps `tbl + row` as a sum of its own (pointer first, `+1` as the
//! load's displacement) instead of sharing the row pointer's `row + TABLE`, and the pointer, set once to a constant
//! and given no register, is rematerialised by reload into the register that already holds the table's address. A
//! 1064-instruction N64 HUD routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) reads a colour row as `addu $v0, $v1, $t0;
//! lbu $s2, 0($v0); addu $v0, $t0, $v1; lbu $s0, 1($v0)`: the second sum, with its operands the other way round,
//! is this pointer; it took the routine from 135 to 0. Written with the table's own name (`TABLE.bytes[row + 1]`)
//! the address folds into `TABLE+1` instead.
//!
//! The same program: the new pointer is the table's address, set once, and the read names the same element, as long
//! as nothing the row expression reads is assigned between the row pointer's declaration and the read (checked).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "table_pointer_scope_read",
    families: &["table_pointer_scope_read"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "table_pointer_scope_read";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn words(t: &[char]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if word_char(t[i]) && (i == 0 || !word_char(t[i - 1])) {
            let mut j = i;
            while j < t.len() && word_char(t[j]) {
                j += 1;
            }
            if !t[i].is_ascii_digit() {
                out.push(s(&t[i..j]));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn next_non_space(t: &[char], pos: usize, hi: usize) -> usize {
    let mut i = pos;
    while i < hi && t[i].is_whitespace() {
        i += 1;
    }
    i
}

/// A global's address expression: a name with `.field` steps (no call, no index, no arrow through a pointer).
fn table_expr(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && t.split('.').all(|p| !p.is_empty() && p.chars().all(word_char) && !p.starts_with(|c: char| c.is_ascii_digit()))
}

/// No call, assignment, increment or comma.
fn pure(t: &str) -> bool {
    let c: Vec<char> = t.chars().collect();
    if t.contains("++") || t.contains("--") || t.contains(',') || t.contains('{') {
        return false;
    }
    for (i, &ch) in c.iter().enumerate() {
        if ch == '=' {
            let prev = if i > 0 { c[i - 1] } else { ' ' };
            if c.get(i + 1) != Some(&'=') && !"=!<>".contains(prev) {
                return false;
            }
        }
        if ch == '(' {
            let mut p = i;
            while p > 0 && c[p - 1] == ' ' {
                p -= 1;
            }
            if p > 0 && word_char(c[p - 1]) && words(&c[..p]).last().map_or(false, |w| w != "sizeof") {
                return false;
            }
        }
    }
    true
}

/// Whether `[a, b)` assigns, increments or takes the address of `v`.
fn writes(clean: &[char], a: usize, b: usize, v: &str) -> bool {
    let vc: Vec<char> = v.chars().collect();
    let mut i = a;
    while i + vc.len() <= b {
        if clean[i..i + vc.len()] == vc[..] && (i == 0 || !word_char(clean[i - 1])) && !word_char(*clean.get(i + vc.len()).unwrap_or(&' ')) {
            let n = next_non_space(clean, i + vc.len(), b);
            let after: String = clean[n..(n + 3).min(b)].iter().collect();
            let assign = (after.starts_with('=') && !after.starts_with("=="))
                || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "++", "--"].iter().any(|op| after.starts_with(op));
            let mut p = i;
            while p > a && clean[p - 1] == ' ' {
                p -= 1;
            }
            let before: String = clean[p.saturating_sub(2)..p].iter().collect();
            let pre = before.ends_with("++") || before.ends_with("--") || (before.ends_with('&') && !before.ends_with("&&"));
            if assign || pre {
                return true;
            }
            i += vc.len();
        } else {
            i += 1;
        }
    }
    false
}

/// The end of the function's leading declarations (after the last one's `;`), or the opening brace + 1.
fn declarations_end(clean: &[char], opening: usize, hi: usize) -> usize {
    let types = [
        "const", "volatile", "static", "register", "unsigned", "signed", "int", "char", "short", "long", "float", "double",
        "struct", "union", "enum", "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64",
    ];
    let mut at = opening + 1;
    loop {
        let a = next_non_space(clean, at, hi);
        let Some(semi) = (a..hi).find(|&k| clean[k] == ';' || clean[k] == '{' || clean[k] == '}') else { break };
        if clean[semi] != ';' {
            break;
        }
        let stmt = &clean[a..semi];
        let w = words(stmt);
        let Some(first) = w.first() else { break };
        let decl = types.contains(&first.as_str()) || {
            // `Type name;` / `Type *name;`
            let mut k = 0;
            while k < stmt.len() && word_char(stmt[k]) {
                k += 1;
            }
            let n = next_non_space(stmt, k, stmt.len());
            n < stmt.len() && (word_char(stmt[n]) || stmt[n] == '*') && !matches!(first.as_str(), "return" | "goto")
        };
        if !decl {
            break;
        }
        at = semi + 1;
    }
    at
}

fn line_indent(source: &[char], pos: usize) -> String {
    let mut ls = pos;
    while ls > 0 && source[ls - 1] != '\n' {
        ls -= 1;
    }
    source[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').collect()
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening, part.end.min(clean.len()));
    let body: Vec<String> = words(&clean[lo..hi]);
    let head_end = declarations_end(clean, lo, hi);
    let mut out: Vec<(Text, Text)> = vec![];
    // block-local row pointers: `[const] T *p = TABLE + row;`
    let mut i = head_end;
    while i < hi {
        if clean[i] != '*' {
            i += 1;
            continue;
        }
        // the declaration statement around this `*`
        let mut a = i;
        while a > lo && !matches!(clean[a - 1], ';' | '{' | '}') {
            a -= 1;
        }
        let a = next_non_space(clean, a, i);
        let Some(semi) = (i..hi).find(|&k| matches!(clean[k], ';' | '{' | '}')) else { break };
        if clean[semi] != ';' {
            i += 1;
            continue;
        }
        let ty = s(&clean[a..i]);
        let tyw = words(&clean[a..i]);
        let rest = s(&clean[i + 1..semi]);
        let Some((pname, value)) = rest.split_once('=') else {
            i += 1;
            continue;
        };
        let pname = pname.trim().to_string();
        let Some((table, row)) = value.split_once('+') else {
            i += 1;
            continue;
        };
        let (table, row) = (table.trim().to_string(), row.trim().to_string());
        let scalar = tyw.len() >= 1 && tyw.len() <= 2 && tyw.iter().all(|w| w == "const" || w.chars().all(word_char));
        if !scalar
            || ty.contains('=')
            || pname.is_empty()
            || !pname.chars().all(word_char)
            || !table_expr(&table)
            || !pure(&row)
            || row.is_empty()
            || value.contains('=')
        {
            i = semi;
            continue;
        }
        // the table must be a global: its name is declared nowhere in the function
        let base = table.split('.').next().unwrap().to_string();
        let declared = {
            let mut k = lo;
            let mut found = false;
            while let Some(p) = (k..hi).find(|&q| clean[q..].starts_with(&base.chars().collect::<Vec<_>>()[..])) {
                let before = &clean[lo.max(p.saturating_sub(40))..p];
                let bw = words(before);
                let left = p == 0 || !word_char(clean[p - 1]);
                let right = !word_char(*clean.get(p + base.len()).unwrap_or(&' '));
                if left && right {
                    let prev = before.iter().rev().find(|c| !c.is_whitespace()).copied();
                    if matches!(prev, Some('*')) || (bw.last().map_or(false, |w| w.chars().all(word_char)) && matches!(prev, Some(c) if word_char(c))) {
                        let n = next_non_space(clean, p + base.len(), hi);
                        if matches!(clean.get(n), Some(';' | '=' | '[' | ',' | ')')) {
                            found = true;
                            break;
                        }
                    }
                }
                k = p + 1;
            }
            found
        };
        let open = clean[..lo].iter().rposition(|&c| c == '(').unwrap_or(lo);
        let parameter = words(&clean[open..lo]).iter().any(|w| *w == base);
        if declared || parameter {
            i = semi;
            continue;
        }
        let Some(tbl) = ["tbl", "table", "tab", "tbase"].iter().find(|n| !body.iter().any(|w| w == *n)) else { return out };
        // reads `p[K]`, K a positive literal, in the rest of the declaring block
        let mut depth = 0i64;
        let mut end = semi;
        while end < hi {
            match clean[end] {
                '{' => depth += 1,
                '}' if depth == 0 => break,
                '}' => depth -= 1,
                _ => {}
            }
            end += 1;
        }
        let pc: Vec<char> = pname.chars().collect();
        let mut r = semi;
        while r + pc.len() < end {
            if clean[r..r + pc.len()] == pc[..] && !word_char(clean[r - 1]) && clean[r + pc.len()] == '[' {
                let k0 = r + pc.len() + 1;
                let Some(k1) = (k0..end).find(|&q| clean[q] == ']') else { break };
                let k = s(&clean[k0..k1]).trim().to_string();
                let positive = !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) && k.chars().any(|c| c != '0');
                let row_words = words(&row.chars().collect::<Vec<_>>());
                if positive && !row_words.iter().any(|v| writes(clean, semi, r, v)) && !writes(clean, semi, r, &pname) {
                    let indent = line_indent(source, next_non_space(clean, lo + 1, hi));
                    let wrapped = if row.chars().all(word_char) { row.clone() } else { format!("({row})") };
                    let decl = format!("\n{indent}{} {tbl} = {table};", ty.trim_end().trim_end_matches('*').trim_end().to_string() + " *");
                    let decl = decl.replace(" * ", " *");
                    let edits = vec![(head_end, head_end, cs(&decl)), (r, k1 + 1, cs(&format!("({tbl} + {wrapped})[{k}]")))];
                    let candidate = edit(source, &edits);
                    if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
                        out.push((cs(FAMILY), candidate));
                    }
                    if out.len() >= LIMIT {
                        return out;
                    }
                }
                r = k1;
            } else {
                r += 1;
            }
        }
        i = semi;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "table_pointer_scope_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(s32 slot) {\n    s32 a;\n    s32 b;\n\n    while (slot != 0) {\n        s32 rowByte = slot * 3;\n        const u8 *redGreen = D_80085AE4.bytes + rowByte;\n\n        b = redGreen[0];\n        a = redGreen[1];\n        g(b, a);\n        slot = h();\n    }\n}\n";

    #[test]
    fn reads_the_second_byte_through_a_function_scope_table_pointer() {
        let got = run(SRC);
        assert_eq!(got.len(), 1, "{got:#?}");
        assert!(got[0].starts_with("void f(s32 slot) {\n    s32 a;\n    s32 b;\n    const u8 *tbl = D_80085AE4.bytes;\n\n"), "{}", got[0]);
        assert!(got[0].contains("        b = redGreen[0];\n        a = (tbl + rowByte)[1];\n"), "{}", got[0]);
    }

    #[test]
    fn leaves_locals_changed_rows_and_calls() {
        // the row changes before the read
        assert!(run(&SRC.replace("        b = redGreen[0];\n", "        rowByte = 0;\n        b = redGreen[0];\n")).is_empty());
        // the base is a local
        assert!(run("void f(s32 slot) {\n    u8 *buf;\n    s32 a;\n    {\n        const u8 *p = buf + slot;\n        a = p[1];\n    }\n}\n").is_empty());
        // a call in the row
        assert!(run(&SRC.replace("D_80085AE4.bytes + rowByte", "D_80085AE4.bytes + h()")).is_empty());
    }
}
