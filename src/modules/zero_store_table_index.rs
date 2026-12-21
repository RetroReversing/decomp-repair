//! Replace a constant-zero table subscript (`T[0 & 0xFF]` or `T[0]`) with a
//! nearby zeroed field or variable (`field = 0; ... T[field]`), moving a
//! following zero-store ahead of the lookup when m2c reordered them.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! - When original C zeroes a `u8` field and immediately uses it as a table
//!   index (`obj[0xDBA] = 0; obj[0xDB9] = T[obj[0xDBA]];`), IDO 7.1 `-O2`
//!   propagates the known zero into the index expression while keeping
//!   `andi $t9, $zero, 0xFF` and `addu $t0, $t0, $t9` before the `lbu` load.
//! - m2c decompiles that as `T[0 & 0xFF]` (often placed before the `sb $zero`
//!   store). Recompiling `T[0 & 0xFF]` or `T[0]` constant-folds the index away,
//!   dropping `andi` and `addu` and shifting temporary register allocation for
//!   the rest of the function.
//! - Restoring `field = 0;` before the lookup and indexing `T[field]` recovers
//!   the `andi $reg, $zero, 0xFF` + `addu` pair and the surrounding register
//!   allocation (`aero-fighters-assaul/func_80315544`: 435 -> 120 on the saved
//!   best alone, eliminating all reordered/missing rows; 435 -> 0 with clean
//!   local/frame cleanup).

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "zero_store_table_index";
const LIMIT: usize = 8;
const WINDOW: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 118,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

fn is_type_keyword(word: &str) -> bool {
    matches!(
        word,
        "void"
            | "char"
            | "short"
            | "int"
            | "long"
            | "float"
            | "double"
            | "signed"
            | "unsigned"
            | "s8"
            | "u8"
            | "s16"
            | "u16"
            | "s32"
            | "u32"
            | "s64"
            | "u64"
            | "f32"
            | "f64"
            | "static"
            | "extern"
            | "const"
            | "volatile"
            | "register"
            | "struct"
            | "union"
            | "enum"
            | "typedef"
            | "return"
    )
}

