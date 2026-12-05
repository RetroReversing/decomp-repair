//! multiply_shift_add.py: `(x * 0xA)` written as the shift-and-add chain `((x << 2) + x) << 1`.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, py_int, re, slice, span};
use super::cs;

const FAMILY: &str = "multiply_shift_add";
const LIMIT: usize = 8;
const FLOAT_TYPES: &str = r"(?:f32|f64|float|double)";

/// `int(text, 0)` for the literals `NUMBER` matches (suffixes already dropped): `0x` hex or decimal, where a decimal
/// with a leading zero and a nonzero digit is a `ValueError`. `None`: Python raises (or the value exceeds an `i128`).
fn int0(text: &[char]) -> Option<i128> {
    if text.len() >= 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') {
        return py_int(text, 16);
    }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(text, 10)
}

/// `chain(var, k)`. `Err(())`: Python raises (`k == 0` shifts by -1). `Ok(None)`: no one-step form.
fn chain(var: &str, k: i128) -> Result<Option<String>, ()> {
    if k <= 0 {
        return Err(());
    }
    let low = k.trailing_zeros();
    let odd = k >> low;
    if odd < 3 {
        return Ok(None);
    }
    let inner = if (odd - 1) & (odd - 2) == 0 {
        format!("({var} << {}) + {var}", (odd - 1).ilog2())
    } else if (odd + 1) & odd == 0 {
        format!("({var} << {}) - {var}", (odd + 1).ilog2())
    } else {
        return Ok(None);
    };
    Ok(Some(if low > 0 { format!("(({inner}) << {low})") } else { format!("({inner})") }))
}

/// `variants(source, name)`. `None`: Python raises (a literal `0` product, a leading-zero decimal, or a value beyond
/// an `i128`): keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let product = re(&format!(r"\((?P<var>{IDENT})\s*\*\s*(?P<k>{NUMBER})\)"));
    let (g_var, g_k) = (product.names["var"], product.names["k"]);
    let clean = &part.clean;
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for hit in finditer(&product, clean, part.opening, part.end) {
        let var: String = group(clean, &hit, g_var).iter().collect();
        let float = re(&format!(r"\b{FLOAT_TYPES}\s+\**\s*{var}\b|\b{var}\s*\."));
        if float.search(slice(clean, 0, part.end), 0).is_some() {
            continue;
        }
        let k = group(clean, &hit, g_k);
        let hex = k.len() >= 2 && k[0] == '0' && (k[1] == 'x' || k[1] == 'X');
        if matches!(k.last(), Some('f' | 'F')) && !hex {
            continue;
        }
        let trimmed: Vec<char> = {
            let mut t = k.to_vec();
            while matches!(t.last(), Some('u' | 'U' | 'l' | 'L')) {
                t.pop();
            }
            t
        };
        let value = int0(&trimmed)?;
        let Some(text) = chain(&var, value).ok()? else { continue };
        let (start, end) = span(&hit, 0);
        let child = (cs(FAMILY), edit(source, &[(start, end, cs(&text))]));
        if !out.contains(&child) {
            out.push(child);
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "multiply_shift_add.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
