//! halfword_store_copy.py: a word local that one arm of an `if` passes on and the other stores as halfwords, with a
//! `u16` copy made before the `if` for the stores.
use super::csource::sub;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, span};
use super::{cs, escape};

const FAMILY: &str = "halfword_store_copy";
const LIMIT: usize = 4;

/// `variants(source, name, header='')` (`header` is unused by the Python too).
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end.saturating_sub(1));
    let assign = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<w>{IDENT})\s*=(?!=)\s*[^;{{}}]+;[ \t]*\n"));
    let (g_indent, g_w) = (assign.names["indent"], assign.names["w"]);
    let guard_rx = re(r"(?:[ \t]*[^;{}\n]+;[ \t]*\n)?[ \t]*if\s*\(");
    let then_rx = re(r"\s*\{");
    let else_rx = re(r"\s*else\s*\{");
    let copy_rx = re(r"\bcopy\b");
    let region = slice(clean, lo, hi);
    let mut out = vec![];
    for found in finditer(&assign, region, 0, region.len()) {
        let (fs, fe) = span(&found, 0);
        let (start, end) = (lo + fs, lo + fe);
        let (var, indent) = (group(region, &found, g_w), group(region, &found, g_indent));
        let Some(guard) = guard_rx.match_at(clean, end) else { continue };
        let Some(cond_end) = close_paren(clean, guard[1].unwrap() - 1) else { continue };
        let Some(then) = then_rx.match_at(clean, cond_end) else { continue };
        let a = then[1].unwrap() - 1;
        let Some(b) = close(clean, a, '{', '}') else { continue };
        let Some(other) = else_rx.match_at(clean, b) else { continue };
        let c = other[1].unwrap() - 1;
        let Some(d) = close(clean, c, '{', '}') else { continue };
        let word: String = escape(var).iter().collect();
        let mention = re(&format!(r"(?<![\w.>]){word}\b"));
        let narrow = re(&format!(r"=\s*\(\s*[us]16\s*\)\s*{word}\s*;"));
        let arm = slice(clean, c, d);
        let stores = narrow.find_all(arm);
        if stores.is_empty() || stores.len() != mention.find_all(arm).len() || mention.search(slice(clean, a, b), 0).is_none() {
            continue;
        }
        if copy_rx.search(region, 0).is_some() {
            continue;
        }
        let new_arm = sub(&narrow, slice(source, c, d), &cs("= copy;"));
        let mut text = source[..start].to_vec();
        let mut head = indent.to_vec();
        head.extend(cs("{\n"));
        head.extend_from_slice(indent);
        head.extend(cs("u16 copy;\n"));
        text.extend(head);
        text.extend_from_slice(&source[start..end]);
        text.extend_from_slice(indent);
        text.extend(cs("copy = "));
        text.extend_from_slice(var);
        text.extend(cs(";\n"));
        text.extend_from_slice(&source[end..c]);
        text.extend(new_arm);
        text.push('\n');
        text.extend_from_slice(indent);
        text.push('}');
        text.extend_from_slice(&source[d..]);
        out.push((cs(FAMILY), text));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_store_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