fn brace_delta(line: &str) -> i32 {
    let mut delta = 0i32;
    for c in line.chars() {
        match c {
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

fn is_control_barrier(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    if brace_delta(t) != 0 {
        return true;
    }
    // Same-line `do { ... } while (0);` fences are not control barriers.
    if t.starts_with("do ") || t.starts_with("do{") {
        return !t.ends_with("while (0);") && !t.ends_with("while(0);");
    }
    let first = t
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    matches!(
        first,
        "if" | "else" | "for" | "while" | "switch" | "case" | "default" | "return" | "goto" | "break" | "continue"
    )
}

/// If `line` is a standalone zero-store statement `LHS = 0;` (or `0U` / `(u8)0`),
/// return the trimmed `LHS` expression.
fn parse_zero_store_lhs(line: &str) -> Option<String> {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with("/*") || t.starts_with('#') {
        return None;
    }
    if is_control_barrier(t) {
        return None;
    }
    let body = t.strip_suffix(';')?.trim_end();
    // Must be a single assignment (no extra `;` or `,`).
    if body.contains(';') {
        return None;
    }
    let eq = body.rfind('=')?;
    // Reject `==`, `!=`, `<=`, `>=`, `+=`, etc.
    if eq == 0 {
        return None;
    }
    let prev = body.as_bytes()[eq - 1] as char;
    if matches!(prev, '=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^') {
        return None;
    }
    let lhs = body[..eq].trim();
    let rhs = body[eq + 1..].trim();
    if lhs.is_empty() || rhs.is_empty() || lhs.contains('=') {
        return None;
    }
    // Reject declarations like `s32 x = 0;`.
    let first_word = lhs
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    if is_type_keyword(first_word) {
        return None;
    }
    // Check RHS is an integer zero (optionally cast or suffixed `U`).
    let rhs_re = re(r"^(?:\(\s*(?:u8|s8|u16|s16|u32|s32|char|unsigned\s+char|signed\s+char)\s*\)\s*)?0[uU]?$");
    let rhs_chars: Vec<char> = rhs.chars().collect();
    if finditer(&rhs_re, &rhs_chars, 0, rhs_chars.len()).is_empty() {
        return None;
    }
    Some(lhs.to_string())
}

struct ZeroSubscript {
    line_idx: usize,
    inner_start: usize,
    inner_end: usize,
    is_masked: bool,
}

fn find_zero_subscripts(line: &str, line_idx: usize) -> Vec<ZeroSubscript> {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with("/*") || t.starts_with('#') {
        return vec![];
    }
    // Skip obvious declarations like `extern u8 D_X[];` or `s32 arr[0];`.
    let first_word = t
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("");
    if is_type_keyword(first_word) && !t.contains('=') {
        return vec![];
    }
    let chars: Vec<char> = line.chars().collect();
    let sub_re = re(
        r"\b([A-Za-z_][A-Za-z0-9_]*)\[\s*(0[uU]?\s*&\s*0x[0-9a-fA-F]+[uU]?|\(\s*u(?:8|16|32)\s*\)\s*0[uU]?|0[uU]?)\s*\]",
    );
    let mut out = Vec::new();
    for m in finditer(&sub_re, &chars, 0, chars.len()) {
        let (name_s, name_e) = span(&m, 1);
        let ident: String = chars[name_s..name_e].iter().collect();
        if is_type_keyword(&ident) {
            continue;
        }
        let (in_s, in_e) = span(&m, 2);
        let inner: String = chars[in_s..in_e].iter().collect();
        let is_masked = inner.contains('&') || inner.contains('(');
        out.push(ZeroSubscript {
            line_idx,
            inner_start: in_s,
            inner_end: in_e,
            is_masked,
        });
    }
    out
}

fn replace_char_span(line: &str, start: usize, end: usize, replacement: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + replacement.len());
    for &c in &chars[..start] {
        out.push(c);
    }
    out.push_str(replacement);
    for &c in &chars[end..] {
        out.push(c);
    }
    out
}

fn push_unique(out: &mut Vec<(Vec<char>, Vec<char>)>, cand: Vec<char>, source: &[char]) {
    if cand != source && !out.iter().any(|(_, existing)| existing == &cand) {
        out.push((cs(FAMILY), cand));
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let opening = part.opening;
    let end = part.end;
    let text: String = source.iter().collect();
    let has_trailing_newline = text.ends_with('\n');
    let lines: Vec<&str> = text.lines().collect();

    // Map char offsets of opening/end to line indices.
    let mut open_line = 0usize;
    let mut end_line = lines.len();
    let mut pos = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let len = line.chars().count();
        let next_pos = pos + len + 1;
        if pos <= opening && opening < next_pos {
            open_line = idx;
        }
        if pos <= end && end <= next_pos {
            end_line = idx;
        }
        pos = next_pos;
    }

    let mut subscripts: Vec<ZeroSubscript> = Vec::new();
    for idx in (open_line + 1)..end_line.min(lines.len()) {
        subscripts.extend(find_zero_subscripts(lines[idx], idx));
    }
    if subscripts.is_empty() {
        return vec![];
    }
    // Prefer masked zero subscripts (`0 & 0xFF`, `(u8)0`) over plain `[0]`.
    subscripts.sort_by_key(|s| (!s.is_masked, s.line_idx, s.inner_start));

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    for sub in &subscripts {
        if out.len() >= LIMIT {
            break;
        }
        let i = sub.line_idx;
        let mut store_candidates: Vec<(usize, String)> = Vec::new();

        // Scan forward up to WINDOW lines (m2c often puts `field = 0;` right after `T[0 & 0xFF]`).
        // Do not cross out of or into a block if line `i` itself opens/closes a brace.
        if brace_delta(lines[i]) == 0 {
            for step in 1..=WINDOW {
                let j = i + step;
                if j >= end_line.min(lines.len()) {
                    break;
                }
                if is_control_barrier(lines[j]) {
                    break;
                }
                if let Some(lhs) = parse_zero_store_lhs(lines[j]) {
                    if !lines[i].contains(&lhs) {
                        store_candidates.push((j, lhs));
                    }
                }
            }
        }

        // Scan backward up to WINDOW lines (when `field = 0;` is already above `T[0 & 0xFF]`).
        for step in 1..=WINDOW {
            if i < step || i - step <= open_line {
                break;
            }
            let j = i - step;
            if is_control_barrier(lines[j]) {
                break;
            }
            if let Some(lhs) = parse_zero_store_lhs(lines[j]) {
                if !lines[i].contains(&lhs) {
                    store_candidates.push((j, lhs));
                }
            }
        }

        for (j, lhs) in store_candidates {
            if out.len() >= LIMIT {
                break;
            }
            let mut new_lines: Vec<String> = lines.iter().map(|s| (*s).to_string()).collect();
            new_lines[i] = replace_char_span(&new_lines[i], sub.inner_start, sub.inner_end, &lhs);
            if j > i {
                // Move the zero-store line immediately before the lookup line.
                let store_line = new_lines.remove(j);
                new_lines.insert(i, store_line);
            }
            let mut joined = new_lines.join("\n");
            if has_trailing_newline {
                joined.push('\n');
            }
            push_unique(&mut out, cs(&joined), source);
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_store_table_index.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_following_zero_store_and_replaces_masked_zero_index() {
        let before = "\
extern u8 D_8032B594[];

void func_80315544(u8 *arg0) {
    s32 temp_t0_1;
    if (arg0[0xDBA] == 0x15) {
        (*(s8 *)((s8 *)arg0 + 0xDB8)) = 2;
        do { do { do { temp_t0_1 = D_8032B594[0 & 0xFF]; } while (0); } while (0); } while (0);
        (*(u8 *)((s8 *)arg0 + 0xDBA)) = 0U;
        (*(u8 *)((s8 *)arg0 + 0xDB9)) = ((u8) temp_t0_1);
    }
}
";
        let out = variants(&cs(before), &cs("func_80315544"));
        let rendered: Vec<String> = out
            .iter()
            .map(|(fam, src)| {
                assert_eq!(fam, &cs(FAMILY));
                src.iter().collect()
            })
            .collect();
        let expected = "\
extern u8 D_8032B594[];

void func_80315544(u8 *arg0) {
    s32 temp_t0_1;
    if (arg0[0xDBA] == 0x15) {
        (*(s8 *)((s8 *)arg0 + 0xDB8)) = 2;
        (*(u8 *)((s8 *)arg0 + 0xDBA)) = 0U;
        do { do { do { temp_t0_1 = D_8032B594[(*(u8 *)((s8 *)arg0 + 0xDBA))]; } while (0); } while (0); } while (0);
        (*(u8 *)((s8 *)arg0 + 0xDB9)) = ((u8) temp_t0_1);
    }
}
";
        assert!(
            rendered.contains(&expected.to_string()),
            "expected moved zero store + field index in {rendered:#?}"
        );
    }

    #[test]
    fn replaces_zero_index_using_preceding_zero_store() {
        let before = "\
extern u8 D_8032B594[];

void f(u8 *arg0) {
    arg0[0xDBA] = 0;
    arg0[0xDB9] = D_8032B594[0];
}
";
        let out = variants(&cs(before), &cs("f"));
        let rendered: Vec<String> = out.iter().map(|(_, src)| src.iter().collect()).collect();
        let expected = "\
extern u8 D_8032B594[];

void f(u8 *arg0) {
    arg0[0xDBA] = 0;
    arg0[0xDB9] = D_8032B594[arg0[0xDBA]];
}
";
        assert!(
            rendered.contains(&expected.to_string()),
            "expected preceding zero-store index in {rendered:#?}"
        );
    }

    #[test]
    fn ignores_non_zero_or_float_stores_and_cross_block() {
        let src = "\
extern u8 T[];

void f(u8 *arg0) {
    *(f32 *)(arg0 + 0xDBC) = 0.0f;
    if (arg0[0]) {
        arg0[1] = 0;
    }
    arg0[2] = T[0];
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
