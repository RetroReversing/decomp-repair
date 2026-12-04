//! Rust-only repair: a byte cleared or set with a mask of contiguous bits, written as a bit-field store.
//!
//! `*flags &= -3;` and `((struct { u8 lo_:1; u8 f_:1; u8 hi_:6; } *) flags)->f_ = 0;` are one program, but old_agbcc
//! narrows the compound mask to the byte (`movs r0, #0xfd`) and loads the bit-field's as a word, where it can derive it
//! from a constant just stored (`movs r0, #0xf; ... subs r0, #0x12`). The stored constant is only known to it as a word
//! when that store, too, goes through a struct member, so the two are also offered together: on two functions of one
//! GBA game (`-mthumb-interwork -O2`) neither alone moved the score and both gave 200 -> 0. (Why the member store keeps
//! the constant as a word: not checked in the compiler source.)
//!
//! Children, per masked byte: with the nearest literal byte store ahead of it written through a one-member struct, then
//! the bit-field alone. Then every masked byte at once.
use super::constant_store_local::{assignment, literal};
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_mask_bitfield",
    families: &["byte_mask_bitfield"],
    needs: &["source", "name"],
    order: 22,
    lanes: &["draft", "beam", "local"],
    archs: &["arm"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_mask_bitfield";
const SITES: usize = 6;
type Text = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The index of the bracket that closes the one `text` opens with.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn byte_type(text: &str) -> bool {
    ["u8", "s8", "unsignedchar", "signedchar", "char"].contains(&text)
}

/// Whether `name` is declared a pointer to a byte somewhere in `text`.
fn byte_pointer(text: &str, name: &str) -> bool {
    text.split([';', '{', '}', '(', ')', ',']).any(|piece| {
        let Some((kind, rest)) = piece.split_once('*') else { return false };
        let rest = rest.trim();
        byte_type(&squeeze(kind)) && rest.split(|c| !ident_char(c)).next() == Some(name)
    })
}

/// Whether `lv` reads one byte of memory and can be written twice: `M2C_FIELD(p, u8 *, K)`, `*(u8 *)(..)`, or `*p`
/// for a byte pointer `p`.
fn byte_lvalue(text: &str, lv: &str) -> bool {
    if lv.contains("++") || lv.contains("--") || lv.contains("volatile") || lv.contains('?') {
        return false;
    }
    if let Some(rest) = lv.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if closing(rest) != Some(rest.len() - 1) {
            return false;
        }
        let kind = rest.split(',').nth(1).map(squeeze).unwrap_or_default();
        return kind.strip_suffix('*').is_some_and(byte_type);
    }
    let Some(rest) = lv.strip_prefix('*') else { return false };
    let rest = rest.trim_start();
    if !rest.is_empty() && rest.chars().all(ident_char) {
        return byte_pointer(text, rest);
    }
    if !rest.starts_with('(') {
        return false;
    }
    let Some(close) = closing(rest) else { return false };
    let kind = squeeze(&rest[1..close]);
    let operand = rest[close + 1..].trim_start();
    let whole = operand.chars().all(ident_char) && !operand.is_empty()
        || operand.starts_with('(') && closing(operand) == Some(operand.len() - 1);
    kind.strip_suffix('*').is_some_and(byte_type) && whole
}

/// An integer literal, `-K` or `~K`.
fn mask(text: &str) -> Option<i64> {
    let text = squeeze(text);
    let (op, digits) = match text.chars().next()? {
        c @ ('-' | '~') => (Some(c), &text[1..]),
        _ => (None, text.as_str()),
    };
    let digits = digits.trim_end_matches(['u', 'U', 'l', 'L']);
    let n = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    if !(0..=0xFFFF_FFFF).contains(&n) {
        return None;
    }
    Some(match op {
        Some('-') => -n,
        Some('~') => !n,
        _ => n,
    })
}

