//! A byte-pointer sum with two scaled indices, `*(T *)((j << 2) + (p + (i << 6)) + K)`, written as the two-dimensional
//! array it addresses: `((T (*)[16]) (p + K))[i][j]`.
//!
//! m2c spells every access to a row of a 2-D array behind a `u8 *` as a byte sum, in whatever association the
//! compiler's tree had after its own reassociation. IDO 5.3 `-O1` (an N64 puzzle game's 82-instruction grid filler,
//! four such accesses at 0, 0x600, 0xC00 and 0x1200 of one parameter) lays the indexed form out as
//! `addu t6, base, row; addu t0, t6, col`, the base and the row sum first. No association of the byte sum gives that
//! operand order at every site: a grid of four spellings at each of the four sites (256 candidates) stayed at 55 (eleven
//! register rows, `addu $t0, $t9, $t6` for `addu $t0, $t6, $t9`), while the array form was exact at once, written on the
//! parameter (`((s32 (*)[16]) (arg0 + 0xC00))[i][j]`) or through a record of four arrays alike. Nothing in the library
//! wrote a second subscript: the record and stride families index one dimension.
//!
//! A site qualifies when its sum is a byte pointer (a `u8`/`s8`/`char` pointer declared in the file, or `void *`, cast to
//! `u8 *`), an optional integer offset and exactly two scaled index terms (`x << k` or `x * n` on a plain name), the
//! smaller stride being the element's size and the larger a multiple of it. Each site is offered alone, then all of them
//! together (the case above needed all four).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "byte_sum_row_array_index";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// One additive term of the address.
#[derive(Debug, Clone, PartialEq)]
enum Term {
    Base(String),
    Scaled(String, u64),
    Offset(u64),
}

fn element_size(ty: &str) -> Option<u64> {
    match ty {
        "s32" | "u32" | "int" | "unsigned int" | "f32" | "float" | "long" => Some(4),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s8" | "u8" | "char" | "unsigned char" | "signed char" => Some(1),
        _ => None,
    }
}

fn is_ident(t: &str) -> bool {
    let mut chars = t.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn number(t: &str) -> Option<u64> {
    let body = t.trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if !body.is_empty() && body.chars().all(|c| c.is_ascii_digit()) && (body == "0" || !body.starts_with('0')) {
        body.parse().ok()
    } else {
        None
    }
}

/// `text` without the parentheses that wrap all of it.
fn unwrap(mut text: &str) -> &str {
    loop {
        text = text.trim();
        if !(text.starts_with('(') && text.ends_with(')')) {
            return text;
        }
        let mut depth = 0i32;
        for (i, c) in text.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 != text.len() {
                        return text;
                    }
                }
                _ => {}
            }
        }
        text = &text[1..text.len() - 1];
    }
}

/// The text split at its top-level occurrences of `op`.
fn top_split<'a>(text: &'a str, op: &str) -> Vec<&'a str> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let (mut parts, mut last) = (vec![], 0);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && text[i..].starts_with(op) => {
                parts.push(&text[last..i]);
                i += op.len();
                last = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&text[last..]);
    parts
}

