//! scoped_byte_read_call.py: keep a byte-table address live across a call while preserving both reads.
//! `None` (keep the Python): `asm` is `none` (Python raises in `re.sub`).
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::{cs, escape};
use std::collections::HashSet;

const ID: &str = r"[A-Za-z_]\w*";

pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    if arch != cs("mips").as_slice() { return Some(vec![]); }
    let sp = match find(source, name) { Some(s) => s, None => return Some(vec![]) };
    let clean = blank(source);
    let assembly = delete(&re(r"/\*[^\n]*?\*/", 0), asm);
    let opening = find_ch(&clean, '{', sp.0, sp.1);
    if opening < 0 { return Some(vec![]); }
    let opening = opening as usize;
    let mut with_header = clean.clone();
    with_header.push('\n');
    with_header.extend_from_slice(header);
    let used: HashSet<Text> = re(ID, 0).find_all(&with_header).iter().map(|m| with_header[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let pattern = re(&format!(
        r"\bif\s*\(\s*(?P<first>(?P<table>{ID})\s*\[\s*0\s*\])\s*!=\s*0\s*\)\s*{{\s*(?P<call>{ID}\s*\([^;{{}}]*\)\s*;)\s*if\s*\(\s*(?P<second>(?P=table)\s*\[\s*0\s*\])\s*(?:>=|==|>)\s*\d+[Uu]?\s*\)"), 0);
    for hit in finditer(&pattern, &clean, opening, sp.1) {
        let h0 = hit[0].unwrap();
        let before = rstrip(sl(&clean, opening, h0));
        if !matches!(before.last(), Some(';') | Some('{') | Some('}')) { continue; }
        let table = g(&clean, &hit, 2).to_vec();
        let tb: String = table.iter().collect();
        let mut pre = sl(&clean, 0, sp.0).to_vec();
        pre.push('\n');
        pre.extend_from_slice(header);
        let et = escape(&table).iter().collect::<String>();
        let _ = &tb;
        if re(&format!(r"\bextern\s+u8\s+{et}\s*\[\s*\]\s*;"), 0).search(&pre, 0).is_none() { continue; }
        let mut src_h = source.to_vec();
        src_h.push('\n');
        src_h.extend_from_slice(header);
        if re(&format!(r"(?m)^\s*#\s*define\s+{tb}\b"), 0).search(&src_h, 0).is_some() { continue; }
        let evidence = format!(
            r"\blui\s+(\$s[0-7]),\s*%hi\({tb}\)\s*\n\s*addiu\s+\1,\s*\1,\s*%lo\({tb}\)\s*\n\s*lbu\s+\$\w+,\s*(?:0x0|0)?\(\1\)[^\n]*\n(?:[^\n]*\n){{0,4}}?\s*jal\s+{ID}[^\n]*\n(?:[^\n]*\n){{0,3}}?\s*lbu\s+\$\w+,\s*(?:0x0|0)?\(\1\)");
        if re(&evidence, 0).search(&assembly, 0).is_none() { continue; }
        let mut pointer = cs("__repair_byte_table");
        while used.contains(&pointer) { pointer.push('_'); }
        let (a, b) = span(&hit, 1);
        let (c, d) = span(&hit, 3);
        let (e, f) = span(&hit, 4);
        let line = rfind_ch(source, '\n', 0, h0);
        let rest = from(source, (line + 1) as usize);
        let n = rest.iter().take_while(|&&ch| py_ws_not_nl(ch)).count();
        let indent = &rest[..n];
        let p0 = cat(&[&pointer, &cs("[0]")]);
        let tail = cat(&[sl(source, h0, a), &p0, sl(source, b, c), &cs("do { "), sl(source, c, d), &cs(" } while (0);"), sl(source, d, e), &p0, from(source, f)]);
        let out = cat(&[sl(source, 0, opening + 1), &cs("\n    u8 *"), &pointer, &cs(";"), sl(source, opening + 1, h0), &cs("do { "), &pointer, &cs(" = "), &table,
            &cs("; } while (0);\n"), indent, &tail]);
        return Some(vec![(cs("scoped_byte_read_call"), out)]);
    }
    Some(vec![])
}

fn py_ws_not_nl(c: char) -> bool {
    c != '\n' && crate::scan::py_isspace(c)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scoped_byte_read_call.variants" => {
            if a[3] == "none" || a[1] == "none" || a[2] == "none" { return Some("ni".into()); }
            let header = if a.len() > 4 { text(a[4]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &header).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
