//! measured_scalar_updates.py: measured MIPS scalar updates whose allocation depends on source sequencing.
//! `variants(source, name, header, toolchain, rows, asm)` returns `[(label, new_source)]`; `None`: Python raises
//! (a literal beyond `i128`), which the dispatch hands back (`ni`).
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::mips_returns::instructions;
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
/// A measured row: `(marker, target text, prior text)`.
pub type Row = (Text, Text, Text);

const PACK: &str = "andi $v0, $a3, 255\nandi $a2, $a2, 255\nsll $a2, $a2, 8\naddu $v0, $v0, $a2\nandi $a1, $a1, 255\nsll $a1, $a1, 16\naddu $v0, $v0, $a1\nsll $a0, $a0, 24\njr $ra\naddu $v0, $v0, $a0";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn fullmatch(pattern: &str, text: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0)
}

/// `_ops(asm)`: the instructions, whitespace-collapsed, with hex literals as decimal.
fn ops(asm: &[char]) -> Option<Text> {
    let lines: Vec<Text> = instructions(asm)
        .iter()
        .map(|r| split_ws(r).join(&' '))
        .collect();
    let text: Text = lines.join(&'\n');
    let mut out: Text = vec![];
    let mut at = 0;
    for m in re(r"(?<!\w)-?0x[\da-fA-F]+\b").find_all(&text) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&text[at..s]);
        out.extend(py_int(&text[s..e], 16)?.to_string().chars());
        at = e;
    }
    out.extend_from_slice(&text[at..]);
    Some(out)
}

