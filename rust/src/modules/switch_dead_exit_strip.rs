//! switch_dead_exit_strip.py: a switch arm's dead exits (`if (x || y) { break; } else { break; }` and
//! `do { break; } while (0);`) taken out, all in one child.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, finditer, re, slice, slice_from, Edit};
use super::cs;

type Text = Vec<char>;

/// `variants(source, name)`: `[(family, new_source)]`, one child with every edit.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut edits: Vec<Edit> = vec![];
    let (if_re, do_re) = (re(r"\bif\s*\("), re(r"\bdo\s*\{\s*break\s*;\s*\}\s*while\s*\(\s*0\s*\)\s*;"));
    let (arm, else_re, call) = (re(r"\s*\{\s*break\s*;\s*\}"), re(r"\s*else\b"), re(r"\w\s*\("));
    for hit in finditer(&if_re, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let shut = close_paren(clean, he - 1);
        let then = shut.and_then(|sh| arm.match_at(clean, sh));
        let other = then.and_then(|t| else_re.match_at(clean, t[1].unwrap()));
        let otherwise = other.and_then(|o| arm.match_at(clean, o[1].unwrap()));
        if let (Some(otherwise), Some(shut)) = (otherwise, shut) {
            // a test that calls something stays
            if call.search(slice(clean, he, shut - 1), 0).is_none() {
                edits.push((hs, otherwise[1].unwrap(), cs("break;")));
            }
        }
    }
    let label = re(r"\s*(?:case\b|default\s*:)");
    for hit in finditer(&do_re, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        // right before the next label the author meant to leave the switch: the real `break;`
        let rest = slice_from(clean, he);
        edits.push((hs, he, if label.match_at(rest, 0).is_some() { cs("break;") } else { vec![] }));
    }
    if edits.is_empty() {
        return vec![];
    }
    vec![(cs("switch_dead_exit_strip"), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_dead_exit_strip.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
