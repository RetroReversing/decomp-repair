//! last_byte_mask_repairs.py: recover a full byte comparison from a measured, single MIPS mask mismatch.
use super::csource::{splitlines, strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{py_int, re, slice, slice_from, Edit};
use super::wave3_m_util::{finditer, fullmatch, grp};
use super::{cs, escape};

type Text = Vec<char>;
pub type Row = Vec<Text>;

pub const FAMILY: &str = "last_byte_mask";
const REG: &str = r"\$\w+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

/// `int(text, 16) == value` for `0x` followed by hex digits (any length).
fn hex_is(t: &[char], value: u128) -> bool {
    let digits: String = t[2..].iter().collect::<String>().trim_start_matches('0').to_string();
    if digits.len() > 30 {
        return false;
    }
    u128::from_str_radix(if digits.is_empty() { "0" } else { &digits }, 16) == Ok(value)
}

/// `residual(rows)`: the matched load, constant, mask and branch rows only for a single differing instruction (empty:
/// `()`). `None`: a decimal immediate beyond 128 bits.
pub fn residual(rows: &[Row]) -> Option<Vec<Row>> {
    if rows.iter().any(|r| r.len() != 3) {
        return Some(vec![]);
    }
    let positions: Vec<usize> = (0..rows.len()).filter(|&i| rows[i][0] != cs(" ") || rows[i][1] != rows[i][2]).collect();
    if positions.len() != 1 {
        return Some(vec![]);
    }
    let i = positions[0];
    if i < 2 || i + 1 >= rows.len() {
        return Some(vec![]);
    }
    let mask_pat = cs(&format!(r"andi ({REG}), ({REG}), (0x[0-9a-f]+)"));
    let (Some(mask), Some(other)) = (fullmatch(&[&mask_pat], 0, &rows[i][1]), fullmatch(&[&mask_pat], 0, &rows[i][2])) else { return Some(vec![]) };
    let g = |t: &[char], c: &Vec<Option<usize>>, k: usize| grp(t, c, k).unwrap().to_vec();
    let (m1, m2) = (&rows[i][1], &rows[i][2]);
    if g(m1, &mask, 1) != g(m2, &other, 1) || g(m1, &mask, 2) != g(m2, &other, 2) {
        return Some(vec![]);
    }
    if !hex_is(&g(m1, &mask, 3), 255) || !hex_is(&g(m2, &other, 3), 127) {
        return Some(vec![]);
    }
    let (dest, src) = (g(m1, &mask, 1), g(m1, &mask, 2));
    let (left, right) = (&rows[i - 2][1], &rows[i - 1][1]);
    let (load, immediate) = if starts(left, "lbu ") { (left, right) } else { (right, left) };
    if !starts(load, &format!("lbu {}, ", st(&src))) {
        return Some(vec![]);
    }
    let value_pat = cs(&format!(r"addiu ({REG}), \$zero, (\d+|0x[0-9a-f]+)"));
    let branch_pat = cs(&format!(r"(beq|bne) ({REG}), ({REG}), .+"));
    let (Some(value), Some(branch)) = (fullmatch(&[&value_pat], 0, immediate), fullmatch(&[&branch_pat], 0, &rows[i + 1][1])) else { return Some(vec![]) };
    let v1 = g(immediate, &value, 1);
    let (b2, b3) = (g(&rows[i + 1][1], &branch, 2), g(&rows[i + 1][1], &branch, 3));
    let same_set = (b2 == dest && b3 == v1) || (b2 == v1 && b3 == dest);
    if !same_set || dest == v1 {
        return Some(vec![]);
    }
    let v2 = g(immediate, &value, 2);
    let constant = if starts(&v2, "0x") { py_int(&v2[2..], 16)? } else { py_int(&v2, 10)? };
    Some(if constant < 128 { rows[i - 2..i + 2].to_vec() } else { vec![] })
}

/// `variants(source, name, rows, header='')`. `None`: a number beyond 128 bits in the rows.
pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Option<Vec<(String, Text)>> {
    let window = residual(rows)?;
    let part = if window.is_empty() { None } else { view(source, name) };
    let Some(part) = part else { return Some(vec![]) };
    let immediate = window[..2].iter().map(|r| &r[1]).find(|t| starts(t, "addiu ")).unwrap();
    let literal = &immediate[immediate.iter().rposition(|&c| c == ' ').unwrap() + 1..];
    let constant = if starts(literal, "0x") { py_int(&literal[2..], 16)? } else { py_int(literal, 10)? };
    let guard = re(&format!(
        r"\bif\s*\(\s*\(\s*(\*\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)\s*\(\s*\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)\s*&\s*{IDENT}\s*\+\s*(\(\s*({IDENT})\s*\*\s*(?:0x[0-9a-fA-F]+|[0-9]+)\s*\))\s*\))\s*&\s*0[xX]7[fF][uU]?\s*\)\s*(==|!=)\s*([0-9]+)\s*\)\s*\{{"
    ));
    let clean = &part.clean;
    let want = constant.to_string();
    let matches: Vec<Vec<Option<usize>>> = finditer(&guard, clean, part.opening, part.end)
        .into_iter()
        .filter(|h| {
            let d = st(grp(clean, h, 5).unwrap());
            let t = d.trim_start_matches('0');
            (if t.is_empty() { "0" } else { t }) == want
        })
        .collect();
    if matches.len() != 1 {
        return Some(vec![]);
    }
    let hit = &matches[0];
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    if re(r"/[*/]|\\").search(slice(source, hs, he), 0).is_some() {
        return Some(vec![]);
    }
    let load = grp(source, hit, 1).unwrap();
    let operator = st(grp(source, hit, 4).unwrap());
    let pred = format!("{operator} {constant}");
    let begin = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = &source[begin..hs];
    if !strip(indent).is_empty() {
        return Some(vec![]);
    }
    let local = "repair_byte_flag";
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re(&format!(r"\b{local}\b")).search(&both, 0).is_some() {
        return Some(vec![]);
    }
    let (ls, ind) = (st(load), st(indent));
    let mut result: Vec<(String, Text)> = vec![];
    for expression in [format!("({ls} & 0xffU)"), format!("(unsigned char)({ls})")] {
        result.push((FAMILY.to_string(), edit(source, &[(hs, he, cs(&format!("if ({expression} {pred}) {{")))])));
    }
    for kind in ["unsigned int", "volatile unsigned int"] {
        let replacement = format!("{local} = {ls};\n{ind}if (({local} & 0xffU) {pred}) {{");
        let declaration = format!("\n    {kind} {local};");
        let edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, cs(&declaration)), (hs, he, cs(&replacement))];
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    let offset = "repair_byte_offset";
    let from = {
        // `source.rfind(name, 0, part.opening)`; -1 slices from the last character
        let end = part.opening.min(source.len());
        let mut found: isize = -1;
        if name.len() <= end {
            for s in (0..=end - name.len()).rev() {
                if source[s..s + name.len()] == *name {
                    found = s as isize;
                    break;
                }
            }
        }
        if found < 0 { source.len().saturating_sub(1) } else { found as usize }
    };
    let signature = slice(source, from, part.opening);
    let index_name = st(&escape(grp(source, hit, 3).unwrap()));
    let signed = re(&format!(r"(?:\(|,)\s*(?:s32|int)\s+{index_name}\b")).search(signature, 0).is_some();
    if signed && re(&format!(r"\b{offset}\b")).search(&both, 0).is_none() {
        let index = grp(source, hit, 2).unwrap();
        // `load.replace(index, offset, 1)`
        let mut indexed: Text = load.to_vec();
        if let Some(p) = (0..=load.len().saturating_sub(index.len())).find(|&p| !index.is_empty() && load[p..].starts_with(index)) {
            indexed = load[..p].to_vec();
            indexed.extend(cs(offset));
            indexed.extend_from_slice(&load[p + index.len()..]);
        }
        let cast = re(r"\(\s*(?:u8|unsigned\s+char)\s*\*\s*\)");
        let indexed = match cast.search(&indexed, 0) {
            Some(m) => {
                let mut t = indexed[..m[0].unwrap()].to_vec();
                t.extend(cs("(volatile unsigned char *)"));
                t.extend_from_slice(slice_from(&indexed, m[1].unwrap()));
                t
            }
            None => indexed,
        };
        let replacement = format!("{offset} = {};\n{ind}if (({} & 0xffU) {pred}) {{", st(index), st(&indexed));
        let edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, cs(&format!("\n    int {offset};"))), (hs, he, cs(&replacement))];
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    Some(result)
}

