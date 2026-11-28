//! unaligned_tail_struct_copy.py: rewrite m2c's unaligned word-plus-tail copies into a record assignment.
use super::cs;
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, contains, digit_value, finditer, re, re_m, Edit};
use super::wave10_p_util::gn;
use super::wave3_m_util::find_ch;
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "unaligned_tail_struct_copy";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const WORD: &str = r"(?:s32|u32|int|M2C_UNK32|M2C_UNK)";
const BYTE_TYPES: [&str; 6] = ["M2C_UNK", "M2C_UNK32", "M2C_UNK8", "s8", "u8", "char"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn int0_u128(t: &[char]) -> Option<u128> {
    if t.is_empty() {
        return None;
    }
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        let hex: String = t[2..].iter().collect();
        return u128::from_str_radix(&hex, 16).ok();
    }
    if t.len() > 1 && digit_value(t[0]) == Some(0) && t.iter().any(|&c| digit_value(c) != Some(0)) {
        return None;
    }
    let mut val = 0u128;
    for &c in t {
        let d = digit_value(c)? as u128;
        val = val.checked_mul(10)?.checked_add(d)?;
    }
    Some(val)
}

fn hex_u128(t: &[char]) -> Option<u128> {
    let s = st(t);
    u128::from_str_radix(&s, 16).ok()
}

fn part_width(ty: &[char]) -> usize {
    let s = st(ty);
    match s.as_str() {
        "s8" | "u8" | "M2C_UNK8" => 1,
        "s16" | "u16" | "M2C_UNK16" => 2,
        _ => 0,
    }
}

struct Piece {
    start: usize,
    end: usize,
    symbol: Text,
    via: Text,
    off: Text,
    indent: Text,
    temp: Option<Text>,
    width: usize,
}

fn piece(clean: &[char], at: usize, end: usize, head_re: &Regex, direct_re: &Regex, tail_re: &Regex) -> Option<Piece> {
    let slice_end = &clean[..end];
    if let Some(m) = head_re.match_at(slice_end, at) {
        return Some(Piece {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            symbol: gn(clean, &m, head_re, "symbol"),
            via: gn(clean, &m, head_re, "via"),
            off: gn(clean, &m, head_re, "off"),
            indent: gn(clean, &m, head_re, "indent"),
            temp: Some(gn(clean, &m, head_re, "temp")),
            width: 4,
        });
    }
    if let Some(m) = direct_re.match_at(slice_end, at) {
        return Some(Piece {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            symbol: gn(clean, &m, direct_re, "symbol"),
            via: gn(clean, &m, direct_re, "via"),
            off: gn(clean, &m, direct_re, "off"),
            indent: gn(clean, &m, direct_re, "indent"),
            temp: None,
            width: 4,
        });
    }
    if let Some(m) = tail_re.match_at(slice_end, at) {
        let w = part_width(&gn(clean, &m, tail_re, "type"));
        return Some(Piece {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            symbol: gn(clean, &m, tail_re, "symbol"),
            via: gn(clean, &m, tail_re, "via"),
            off: gn(clean, &m, tail_re, "off"),
            indent: vec![],
            temp: None,
            width: w,
        });
    }
    None
}

