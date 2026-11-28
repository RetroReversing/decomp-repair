//! local_widening_repairs.py: try wider locals when arithmetic or a later conversion contradicts a byte/halfword declaration.
use super::fmt::*;
use super::integer_repair_support::{edit, integer, locals_for, refs, view, NUMBER};
use super::pattern_repairs::{close_paren, group, re, slice, slice_from};
use super::wave3_m_util::fullmatch;
use super::cs;

type Text = Vec<char>;

/// `WIDTHS`: the bit width of a byte/halfword type spelling.
fn width(t: &str) -> Option<u32> {
    match t {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(8),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some(16),
        _ => None,
    }
}

fn strip(t: &[char]) -> &[char] {
    super::wave3_m_util::strip(t)
}

/// `large_arithmetic(rhs, maximum)`: a large coefficient/value at expression depth zero. `None`: Python's `int` of a
/// literal raises or the value does not fit an `i128`.
pub fn large_arithmetic(rhs: &[char], maximum: i128) -> Option<bool> {
    let mut rhs = strip(rhs);
    while rhs.first() == Some(&'(') && close_paren(rhs, 0) == Some(rhs.len()) {
        rhs = strip(slice(rhs, 1, rhs.len() - 1));
    }
    if re(r"\bsizeof\b").search(rhs, 0).is_some() {
        return Some(false);
    }
    let mut depth = 0i64;
    for token in re(&format!(r"(?<![\w.]){NUMBER}(?![\w.])|[()]")).find_all(rhs) {
        let tok = &rhs[token[0].unwrap()..token[1].unwrap()];
        if tok == ['('] {
            depth += 1;
        } else if tok == [')'] {
            depth -= 1;
        } else if depth == 0 && integer(tok)? > maximum {
            let whole = fullmatch(&[&cs(NUMBER)], 0, rhs).is_some();
            return Some(whole || re(r"[+*\-]|<<").search(rhs, 0).is_some());
        }
    }
    Some(false)
}

/// `variants(source, name)`: the widened declarations (plain texts). `None`: an integer literal Python would reject.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<Text>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut result: Vec<Text> = vec![];
    let assignment = re(r"\s*=(?!=)([^;{}]+);");
    let shift = re(&format!(r"\s*<<\s*({NUMBER})"));
    let conv = re(r"\(\s*(?:[su]16|(?:unsigned\s+)?short)\s*\)\s*$");
    for decl in locals_for(&part) {
        let typ: String = decl.type_(&part).iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        let Some(bits) = width(&typ) else { continue };
        let unsigned = typ.starts_with('u');
        let maximum: i128 = (1i128 << if unsigned { bits } else { bits - 1 }) - 1;
        let (mut arithmetic, mut conversion) = (false, false);
        for (hs, he) in refs(&part, &decl) {
            let tail = slice_from(&part.clean, he);
            if let Some(m) = assignment.match_at(tail, 0) {
                arithmetic |= large_arithmetic(group(tail, &m, 1), maximum)?;
            }
            if bits == 8 {
                conversion |= conv.search(slice(&part.clean, 0, hs), 0).is_some();
            }
            if let Some(m) = shift.match_at(tail, 0) {
                conversion |= integer(group(tail, &m, 1))? >= bits as i128;
            }
        }
        if !arithmetic && !conversion {
            continue;
        }
        let choices: &[&str] = if bits == 8 { &["short", "unsigned short", "int"] } else { &["int", "unsigned int"] };
        for choice in choices {
            result.push(edit(source, &[(decl.type_span.0, decl.type_span.1, cs(choice))]));
        }
        if result.len() >= 8 {
            break;
        }
    }
    result.truncate(8);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "local_widening_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |t| s(t)),
            None => "ni".into(),
        }),
        "local_widening_repairs.large_arithmetic" => Some(match large_arithmetic(&text(a[0]), int(a[1]) as i128) {
            Some(v) => b(v),
            None => "ni".into(),
        }),
        _ => None,
    }
}
