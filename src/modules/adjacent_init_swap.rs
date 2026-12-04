//! adjacent_init_swap.py: two neighbouring initialised locals written in the other order. Complete.
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::lines;
use super::pattern_repairs::re;
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "adjacent_init_swap";
const MAX_CHILDREN: usize = 8;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let decl = re(&format!(
        r"^((?:(?:unsigned|signed|struct|const)\s+)*{IDENT}(?:\s+|\s*\*[\s*]*))?({IDENT})\s*=\s*(NULL|0|-?\d+|0[xX][0-9a-fA-F]+)\s*;$"
    ));
    let found = lines(&part, source);
    let mut out = vec![];
    for w in found.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let (Some(a), Some(b)) = (decl.match_at(first.stripped(), 0), decl.match_at(second.stripped(), 0)) else { continue };
        if first.indent() != second.indent() || grp(first.stripped(), &a, 2) == grp(second.stripped(), &b, 2) {
            continue;
        }
        if first.end != second.start {
            continue;
        }
        let mut swapped = second.source.clone();
        swapped.push('\n');
        swapped.extend_from_slice(&first.source);
        swapped.push('\n');
        let t = edit(source, &[(first.start, second.end, swapped)]);
        if t != source {
            out.push((FAMILY.to_string(), t));
        }
        if out.len() >= MAX_CHILDREN {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_init_swap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
