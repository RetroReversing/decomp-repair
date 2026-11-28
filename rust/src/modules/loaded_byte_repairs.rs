//! loaded_byte_repairs.py: ordinary byte-array compound updates staged through a same-type scalar.
use super::csource::blank;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{finditer, py_int, re, re_m, rstrip, slice};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "loaded_byte_compound";
const BYTE: &str = r"(?:u8|unsigned\s+char)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `declarators(text, name)`: the start of the `name` group of each declarator of `name`.
pub fn declarators(text: &[char], name: &[char]) -> Vec<usize> {
    re(&format!(r"\b{IDENT}(?:\s+\**\s*|\s*\*+\s*)({})\s*(?=[;=,)\[])", st(&escape(name))))
        .find_all(text)
        .iter()
        .map(|m| m[2].unwrap())
        .collect()
}

/// `complex_declarator(text, name)`: whether the pattern finds one.
pub fn complex_declarator(text: &[char], name: &[char]) -> bool {
    let n = st(&escape(name));
    re(&format!(
        r"\(\s*\**\s*(?:(?:const|volatile|restrict)\s+)*{n}\s*\)\s*(?=[;=(,\[])|,\s*\**\s*{n}\s*(?=[;=)\[])"
    ))
    .search(text, 0)
    .is_some()
}

