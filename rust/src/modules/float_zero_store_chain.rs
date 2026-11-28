//! float_zero_store_chain.py: three consecutive `M2C_FIELD(b, f32 *, off) = 0.0f;` stores chained into one assignment when
//! the target stores one float zero three times. `variants` is `None` when Python raises (`int(x, 0)` on a decimal with a
//! leading zero, the usual `ValueError`): keep the Python.
use super::csource::splitlines;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::wave3_m_util::int0;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "float_zero_store_chain";
const FIELD: &str = r"M2C_FIELD\(\s*([A-Za-z_]\w*)\s*,\s*f32\s*\*\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)";

fn macro_re() -> crate::pyre::Regex {
    re_m(r"^\s*#\s*define\s+M2C_FIELD\(expr,\s*type_ptr,\s*offset\)\s*\(\*\(type_ptr\)\(\(s8\s*\*\)\(expr\)\s*\+\s*\(offset\)\)\)[ \t]*$")
}
use super::pattern_repairs::re_m;

/// `variants(source, name, asm, header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if macro_re().search(&both, 0).is_none() { return Some(vec![]); }
    let lines = splitlines(asm);
    let asm_store = re(r"\bswc1\s+\$(\w+)\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\(\$(\w+)\)");
    let mut target: Vec<Vec<u128>> = vec![];
    for i in 0..lines.len().saturating_sub(2) {
        let stores: Vec<_> = lines[i..i + 3].iter().map(|l| asm_store.search(l, 0).map(|m| (m, *l))).collect();
        if stores.iter().any(|s| s.is_none()) { continue; }
        let stores: Vec<_> = stores.into_iter().map(|s| s.unwrap()).collect();
        let key = |k: usize| (group(stores[k].1, &stores[k].0, 1).to_vec(), group(stores[k].1, &stores[k].0, 3).to_vec());
        if key(1) != key(0) || key(2) != key(0) { continue; }
        let reg = group(stores[0].1, &stores[0].0, 1);
        let mtc = re(&format!(r"\bmtc1\s+\$zero\s*,\s*\${}\b", escape(reg).iter().collect::<String>()));
        if !lines[i.saturating_sub(3)..i].iter().any(|l| mtc.search(l, 0).is_some()) { continue; }
        let mut offs = vec![];
        for s in &stores {
            match int0(group(s.1, &s.0, 2)) { Ok(Some(v)) => offs.push(v), _ => return None }
        }
        target.push(offs);
    }
    let store = re(&format!(r"({FIELD})\s*=\s*0(?:\.0*)?[fF]\s*;"));
    let ws = re(r"\s*");
    let clean = &part.clean;
    let mut out = vec![];
    for first in finditer(&store, clean, part.opening, part.end) {
        let mut matches = vec![first];
        for _ in 0..2 {
            let last_end = matches.last().unwrap()[1].unwrap();
            let at = ws.match_at(slice(clean, last_end, clean.len()), 0).unwrap()[1].unwrap() + last_end;
            match store.match_at(clean, at) { Some(m) => matches.push(m), None => break }
        }
        if matches.len() != 3 { continue; }
        let base = |m: &Vec<Option<usize>>| group(clean, m, 2).to_vec();
        if base(&matches[1]) != base(&matches[0]) || base(&matches[2]) != base(&matches[0]) { continue; }
        if matches.windows(2).any(|w| !super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(slice(source, w[0][1].unwrap(), w[1][0].unwrap()))).is_empty()) { continue; }
        let mut offsets = vec![];
        for m in &matches {
            match int0(group(clean, m, 3)) { Ok(Some(v)) => offsets.push(v), _ => return None }
        }
        if offsets[0] == offsets[1] || offsets[0] == offsets[2] || offsets[1] == offsets[2] || !target.contains(&offsets) { continue; }
        let mut chain: Text = vec![];
        for (k, m) in matches.iter().rev().enumerate() {
            if k > 0 { chain.extend(cs(" = ")); }
            let (a, b) = span(m, 1);
            chain.extend_from_slice(&source[a..b]);
        }
        chain.extend(cs(" = 0.0f;"));
        let mut text = source[..first_start(&matches)].to_vec();
        text.extend(chain);
        text.extend_from_slice(&source[matches[2][1].unwrap()..]);
        out.push((cs(FAMILY), text));
    }
    out.truncate(24);
    Some(out)
}
fn first_start(m: &[Vec<Option<usize>>]) -> usize { m[0][0].unwrap() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_zero_store_chain.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
