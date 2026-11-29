//! shared_fp_return_repairs.py: route a shared 0/1 comparison return directly to two constant exits.
//! Complete for every `str` argument; `dispatch` answers `ni` for anything else.
use super::csource::strip;
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, Edit};
use super::residual_source_repairs::part_for;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "shared_fp_return";

/// `_comparison(expr)`.
fn comparison(expr: &[char]) -> bool {
    let mut e = strip(expr).to_vec();
    while e.first() == Some(&'(') && close_paren(&e, 0) == Some(e.len()) {
        e = strip(&e[1..e.len() - 1]).to_vec();
    }
    let (mut depth, mut outer) = (0i64, vec![]);
    for &c in &e {
        if c == '(' || c == '[' { depth += 1; }
        else if c == ')' || c == ']' { depth -= 1; }
        else if depth == 0 { outer.push(c); }
    }
    re(r"[?,|&^]|(?<![<>])=").search(&outer, 0).is_none()
        && finditer(&re(r"(?<![<>])(?:<=|>=|<|>)(?![<>])"), &outer, 0, outer.len()).len() == 1
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = part_for(source, name, header) else { return vec![] };
    let Some(closing) = close(&part.clean, part.opening, '{', '}').filter(|&c| c != 0) else { return vec![] };
    let start = part.opening + 1;
    let body = slice(&part.clean, start, closing.saturating_sub(1)).to_vec();
    let end_re = re_m(&format!(
        r"^\s*(?P<label>{IDENT})\s*:\s*return\s*\(?\s*(?P<flag>{IDENT})\s*\)?\s*\?\s*\(?\s*1\s*\)?\s*:\s*\(?\s*0\s*\)?\s*;\s*$"
    ));
    let Some(end) = end_re.search(&body, 0) else { return vec![] };
    let label: Text = group(&body, &end, 1).to_vec();
    let flag: Text = group(&body, &end, 2).to_vec();
    let (yes, no) = ("__repair_fp_yes", "__repair_fp_no");
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let macros: Vec<Text> = finditer(&re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b")), &both, 0, both.len())
        .iter().map(|m| group(&both, m, 1).to_vec()).collect();
    let reserved = ["if", "goto", "else", "return", "s32", "int"];
    let flag_s: String = flag.iter().collect();
    let label_s: String = label.iter().collect();
    if macros.iter().any(|m| { let s: String = m.iter().collect(); s == flag_s || s == label_s || reserved.contains(&s.as_str()) })
        || [yes, no].iter().any(|w| re(&format!(r"\b{w}\b")).search(&both, 0).is_some()) {
        return vec![];
    }
    let fe: String = escape(&flag).iter().collect();
    let le: String = escape(&label).iter().collect();
    let _ = &le;
    let declaration = finditer(&re_m(&format!(r"^[ \t]*(?:s32|int)\s+{flag_s}\s*;")), &body, 0, body.len());
    if declaration.len() != 1 { return vec![]; }
    let before = slice(&body, 0, end[0].unwrap());
    let pattern = re(&format!(r"(?<=[;{{}}])\s*\b{flag_s}\s*=\s*(?P<expr>[^;{{}}]+);(?P<jump>\s*goto\s+{label_s}\s*;)?"));
    let sites = finditer(&pattern, before, 0, before.len());
    if !(2..=6).contains(&sites.len()) || !sites[..sites.len() - 1].iter().all(|s| s[4].is_some()) { return vec![]; }
    let lastsite = &sites[sites.len() - 1];
    if lastsite[4].is_some() || !strip(slice_from(before, lastsite[1].unwrap())).is_empty() { return vec![]; }
    if re(&format!(r"\b{flag_s}\b")).find_all(&body).len() != sites.len() + 2
        || re(&format!(r"\b{label_s}\b")).find_all(&body).len() != sites.len() { return vec![]; }
    if sites.iter().any(|s| !comparison(group(before, s, 1))) { return vec![]; }
    let _ = fe;
    let mut edits: Vec<Edit> = vec![(start + declaration[0][0].unwrap(), start + declaration[0][1].unwrap(), vec![])];
    for site in &sites {
        let (a, b) = (site[2].unwrap(), site[3].unwrap());
        let expr: String = slice(source, start + a, start + b).iter().collect();
        edits.push((start + site[0].unwrap(), start + site[1].unwrap(), cs(&format!("\n    if ({expr}) goto {yes}; else goto {no};"))));
    }
    edits.push((start + end[0].unwrap(), start + end[1].unwrap(), cs(&format!("\n{no}: return 0;\n{yes}: return 1;\n"))));
    vec![(FAMILY.to_string(), edit(source, &edits))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "shared_fp_return_repairs.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            Some(list(&variants(&source, &fname, &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
