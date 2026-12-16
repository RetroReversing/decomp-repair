//! Rust-only repair: an integer parameter read only as byte rows (`*((s8 *) ((arg0 + (i * 4)) + j))`), declared as the
//! pointer to rows the game passed (`s8 (*arg0)[4]`) and indexed `arg0[i][j]`.
//!
//! m2c types a pointer parameter it cannot follow as `s32` and spells every access as byte arithmetic. A 125-instruction
//! N64 flood fill (IDO 5.3 `-O1 -mips1 -G 0`) read a 4x4 grid that way; IDO adds the integer and the scaled index in
//! the other operand order (`addu $t8, $t0, $t6` against the target's `addu $t8, $t6, $t0`), and `arg0[i][j]` on a
//! pointer to rows gives the target's order (one of the four edits that took the function from 35 to 0: alone it
//! scores the same, since the frame still differed; docs/learnings/function/ido-flood-fill-byte-register-frame.md).
//!
//! The parameter must be an `s32`/`int`/`u32`/`unsigned` whose every reference is such an access with one literal row
//! size, or an argument passed straight to the function itself (a recursive call keeps the new type). The element type
//! is a byte type read by the accesses; an access of the other signedness keeps its type through a cast when it is
//! read (a store of a byte is the same store either way). One child per byte type the accesses use (at most two).
use super::csource::blank;
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "int_param_row_array";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 141,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const WORD: [&str; 5] = ["s32", "int", "u32", "unsigned", "unsigned int"];
const BYTE: [&str; 5] = ["s8", "u8", "char", "signed char", "unsigned char"];

fn is_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// Every whole-word occurrence of `word` in `text[from..to]` that is not a member (`.x`, `->x`).
pub(crate) fn word_hits(text: &str, word: &str, from: usize, to: usize) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut at = from;
    while let Some(p) = text[at..to].find(word) {
        let s = at + p;
        let e = s + word.len();
        let before_ok = s == 0 || !is_word_char(b[s - 1]);
        let after_ok = e >= b.len() || !is_word_char(b[e]);
        let pre = text[..s].trim_end();
        let member = pre.ends_with('.') || pre.ends_with("->");
        if before_ok && after_ok && !member {
            out.push(s);
        }
        at = e;
    }
    out
}

