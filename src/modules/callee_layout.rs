//! callee_layout.py: constant-index write footprints from a known C callee.
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{group, py_int, re};
use super::escape;
use std::collections::BTreeSet;


/// `extent(body, parameter)`: a possible buffer extent from a complete, nonescaping set of writes. Outer `None`: an
/// index digit `int()` cannot read or that overflows (keep the Python).
pub fn extent(body: &[char], parameter: &[char]) -> Option<Option<usize>> {
    let p: String = escape(parameter).iter().collect();
    let writes = re(&format!(r"\b{p}\s*\[\s*(\d+)\s*\]\s*=(?!=)")).find_all(body);
    let mut indices: BTreeSet<i128> = BTreeSet::new();
    for w in &writes {
        indices.insert(py_int(group(body, w, 1), 10)?);
    }
    let limit = indices.iter().next_back().map_or(0, |&m| m.max(-1) + 1);
    if !(2..=32).contains(&limit) || indices != (0..limit).collect::<BTreeSet<i128>>() {
        return Some(None);
    }
    if re(&format!(r"\b{p}\b")).find_all(body).len() != writes.len() {
        return Some(None);
    }
    if re(&format!(r"\b(?:for|while|goto)\b|\b{IDENT}\s*\(")).search(body, 0).is_some() {
        return Some(None);
    }
    Some(Some(limit as usize))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_layout.extent" => Some(match extent(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => opt(v, i),
        }),
        _ => None,
    }
}

/// `SCALAR`: `(?:INTEGER|float|double|f32|f64)`.
pub fn scalar() -> String {
    format!("(?:{}|float|double|f32|f64)", super::integer_repair_support::INTEGER)
}
