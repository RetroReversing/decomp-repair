//! Rust-only repair: a word global holding a pointer, read only as `*((u8 *) (G + (E) * K))`, declared as a pointer to
//! K-byte records (`extern Rec *G;`) and read `G[E].f0`.
//!
//! m2c declares a pointer global it cannot type as `extern s32 G;` and writes each read as byte arithmetic on its value.
//! A 125-instruction N64 flood fill (IDO 5.3 `-O1 -mips1 -G 0`) read a 10-column map of 3-byte cells that way: IDO
//! adds the scaled index first (`addu $t8, $t9, $t0`) where the target adds the loaded pointer first (`addu $t8, $t0,
//! $t9`), and only a pointer to 3-byte records indexed by the cell gives the target's order; `*(u8 *p + i * 3)` and
//! `p[i * 3]` on a `u8 *` do not (25 -> 0, the last of four edits; docs/learnings/function/ido-flood-fill-byte-register-frame.md).
//!
//! The global must be declared `extern s32|int|u32 G;` in the source (not the header), and every reference to it in the
//! file must be such a read with one literal record size (2 to 16) and an optional literal byte offset inside the
//! record (`G + (E) * K + off`); each offset read is one field (`f<off>`) of the byte type its reads use, the other
//! bytes `u8`. The record type is named after the global (`<G>_Rec`) and declared where the global was.
use super::csource::blank;
use super::int_param_row_array::{close_paren, unwrap, word_hits};
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "word_global_record_pointer";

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

const BYTE: [&str; 5] = ["s8", "u8", "char", "signed char", "unsigned char"];

fn literal_value(t: &str) -> Option<u64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else if !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()) && (t == "0" || !t.starts_with('0')) {
        t.parse().ok()
    } else {
        None
    }
}

/// The top-level `+` operands of `text` (parentheses respected): `None` when another operator stands at the top.
fn sum_terms(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let (mut depth, mut last) = (0i32, 0usize);
    for (i, c) in text.bytes().enumerate() {
        match c {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 => {
                out.push(text[last..i].trim());
                last = i + 1;
            }
            _ => {}
        }
    }
    out.push(text[last..].trim());
    out
}

/// `E * K` at the top level of `text`: (E, K).
fn scaled(text: &str) -> Option<(&str, u64)> {
    let text = unwrap(text);
    let star = text.rfind('*')?;
    let (left, right) = (text[..star].trim(), text[star + 1..].trim());
    let size = literal_value(right)?;
    let simple = left.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    let grouped = left.starts_with('(') && close_paren(left, 0) == Some(left.len());
    if left.is_empty() || !(simple || grouped) {
        return None;
    }
    Some((left, size))
}

/// One read `*((T *) (G + (E) * K [+ off]))`: span, T, E, K, off.
struct Read {
    start: usize,
    end: usize,
    kind: String,
    index: String,
    size: u64,
    field: u64,
}

