//! mmio_repairs.py: explicit lvalues for named volatile hardware registers.
use super::csource::{blank, find};
use super::{cs, escape, rx};

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Vec<char> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => t[a..b].to_vec(), _ => vec![] }
}
fn st(v: &[char]) -> String { v.iter().collect() }

fn hex(v: &[char]) -> u64 { u64::from_str_radix(&st(&v[2..]), 16).unwrap() }

fn literal_variants(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Vec<char>> {
    let re = rx(&[&cs(r"\*\s*\(\s*(?P<type>(?:unsigned\s+)?(?:char|short|int)|[su](?:8|16|32))\s*\*\s*\)\s*(?P<addr>0x[ABab][0-9A-Fa-f]{7})\b")], 0);
    let hay = &clean[..end];
    let mut hits = vec![];
    let mut pos = opening;
    while let Some(m) = re.search(hay, pos) {
        pos = m[1].unwrap();
        let addr = hex(&grp(hay, &m, 2));
        if (0xA0000000..0xC0000000).contains(&addr) { hits.push(m); }
    }
    let mut out: Vec<Vec<char>> = vec![];
    for flip in [false, true] {
        let mut text = source.to_vec();
        for m in hits.iter().rev() {
            let ty = grp(hay, m, 1);
            let words: Vec<String> = ty.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).map(|w| st(w)).collect();
            let mut typ = words.join(" ");
            if flip {
                typ = match typ.as_str() {
                    "s8" => "u8", "u8" => "s8", "s16" => "u16", "u16" => "s16", "s32" => "u32", "u32" => "s32", o => o,
                }.to_string();
            }
            let rep = cs(&format!("*(volatile {typ} *){}", st(&grp(hay, m, 2))));
            text.splice(m[0].unwrap()..m[1].unwrap(), rep);
        }
        if !hits.is_empty() && !out.contains(&text) { out.push(text); }
    }
    out
}

/// `arch` is `None` when the caller passes none (anything but "mips" answers `[]`).
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>) -> Vec<Vec<char>> {
    if arch != Some(&cs("mips")[..]) { return vec![]; }
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let opening = match clean[span.0..span.1].iter().position(|c| *c == '{') { Some(p) => span.0 + p, None => return vec![] };
    if clean[opening..span.1].contains(&'#') { return vec![]; }
    let literal = literal_variants(source, &clean, opening, span.1);
    let decl = rx(&[&cs(r"\bextern\s+(?P<type>vu(?:8|16|32)|volatile\s+(?:unsigned\s+)?(?:char|short|int))\s+(?P<name>D_(?P<addr>[ABab][0-9A-Fa-f]{7}))\s*;")], 0);
    let before = &clean[..opening];
    let mut out: Vec<Vec<char>> = vec![];
    for m in decl.find_all(before) {
        let addr = u64::from_str_radix(&st(&grp(before, &m, 3)), 16).unwrap();
        if !(0xA0000000..0xC0000000).contains(&addr) { continue; }
        let ty = grp(before, &m, 1);
        let typ = match st(&ty).as_str() {
            "vu8" => "volatile unsigned char".to_string(),
            "vu16" => "volatile unsigned short".to_string(),
            "vu32" => "volatile unsigned int".to_string(),
            o => o.to_string(),
        };
        let mut body: Vec<char> = source[opening..span.1].to_vec();
        let nm = grp(before, &m, 2);
        let re = rx(&[&cs(r"(?<![\w&])\b"), &escape(&nm), &cs(r"\b(?=\s*=(?!=))")], 0);
        let matches = re.find_all(&clean[opening..span.1]);
        if matches.is_empty() { continue; }
        for h in matches.iter().rev() {
            body.splice(h[0].unwrap()..h[1].unwrap(), cs(&format!("*({typ} *)0x{addr:08X}")));
        }
        let mut t = source[..opening].to_vec();
        t.extend(body);
        t.extend_from_slice(&source[span.1..]);
        out.push(t);
        if out.len() >= 4 { break; }
    }
    out.extend(literal);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mmio_repairs.variants" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(list(&variants(&text(a[0]), &text(a[1]), arch.as_deref()), |t| s(t)))
        }
        _ => None,
    }
}
