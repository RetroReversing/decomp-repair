//! record_row_member.py: `*(T *)((char *)(base + i * S) + off)` written as a member of a record array in the owner `base` points to.
//! Python raises (`int('010', 0)`, an offset beyond 2**100 whose arithmetic this twin does not carry) answer `ni`.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;
use crate::pyre::DOTALL;

const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const SIZES: [(&str, i128); 7] = [("u8", 1), ("s8", 1), ("u16", 2), ("s16", 2), ("u32", 4), ("s32", 4), ("f32", 4)];

fn size_of(t: &[char]) -> i128 {
    SIZES.iter().find(|(n, _)| cs(n).as_slice() == t).unwrap().1
}

/// `_python_expression_end`: one past the `)` that closes the balanced expression at `start`.
fn expression_end(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..text.len() {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        if depth == 0 { return Some(i + 1); }
    }
    None
}

struct Site { start: usize, end: usize, t: Text, b: Text, e: Text, s: i128, o: i128 }

/// `_sites(source, name)`; `None` when Python raises.
fn sites(source: &[char], name: &[char]) -> Option<Vec<Site>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let types: Vec<&str> = SIZES.iter().map(|(n, _)| *n).collect();
    let head = re(&format!(r"\*\s*\(\s*\(\s*(?P<t>{})\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*\(\s*(?P<b>{IDENT})\s*\+\s*(?=\()", types.join("|")), 0);
    let inner = re(r"(?:\(\s*(?P<e>.+?)\s*\*\s*(?P<s>\d+)\s*\))\Z", DOTALL);
    let tail = re(r"\s*\)\s*\)\s*\+\s*(?P<o>0[xX][0-9a-fA-F]+|\d+)\s*\)\s*\)", 0);
    let mut out = vec![];
    for hit in finditer(&head, &clean, sp.0, sp.1) {
        let product = hit[1].unwrap();
        let Some(stop) = expression_end(&clean, product) else { continue };
        let Some(m) = inner.match_at(sl(source, product, stop), 0) else { continue };
        let piece = sl(source, product, stop);
        let s_text = g(piece, &m, 2);
        // a size that is not one of these never survives (a long digit string is read as huge)
        let s: i128 = s_text.iter().collect::<String>().parse().unwrap_or(i128::MAX);
        if ![2, 4, 8, 16, 32, 64].contains(&s) { continue; }
        let Some(tl) = tail.match_at(&clean, stop) else { continue };
        let o = int0(g(&clean, &tl, 1))?;
        if o > 1u128 << 100 { return None; }
        out.push(Site { start: hit[0].unwrap(), end: tl[1].unwrap(), t: g(&clean, &hit, 1).to_vec(), b: g(&clean, &hit, 2).to_vec(),
                        e: strip(g(piece, &m, 1)).to_vec(), s, o: o as i128 });
    }
    Some(out)
}

fn hex(v: i128) -> Text { cs(&format!("{:X}", v)) }

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    if find(source, name).is_none() { return Some(vec![]); }
    let mut keys: Vec<(Text, i128)> = vec![];
    let mut groups: Vec<Vec<Site>> = vec![];
    for site in sites(source, name)? {
        let key = (site.b.clone(), site.s);
        match keys.iter().position(|k| *k == key) {
            Some(i) => groups[i].push(site),
            None => { keys.push(key); groups.push(vec![site]); }
        }
    }
    let mut out = vec![];
    for ((base, size), sites) in keys.iter().zip(&groups) {
        let size = *size;
        let low = sites.iter().map(|s| s.o).min().unwrap();
        let high = sites.iter().map(|s| s.o + size_of(&s.t)).max().unwrap();
        if high - low > size { continue; }
        let widest = sites.iter().map(|s| size_of(&s.t)).max().unwrap();
        let mut first = high - size;
        first += (-first).rem_euclid(widest);
        if first > low || first < 0 { continue; }
        let mut fields: Vec<(i128, Text)> = vec![];
        let mut clash = false;
        for s in sites {
            let at = s.o - first;
            let sz = size_of(&s.t);
            if let Some((_, t)) = fields.iter().find(|(o, _)| *o == at) {
                if *t != s.t { clash = true; }
            }
            if fields.iter().any(|(o, t)| *o != at && *o < at + sz && at < *o + size_of(t)) { clash = true; }
            match fields.iter().position(|(o, _)| *o == at) {
                Some(i) => fields[i].1 = s.t.clone(),
                None => fields.push((at, s.t.clone())),
            }
        }
        if clash { continue; }
        let b: String = base.iter().collect();
        let (record, owner) = (format!("Row{size}_{b}"), format!("Rows{size}_{b}"));
        fields.sort_by_key(|f| f.0);
        let (mut lines, mut at) = (vec![], 0i128);
        for (offset, t) in &fields {
            if *offset > at { lines.push(format!("  u8 pad{:X}[0x{:X}];", at, offset - at)); }
            lines.push(format!("  {} f{:X};", t.iter().collect::<String>(), offset));
            at = offset + size_of(t);
        }
        if at < size { lines.push(format!("  u8 pad{:X}[0x{:X}];", at, size - at)); }
        let typedefs = cs(&format!("typedef struct\n{{\n{}\n}} {record};\ntypedef struct\n{{\n  u8 head[0x{:X}];\n  {record} rec[1];\n}} {owner};\n", lines.join("\n"), first));
        let mut child = source.to_vec();
        let mut order: Vec<&Site> = sites.iter().collect();
        order.sort_by_key(|s| std::cmp::Reverse(s.start));
        for s in order {
            let repl = cat(&[&cs(&format!("(({owner} *) ")), base, &cs(")->rec["), &s.e, &cs("].f"), &hex(s.o - first)]);
            child = cat(&[sl(&child, 0, s.start), &repl, from(&child, s.end)]);
        }
        let start = find(&child, name)?.0;
        let line = (rfind_ch(&child, '\n', 0, start) + 1) as usize;
        out.push((cs("record_row_member"), cat(&[sl(&child, 0, line), &typedefs, from(&child, line)])));
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "record_row_member.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
