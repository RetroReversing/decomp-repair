//! measured_kmc_masked_rank_counter.py: try byte storage for a bounded rank counter returned modulo 256.
//! Domain: `rows` are (marker, target, candidate) triples of str; a non-ASCII hexadecimal digit in a row's integer makes
//! `variants` answer `None` (keep the Python), as `mips::normalized_integer_lines` does.
use super::csource::sub;
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, re, Edit};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn count(pattern: &str, t: &[char]) -> usize {
    re(pattern).find_all(t).len()
}

/// `variants(source, name, header, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let _ = name;
    let mut changed: Vec<(Text, Text)> = vec![];
    for (marker, left, right) in rows {
        if marker != &[' '] {
            let n = normalized_integer_lines(&[left.clone(), right.clone()])?;
            changed.push((n[0].clone(), n[1].clone()));
        }
    }
    let none = Some(vec![]);
    if !changed.iter().any(|(l, r)| l.starts_with(&cs("bnel $v0, $zero, ")) && r == &cs("subu $a2, $a2, $v0")) {
        return none;
    }
    if !changed.contains(&(cs("addiu $a2, $a2, -1"), vec![])) {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return none;
    }
    let body = part.body().to_vec();
    let returned = finditer(&re(&format!(r"\breturn\s*\(\s*(?P<count>{IDENT})\s*-\s*1\s*\)\s*&\s*0[xX][fF][fF]\s*;")), &body, 0, body.len());
    let loops = finditer(&re(&format!(r"\bwhile\s*\(\s*\(\s*u32\s*\)\s*\(\s*(?P<index>{IDENT})\s*&\s*0[xX][fF][fF]\s*\)\s*<\s*4[uU]?\s*\)")), &body, 0, body.len());
    if returned.len() != 1 || loops.len() != 1 {
        return none;
    }
    let counter_name = grp(&body, &returned[0], 1).unwrap().to_vec();
    let index_name = grp(&body, &loops[0], 1).unwrap().to_vec();
    let mut outside = header.to_vec();
    outside.push('\n');
    outside.extend_from_slice(&part.clean[..part.opening]);
    if counter_name == index_name || re(&format!(r"\b{}\b", counter_name.iter().collect::<String>())).search(&outside, 0).is_some() {
        return none;
    }
    let counter: String = escape(&counter_name).iter().collect();
    let decls = finditer(&re(&format!(r"\bs32\s+{counter}\s*;")), &body, 0, body.len());
    if decls.len() != 1
        || count(&format!(r"\b{counter}\b"), &body) != 4
        || count(&format!(r"\b{counter}\s*=\s*4\s*;"), &body) != 1
        || count(&format!(r"\b{counter}\s*-=\s*1\s*;"), &body) != 1
    {
        return none;
    }
    let idx: String = escape(&index_name).iter().collect();
    let mut with_header = part.clean.clone();
    with_header.push('\n');
    with_header.extend_from_slice(header);
    let stripped = sub(&re(&format!(r"\b{idx}\s*(?:=\s*0|\+=\s*1)\s*;")), &body, &[]);
    if re(&format!(r"(?:&|\+\+|--)\s*{idx}\b")).search(&body, 0).is_some()
        || re(&format!(r"(?m)^\s*#\s*define\s+{idx}\b")).search(&with_header, 0).is_some()
        || count(&format!(r"\b{idx}\s*=\s*0\s*;"), &body) != 1
        || count(&format!(r"\b{idx}\s*\+=\s*1\s*;"), &body) != 1
        || re(&format!(r"\b{idx}\s*(?:=(?!=)|\+=|-=|\+\+|--)")).search(&stripped, 0).is_some()
    {
        return none;
    }
    let start = part.opening + 1 + decls[0][0].unwrap();
    let edits: Vec<Edit> = vec![(start, start + 3, cs("u8"))];
    Some(vec![(cs("measured_masked_rank_counter"), edit(source, &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_masked_rank_counter.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
