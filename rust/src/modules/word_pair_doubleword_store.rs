//! word_pair_doubleword_store.py: two adjacent word stores of the same constant at K and K + 4 (K a multiple of 8) as one `s64` store.
//! `None` (keep the Python): Python raises (`int('010', 0)`) or a number does not fit 128 bits.
use super::{cs, rx};
use crate::pyre::{DOTALL, MULTILINE};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;

const BASE: &str = r"[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*)*";
const WORD: &str = r"(?:s32|u32|M2C_UNK|M2C_UNK32|int|unsigned int|unsigned)";
const NUM: &str = r"0[xX][0-9A-Fa-f]+|\d+";

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn blank(t: &[char]) -> Vec<char> {
    t.iter().map(|&c| if c == '\n' { c } else { ' ' }).collect()
}

fn sub_blank(text: &[char], re: &crate::pyre::Regex) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(text) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[at..a]);
        out.extend(blank(&text[a..b]));
        at = b;
    }
    out.extend_from_slice(&text[at..]);
    out
}

fn mask(source: &[char]) -> Text {
    let text = sub_blank(source, &rx(&[&cs(r"/\*.*?\*/|//[^\n]*")], DOTALL));
    sub_blank(&text, &rx(&[&cs(r"^[ \t]*#(?:[^\n\\]|\\\n)*")], MULTILINE))
}

/// `int(s, 0)` of a `0[xX]hex+ | \d+` text (with an optional leading `-`); None: Python raises or 128 bits overflow.
fn int0(s: &[char]) -> Option<i128> {
    let st: String = s.iter().collect();
    let (neg, body) = match st.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, st.as_str()),
    };
    let v: i128 = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

