//! raw_address_repairs.py: bounded expression-local high-half corrections supported by raw target addresses.
use super::csource::strip;
use super::integer_repair_support::{edit, integer, view};
use super::mips_addresses::addresses;
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILIES: [&str; 2] = ["raw_address_correction", "raw_address_pair"];
const NUMBER: &str = r"0[xX][0-9A-Fa-f]{8}[uUlL]*";
const AUTO: &str = r"D_[0-9A-Fa-f]{8}";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, arch, asm='', header='')`. `None`: Python reads a number or address field the port does not
/// (an address field over 30 digits, an offset beyond 128 bits): keep the Python.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if arch != Some(&cs("mips")[..]) {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut joined = header.to_vec();
    joined.push('\n');
    joined.extend_from_slice(&source[..part.opening]);
    let body = part.body().to_vec();
    let macros: Vec<Text> = finditer(&re_m(r"^\s*#\s*define\s+(\w+)\("), &joined, 0, joined.len())
        .iter()
        .map(|m| group(&joined, m, 1).to_vec())
        .collect();
    if body.contains(&'#') {
        return Some(vec![]);
    }
    for m in &macros {
        if re(&format!(r"\b{}\s*\(", esc(m))).search(&body, 0).is_some() {
            return Some(vec![]);
        }
    }
    let targets = addresses(asm)?;
    if targets.is_empty() {
        return Some(vec![]);
    }
    let mut declarations = header.to_vec();
    declarations.push('\n');
    declarations.extend_from_slice(&part.clean[..part.opening]);
    let byte_re = re(&format!(r"\bextern\s+(?:char|unsigned char|signed char|[su]8)\s+({AUTO})\s*\[\s*\]\s*;"));
    let byte_arrays: Vec<Text> = finditer(&byte_re, &declarations, 0, declarations.len()).iter().map(|m| group(&declarations, m, 1).to_vec()).collect();
    let scalar_re = re(&format!(r"\bextern\s+((?:volatile\s+)?(?:[su](?:8|16|32)|(?:unsigned\s+|signed\s+)?(?:char|short|int)))\s+({AUTO})\s*;"));
    let mut scalars: Vec<(Text, Text)> = vec![];
    for m in finditer(&scalar_re, &declarations, 0, declarations.len()) {
        let (n, t) = (group(&declarations, &m, 2).to_vec(), group(&declarations, &m, 1).to_vec());
        match scalars.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = t,
            None => scalars.push((n, t)),
        }
    }
    let pattern = re(&format!(
        r"\b({AUTO})\s*([+-])\s*(0[xX][0-9a-fA-F]+|[0-9]+)\b|\b({NUMBER})\b|\b({AUTO})\b"
    ));
    let mut edits: Vec<Edit> = vec![];
    let hexv = |v: i64| format!("0x{v:x}");
    for m in finditer(&pattern, &body, 0, body.len()) {
        let old: i64;
        let mut value_of: Box<dyn Fn(i64) -> Text> = Box::new(|_| vec![]);
        if m[2].is_some() {
            let base = group(&body, &m, 1).to_vec();
            if !byte_arrays.contains(&base) {
                continue;
            }
            let off = integer(group(&body, &m, 3))?;
            let sign: i128 = if group(&body, &m, 2) == ['+'] { 1 } else { -1 };
            let b = i64::from_str_radix(&base[2..].iter().collect::<String>(), 16).unwrap();
            old = ((b as i128 + off * sign) & 0xffff_ffff) as i64;
            value_of = Box::new(move |new| {
                let delta = new - b;
                let mut v = base.clone();
                v.extend(cs(if delta >= 0 { " + " } else { " - " }));
                v.extend(cs(&hexv(delta.abs())));
                v
            });
        } else if m[8].is_some() {
            let lit = group(&body, &m, 4).to_vec();
            old = integer(&lit)? as i64;
            let suffix: Text = lit.iter().rev().take_while(|c| "uUlL".contains(**c)).copied().collect::<Text>().into_iter().rev().collect();
            value_of = Box::new(move |new| {
                let mut v = cs(&hexv(new));
                v.extend_from_slice(&suffix);
                v
            });
        } else {
            let scalar = group(&body, &m, 5).to_vec();
            let Some((_, ty)) = scalars.iter().find(|(k, _)| *k == scalar) else { continue };
            let declared = re(&format!(r"\b(?:int|short|char|[su](?:8|16|32))\s+{}\b", esc(&scalar)));
            if declared.search(&body, 0).is_some() {
                continue;
            }
            old = py_int(&scalar[2..], 16)? as i64;
            let ty = ty.clone();
            value_of = Box::new(move |new| {
                let mut v = cs("(*(");
                v.extend_from_slice(&ty);
                v.extend(cs(" *)"));
                v.extend(cs(&hexv(new)));
                v.push(')');
                v
            });
        }
        if targets.contains(&old) || !(0x8000_0000..0xc000_0000).contains(&old) {
            continue;
        }
        let nearby: Vec<i64> = targets.iter().copied().filter(|t| (t - old).abs() == 65536).collect();
        if nearby.len() != 1 {
            continue;
        }
        let (s, e) = span(&m, 0);
        edits.push((part.opening + 1 + s, part.opening + 1 + e, value_of(nearby[0])));
    }
    edits.truncate(4);
    let mut all: Vec<(Text, Text)> = edits.iter().map(|it| (cs(FAMILIES[0]), edit(source, &[it.clone()]))).collect();
    for i in 0..edits.len() {
        for j in i + 1..edits.len() {
            all.push((cs(FAMILIES[1]), edit(source, &[edits[i].clone(), edits[j].clone()])));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for it in all {
        if !out.contains(&it) {
            out.push(it);
        }
    }
    out.truncate(10);
    let _ = (strip, slice);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "raw_address_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(match variants(&text(a[0]), &text(a[1]), arch.as_deref(), &text(a[3]), &text(a[4])) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
