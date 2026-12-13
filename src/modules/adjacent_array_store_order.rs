//! adjacent_array_store_order.py: two stores to different elements of one local array, written in the other order, and
//! two adjacent stores to different fields of one array's elements. `Err(())`: Python raises (`int(index, 0)` of an
//! index with a `u`/`l` suffix or a leading-zero decimal); the caller keeps the Python.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::wave3_m_util::{int0, sub};
use super::cs;

const FAMILY: &str = "adjacent_array_store_order";
const LIMIT: usize = 40;

type Out = Vec<(Vec<char>, Vec<char>)>;

fn store_rx() -> crate::pyre::Regex {
    re_m(&format!(r"^(?P<indent>[ \t]*)(?P<array>{IDENT})\[\s*(?P<index>{NUMBER})\s*\]\s*=(?!=)\s*(?P<value>[^;{{}}]*);[ \t]*\n"))
}

fn element_rx() -> crate::pyre::Regex {
    re(&format!(r"(?P<array>{IDENT})\[(?P<index>[^\[\];{{}}]+)\]\s*\.\s*(?P<field>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}]*);"))
}

/// `int(text, 0)` of a `NUMBER`: `Err` when Python raises (a size suffix, a leading-zero decimal) or the value is huge.
fn int_zero(text: &[char]) -> Result<u128, ()> {
    if text.last().is_some_and(|c| "uUlL".contains(*c)) {
        return Err(());
    }
    int0(text)?.ok_or(())
}

/// `_no_load(value)`: an address, a name, a number and arithmetic of them, with no load.
fn no_load(value: &[char]) -> bool {
    let address = re(&format!(r"(?&)\s*{IDENT}(?:\s*\[[^\[\];]*\])?(?:\s*\.\s*{IDENT})*"));
    let rest = sub(&address, &cs("0"), value, 0);
    let plain = re(&format!(r"^(?:{IDENT}|{NUMBER}|[\s+\-*()]|0x[0-9a-fA-F]+)*$"));
    plain.match_at(&rest, 0).is_some() && !star_after_spaced(&rest)
}

/// `'*' in rest.replace(' * ', '+')`.
fn star_after_spaced(rest: &[char]) -> bool {
    let mut i = 0;
    while i < rest.len() {
        if rest[i..].starts_with(&[' ', '*', ' ']) {
            i += 3;
            continue;
        }
        if rest[i] == '*' {
            return true;
        }
        i += 1;
    }
    false
}

/// `element_field_variants(source, name)`.
pub fn element_field_variants(source: &[char], name: &[char]) -> Out {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let element = element_rx();
    let (g_array, g_field, g_value) = (element.names["array"], element.names["field"], element.names["value"]);
    let gap = re(r"[ \t]*\n?[ \t]*");
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mut result = vec![];
    for first in finditer(&element, clean, part.opening, part.end) {
        let g = gap.match_at(clean, first[1].unwrap()).unwrap();
        let Some(second) = element.match_at(clean, g[1].unwrap()) else { continue };
        let (fv, sv) = (group(clean, &first, g_value), group(clean, &second, g_value));
        let mut both = fv.to_vec();
        both.extend_from_slice(sv);
        if second[1].unwrap() > part.end
            || group(clean, &second, g_array) != group(clean, &first, g_array)
            || group(clean, &second, g_field) == group(clean, &first, g_field)
            || !no_load(fv)
            || !no_load(sv)
            || call.search(&both, 0).is_some()
        {
            continue;
        }
        let (fs, fe) = span(&first, 0);
        let (ss, se) = span(&second, 0);
        let mut text = slice(source, ss, se).to_vec();
        text.extend_from_slice(slice(source, fe, ss));
        text.extend_from_slice(slice(source, fs, fe));
        result.push((cs(FAMILY), edit(source, &[(fs, se, text)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

/// `_array_variants(source, name)`.
pub fn array_variants(source: &[char], name: &[char]) -> Result<Out, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let arrays_rx = re(&format!(r"\b(?:[su](?:8|16|32)|f32|char|short|int|float)\s+({IDENT})\s*\[[^\]]*\]\s*;"));
    let arrays: Vec<Vec<char>> = arrays_rx.find_all(slice(clean, 0, part.end)).iter().map(|m| group(clean, m, 1).to_vec()).collect();
    let store = store_rx();
    let (g_indent, g_array, g_index, g_value) = (store.names["indent"], store.names["array"], store.names["index"], store.names["value"]);
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mut result = vec![];
    for first in finditer(&store, clean, part.opening, part.end) {
        let Some(second) = store.match_at(clean, first[1].unwrap()) else { continue };
        let fa = group(clean, &first, g_array);
        if !arrays.iter().any(|a| a == fa) || group(clean, &second, g_array) != fa || group(clean, &second, g_indent) != group(clean, &first, g_indent) {
            continue;
        }
        if int_zero(group(clean, &first, g_index))? == int_zero(group(clean, &second, g_index))? {
            continue;
        }
        let mut values = group(clean, &first, g_value).to_vec();
        values.push(' ');
        values.extend_from_slice(group(clean, &second, g_value));
        let stripped = sub(&re(r"M2C_FIELD\("), &[], &values, 0);
        let stripped = sub(&re(r"sizeof\("), &[], &stripped, 0);
        let w: String = super::escape(fa).iter().collect();
        if call.search(&stripped, 0).is_some() || re(&format!(r"\b{w}\b")).search(&values, 0).is_some() {
            continue;
        }
        let (fs, fe) = span(&first, 0);
        let (ss, se) = span(&second, 0);
        let mut text = slice(source, ss, se).to_vec();
        text.extend_from_slice(slice(source, fs, fe));
        result.push((cs(FAMILY), edit(source, &[(fs, se, text)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    Ok(result)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Out, ()> {
    let mut out = array_variants(source, name)?;
    out.extend(element_field_variants(source, name));
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let show = |r: Result<Out, ()>| match r {
        Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        Err(()) => "ni".to_string(),
    };
    match name {
        "adjacent_array_store_order.variants" => Some(show(variants(&text(a[0]), &text(a[1])))),
        "adjacent_array_store_order._array_variants" => Some(show(array_variants(&text(a[0]), &text(a[1])))),
        "adjacent_array_store_order.element_field_variants" => Some(show(Ok(element_field_variants(&text(a[0]), &text(a[1]))))),
        "adjacent_array_store_order._no_load" => Some(b(no_load(&text(a[0])))),
        _ => None,
    }
}