/// The index just past the `)` closing the `(` at `open`.
pub(crate) fn close_paren(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in text.bytes().enumerate().skip(open) {
        if c == b'(' {
            depth += 1;
        } else if c == b')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// `text` without the parentheses that wrap the whole of it.
pub(crate) fn unwrap(mut text: &str) -> &str {
    loop {
        let t = text.trim();
        if t.starts_with('(') && close_paren(t, 0) == Some(t.len()) {
            text = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn normal_type(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn literal(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && (t.bytes().all(|c| c.is_ascii_digit())
            || ((t.starts_with("0x") || t.starts_with("0X")) && t.len() > 2 && t[2..].bytes().all(|c| c.is_ascii_hexdigit())))
}

fn ident(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && !t.as_bytes()[0].is_ascii_digit() && t.bytes().all(is_word_char)
}

/// One byte access `*((T *) (P + I * K + J))`: its span, `T`, the row index, the row size and the column.
struct Access {
    start: usize,
    end: usize,
    kind: String,
    row: String,
    size: String,
    column: String,
    store: bool,
}

/// The access whose cast starts at `star` (the `*`), when it reads `param`.
fn access(text: &str, star: usize, param: &str) -> Option<Access> {
    let rest = &text[star + 1..];
    let open = star + 1 + (rest.len() - rest.trim_start().len());
    if text.as_bytes().get(open) != Some(&b'(') {
        return None;
    }
    let end = close_paren(text, open)?;
    let inner = text[open + 1..end - 1].trim();
    // `(T *) X`
    if !inner.starts_with('(') {
        return None;
    }
    let cast_end = close_paren(inner, 0)?;
    let cast = inner[1..cast_end - 1].trim();
    let kind = normal_type(cast.strip_suffix('*')?.trim());
    if !BYTE.contains(&kind.as_str()) {
        return None;
    }
    let operand = inner[cast_end..].trim();
    if !operand.starts_with('(') || close_paren(operand, 0) != Some(operand.len()) {
        return None;
    }
    let compact: String = operand.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.matches('(').count() != compact.matches(')').count() || compact.contains(")*") || compact.contains("*(") {
        return None;
    }
    let flat: String = compact.chars().filter(|&c| c != '(' && c != ')').collect();
    let terms: Vec<&str> = flat.split('+').collect();
    if terms.len() != 3 || terms[0] != param {
        return None;
    }
    let (row, size) = terms[1].split_once('*')?;
    let column = terms[2];
    if !ident(row) && !literal(row) || !literal(size) || !(ident(column) || literal(column)) || terms[2].contains('*') {
        return None;
    }
    let after = text[end..].trim_start();
    let store = after.starts_with('=') && !after.starts_with("==");
    Some(Access { start: star, end, kind, row: row.to_string(), size: size.to_string(), column: column.to_string(), store })
}

/// The function called at the innermost unclosed `(` before `at` (its name), if `at` is a bare argument there.
fn call_argument_of(text: &str, at: usize, len: usize) -> Option<String> {
    let before = text[..at].trim_end();
    let after = text[at + len..].trim_start();
    if !(before.ends_with('(') || before.ends_with(',')) || !(after.starts_with(',') || after.starts_with(')')) {
        return None;
    }
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut i = at;
    while i > 0 {
        i -= 1;
        match b[i] {
            b')' => depth += 1,
            b'(' => {
                if depth == 0 {
                    let head = text[..i].trim_end();
                    let start = head.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).map_or(0, |p| p + 1);
                    return Some(head[start..].to_string());
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// The parameter list of the definition that opens at `opening`: its span inside `text`.
pub(crate) fn parameters(text: &str, opening: usize) -> Option<(usize, usize)> {
    let head = text[..opening].trim_end();
    if !head.ends_with(')') {
        return None;
    }
    let close = head.len() - 1;
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut i = close + 1;
    while i > 0 {
        i -= 1;
        match b[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    return Some((i + 1, close));
                }
            }
            _ => {}
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !source.iter().all(|c| c.is_ascii()) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let name: String = name.iter().collect();
    let header: String = blank(header).iter().collect();
    let (opening, end) = (part.opening, part.end);
    let Some((p_start, p_end)) = parameters(&clean, opening) else { return vec![] };
    if src[p_start..end] != clean[p_start..end] {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let mut offset = p_start;
    for piece in clean[p_start..p_end].split(',') {
        let piece_start = offset;
        offset += piece.len() + 1;
        let words: Vec<&str> = piece.split_whitespace().collect();
        if words.len() < 2 {
            continue;
        }
        let param = *words.last().unwrap();
        let kind = words[..words.len() - 1].join(" ");
        if !ident(param) || !WORD.contains(&kind.as_str()) || !word_hits(&header, param, 0, header.len()).is_empty() {
            continue;
        }
        let hits = word_hits(&clean, param, opening, end);
        let all: Vec<Access> =
            (opening..end).filter(|&i| clean.as_bytes()[i] == b'*').filter_map(|star| access(&clean, star, param)).collect();
        let mut accesses: Vec<&Access> = vec![];
        let mut ok = !hits.is_empty();
        for &hit in &hits {
            if let Some(a) = all.iter().find(|a| a.start < hit && hit < a.end) {
                if accesses.iter().all(|b| b.start != a.start) {
                    accesses.push(a);
                }
                continue;
            }
            if call_argument_of(&clean, hit, param.len()).as_deref() == Some(name.as_str()) {
                continue;
            }
            ok = false;
            break;
        }
        if !ok || accesses.is_empty() || accesses.iter().any(|a| a.size != accesses[0].size) {
            continue;
        }
        let mut kinds: Vec<String> = vec![];
        for a in accesses.iter().filter(|a| !a.store).chain(accesses.iter().filter(|a| a.store)) {
            if !kinds.contains(&a.kind) {
                kinds.push(a.kind.clone());
            }
        }
        let piece_text = &src[piece_start..piece_start + piece.len()];
        let lead = piece_text.len() - piece_text.trim_start().len();
        for element in kinds.iter().take(2) {
            let mut edits: Vec<(usize, usize, String)> = vec![(
                piece_start + lead,
                piece_start + piece_text.trim_end().len(),
                format!("{element} (*{param})[{}]", accesses[0].size),
            )];
            for a in &accesses {
                let indexed = format!("{param}[{}][{}]", a.row, a.column);
                let text = if a.kind != *element && !a.store { format!("(({}) {indexed})", a.kind) } else { indexed };
                edits.push((a.start, a.end, text));
            }
            edits.sort_by_key(|e| std::cmp::Reverse(e.0));
            let mut child = src.clone();
            for (s, e, r) in edits {
                child.replace_range(s..e, &r);
            }
            out.push((cs(FAMILY), cs(&child)));
        }
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "int_param_row_array.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "s32 f(s32 arg0, u8 x, u8 y)
{
  if ((*((s8 *) ((arg0 + (x * 4)) + y))) == 0)
  {
    *((u8 *) ((arg0 + (x * 4)) + y)) = 1;
    return f(arg0, x + 1, y);
  }
  return 0;
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs("")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn declares_the_rows_and_indexes_them() {
        let got = children(SOURCE);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0],
            SOURCE
                .replace("s32 arg0", "s8 (*arg0)[4]")
                .replace("(*((s8 *) ((arg0 + (x * 4)) + y)))", "(arg0[x][y])")
                .replace("*((u8 *) ((arg0 + (x * 4)) + y)) = 1", "arg0[x][y] = 1")
        );
        assert!(got[1].starts_with("s32 f(u8 (*arg0)[4]"));
        assert!(got[1].contains("(((s8) arg0[x][y])) == 0"));
    }

    #[test]
    fn declines_other_uses_and_other_shapes() {
        for (from, to) in [
            ("return f(arg0, x + 1, y);", "return g(arg0, x + 1, y);"),
            ("return f(arg0, x + 1, y);", "return arg0 + 1;"),
            ("(arg0 + (x * 4)) + y)) = 1", "(arg0 + (x * 8)) + y)) = 1"),
            ("*((u8 *) ((arg0 + (x * 4)) + y))", "*((u16 *) ((arg0 + (x * 4)) + y))"),
            ("(*((s8 *) ((arg0 + (x * 4)) + y)))", "(*((s8 *) (((arg0 + x) * 4) + y)))"),
            ("s32 f(s32 arg0", "s32 f(u8 *arg0"),
        ] {
            assert!(children(&SOURCE.replace(from, to)).is_empty(), "{from} => {to}");
        }
        assert!(variants(&cs(SOURCE), &cs("f"), &cs("extern s32 arg0;")).is_empty());
    }
}