/// `(low bit, width)` of the one run of bits a `&` clears or a `|` sets in a byte, when it is not the whole byte.
fn run(value: i64, clears: bool) -> Option<(u32, u32)> {
    let bits = if clears { !value & 0xFF } else { value };
    if bits <= 0 || bits >= 0xFF {
        return None;
    }
    let low = bits.trailing_zeros();
    let run = bits >> low;
    (run & (run + 1) == 0).then(|| (low, run.count_ones()))
}

/// Without the integer casts and the parentheses around the whole of it.
fn bare(mut text: &str) -> &str {
    loop {
        text = text.trim();
        if !text.starts_with('(') {
            return text;
        }
        let Some(close) = closing(text) else { return text };
        if close == text.len() - 1 {
            text = &text[1..close];
        } else if byte_type(&squeeze(&text[1..close])) || ["s32", "u32", "int"].contains(&text[1..close].trim()) {
            text = &text[close + 1..];
        } else {
            return text;
        }
    }
}

/// The two operands of the one `op` outside every bracket.
fn operands(text: &str, op: char) -> Option<(&str, &str)> {
    let mut depth = 0i64;
    let mut at = None;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth == 0 && c == op => {
                if at.is_some() {
                    return None;
                }
                at = Some(i);
            }
            _ => {}
        }
    }
    at.map(|i| (&text[..i], &text[i + 1..]))
}

/// A statement `start..end` (without its `;`) rewritten as `text`.
struct Rewrite {
    start: usize,
    end: usize,
    text: String,
}

/// The bit-field store a masked byte update is: `lv &= K`, or `lv = (u8) (K & lv)`.
fn field(body: &str, statement: &str) -> Option<String> {
    let (lv, clears, constant) = compound(statement).or_else(|| spelled_out(statement))?;
    if !byte_lvalue(body, lv) {
        return None;
    }
    let (low, width) = run(constant, clears)?;
    let mut members = String::new();
    if low > 0 {
        members.push_str(&format!("u8 lo_:{low}; "));
    }
    members.push_str(&format!("u8 f_:{width}; "));
    if low + width < 8 {
        members.push_str(&format!("u8 hi_:{}; ", 8 - low - width));
    }
    let value = if clears { 0 } else { (1u32 << width) - 1 };
    Some(format!("((struct {{ {members}}} *) &{lv})->f_ = {value}"))
}

fn compound(statement: &str) -> Option<(&str, bool, i64)> {
    for (token, clears) in [("&=", true), ("|=", false)] {
        if let Some((lv, k)) = statement.split_once(token) {
            return Some((lv.trim(), clears, mask(bare(k))?));
        }
    }
    None
}

fn spelled_out(statement: &str) -> Option<(&str, bool, i64)> {
    let chars: Vec<char> = statement.chars().collect();
    let eq = assignment(&chars)?;
    let byte = statement.char_indices().nth(eq)?.0;
    let (lv, value) = (statement[..byte].trim(), bare(&statement[byte + 1..]));
    for (op, clears) in [('&', true), ('|', false)] {
        if let Some((a, b)) = operands(value, op) {
            for (k, read) in [(a, b), (b, a)] {
                if squeeze(bare(read)) == squeeze(lv) {
                    if let Some(k) = mask(bare(k)) {
                        return Some((lv, clears, k));
                    }
                }
            }
        }
    }
    None
}

/// A literal byte store `lv = K` written through a one-member struct.
fn member(body: &str, statement: &str) -> Option<String> {
    let chars: Vec<char> = statement.chars().collect();
    let eq = assignment(&chars)?;
    let byte = statement.char_indices().nth(eq)?.0;
    let (lv, rhs) = (statement[..byte].trim(), &statement[byte + 1..]);
    let value = rhs[literal(rhs)?..].trim();
    byte_lvalue(body, lv).then(|| format!("((struct {{ u8 v_; }} *) &{lv})->v_ = {value}"))
}

