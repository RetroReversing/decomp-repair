//! repair_source_view.py: local views for narrow repairs that can leave unconditional macro definitions opaque.
//! `read(source, name)` is `integer_repair_support.view`, or else a view of a function whose body holds only `#define`/`#undef` lines
//! (blanked in `clean`). Complete for every argument.
use super::csource::{blank, find};
use super::integer_repair_support::{view, View};
use super::pattern_repairs::{close, finditer, re, re_m, slice, span};
use super::escape;

type Text = Vec<char>;

/// `read(source, name)`: the function's `View`, `None` when there is none.
pub fn read(source: &[char], name: &[char]) -> Option<View> {
    if let Some(ordinary) = view(source, name) {
        return Some(ordinary);
    }
    let sp = find(source, name)?;
    let mut clean = blank(source);
    let pat = format!(r"\b{}\s*\([^{{}};]*\)\s*{{", escape(name).iter().collect::<String>());
    let definition = re(&pat).search(slice(&clean, sp.0, sp.1), 0)?;
    let opening = sp.0 + definition[1].unwrap() - 1;
    if re(r"::|\b(?:class|template|namespace)\b").search(&clean, 0).is_some() {
        return None;
    }
    let region = slice(&clean, opening, sp.1).to_vec();
    let directives: Vec<(usize, usize)> = finditer(&re_m(r"^[ \t]*#(?:[^\n\\]|\\[^\n]|\\\n)*"), &region, 0, region.len())
        .iter()
        .map(|m| span(m, 0))
        .collect();
    let define = re(r"\s*#\s*(?:define|undef)\b");
    if directives.is_empty() || directives.iter().any(|&(a, b)| define.match_at(&region[a..b], 0).is_none()) {
        return None;
    }
    for &(a, b) in directives.iter().rev() {
        let (a, b) = (opening + a, opening + b);
        let blanked: Text = clean[a..b].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }).collect();
        clean.splice(a..b, blanked);
    }
    let end = close(&clean, opening, '{', '}')?;
    Some(View { source: source.to_vec(), clean, opening, end })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repair_source_view.read" => Some(match read(&text(a[0]), &text(a[1])) {
            None => "none".to_string(),
            Some(v) => tuple(&[v.opening.to_string(), v.end.to_string(), s(&v.clean)]),
        }),
        _ => None,
    }
}