type Atom = (usize, usize, &'static str, Text, i128, i128);

fn atoms(text: &[char]) -> Option<Vec<Atom>> {
    let c = |parts: &[&str]| -> crate::pyre::Regex {
        let v: Vec<Vec<char>> = parts.iter().map(|p| cs(p)).collect();
        rx(&v.iter().map(|x| &x[..]).collect::<Vec<_>>(), 0)
    };
    let konst = format!("(?:{NUM})");
    let pats: Vec<(&'static str, crate::pyre::Regex)> = vec![
        ("field", c(&[&format!(r"M2C_FIELD\(\s*({BASE})\s*,\s*{WORD}\s*\*\s*,\s*({NUM})\s*\)\s*=\s*({konst})\s*;")])),
        ("plus", c(&[&format!(r"\*\s*\(\s*{WORD}\s*\*\s*\)\s*\(\s*({BASE})\s*\+\s*({NUM})\s*\)\s*=\s*({konst})\s*;")])),
        ("deref", c(&[&format!(r"\*\s*\(\s*{WORD}\s*\*\s*\)\s*({BASE})\s*=\s*({konst})\s*;")])),
        ("index", c(&[&format!(r"\(\s*\(\s*{WORD}\s*\*\s*\)\s*({BASE})\s*\)\s*\[\s*({NUM})\s*\]\s*=\s*({konst})\s*;")])),
    ];
    let mut found: Vec<Atom> = vec![];
    for (kind, re) in &pats {
        for m in re.find_all(text) {
            let base = grp(text, &m, 1).to_vec();
            let (offset, cst) = if *kind == "deref" {
                (0, int0(grp(text, &m, 2))?)
            } else {
                let o = int0(grp(text, &m, 2))?;
                let o = if *kind == "index" { o.checked_mul(4)? } else { o };
                (o, int0(grp(text, &m, 3))?)
            };
            found.push((m[0].unwrap(), m[1].unwrap(), kind, base, offset, cst));
        }
    }
    found.sort();
    Some(found)
}

fn split_pair(asm: &[char]) -> Option<bool> {
    let re = rx(&[&cs(r"\bsw\s+\$(\w+)\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))?\(\s*\$(\w+)\s*\)")], 0);
    let mut seen: Vec<(Text, Vec<(i128, Text)>)> = vec![];
    for m in re.find_all(asm) {
        let reg = grp(asm, &m, 1);
        let base = grp(asm, &m, 3).to_vec();
        let zero = reg == ['z', 'e', 'r', 'o'] || reg == ['0'];
        if !zero {
            let off = match (m[4], m[5]) {
                (Some(a), Some(b)) if b > a => int0(&asm[a..b])?,
                _ => 0,
            };
            let row = (off, reg.to_vec());
            match seen.iter_mut().find(|(b, _)| *b == base) {
                Some((_, rows)) => rows.push(row),
                None => seen.push((base, vec![row])),
            }
        }
    }
    Some(seen.iter().any(|(_, rows)| rows.iter().any(|(a, ra)| rows.iter().any(|(b, rb)| *b == a + 4 && rb != ra))))
}

fn symbol_atoms(text: &[char]) -> Option<Vec<(usize, usize, Text, i128, i128)>> {
    let re = rx(&[&cs(&format!(r"(?:\A|(?<=[;{{}}]))\s*(D_[0-9A-F]{{8}})\s*=\s*({NUM})\s*;"))], 0);
    let mut out = vec![];
    for m in re.find_all(text) {
        let sym = grp(text, &m, 1).to_vec();
        let hex_str: String = sym[2..].iter().collect();
        let addr = i128::from_str_radix(&hex_str, 16).ok()?;
        let cst = int0(grp(text, &m, 2))?;
        out.push((m[2].unwrap(), m[1].unwrap(), sym, addr, cst));
    }
    Some(out)
}

fn split_symbols(asm: &[char], first: &[char], second: &[char]) -> bool {
    let re = rx(&[&cs(r"\bsw\s+\$(\w+)\s*,\s*%lo\(\s*(D_[0-9A-F]{8})\s*\)")], 0);
    let mut low: HashSet<Text> = HashSet::new();
    let mut high: HashSet<Text> = HashSet::new();
    for m in re.find_all(asm) {
        let reg = grp(asm, &m, 1).to_vec();
        let sym = grp(asm, &m, 2);
        if sym == first {
            low.insert(reg);
        } else if sym == second {
            high.insert(reg);
        }
    }
    let zero_a = cs("zero");
    let zero_b = cs("0");
    !low.is_empty()
        && !high.is_empty()
        && !low.contains(&zero_a)
        && !low.contains(&zero_b)
        && !high.contains(&zero_a)
        && !high.contains(&zero_b)
        && low.is_disjoint(&high)
}

fn store(base: &[char], offset: i128, constant: i128) -> Text {
    let value = if constant == 0 { "0".to_string() } else { format!("0x{constant:08X}{constant:08X}") };
    let b: String = base.iter().collect();
    if base.first() == Some(&'&') {
        cs(&format!("*(s64 *) {b} = {value};"))
    } else if offset != 0 {
        cs(&format!("M2C_FIELD({b}, s64 *, {offset}) = {value};"))
    } else {
        cs(&format!("*(s64 *){b} = {value};"))
    }
}

fn slice(s: &[char], a: usize, b: usize) -> &[char] {
    let a = a.min(s.len());
    let b = b.min(s.len());
    if b < a { &[] } else { &s[a..b] }
}

pub fn variants(source: &[char], asm: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    let text = mask(source);
    let has_asm = asm.is_some_and(|a| !a.is_empty());
    let atoms = if !has_asm || split_pair(asm.unwrap())? { atoms(&text)? } else { vec![] };
    let mut sites: Vec<(usize, usize, Text)> = vec![];
    for first in &atoms {
        let (start, end, _, base, offset, constant) = first;
        if offset % 8 != 0 || !(0..=0x7FFFFFFF).contains(constant) {
            continue;
        }
        for second in &atoms {
            if second.0 < *end || second.3 != *base || second.4 != offset + 4 || second.5 != *constant {
                continue;
            }
            if !text[*end..second.0].iter().all(|&c| py_isspace(c)) {
                continue;
            }
            sites.push((*start, second.1, store(base, *offset, *constant)));
        }
    }
    if has_asm {
        let symbols = symbol_atoms(&text)?;
        let asm_t = asm.unwrap();
        for w in symbols.windows(2) {
            let (start, end, ref low, address, constant) = w[0];
            let (after, stop, ref high, next_address, other) = w[1];
            if address % 8 != 0
                || next_address != address + 4
                || constant != other
                || !(0..=0x7FFFFFFF).contains(&constant)
                || !text[end..after].iter().all(|&c| py_isspace(c))
                || !split_symbols(asm_t, low, high)
            {
                continue;
            }
            let mut amp = vec!['&'];
            amp.extend_from_slice(low);
            sites.push((start, stop, store(&amp, 0, constant)));
        }
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let apply = |chosen: &[&(usize, usize, Text)]| -> Text {
        let mut c: Vec<_> = chosen.to_vec();
        c.sort_by(|x, y| y.cmp(x));
        let mut out = source.to_vec();
        for (a, b, sp) in c {
            let mut n = slice(&out, 0, *a).to_vec();
            n.extend_from_slice(sp);
            n.extend_from_slice(slice(&out, *b, usize::MAX));
            out = n;
        }
        out
    };
    let mut kids: Vec<Text> = sites.iter().map(|s| apply(&[s])).collect();
    if sites.len() > 1 {
        kids.insert(0, apply(&sites.iter().collect::<Vec<_>>()));
    }
    let mut seen: HashSet<Text> = HashSet::new();
    let mut out = vec![];
    for k in kids {
        if seen.insert(k.clone()) && k != source {
            out.push((cs("word_pair_doubleword_store"), k));
        }
    }
    out.truncate(6);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_pair_doubleword_store.variants" => {
            let asm = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(variants(&text(a[0]), asm.as_deref()).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