/// The statements of `top..end` that end in `;`, without their leading space.
fn statements(t: &[char], top: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut start) = (0i64, top);
    for i in top..end {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '{' | '}' if depth == 0 => start = i + 1,
            ';' if depth == 0 => {
                let mut a = start;
                while a < i && t[a].is_whitespace() {
                    a += 1;
                }
                out.push((a, i));
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn apply(source: &[char], rewrites: &[&Rewrite]) -> Text {
    let edits: Vec<_> = rewrites.iter().map(|r| (r.start, r.end, cs(&r.text))).collect();
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let t = &part.clean;
    let (top, end) = (part.opening + 1, part.end.saturating_sub(1));
    // Declarations of the parameters and the locals alike.
    let body: String = t.iter().collect();
    let mut fields: Vec<(usize, Rewrite)> = vec![];
    let mut members: Vec<Rewrite> = vec![];
    let found = statements(t, top, end);
    for &(a, b) in &found {
        // A comment or a literal inside the statement would be lost in the rewrite.
        if t[a..b] != source[a..b] {
            continue;
        }
        let statement: String = t[a..b].iter().collect();
        if let Some(text) = field(&body, &statement) {
            fields.push((a, Rewrite { start: a, end: b, text }));
        } else if let Some(text) = member(&body, &statement) {
            members.push(Rewrite { start: a, end: b, text });
        }
    }
    fields.truncate(SITES);
    let mut out: Vec<(Text, Text)> = vec![];
    for (at, rewrite) in &fields {
        if let Some(store) = members.iter().rev().find(|m| m.start < *at) {
            out.push((cs(FAMILY), apply(source, &[store, rewrite])));
        }
        out.push((cs(FAMILY), apply(source, &[rewrite])));
    }
    if fields.len() > 1 {
        let all: Vec<&Rewrite> = fields.iter().map(|(_, r)| r).collect();
        out.push((cs(FAMILY), apply(source, &all)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_mask_bitfield.variants" => {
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
        variants(&cs(src), &cs("f")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn a_mask_after_a_byte_store_is_offered_with_the_store_as_a_member() {
        let out = run("void f(void *a) {\n    u8 *p;\n    M2C_FIELD(a, s8 *, 0x2B) = 0xF;\n    p = (a + 0x2B) - 3;\n    *p &= -3;\n}\n");
        assert_eq!(out[0], "void f(void *a) {\n    u8 *p;\n    ((struct { u8 v_; } *) &M2C_FIELD(a, s8 *, 0x2B))->v_ = 0xF;\n    p = (a + 0x2B) - 3;\n    ((struct { u8 lo_:1; u8 f_:1; u8 hi_:6; } *) &*p)->f_ = 0;\n}\n");
        assert_eq!(out.len(), 2, "{out:?}");
    }

    #[test]
    fn m2c_spelled_out_updates_and_set_bits() {
        let out = run("void f(u8 *p) {\n    M2C_FIELD(p, u8 *, 0xC) = (u8) (0xF7 & M2C_FIELD(p, u8 *, 0xC));\n    *(u8 *)(p + 1) |= 0xF0;\n}\n");
        assert_eq!(out[0], "void f(u8 *p) {\n    ((struct { u8 lo_:3; u8 f_:1; u8 hi_:4; } *) &M2C_FIELD(p, u8 *, 0xC))->f_ = 0;\n    *(u8 *)(p + 1) |= 0xF0;\n}\n");
        assert_eq!(out[1], "void f(u8 *p) {\n    M2C_FIELD(p, u8 *, 0xC) = (u8) (0xF7 & M2C_FIELD(p, u8 *, 0xC));\n    ((struct { u8 lo_:4; u8 f_:4; } *) &*(u8 *)(p + 1))->f_ = 15;\n}\n");
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn leaves_words_split_masks_and_volatiles() {
        assert!(run("void f(s32 *w, u8 *b) {\n    *w &= -3;\n    *b &= 0xA5;\n    *b &= 0;\n    *(volatile u8 *)b &= -3;\n    *(u16 *)b |= 2;\n    *b++ &= -3;\n    b[0] = b[1] & 0xF7;\n}\n").is_empty());
    }
}