fn runs(clean: &[char], start: usize, end: usize) -> Option<Vec<(Vec<Piece>, usize)>> {
    let load = format!(
        r"(?:\(\s*{WORD}\s*\)\s*)?M2C_UNALIGNED32\(\s*M2C_FIELD\(\s*&\s*(?P<symbol>{ID})\s*,\s*{WORD}\s*\*\s*,\s*(?P<off>{NUM})\s*\)\s*\)"
    );
    let head_re = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?:(?P<temp>{ID})\s*=\s*(?P<load>{load})\s*;[ \t]*\n[ \t]*sp(?P<via>[0-9A-F]+)\s*=\s*(?P=temp)\s*;[ \t]*\n)"
    ));
    let direct_re = re_m(&format!(
        r"^(?P<indent>[ \t]*)sp(?P<via>[0-9A-F]+)\s*=\s*(?P<load>{load})\s*;[ \t]*\n"
    ));
    let tail_re = re_m(&format!(
        r"^[ \t]*sp(?P<via>[0-9A-F]+)\s*=\s*(?:\(\s*\w+\s*\)\s*)?M2C_FIELD\(\s*&\s*(?P<symbol>{ID})\s*,\s*(?P<type>s8|u8|M2C_UNK8|s16|u16|M2C_UNK16)\s*\*\s*,\s*(?P<off>{NUM})\s*\)\s*;[ \t]*\n"
    ));
    let mut out = Vec::new();
    let mut at = start;
    while at < end {
        let first = piece(clean, at, end, &head_re, &direct_re, &tail_re);
        let Some(first_piece) = first else {
            at = find_ch(clean, '\n', at, end).map_or(end, |l| l + 1);
            continue;
        };
        if first_piece.width != 4 || int0_u128(&first_piece.off)? != 0 {
            at = find_ch(clean, '\n', at, end).map_or(end, |l| l + 1);
            continue;
        }
        let base = hex_u128(&first_piece.via)?;
        let symbol = first_piece.symbol.clone();
        let mut run = vec![first_piece];
        let mut size = 4usize;
        let mut parts = 0usize;
        loop {
            let later = piece(clean, run.last().unwrap().end, end, &head_re, &direct_re, &tail_re);
            let Some(m) = later else { break };
            if m.symbol != symbol
                || int0_u128(&m.off)? != size as u128
                || base.checked_add(size as u128) != Some(hex_u128(&m.via)?)
                || (m.width == 4 && parts > 0)
            {
                break;
            }
            size += m.width;
            if m.width != 4 {
                parts += 1;
            }
            run.push(m);
        }
        at = run.last().unwrap().end;
        if parts > 0 {
            out.push((run, size));
        }
    }
    Some(out)
}

fn declaration(clean: &[char], opening: usize, end: usize, name: &[char]) -> Option<(usize, usize, Text)> {
    let rx = re_m(&format!(r"^[ \t]*(?P<type>{ID})[ \t]+{}\s*;[ \t]*\n", st(name)));
    let found = finditer(&rx, clean, opening, end);
    if found.len() != 1 {
        return None;
    }
    let m = &found[0];
    let ty = gn(clean, m, &rx, "type");
    Some((m[0].unwrap(), m[1].unwrap(), ty))
}

fn uses(clean: &[char], opening: usize, end: usize, name: &[char], skip: &[(usize, usize)]) -> Vec<usize> {
    let rx = re(&format!(r"\b{}\b", st(name)));
    finditer(&rx, clean, opening, end)
        .into_iter()
        .map(|m| m[0].unwrap())
        .filter(|&pos| !skip.iter().any(|&(low, high)| low <= pos && pos < high))
        .collect()
}

fn written(clean: &[char], opening: usize, end: usize, use_pos: usize, name: &[char]) -> bool {
    let post_re = re(r"\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)");
    let pre_re = re(r"(?:(?<!&)&|\+\+|--)\s*$");
    post_re.match_at(&clean[..end], use_pos + name.len()).is_some()
        || pre_re.search(&clean[opening..use_pos], 0).is_some()
}

