//! stack_gap_padding.py: the frame the target reserves below its lowest stack object, declared as an unused array.
//! Complete for every argument except where Python's `int(x, 0)` raises (a decimal with a leading zero, or a number beyond
//! 128 bits): those answer `None` (keep the Python).
use super::csource::splitlines;
use super::frame_padding_repairs::declaration_ends;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use super::wave3_m_util::{grp, int0};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "stack_gap_padding";
const MINIMUM: i128 = 16;
const MAXIMUM: i128 = 0x400;
const NUMBER: &str = r"(0x[0-9a-fA-F]+|\d+)";

fn num(t: &[char]) -> Option<i128> {
    int0(t).ok()?.map(|v| v as i128)
}

/// `argument_area(asm, floor)`. `None`: Python raises.
pub fn argument_area(asm: &[char], floor: i128) -> Option<i128> {
    let mut area: i128 = if re(r"\bjalr?\b").search(asm, 0).is_some() { 16 } else { 0 };
    let store = re_m(&format!(r"\b(?:sw|sd|sh|sb|swc1|sdc1)\s+\$\w+\s*,\s*{NUMBER}\(\$sp\)"));
    for m in finditer(&store, asm, 0, asm.len()) {
        let offset = num(grp(asm, &m, 1).unwrap())?;
        if area <= offset && offset < floor {
            area = (offset + 4 + 7) / 8 * 8;
        }
    }
    Some(area)
}

/// `prologue(asm)`: the text up to and including the delay slot of the first call or branch.
pub fn prologue(asm: &[char]) -> Text {
    let lines = splitlines(asm);
    let branch = re(r"\b(?:jalr?|jr|j|b|beq|bne|beqz|bnez|bgez|bgtz|blez|bltz|bc1[tf])\b");
    for (index, line) in lines.iter().enumerate() {
        if branch.search(line, 0).is_some() {
            let mut out: Text = vec![];
            for (k, l) in lines.iter().take(index + 2).enumerate() {
                if k > 0 {
                    out.push('\n');
                }
                out.extend_from_slice(l);
            }
            return out;
        }
    }
    asm.to_vec()
}

/// `gap(source_body, asm)`: `Ok(Some((bytes, lowest object offset)))`, `Ok(None)` for Python's `None`, `Err` where Python raises.
pub fn gap(body: &[char], asm: &[char]) -> Result<Option<(i128, i128)>, ()> {
    let frame = re(&format!(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-{NUMBER}")).search(asm, 0);
    let save = re(&format!(r"\b(?:sw|sd|swc1|sdc1)\s+\$(?:s[0-8]|ra|fp|f2[0-9]|f3[01])\s*,\s*{NUMBER}\(\$sp\)"));
    let pro = prologue(asm);
    let mut saved = vec![];
    for m in finditer(&save, &pro, 0, pro.len()) {
        saved.push(num(grp(&pro, &m, 1).unwrap()).ok_or(())?);
    }
    let Some(frame) = frame else { return Ok(None) };
    if saved.is_empty() {
        return Ok(None);
    }
    let local = re_m(r"^[ \t]*(?:[A-Za-z_]\w*[ \t]+)+?\**[ \t]*sp([0-9A-Fa-f]+)(?:\[[^\]\n]*\])?[ \t]*;");
    let mut declared: Vec<i128> = vec![];
    for m in finditer(&local, body, 0, body.len()) {
        let h: String = grp(body, &m, 1).unwrap().iter().collect();
        declared.push(i128::from_str_radix(&h, 16).map_err(|_| ())?);
    }
    let access = re_m(&format!(
        r"(?:\b(?:lw|ld|lh|lhu|lb|lbu|lwc1|ldc1|sw|sd|sh|sb|swc1|sdc1)\s+\$\w+\s*,\s*{NUMBER}\(\$sp\)|\baddiu\s+\$(?!sp\b)\w+\s*,\s*\$sp\s*,\s*{NUMBER})"
    ));
    let mut touched: Vec<i128> = vec![];
    for m in finditer(&access, asm, 0, asm.len()) {
        let g = grp(asm, &m, 1).or_else(|| grp(asm, &m, 2)).unwrap();
        let v = num(g).ok_or(())?;
        if !saved.contains(&v) {
            touched.push(v);
        }
    }
    let min_saved = *saved.iter().min().unwrap();
    let low;
    if !declared.is_empty() {
        low = *declared.iter().min().unwrap();
        if !touched.contains(&low) || low >= min_saved {
            return Ok(None);
        }
    } else if touched.iter().any(|&o| o >= 16) {
        return Ok(None);
    } else {
        low = min_saved;
    }
    if low >= num(grp(asm, &frame, 1).unwrap()).ok_or(())? {
        return Ok(None);
    }
    let size = low - argument_area(asm, low).ok_or(())?;
    Ok(if (MINIMUM..=MAXIMUM).contains(&size) && size % 4 == 0 { Some((size, low)) } else { None })
}

/// `variants(source, name, asm)`. `None`: Python raises (keep the Python).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let region = &part.clean[part.opening..part.end.min(part.clean.len())];
    let found = gap(region, asm).ok()?;
    let Some((size, _)) = found else { return Some(vec![]) };
    if re(r"\b(?:volatile|pad|__repair_gap_pad)\w*\b").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let line = if size % 8 == 0 { format!("\n    s32 pad[{}];", size / 4) } else { format!("\n    u8 pad[{size}];") };
    let ends = declaration_ends(&part);
    let mut places: Vec<usize> = vec![];
    for p in ends.last().copied().into_iter().chain([part.opening + 1]) {
        if !places.contains(&p) {
            places.push(p);
        }
    }
    Some(places.iter().map(|&at| (cs(FAMILY), edit(source, &[(at, at, cs(&line))] as &[Edit]))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let asm_of = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "stack_gap_padding.argument_area" => argument_area(&text(a[0]), int(a[1]) as i128).map(i),
        "stack_gap_padding.prologue" => Some(s(&prologue(&text(a[0])))),
        "stack_gap_padding.gap" => {
            let r = gap(&text(a[0]), &asm_of(a[1])).ok()?;
            Some(opt(r, |(x, y)| tuple(&[x.to_string(), y.to_string()])))
        }
        "stack_gap_padding.variants" => variants(&text(a[0]), &text(a[1]), &asm_of(a[2])).map(|v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