fn global_byte(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Option<Text>> {
    let o = ops(asm)?;
    let Some(t) = fullmatch(
        &format!(r"lui (\$\w+), %hi\(({IDENT})\)\naddiu \1, \1, %lo\(\2\)\nlbu (\$\w+), (?:0)?\(\1\)\naddiu \3, \3, (-\d+)\njr \$ra\nsb \3, (?:0)?\(\1\)"),
        &o,
    ) else { return Some(None) };
    if group(&o, &t, 1) == group(&o, &t, 3) {
        return Some(None);
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let both: Text = source.iter().chain(header.iter()).copied().collect();
    if st(&both).contains("__repair_byte_value") {
        return Some(None);
    }
    let symbol = group(&o, &t, 2).to_vec();
    let sym = st(&symbol);
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(None) };
    if re(&format!(r"\bextern\s+u8\s+{sym}\s*;")).search(slice(&part.clean, 0, part.opening), 0).is_none() {
        return Some(None);
    }
    if re(&format!(r"\bvolatile\b[^;]*\b{sym}\b")).search(header, 0).is_some()
        || re_m(&format!(r"^\s*#\s*define\s+{sym}\b")).search(header, 0).is_some()
    {
        return Some(None);
    }
    let inner = slice(&part.clean, part.opening + 1, end - 1);
    let Some(update) = fullmatch(&format!(r"\s*{sym}\s*-=\s*({NUMBER})\s*;\s*"), inner) else { return Some(None) };
    let count = -py_int(group(&o, &t, 4), 10)?;
    if integer(group(inner, &update, 1))? != count {
        return Some(None);
    }
    let mut body = format!("\n    s32 __repair_byte_value;\n    __repair_byte_value = {sym};\n");
    body += &format!("    __repair_byte_value -= {count};\n    {sym} = __repair_byte_value;\n");
    Some(Some(edit(source, &[(part.opening + 1, end - 1, cs(&body))])))
}

fn packed_bytes(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Option<Text> {
    let both: Text = source.iter().chain(header.iter()).copied().collect();
    if ops(asm)? != cs(PACK) || st(&both).contains("__repair_pack_") {
        return None;
    }
    let part = view(source, name)?;
    let formals = (0..4).map(|_| format!(r"s32\s+({IDENT})")).collect::<Vec<_>>().join(r"\s*,\s*");
    let head = slice(&part.clean, 0, part.opening);
    let signature = re(&format!(r"\bs32\s+{}\s*\({formals}\)\s*$", st(&escape(name)))).search(head, 0);
    let end = close(&part.clean, part.opening, '{', '}');
    let (Some(signature), Some(end)) = (signature, end) else { return None };
    let g = |k| st(group(head, &signature, k));
    let (a, b, c, d) = (g(1), g(2), g(3), g(4));
    let mask = r"(?:0x[fF][fF]|255)";
    let expression = format!(
        r"return \({d} & {mask}\) \+ \(\({c} & {mask}\) << (?:0x8|8)\) \+ \(\({b} & {mask}\) << (?:0x10|16)\) \+ \({a} << (?:0x18|24)\);"
    );
    let inner = slice(&part.clean, part.opening + 1, end - 1);
    let joined: Text = split_ws(inner).join(&' ');
    fullmatch(&expression, &joined)?;
    let body = format!(
        "\n    s32 __repair_pack_value, __repair_pack_high, __repair_pack_mid_high, __repair_pack_mid_low;\n    __repair_pack_value = {d} & 0xFF;\n    __repair_pack_mid_low = {c} & 0xFF;\n    __repair_pack_mid_low <<= 8;\n    __repair_pack_value += __repair_pack_mid_low;\n    __repair_pack_mid_high = {b} & 0xFF;\n    __repair_pack_mid_high <<= 16;\n    __repair_pack_value += __repair_pack_mid_high;\n    __repair_pack_high = {a} << 24;\n    __repair_pack_value += __repair_pack_high;\n    return __repair_pack_value;\n"
    );
    Some(edit(source, &[(part.opening + 1, end - 1, cs(&body))]))
}

fn field_store(source: &[char], name: &[char], rows: &[Row]) -> Option<Option<Text>> {
    let changed: Vec<usize> = (0..rows.len()).filter(|&i| rows[i].0 != [' ']).collect();
    let (high, low, one, store) = (changed[0], changed[1], changed[2], changed[3]);
    let t = |i: usize| &rows[i].1[..];
    if high < 2 || low != high + 1 || one != low + 1 || store != one + 2 || t(high - 2) != &cs("addiu $v0, $v0, -1")[..] || !st(t(store - 1)).starts_with("jal ") {
        return Some(None);
    }
    let anchor = fullmatch(&format!(r"lui \$v0, %hi\(({IDENT})\)"), t(high));
    let constant = t(one) == &cs("addiu $v1, $zero, 1")[..];
    let write = fullmatch(&format!(r"sb \$v1, ({NUMBER})\(\$v0\)"), t(store));
    let decrement = fullmatch(&format!(r"sb \$v0, ({NUMBER})\(\$v1\)"), t(high - 1));
    let (Some(anchor), true, Some(write), Some(decrement)) = (anchor, constant, write, decrement) else { return Some(None) };
    let base = st(group(t(high), &anchor, 1));
    if st(t(low)) != format!("lw $v0, %lo({base})($v0)") {
        return Some(None);
    }
    let swap = re(r"\$v[01]\b");
    for &i in &changed {
        let text = &rows[i].1;
        let mut swapped: Text = vec![];
        let mut at = 0;
        for m in swap.find_all(text) {
            swapped.extend_from_slice(&text[at..m[0].unwrap()]);
            swapped.extend(if text[m[0].unwrap()..m[1].unwrap()] == cs("$v1")[..] { "$v0" } else { "$v1" }.chars());
            at = m[1].unwrap();
        }
        swapped.extend_from_slice(&text[at..]);
        if rows[i].2 != swapped {
            return Some(None);
        }
    }
    let Some(part) = view(source, name) else { return Some(None) };
    let shape = re_m(&format!(
        r"^[ \t]*M2C_FIELD\(\s*{base},\s*u8\s*\*,\s*({NUMBER})\)\s*=\s*(\(u8\)\s*\(({IDENT})\s*-\s*1\))\s*;\s*M2C_FIELD\(\s*{base},\s*[su]8\s*\*,\s*({NUMBER})\)\s*=\s*1\s*;"
    ));
    let clean = &part.clean;
    for m in finditer(&shape, clean, part.opening + 1, part.end) {
        let local = st(group(clean, &m, 3));
        let before = slice(clean, part.opening + 1, m[0].unwrap());
        let after = slice(clean, m[1].unwrap(), part.end);
        let d = integer(group(clean, &m, 1))?;
        let w = integer(group(clean, &m, 4))?;
        if d == integer(group(t(high - 1), &decrement, 1))?
            && w == integer(group(t(store), &write, 1))?
            && d != w
            && re_m(&format!(r"^\s*u8\s+{local}\s*;")).search(before, 0).is_some()
            && re(&format!(r"(?&)\s*{local}\b")).search(before, 0).is_none()
            && re(&format!(r"\b{local}\b")).search(after, 0).is_none()
        {
            let (a, b) = (m[4].unwrap(), m[5].unwrap());
            let e: Edit = (a, b, cs(&format!("--{local}")));
            return Some(Some(edit(source, &[e])));
        }
    }
    Some(None)
}

/// `variants(source, name, header, toolchain, rows, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], toolchain: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let count = rows.iter().filter(|r| r.0 != [' ']).count();
    if count != 4 && count != 5 {
        return Some(vec![]);
    }
    let tc = st(toolchain);
    let src = st(source);
    let (label, candidate) = if tc == "ido-5.3" && count == 5 && src.contains("-=") {
        ("staged_global_byte_decrement", global_byte(source, name, header, asm)?)
    } else if tc == "gcc-2.7.2-kmc" && count == 5 && src.contains("<<") {
        ("staged_packed_bytes", packed_bytes(source, name, header, asm))
    } else if tc == "gcc-2.7.2-kmc" && count == 4 && src.contains("M2C_FIELD") {
        ("decrement_local_before_byte_store", field_store(source, name, rows)?)
    } else {
        return Some(vec![]);
    };
    Some(candidate.map(|c| vec![(label.to_string(), c)]).unwrap_or_default())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_scalar_updates.variants" => {
            let rows: Vec<Row> = items(a[4]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &rows, &text(a[5])) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