fn nows(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

/// `variants(source, name, header='', arch=None)`. `None`: a case Python would raise on (no cell load in a right side).
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = part.body();
    if body.contains(&'#') || re(r"\b(?:volatile|_Atomic|asm|__asm__|typeof|__typeof__)\b").search(body, 0).is_some() {
        return Some(vec![]);
    }
    let mut joined = slice(source, 0, part.opening).to_vec();
    joined.push('\n');
    joined.extend_from_slice(header);
    let context = blank(&joined);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&context)
        .iter()
        .map(|m| grp(&context, m, 1).unwrap().to_vec())
        .collect();
    let mut with_body = context.clone();
    with_body.push('\n');
    with_body.extend_from_slice(body);
    // dict: root -> spelling (first insertion keeps its place)
    let mut arrays: Vec<(Text, Text)> = vec![];
    for d in re(&format!(r"\bextern\s+({BYTE})\s+({IDENT})\s*\[\s*[0-9]*\s*\]\s*;")).find_all(&context) {
        let root = grp(&context, &d, 2).unwrap().to_vec();
        let spelling = grp(&context, &d, 1).unwrap().to_vec();
        if scalar(&spelling, &context, arch, &[]) != Some((8, false)) {
            continue;
        }
        if declarators(&context, &root).len() != 1 || !declarators(body, &root).is_empty() || complex_declarator(&with_body, &root) {
            continue;
        }
        match arrays.iter_mut().find(|a| a.0 == root) {
            Some(a) => a.1 = spelling,
            None => arrays.push((root, spelling)),
        }
    }
    let clean = &part.clean;
    let mut indices: BTreeSet<Text> = BTreeSet::new();
    for d in locals_for(&part) {
        let index = d.name(&part).to_vec();
        let declarations = declarators(slice(clean, part.opening + 1, part.end), &index);
        let upto = slice(clean, part.opening + 1, d.start);
        if scalar(d.type_(&part), &context, arch, &[]).is_some()
            && declarations.len() == 1
            && declarations[0] + part.opening + 1 == d.name_span.0
            && declarators(&context, &index).is_empty()
            && !complex_declarator(&with_body, &index)
            && upto.iter().filter(|&&c| c == '{').count() == upto.iter().filter(|&&c| c == '}').count()
        {
            indices.insert(index);
        }
    }
    let mut token = "__repair_loaded_byte".to_string();
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    while re(&format!(r"\b{token}\b")).search(&both, 0).is_some() {
        token.push('_');
    }
    let cell = format!(r"{IDENT}\s*\[\s*(?:{IDENT}|[0-9]+)\s*\]");
    let pattern = re(&format!(r"(({IDENT})\s*\[\s*({IDENT})\s*\])\s*\+=\s*([^;{{}}]+);"));
    let ident = re(IDENT);
    struct Hit {
        start: usize,
        end: usize,
        replacement: Text,
        spelling: Text,
    }
    let mut hits: Vec<Hit> = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let root = grp(clean, &m, 2).unwrap();
        let index = grp(clean, &m, 3).unwrap();
        let Some(array) = arrays.iter().find(|a| a.0 == root) else { continue };
        if !indices.contains(index) {
            continue;
        }
        if let Some(&last) = rstrip(slice(clean, 0, m[0].unwrap())).last() {
            if !";{}".contains(last) {
                continue;
            }
        }
        let lhs = nows(grp(clean, &m, 1).unwrap());
        let rhs = nows(grp(clean, &m, 4).unwrap());
        let whole = &clean[m[0].unwrap()..m[1].unwrap()];
        if ident.find_all(whole).iter().any(|i| macros.contains(&whole[i[0].unwrap()..i[1].unwrap()])) {
            continue;
        }
        let le = st(&escape(&lhs));
        let shift = fullmatch(&[&cs(&format!(r"{le}>>(\d+)"))], 0, &rhs);
        let product = fullmatch(&[&cs(&format!(r"\({le}\*({cell})\)/(\d+)"))], 0, &rhs);
        if let Some(sh) = shift {
            let v = py_int(grp(&rhs, &sh, 1).unwrap(), 10);
            if !matches!(v, Some(v) if 0 < v && v < 8) {
                continue;
            }
        } else if let Some(pr) = product {
            let cellt = grp(&rhs, &pr, 1).unwrap();
            let factor_m = re(IDENT).match_at(cellt, 0).unwrap();
            let factor = &cellt[..factor_m[1].unwrap()];
            let div = py_int(grp(&rhs, &pr, 2).unwrap(), 10);
            if !arrays.iter().any(|a| a.0 == factor) || !matches!(div, Some(v) if 0 < v && v <= 2147483647) {
                continue;
            }
            let lb = cellt.iter().position(|&c| c == '[').unwrap();
            let rb = cellt.iter().rposition(|&c| c == ']').unwrap();
            let factor_index = &cellt[lb + 1..rb];
            if !factor_index.first().map_or(false, |c| c.is_ascii_digit()) && !indices.contains(factor_index) {
                continue;
            }
        } else {
            continue;
        }
        let (ls, le_) = (m[2].unwrap(), m[3].unwrap());
        let original_lhs = slice(source, ls, le_);
        let (rs, re_) = (m[8].unwrap(), m[9].unwrap());
        let original_rhs = slice(source, rs, re_);
        let cell_re = re(&format!(r"{}\s*\[\s*{}\s*\]", st(&escape(root)), st(&escape(index))));
        let rhs_clean = slice(clean, rs, re_);
        let load = cell_re.search(rhs_clean, 0)?;
        let mut expression = slice(original_rhs, 0, load[0].unwrap()).to_vec();
        expression.extend(cs(&token));
        expression.extend_from_slice(&original_rhs[load[1].unwrap().min(original_rhs.len())..]);
        let (ol, ex) = (st(original_lhs), st(&expression));
        let replacement = cs(&format!("{token} = {ol}; {token} += {ex}; {ol} = {token};"));
        hits.push(Hit { start: m[0].unwrap(), end: m[1].unwrap(), replacement, spelling: array.1.clone() });
    }
    hits.truncate(4);
    let mut groups: Vec<Vec<&Hit>> = vec![];
    for i in 0..hits.len() {
        for j in i + 1..hits.len() {
            groups.push(vec![&hits[i], &hits[j]]);
        }
    }
    groups.extend(hits.iter().map(|h| vec![h]));
    let mut result = vec![];
    for group in groups.into_iter().take(10) {
        if group.iter().any(|h| h.spelling != group[0].spelling) {
            continue;
        }
        let mut edits: Vec<super::pattern_repairs::Edit> = group.iter().map(|h| (h.start, h.end, h.replacement.clone())).collect();
        let mut decl = cs("\n");
        decl.extend_from_slice(&group[0].spelling);
        decl.push(' ');
        decl.extend(cs(&token));
        decl.extend(cs(";\n"));
        edits.push((part.opening + 1, part.opening + 1, decl));
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    match name {
        "loaded_byte_repairs.variants" => {
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            Some(answer(variants(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref())))
        }
        "loaded_byte_repairs.declarators" => Some(list(&declarators(&text(a[0]), &text(a[1])), |x| x.to_string())),
        _ => None,
    }
}
