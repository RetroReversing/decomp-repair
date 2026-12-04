//! stack_buffer_frame_fit.py: the stack buffer a call fills, sized to the frame the target reserves (`room(asm)`,
//! `variants(source, name, asm)`). Complete; `ni` where Python's `int(x, 0)` raises (a decimal with a leading zero).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::stack_gap_padding::{argument_area, prologue};
use super::wave21a_util::*;
use super::wave3_m_util::int0;
use super::cs;

const FAMILY: &str = "stack_buffer_frame_fit";
const NUMBER: &str = r"(0x[0-9a-fA-F]+|\d+)";

fn num(t: &[char]) -> Option<i128> {
    int0(t).ok()?.map(|v| v as i128)
}

fn unit_of(t: &[char]) -> i128 {
    let s: String = t.iter().collect();
    match s.as_str() {
        "char" | "u8" | "s8" | "unsigned char" => 1,
        "s16" | "u16" => 2,
        _ => 4,
    }
}

/// `room(asm)`: `Ok(Some((lowest saved offset, argument area)))`, `Ok(None)` for Python's `None`, `Err` where Python raises.
pub fn room(asm: &[char]) -> Result<Option<(i128, i128)>, ()> {
    let save = re(&format!(r"\b(?:sw|sd|swc1|sdc1)\s+\$(?:s[0-8]|ra|fp|f2[0-9]|f3[01])\s*,\s*{NUMBER}\(\$sp\)"));
    let pro = prologue(asm);
    let mut saves = vec![];
    for m in finditer(&save, &pro, 0, pro.len()) {
        saves.push(num(group(&pro, &m, 1)).ok_or(())?);
    }
    let Some(&low) = saves.iter().min() else { return Ok(None) };
    let taken = re(&format!(r"\baddiu\s+\$(?!sp\b)\w+\s*,\s*\$sp\s*,\s*{NUMBER}"));
    let mut objects = vec![];
    for m in finditer(&taken, asm, 0, asm.len()) {
        let at = num(group(asm, &m, 1)).ok_or(())?;
        if 16 <= at && at < low {
            objects.push(at);
        }
    }
    let floor = objects.into_iter().min().unwrap_or(low);
    Ok(Some((low, argument_area(asm, floor).ok_or(())?)))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if asm.is_empty() {
        return Ok(vec![]);
    }
    let Some((low, area)) = room(asm).map_err(|_| Bail)? else { return Ok(vec![]) };
    let body = &part.clean[part.opening..part.end];
    let array = re_m(r"^([ \t]*)((?:unsigned\s+)?(?:char|u8|s8|s16|u16|s32|u32|f32|int))\s+(sp[0-9A-Fa-f]+)\[(0x[0-9A-Fa-f]+|\d+)\]\s*;");
    let arrays = finditer(&array, &part.clean, part.opening, part.end);
    let mut passed = vec![];
    for a in &arrays {
        let n = esc(group(&part.clean, a, 3));
        if re(&format!(r"[(,]\s*{n}\s*[,)]")).search(body, 0).is_some() {
            passed.push(a);
        }
    }
    if passed.len() != 1 || arrays.len() != 1 {
        return Ok(vec![]);
    }
    let buf = passed[0];
    let scalar = re_m(r"^[ \t]*(?:volatile\s+)?(s32|u32|int|f32|s16|u16|s8|u8|char)\s+sp[0-9A-Fa-f]+\s*;");
    let scalars: i128 = finditer(&scalar, &part.clean, part.opening, part.end).len() as i128 * 4;
    let unit = unit_of(group(&part.clean, buf, 2));
    let n_text = group(&part.clean, buf, 4);
    let n_value = num(n_text).ok_or(Bail)?;
    let (ns, ne) = span(buf, 4);
    let mut out: Vec<(&'static str, Text)> = vec![];
    for taken in [scalars, 0] {
        let bytes = (low - area - taken).div_euclid(8) * 8;
        let count = bytes.div_euclid(unit);
        if bytes <= 0 || count == n_value {
            continue;
        }
        let hex = n_text.len() >= 2 && n_text[0] == '0' && (n_text[1] == 'x' || n_text[1] == 'X');
        let spelling = if hex { format!("0x{count:X}") } else { count.to_string() };
        let text = edit(source, &[(ns, ne, cs(&spelling))]);
        if !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY, text));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_buffer_frame_fit.room" => Some(match room(&text(a[0])) {
            Err(()) => "ni".to_string(),
            Ok(r) => opt(r, |(l, ar)| tuple(&[l.to_string(), ar.to_string()])),
        }),
        "stack_buffer_frame_fit.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".to_string(), |r| encode(&r))),
        _ => None,
    }
}
