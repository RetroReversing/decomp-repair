//! float_local_safety.py: conservative shadow and member checks for float-local source rewrites.
use super::{cs, escape, rx};

/// `unshadowed(clean, opening, end, *names)`: rejects other local declarations and member names that could bind a
/// different object. `None`: a slice Python reads from the end, left to the Python.
pub fn unshadowed(clean: &[char], opening: isize, end: isize, names: &[Vec<char>]) -> Option<bool> {
    if opening + 1 < 0 || end < 0 || end > clean.len() as isize {
        return None;
    }
    let body: &[char] = if opening + 1 <= end { &clean[(opening + 1) as usize..end as usize] } else { &[] };
    for name in names {
        let e = escape(name);
        let decl = rx(&[&cs(r"(?m)(?:^|[;{}])\s*(?:[A-Za-z_]\w*[ \t]+)*[A-Za-z_]\w*[ \t]+\**\s*"), &e, &cs(r"\s*(?=[;=,\[])")], 0);
        let float_decl = rx(&[&cs(r"(?m)^\s*f32\s+"), &e, &cs(r"\s*;")], 0);
        let member = rx(&[&cs(r"(?:\.|->)\s*"), &e, &cs(r"\b")], 0);
        if decl.find_all(body).len() > float_decl.find_all(body).len() || member.search(body, 0).is_some() {
            return Some(false);
        }
        let second = rx(
            &[&cs(r"(?m)^\s*(?:const\s+|volatile\s+|unsigned\s+|signed\s+)*[A-Za-z_]\w*[ \t]+[^;{}\n]*,[^;{}\n]*\b"), &e, &cs(r"\s*(?=[;=,\[])")],
            0,
        );
        if second.search(body, 0).is_some() {
            return Some(false);
        }
    }
    Some(true)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_local_safety.unshadowed" => {
            let names: Vec<Vec<char>> = a[3..].iter().map(|n| text(n)).collect();
            Some(unshadowed(&text(a[0]), int(a[1]), int(a[2]), &names).map_or("ni".into(), b))
        }
        _ => None,
    }
}