fn rewrite(source: &[char], clean: &[char], opening: usize, end: usize, run: &[Piece], size: usize) -> Option<Vec<Edit>> {
    let locals: Vec<Text> = run.iter().map(|c| cs(&format!("sp{}", st(&c.via)))).collect();
    let mut declared = Vec::with_capacity(locals.len());
    for local in &locals {
        declared.push(declaration(clean, opening, end, local)?);
    }
    let copies: Vec<(usize, usize)> = run.iter().map(|c| (c.start, c.end)).collect();
    let first = &locals[0];
    let kind = st(&declared[0].2);
    for (k, local) in locals.iter().enumerate() {
        if k > 0 {
            let mut skip = copies.clone();
            skip.push((declared[k].0, declared[k].1));
            if !uses(clean, opening, end, local, &skip).is_empty() {
                return None;
            }
        }
    }
    let mut edits: Vec<Edit> = Vec::new();
    let mut skip0 = copies.clone();
    skip0.push((declared[0].0, declared[0].1));
    let addr_re = re(r"(?<!&)&\s*$");
    let arith_re = re(r"\s*(?:\+(?![+=])|-(?![-=>]))");
    for use_pos in uses(clean, opening, end, first, &skip0) {
        let address = addr_re.search(&clean[opening..use_pos], 0)?;
        if arith_re.match_at(&clean[..end], use_pos + first.len()).is_some() {
            if !BYTE_TYPES.contains(&kind.as_str()) {
                return None;
            }
            let cast = if kind == "s8" { "(s8 *) " } else { "(u8 *) " };
            let at = opening + address[0].unwrap();
            edits.push((at, at, cs(cast)));
        }
    }
    let record = format!("__repair_bytes{size}");
    let mut spare: Vec<(usize, usize, Text)> = Vec::new();
    let mut reloads = String::new();
    let indent0 = st(&run[0].indent);
    let first_s = st(first);
    let run_last_end = run.last().unwrap().end;
    for (position, copy) in run.iter().enumerate() {
        let Some(ref temp) = copy.temp else { continue };
        let decl = declaration(clean, opening, end, temp)?;
        let mut skip_t = copies.clone();
        skip_t.push((decl.0, decl.1));
        let later = uses(clean, opening, end, temp, &skip_t);
        if later.is_empty() {
            spare.push(decl);
            continue;
        }
        if later.iter().any(|&u| u < run_last_end || written(clean, opening, end, u, temp)) {
            return None;
        }
        reloads.push_str(&format!("{indent0}{} = ((s32 *) &{first_s})[{position}];\n", st(temp)));
    }
    let copied = format!("{indent0}{first_s} = *({record} *) &{};\n", st(&run[0].symbol));
    edits.push((run[0].start, run_last_end, cs(&format!("{copied}{reloads}"))));
    let head = &source[declared[0].0..declared[0].1];
    let decl_indent: String = head.iter().take_while(|&&c| c == ' ' || c == '\t').collect();
    edits.push((declared[0].0, declared[0].1, cs(&format!("{decl_indent}{record} {first_s};\n"))));
    for &(ds, de, _) in declared[1..].iter().chain(spare.iter()) {
        edits.push((ds, de, vec![]));
    }
    Some(edits)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    if !contains(source, "M2C_UNALIGNED32(") {
        return Some(vec![]);
    }
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', span.0, span.1);
    let Some(end) = opening.and_then(|op| close(&clean, op, '{', '}').filter(|&e| e != 0)) else {
        return Some(vec![]);
    };
    let opening = opening.unwrap();
    let mut edits: Vec<Edit> = Vec::new();
    let mut sizes: BTreeSet<usize> = BTreeSet::new();
    let mut claimed: BTreeSet<Text> = BTreeSet::new();
    for (run, size) in runs(&clean, opening, end)? {
        let words: BTreeSet<Text> = run.iter().map(|c| c.via.clone()).collect();
        if !claimed.is_disjoint(&words) {
            continue;
        }
        let Some(found) = rewrite(source, &clean, opening, end, &run, size) else { continue };
        for w in words {
            claimed.insert(w);
        }
        sizes.insert(size);
        edits.extend(found);
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.sort_by(|a, b| b.cmp(a));
    let mut text = source.to_vec();
    for (start, stop, repl) in edits {
        let mut next = text[..start].to_vec();
        next.extend_from_slice(&repl);
        next.extend_from_slice(&text[stop..]);
        text = next;
    }
    let mut typedefs = String::new();
    for n in sizes {
        if !contains(source, &format!("__repair_bytes{n};")) {
            typedefs.push_str(&format!("typedef struct {{ char data[{n}]; }} __repair_bytes{n};\n"));
        }
    }
    let at = (rfind_char(source, '\n', span.0) + 1) as usize;
    let mut out = text[..at].to_vec();
    out.extend(typedefs.chars());
    out.extend_from_slice(&text[at..]);
    Some(vec![(FAMILY.to_string(), out)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unaligned_tail_struct_copy.variants" => Some(
            variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| {
                list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
            }),
        ),
        _ => None,
    }
}