fn read_at(text: &str, star: usize, global: &str) -> Option<Read> {
    let rest = &text[star + 1..];
    let open = star + 1 + (rest.len() - rest.trim_start().len());
    if text.as_bytes().get(open) != Some(&b'(') {
        return None;
    }
    let end = close_paren(text, open)?;
    let inner = text[open + 1..end - 1].trim();
    if !inner.starts_with('(') {
        return None;
    }
    let cast_end = close_paren(inner, 0)?;
    let kind = inner[1..cast_end - 1].trim().strip_suffix('*')?.split_whitespace().collect::<Vec<_>>().join(" ");
    if !BYTE.contains(&kind.as_str()) {
        return None;
    }
    let operand = inner[cast_end..].trim();
    if !operand.starts_with('(') || close_paren(operand, 0) != Some(operand.len()) {
        return None;
    }
    let mut terms = sum_terms(unwrap(operand));
    if terms.len() == 2 {
        // `(G + (E) * K) + off` arrives as one sum term and an offset
        let inner_terms = sum_terms(unwrap(terms[0]));
        if inner_terms.len() == 2 && inner_terms[0] == global && literal_value(terms[1]).is_some() {
            terms = vec![inner_terms[0], inner_terms[1], terms[1]];
        }
    }
    if terms.len() < 2 || terms.len() > 3 || terms[0] != global {
        return None;
    }
    let (index, size) = scaled(terms[1])?;
    let field = if terms.len() == 3 { literal_value(terms[2])? } else { 0 };
    if !(2..=16).contains(&size) || field >= size {
        return None;
    }
    Some(Read { start: star, end, kind, index: unwrap(index).to_string(), size, field })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !source.iter().all(|c| c.is_ascii()) || view(source, name).is_none() {
        return vec![];
    }
    let src: String = source.iter().collect();
    let clean: String = blank(source).iter().collect();
    let header: String = blank(header).iter().collect();
    let mut out = vec![];
    for line_start in std::iter::once(0).chain(clean.match_indices('\n').map(|(i, _)| i + 1)) {
        let line_end = clean[line_start..].find('\n').map_or(clean.len(), |p| line_start + p);
        let words: Vec<&str> = clean[line_start..line_end].split_whitespace().collect();
        let [ext, kind, global_semi] = words[..] else { continue };
        let Some(global) = global_semi.strip_suffix(';') else { continue };
        if ext != "extern" || !["s32", "int", "u32"].contains(&kind) || global.is_empty() {
            continue;
        }
        if !global.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') || !word_hits(&header, global, 0, header.len()).is_empty() {
            continue;
        }
        let record = format!("{global}_Rec");
        if !word_hits(&clean, &record, 0, clean.len()).is_empty() || !word_hits(&header, &record, 0, header.len()).is_empty() {
            continue;
        }
        let reads: Vec<Read> =
            (0..clean.len()).filter(|&i| clean.as_bytes()[i] == b'*').filter_map(|star| read_at(&clean, star, global)).collect();
        let hits: Vec<usize> = word_hits(&clean, global, 0, clean.len()).into_iter().filter(|&h| h < line_start || h >= line_end).collect();
        if reads.iter().any(|r| src[r.start..r.end] != clean[r.start..r.end]) {
            continue;
        }
        if reads.is_empty() || hits.iter().any(|&h| !reads.iter().any(|r| r.start < h && h < r.end)) {
            continue;
        }
        let size = reads[0].size;
        if reads.iter().any(|r| r.size != size) {
            continue;
        }
        let mut fields: Vec<String> = vec![];
        let mut consistent = true;
        for k in 0..size {
            let kinds: Vec<&str> = reads.iter().filter(|r| r.field == k).map(|r| r.kind.as_str()).collect();
            if kinds.iter().any(|&t| t != kinds.first().copied().unwrap_or("u8")) {
                consistent = false;
            }
            fields.push(format!("{} f{k};", kinds.first().copied().unwrap_or("u8")));
        }
        if !consistent {
            continue;
        }
        let mut edits: Vec<(usize, usize, String)> = reads
            .iter()
            .filter(|r| hits.iter().any(|&h| r.start < h && h < r.end))
            .map(|r| (r.start, r.end, format!("{global}[{}].f{}", r.index, r.field)))
            .collect();
        let indent = &src[line_start..line_start + (src[line_start..line_end].len() - src[line_start..line_end].trim_start().len())];
        edits.push((
            line_start,
            line_end,
            format!("{indent}typedef struct {{ {} }} {record};\n{indent}extern {record} *{global};", fields.join(" ")),
        ));
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut child = src.clone();
        for (s, e, r) in edits {
            child.replace_range(s..e, &r);
        }
        out.push((cs(FAMILY), cs(&child)));
    }
    out
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "word_global_record_pointer.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)), |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "extern s32 D_800E1F30;
s32 f(u8 x, u8 y)
{
  if ((*((u8 *) (D_800E1F30 + ((x + ((y & 0xFFFFFFFF) * 0xA)) * 3)))) == 7)
  {
    return 1;
  }
  return 0;
}
";

    fn children(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(header)).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    #[test]
    fn reads_the_records_through_a_typed_pointer() {
        let got = children(SOURCE, "");
        assert_eq!(got.len(), 1);
        assert_eq!(
            got[0],
            SOURCE
                .replace(
                    "extern s32 D_800E1F30;",
                    "typedef struct { u8 f0; u8 f1; u8 f2; } D_800E1F30_Rec;\nextern D_800E1F30_Rec *D_800E1F30;"
                )
                .replace("(*((u8 *) (D_800E1F30 + ((x + ((y & 0xFFFFFFFF) * 0xA)) * 3))))", "(D_800E1F30[x + ((y & 0xFFFFFFFF) * 0xA)].f0)")
        );
        let offset = SOURCE.replace("* 3)))) == 7", "* 3) + 2))) == 7");
        let got = children(&offset, "");
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("(D_800E1F30[x + ((y & 0xFFFFFFFF) * 0xA)].f2) == 7"), "{}", got[0]);
    }

    #[test]
    fn declines_other_uses() {
        for (from, to) in [
            ("return 1;", "return D_800E1F30;"),
            ("* 3)))) == 7", "* 32)))) == 7"),
            ("(u8 *)", "(u16 *)"),
            ("extern s32 D_800E1F30;", "extern u8 *D_800E1F30;"),
            ("(D_800E1F30 + ((x", "(D_800E1F30 - ((x"),
        ] {
            assert!(children(&SOURCE.replace(from, to), "").is_empty(), "{from} => {to}");
        }
        assert!(children(SOURCE, "extern s32 D_800E1F30;").is_empty());
    }
}