/// `legacy_candidate(source, name, assembly)`.
pub fn legacy_candidate(source: &[char], name: &[char], assembly: &[char]) -> Option<bool> {
    let ws = re(r"\s+");
    let mut instructions: Vec<Text> = vec![];
    for line in splitlines(assembly) {
        let lead = super::pattern_repairs::lstrip(line);
        if !starts(lead, "/*") {
            continue;
        }
        let Some(p) = (0..line.len().saturating_sub(1)).find(|&p| line[p] == '*' && line[p + 1] == '/') else { continue };
        let rest = strip(&line[p + 2..]);
        let lowered: Text = sub(&ws, rest, &cs(" ")).iter().flat_map(|c| c.to_lowercase()).collect();
        instructions.push(lowered);
    }
    for index in 2..instructions.len().saturating_sub(1) {
        if !instructions[index].ends_with(&cs(", 0xff")) {
            continue;
        }
        let mut rows: Vec<Row> = instructions[index - 2..index + 2].iter().map(|t| vec![cs(" "), t.clone(), t.clone()]).collect();
        let mask = &instructions[index];
        let mut changed = mask[..mask.len() - 4].to_vec();
        changed.extend(cs("0x7f"));
        rows[2] = vec![cs("i"), mask.clone(), changed];
        if !variants(source, name, &rows, &[])?.is_empty() {
            return Some(true);
        }
    }
    Some(false)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave7_i_util::answer;
    let rows = |x: &str| -> Vec<Row> { items(x).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect() };
    match name {
        "last_byte_mask_repairs.residual" => Some(match residual(&rows(a[0])) {
            None => "ni".to_string(),
            Some(w) => tuple(&w.iter().map(|r| tuple(&r.iter().map(|c| s(c)).collect::<Vec<_>>())).collect::<Vec<_>>()),
        }),
        "last_byte_mask_repairs.variants" => Some(answer(variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3])))),
        "last_byte_mask_repairs.legacy_candidate" => Some(match legacy_candidate(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".to_string(),
            Some(v) => b(v),
        }),
        _ => None,
    }
}
