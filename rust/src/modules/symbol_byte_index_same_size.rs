//! symbol_byte_index_same_size.py: `*(&D + (n * 4))` for a 4-byte extern `D` offered as the element index
//! `*(&D + n)` and as the byte-offset cast `*(f32 *)((s8 *)&D + (n * 4))`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, py_int, re, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

const FAMILY: &str = "symbol_byte_index_same_size";
const SIZES: [(&str, i128); 12] = [
    ("s16", 2), ("u16", 2), ("short", 2), ("s32", 4), ("u32", 4), ("int", 4), ("f32", 4), ("float", 4), ("s64", 8), ("u64", 8), ("f64", 8), ("double", 8),
];
type Text = Vec<char>;

/// `_type(sym, text)`: the spelling of the extern's type (one of `SIZES`), `None` when there is no declaration.
fn type_of(sym: &[char], text: &[char]) -> Option<&'static str> {
    let names: Vec<&str> = SIZES.iter().map(|s| s.0).collect();
    let word: String = escape(sym).iter().collect();
    let hit = re(&format!(r"\bextern\s+(?:const\s+)?(?P<t>{})\s+{word}\s*;", names.join("|"))).search(text, 0)?;
    let t: String = text[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
    SIZES.iter().find(|s| s.0 == t).map(|s| s.0)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let site_rx = re(&format!(r"\*\s*\(\s*&\s*(?P<sym>{IDENT})\s*\+\s*\("));
    let scale_rx = rx(&[&cs(r"^(?P<expr>.+?)\s*(?P<op>\*|<<)\s*(?P<k>\d+)\s*$")], DOTALL);
    let (g_sym, g_expr, g_op, g_k) = (site_rx.names["sym"], scale_rx.names["expr"], scale_rx.names["op"], scale_rx.names["k"]);
    let mut with_header = source.to_vec();
    with_header.push('\n');
    with_header.extend_from_slice(header);
    let (mut element, mut cast) = (vec![], vec![]);
    for site in finditer(&site_rx, &part.clean, part.opening, part.end) {
        let sym = group(&part.clean, &site, g_sym);
        let kind = type_of(sym, &with_header);
        let (site_start, site_end) = span(&site, 0);
        let inner_open = site_end - 1;
        let stop = close_paren(&part.clean, inner_open).filter(|&s| s != 0);
        let tail = stop.and_then(|s| re(r"\s*\)").match_at(slice_from(&part.clean, s), 0));
        let (Some(kind), Some(tail), Some(stop)) = (kind, tail, stop) else { continue };
        let inner = slice(source, inner_open + 1, stop - 1);
        let Some(scale) = scale_rx.match_at(inner, 0) else { continue };
        let expr = group(inner, &scale, g_expr);
        let count = |c: char| expr.iter().filter(|&&x| x == c).count();
        if count('(') != count(')') {
            continue;
        }
        let op = group(inner, &scale, g_op);
        let digits = group(inner, &scale, g_k);
        let size = SIZES.iter().find(|s| s.0 == kind).unwrap().1;
        let star = op == ['*'];
        let step: i128 = match py_int(digits, 10) {
            Some(k) if star => k,
            Some(k) if k < 64 => 1i128 << k,
            _ => i128::MAX, // wider than any element
        };
        if step > size || step & (step - 1) != 0 {
            continue;
        }
        let end = stop + tail[1].unwrap();
        let expr = strip(expr);
        let sym_s: String = sym.iter().collect();
        let (expr_s, op_s, k_s): (String, String, String) = (expr.iter().collect(), op.iter().collect(), digits.iter().collect());
        if step == size {
            let whole = re(r"\w+").match_at(expr, 0).is_some_and(|m| m[1] == Some(expr.len()));
            let index = if whole { expr_s.clone() } else { format!("({expr_s})") };
            element.push((site_start, end, cs(&format!("*(&{sym_s} + {index})"))));
        }
        cast.push((site_start, end, cs(&format!("*({kind} *)((s8 *)&{sym_s} + ({expr_s} {op_s} {k_s}))"))));
    }
    [element, cast].into_iter().filter(|f| !f.is_empty()).map(|f| (cs(FAMILY), edit(source, &f))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_byte_index_same_size.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