/// Whether `text` has, outside parentheses, an operator that makes it something other than a sum of products and
/// shifts: `-`, `?`, `,`, `=`, `&`, `|`, `^`, `/`, `%`, or a comparison or right shift (a `<`/`>` that is not `<<`).
fn foreign_top(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth != 0 => {}
            b'<' if bytes.get(i + 1) == Some(&b'<') && bytes.get(i + 2) != Some(&b'=') => i += 1,
            b'-' | b'?' | b',' | b'=' | b'&' | b'|' | b'^' | b'/' | b'%' | b'<' | b'>' | b'!' | b'~' | b'.' => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// The additive terms of `text`, through nested parenthesised sums.
fn terms(text: &str, out: &mut Vec<Term>) -> Option<()> {
    let text = unwrap(text);
    if foreign_top(text) {
        return None;
    }
    let parts = top_split(text, "+");
    let shift = top_split(text, "<<");
    if parts.len() > 1 {
        // `a + b << 2` shifts the whole sum: not a sum of terms
        if shift.len() > 1 {
            return None;
        }
        for part in parts {
            terms(part, out)?;
        }
        return Some(());
    }
    if shift.len() == 2 {
        let (name, count) = (unwrap(shift[0]), number(unwrap(shift[1]))?);
        if !is_ident(name) || count >= 32 {
            return None;
        }
        out.push(Term::Scaled(name.to_string(), 1 << count));
        return Some(());
    }
    if shift.len() > 2 {
        return None;
    }
    let product = top_split(text, "*");
    if product.len() == 2 {
        let (a, b) = (unwrap(product[0]), unwrap(product[1]));
        let (name, factor) = match (number(a), number(b)) {
            (None, Some(n)) => (a, n),
            (Some(n), None) => (b, n),
            _ => return None,
        };
        if !is_ident(name) || factor == 0 {
            return None;
        }
        out.push(Term::Scaled(name.to_string(), factor));
        return Some(());
    }
    if product.len() > 2 {
        return None;
    }
    if let Some(n) = number(text) {
        out.push(Term::Offset(n));
    } else if is_ident(text) {
        out.push(Term::Base(text.to_string()));
    } else {
        return None;
    }
    Some(())
}

/// How `name` is declared as a pointer in `clean`: `Some(true)` for a byte pointer, `Some(false)` for
/// `void *`, `None` otherwise (the last declaration wins).
fn byte_pointer(clean: &str, name: &str) -> Option<bool> {
    let mut found = None;
    let mut search = 0;
    while let Some(at) = clean[search..].find(name) {
        let start = search + at;
        search = start + name.len();
        let after_ok = !clean[search..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
        let before = clean[..start].trim_end();
        if !after_ok || !before.ends_with('*') {
            continue;
        }
        let before = before[..before.len() - 1].trim_end();
        if before.ends_with('*') {
            continue;
        }
        let word: String = before.chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        let word: String = word.chars().rev().collect();
        let prefix = before[..before.len() - word.len()].trim_end();
        // a declaration starts after `(`, `,`, `;`, `{`, `}` or a qualifier; a product `a * name` does not
        let head = prefix.chars().last();
        let declared = matches!(head, None | Some('(' | ',' | ';' | '{' | '}'))
            || prefix.ends_with("unsigned")
            || prefix.ends_with("signed")
            || prefix.ends_with("const")
            || prefix.ends_with("volatile")
            || prefix.ends_with("register")
            || prefix.ends_with("static");
        if !declared {
            continue;
        }
        found = match word.as_str() {
            "u8" | "s8" | "char" => Some(true),
            "void" => Some(false),
            // `x * name` in an expression is not a declaration: only a type word changes the answer
            w if element_size(w).is_some() || w == "short" || w == "long" || w == "int" => None,
            _ if is_ident(&word) && word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) => None,
            _ => found,
        };
    }
    found
}

/// The array form of one dereference, `*((T *) (sum))` / `*(T *)(sum)`, starting at the `*` at `star`; returns the
/// end of the dereference and its replacement.
fn site(clean: &str, star: usize, end: usize) -> Option<(usize, String)> {
    let rest = &clean[star + 1..end];
    let skip = rest.len() - rest.trim_start().len();
    let mut at = star + 1 + skip;
    let wrapped = clean[at..].starts_with('(') && {
        let inner = clean[at + 1..].trim_start();
        inner.starts_with('(') && !inner[1..].trim_start().starts_with('(')
    };
    let outer = if wrapped { Some(at) } else { None };
    if wrapped {
        at += 1;
        at += clean[at..].len() - clean[at..].trim_start().len();
    }
    // the cast `(T *)`
    if !clean[at..].starts_with('(') {
        return None;
    }
    let close = at + clean[at..].find(')')?;
    let cast = clean[at + 1..close].trim();
    let ty = cast.strip_suffix('*')?.trim();
    let size = element_size(ty)?;
    at = close + 1;
    at += clean[at..].len() - clean[at..].trim_start().len();
    if !clean[at..].starts_with('(') {
        return None;
    }
    let mut depth = 0i32;
    let mut operand_end = None;
    for (i, c) in clean[at..end].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    operand_end = Some(at + i + 1);
                    break;
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    let operand_end = operand_end?;
    let stop = match outer {
        Some(_) => {
            let tail = &clean[operand_end..end];
            let skip = tail.len() - tail.trim_start().len();
            if !tail.trim_start().starts_with(')') {
                return None;
            }
            operand_end + skip + 1
        }
        None => operand_end,
    };
    let mut found = vec![];
    terms(&clean[at..operand_end], &mut found)?;
    let mut base = None;
    let mut offset = 0u64;
    let mut scaled = vec![];
    for term in found {
        match term {
            Term::Base(b) if base.is_none() => base = Some(b),
            Term::Base(_) => return None,
            Term::Offset(n) => offset = offset.checked_add(n)?,
            Term::Scaled(name, stride) => scaled.push((name, stride)),
        }
    }
    let base = base?;
    if scaled.len() != 2 {
        return None;
    }
    scaled.sort_by_key(|(_, stride)| std::cmp::Reverse(*stride));
    let ((row, row_stride), (col, col_stride)) = (scaled[0].clone(), scaled[1].clone());
    if col_stride != size || row_stride <= col_stride || row_stride % col_stride != 0 {
        return None;
    }
    let columns = row_stride / col_stride;
    let byte = byte_pointer(&clean[..star], &base)?;
    let base_text = if byte { base.clone() } else { format!("(u8 *) {base}") };
    let address = if offset == 0 { base_text } else { format!("({base_text} + 0x{offset:X})") };
    Some((stop, format!("(({ty} (*)[{columns}]) {address})[{row}][{col}]")))
}

/// Each byte-sum dereference with two scaled indices, as a 2-D array element alone, then all of them together.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean: String = part.clean.iter().collect();
    // char offsets and byte offsets agree only for ASCII text
    if !clean.is_ascii() {
        return vec![];
    }
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    let mut i = part.opening + 1;
    while i < part.end {
        if clean.as_bytes()[i] == b'*' {
            let head = clean[..i].trim_end();
            let unary = matches!(head.chars().last(), Some('(' | '=' | ',' | ';' | '{' | '}' | '+' | '-' | '*' | '/' | '!' | '&' | '|' | '?' | ':' | '<' | '>'))
                || head.ends_with("return");
            if unary {
                if let Some((stop, replacement)) = site(&clean, i, part.end) {
                    // m2c's `(*((T *) ...))` keeps grouping parentheses the subscript form no longer needs; a call's
                    // or a cast's parentheses (a name, `)` or `]` before the `(`) stay
                    let (mut from, mut to) = (i, stop);
                    let open = clean[..i].trim_end();
                    let close_at = stop + (clean[stop..part.end].len() - clean[stop..part.end].trim_start().len());
                    if open.ends_with('(') && clean[close_at..].starts_with(')') {
                        let outer = open[..open.len() - 1].trim_end();
                        let glued = outer.chars().last().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == ')' || c == ']');
                        if !glued {
                            from = open.len() - 1;
                            to = close_at + 1;
                        }
                    }
                    sites.push((from, to, cs(&replacement)));
                    i = stop;
                    continue;
                }
            }
        }
        i += 1;
    }
    let mut out = vec![];
    for one in &sites {
        let result = edit(source, std::slice::from_ref(one));
        if result != source {
            out.push((cs(FAMILY), result));
        }
    }
    if sites.len() > 1 {
        let result = edit(source, &sites);
        if result != source {
            out.push((cs(FAMILY), result));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "byte_sum_row_array_index.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    // The grid filler's two statements as m2c and the permuter's search left them (55: eleven register rows).
    const FILLER: &str = "void f(u8 *arg0) {\n    s32 j;\n    s32 i;\n    s32 temp;\n    for (i = 0; i < 0x18; i++) {\n        for (j = 0; j < 0x10; j++) {\n            temp = g();\n            *((s32 *) (((j << 2) + (arg0 + (i << 6))) + 0xC00)) = (temp - (*((s32 *) ((j << 2) + (arg0 + (i << 6)))))) / 32;\n            temp = g();\n            *((s32 *) (((j << 2) + (arg0 + (i << 6))) + 0x1200)) = (temp - (*((s32 *) (((j << 2) + (arg0 + (i << 6))) + 0x600)))) / 32;\n        }\n    }\n}\n";

    #[test]
    fn writes_every_site_as_a_row_array_together() {
        let out = run(FILLER);
        assert_eq!(out.len(), 5);
        // the exact source (0) is the last child: all four sites at once
        assert_eq!(
            out[4],
            "void f(u8 *arg0) {\n    s32 j;\n    s32 i;\n    s32 temp;\n    for (i = 0; i < 0x18; i++) {\n        for (j = 0; j < 0x10; j++) {\n            temp = g();\n            ((s32 (*)[16]) (arg0 + 0xC00))[i][j] = (temp - ((s32 (*)[16]) arg0)[i][j]) / 32;\n            temp = g();\n            ((s32 (*)[16]) (arg0 + 0x1200))[i][j] = (temp - ((s32 (*)[16]) (arg0 + 0x600))[i][j]) / 32;\n        }\n    }\n}\n"
        );
        assert!(out[0].contains("((s32 (*)[16]) (arg0 + 0xC00))[i][j] = (temp - (*((s32 *) ((j << 2)"));
    }

    #[test]
    fn reads_products_unwrapped_casts_and_void_bases() {
        let out = run("s16 f(void *p, s32 r, s32 c) {\n    return *(s16 *)(p + r * 0x20 + c * 2 + 8);\n}\n");
        assert_eq!(out, vec!["s16 f(void *p, s32 r, s32 c) {\n    return ((s16 (*)[16]) ((u8 *) p + 0x8))[r][c];\n}\n"]);
    }

    #[test]
    fn leaves_one_index_other_strides_and_word_bases_alone() {
        // one scaled term, a column stride that is not the element's size, a base that is not a byte pointer, a
        // difference instead of a sum
        assert!(run("s32 f(u8 *p, s32 i) { return *(s32 *)(p + (i << 2) + 4); }\n").is_empty());
        assert!(run("s32 f(u8 *p, s32 i, s32 j) { return *(s32 *)(p + (i << 6) + (j << 3)); }\n").is_empty());
        assert!(run("s32 f(s32 *p, s32 i, s32 j) { return *(s32 *)(p + (i << 6) + (j << 2)); }\n").is_empty());
        assert!(run("s32 f(u8 *p, s32 i, s32 j) { return *(s32 *)(p + (i << 6) - (j << 2)); }\n").is_empty());
    }

    #[test]
    fn declares_its_family() {
        assert_eq!(REPAIR_META.families, &[FAMILY]);
    }
}
