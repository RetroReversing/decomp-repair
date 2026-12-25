//! float_bit_argument_repairs.py: float arguments m2c passed as their bit patterns, written back as float literals
//! with a float parameter. Keep-Python domain: `variants` and `target_variants` answer `Err` where the Python raises
//! (`int(text, 0)` on a literal with a leading zero).
use super::csource::{blank, find};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{close_paren, re, re_m, slice};
use super::wave3_m_util::{fullmatch, grp, int0, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "float_argument_bits";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const O32: [&str; 5] = ["-mgp32", "-mabi=32", "-mips1", "-mips2", "-meb"];
const NOT_O32: [&str; 5] = ["-m64", "-mgp64", "-mabi=64", "-mabi=n32", "-mabi=eabi"];
const TYPE_WORDS: [&str; 9] = ["signed", "unsigned", "const", "s32", "u32", "int", "long", "M2C_UNK", "M2C_UNK32"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// Python's `repr(float)` for a positive finite value.
fn py_repr(x: f64) -> String {
    if x < 0.0 {
        return format!("-{}", py_repr(-x));
    }
    let sci = format!("{x:e}");
    let (mant, exp) = sci.split_once('e').unwrap();
    let exp: i64 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|&c| c != '.').collect();
    let decpt = exp + 1;
    if decpt <= -4 || decpt > 16 {
        let m = if digits.len() > 1 { format!("{}.{}", &digits[..1], &digits[1..]) } else { digits.clone() };
        let ex = decpt - 1;
        return format!("{m}e{}{:02}", if ex < 0 { '-' } else { '+' }, ex.abs());
    }
    let n = digits.len() as i64;
    if decpt <= 0 {
        format!("0.{}{digits}", "0".repeat((-decpt) as usize))
    } else if decpt >= n {
        format!("{digits}{}.0", "0".repeat((decpt - n) as usize))
    } else {
        format!("{}.{}", &digits[..decpt as usize], &digits[decpt as usize..])
    }
}

/// `float_text(bits)`.
pub fn float_text(bits: u128) -> Option<String> {
    float_text_within(bits, 7)
}

/// The literal for an f32's bits in at most `most` significant digits.
fn float_text_within(bits: u128, most: usize) -> Option<String> {
    if bits == 0 {
        return Some("0.0f".into());
    }
    let exponent = (bits >> 23) & 0xFF;
    if !(1..=0xFFFF_FFFF).contains(&bits) || exponent == 0 || exponent == 0xFF || !(0x70..=0x96).contains(&exponent) {
        return None;
    }
    let value = f32::from_bits(bits as u32) as f64;
    for digits in 1..=most {
        let text = format!("{:.*e}", digits - 1, value);
        let x: f64 = text.parse().unwrap();
        if (x as f32).to_bits() == bits as u32 {
            return Some(format!("{}f", py_repr(x)));
        }
    }
    None
}

/// `_prototypes(clean, span)`.
pub fn prototypes(clean: &[char], span: (usize, usize)) -> Vec<(Text, (usize, usize))> {
    let mut found: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    let p = re_m(&format!(r"^[ \t]*(?:extern\s+)?(?:{IDENT}[\s*]+)+({IDENT})\s*\(([^;{{}}()]*)\)\s*;"));
    for h in p.find_all(clean) {
        if span.0 <= h[0].unwrap() && h[0].unwrap() < span.1 {
            continue;
        }
        let nm = grp(clean, &h, 1).unwrap().to_vec();
        let place = (h[4].unwrap(), h[5].unwrap());
        match found.iter_mut().find(|(n, _)| *n == nm) {
            Some(s) => s.1.push(place),
            None => found.push((nm, vec![place])),
        }
    }
    found.into_iter().filter(|(_, p)| p.len() == 1).map(|(n, p)| (n, p[0])).collect()
}

fn apply(source: &[char], groups: &[&Vec<(usize, usize, Text)>]) -> Text {
    let mut all: Vec<(usize, usize, Text)> = groups.iter().flat_map(|g| g.iter().cloned()).collect();
    all.sort();
    let mut text = source.to_vec();
    for (a, b, t) in all.iter().rev() {
        let mut out = text[..(*a).min(text.len())].to_vec();
        out.extend_from_slice(t);
        out.extend_from_slice(&text[(*b).min(text.len())..]);
        text = out;
    }
    text
}

/// `variants(source, name, header='', arch='mips', flags=())`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: &[char], flags: &[Text]) -> R<Vec<(String, Text)>> {
    let has = |f: &str| flags.iter().any(|x| st(x) == f);
    if st(arch) != "mips" || !O32.iter().any(|f| has(f)) || NOT_O32.iter().any(|f| has(f)) {
        return Ok(vec![]);
    }
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Ok(vec![]) };
    let bh = blank(header);
    let declared_elsewhere: Vec<Text> = re(&format!(r"\b({IDENT})\s*\(")).find_all(&bh).iter().map(|m| grp(&bh, m, 1).unwrap().to_vec()).collect();
    let mut edits: Vec<Vec<(usize, usize, Text)>> = vec![];
    // for an edit that writes an empty list out whole: where the list is, its length and the position made f32
    let mut written: Vec<Option<(usize, usize, usize, usize)>> = vec![];
    let floating = re(r"\b(?:f32|f64|float|double)\b");
    let int_param = cs(&format!(r"\s*(?:(?:signed|unsigned|const)\s+)*(?:s32|u32|int|long|M2C_UNK|M2C_UNK32|unsigned)(?:\s+{IDENT})?\s*"));
    let literal_p = cs(r"\s*(?:\(\s*(?:(?:un)?signed\s+)?(?:short|char|int|long|s8|u8|s16|u16|s32|u32)\s*\)\s*)?(0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*");
    for (callee, (low, high)) in prototypes(&clean, span) {
        if callee == name || declared_elsewhere.contains(&callee) {
            continue;
        }
        let mut params: Vec<(usize, usize)> = split_args(slice(&clean, low, high)).iter().map(|(a, b)| (low + a, low + b)).collect();
        let mut texts: Vec<Text> = params.iter().map(|&(a, b)| clean[a..b].to_vec()).collect();
        let unlisted = strip(slice(&clean, low, high)).is_empty();
        if texts.is_empty() && !unlisted {
            continue;
        }
        if !texts.is_empty()
            && (floating.search(&texts[0], 0).is_some()
                || texts.iter().any(|t| (floating.search(t, 0).is_some() && st(t).contains("double")) || st(t).contains("...")))
        {
            continue;
        }
        let mut calls: Vec<Vec<(usize, usize)>> = vec![];
        let region = slice(&clean, opening, span.1);
        for h in re(&format!(r"(?<![\w.>]){}\s*\(", e(&callee))).find_all(region) {
            let start = opening + h[1].unwrap() - 1;
            let Some(end) = close_paren(&clean, start) else { break };
            calls.push(split_args(slice(&clean, start + 1, end - 1)).iter().map(|(a, b)| (start + 1 + a, start + 1 + b)).collect());
        }
        if unlisted && !calls.is_empty() && calls.iter().all(|c| c.len() == calls[0].len()) && !calls[0].is_empty() {
            texts = vec![cs("s32"); calls[0].len()];
            params = vec![(low, high); texts.len()];
        }
        if calls.is_empty() || calls.iter().any(|a| a.len() != params.len()) {
            continue;
        }
        for index in 0..params.len() {
            if fullmatch(&[&int_param], 0, &texts[index]).is_none() {
                continue;
            }
            let (mut changes, mut useful, mut broke) = (vec![], false, false);
            for args in &calls {
                let (a, b) = args[index];
                let seg = &clean[a..b];
                let lit = fullmatch(&[&literal_p], 0, seg);
                let value: Option<Option<u128>> = match &lit {
                    Some(l) => Some(int0(grp(seg, l, 1).unwrap())?),
                    None => None,
                };
                let text = match value {
                    // nine significant digits name any f32; eight lose literals such as pi/180
                    Some(Some(v)) => float_text_within(v, 9),
                    _ => None,
                };
                let Some(text) = text else {
                    broke = true;
                    break;
                };
                useful |= value != Some(Some(0));
                changes.push((a, b, cs(&if clean.get(a) == Some(&' ') { format!(" {text}") } else { text })));
            }
            if broke || !useful {
                continue;
            }
            if unlisted {
                let s = (0..texts.len()).map(|i| if i == index { "f32" } else { "s32" }).collect::<Vec<_>>().join(", ");
                changes.push((low, high, cs(&s)));
            } else {
                let t = st(&texts[index]);
                let last = t.split_whitespace().last().unwrap().to_string();
                let param = format!("f32{}", if !TYPE_WORDS.contains(&last.as_str()) { format!(" {last}") } else { String::new() });
                let lead_len = texts[index].iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                let lead = st(&texts[index][..lead_len]);
                changes.push((params[index].0, params[index].1, cs(&format!("{lead}{param}"))));
            }
            edits.push(changes);
            written.push(unlisted.then(|| (low, high, texts.len(), index)));
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    if edits.len() > 1 {
        // Each position of an unprototyped callee wrote its whole list over the same `()`: together they are one list.
        let mut all: Vec<(usize, usize, Text)> = vec![];
        let mut lists: Vec<(usize, usize, usize, Vec<usize>)> = vec![];
        for (changes, list) in edits.iter().zip(&written) {
            match *list {
                Some((low, high, count, index)) => {
                    all.extend(changes.iter().filter(|c| (c.0, c.1) != (low, high)).cloned());
                    match lists.iter_mut().find(|l| l.0 == low) {
                        Some(l) => l.3.push(index),
                        None => lists.push((low, high, count, vec![index])),
                    }
                }
                None => all.extend(changes.iter().cloned()),
            }
        }
        for (low, high, count, floats) in lists {
            let params = (0..count).map(|i| if floats.contains(&i) { "f32" } else { "s32" }).collect::<Vec<_>>().join(", ");
            all.push((low, high, cs(&params)));
        }
        result.push((FAMILY.to_string(), apply(source, &[&all])));
    }
    for g in &edits {
        result.push((FAMILY.to_string(), apply(source, &[g])));
    }
    result.truncate(LIMIT);
    Ok(result)
}

/// `target_variants(source, name, header, arch, flags, rows)`; `rows` are the `(row[1], row[2])` texts.
pub fn target_variants(source: &[char], name: &[char], header: &[char], arch: &[char], flags: &[Text], rows: &[(Text, Text)]) -> R<Vec<(String, Text)>> {
    if flags.iter().any(|f| st(f) == "-msoft-float") {
        return Ok(vec![]);
    }
    let join = |side: usize| -> Text {
        let mut parts: Vec<Text> = vec![];
        for r in rows {
            let t = if side == 1 { &r.0 } else { &r.1 };
            if !t.is_empty() {
                let mut line: Text = vec![];
                for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
                    if !line.is_empty() {
                        line.push(' ');
                    }
                    line.extend_from_slice(w);
                }
                parts.push(line);
            }
        }
        let mut out: Text = vec![];
        for (k, p) in parts.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            out.extend_from_slice(p);
        }
        out
    };
    let (target, candidate) = (join(1), join(2));
    let pattern = re(&format!(r"lui \$at, (0x[0-9a-fA-F]+|[0-9]+)\nmtc1 \$at, \$(?:f12|fa0)\njal ({IDENT})\n"));
    let mut found: Vec<(String, Text)> = vec![];
    let mut generated: Option<Vec<(String, Text)>> = None;
    for m in pattern.find_all(&target) {
        let g1 = grp(&target, &m, 1).unwrap();
        let bits = match int0(g1)? {
            Some(v) if v < (1u128 << 100) => Some(v << 16),
            _ => None,
        };
        let literal = bits.and_then(float_text);
        let callee = e(grp(&target, &m, 2).unwrap());
        let Some(literal) = literal else { continue };
        if re(&format!(r"jal {callee}\nlui \$a0, {}(?:\n|$)", e(g1))).search(&candidate, 0).is_none() {
            continue;
        }
        if generated.is_none() {
            generated = Some(variants(source, name, header, arch, flags)?);
        }
        for (family, proposed) in generated.as_ref().unwrap().iter().rev() {
            if re(&format!(r"\b{callee}\s*\(\s*{}\s*\)", escape(&cs(&literal)).iter().collect::<String>())).search(&blank(proposed), 0).is_some() {
                let item = (family.clone(), proposed.clone());
                if !found.contains(&item) {
                    found.push(item);
                }
                break;
            }
        }
    }
    Ok(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let flags = |x: &str| -> Vec<Text> { items(x).iter().map(|f| text(f)).collect() };
    match name {
        "float_bit_argument_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &flags(a[4])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        "float_bit_argument_repairs.target_variants" => {
            let rows: Vec<(Text, Text)> = items(a[5])
                .iter()
                .map(|r| {
                    let it = items(r);
                    (text(it[1]), text(it[2]))
                })
                .collect();
            Some(match target_variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &flags(a[4]), &rows) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_positions_of_an_unprototyped_callee_share_one_list() {
        let src = "void *setVec3();\nvoid f(s32 x) {\n    setVec3(x, 0x3F800000, x, 0x40000000);\n}\n";
        let got = variants(&cs(src), &cs("f"), &cs(""), &cs("mips"), &[cs("-mgp32")]).unwrap();
        assert!(st(&got[0].1).contains("void *setVec3(s32, f32, s32, f32);"), "{}", st(&got[0].1));
    }

    #[test]
    fn a_first_parameter_passed_as_float_bits_is_retyped() {
        let src = "M2C_UNK turn(M2C_UNK, s32);\nvoid f(s32 x) {\n    turn(0x3C8EFA35, x);\n}\n";
        let got = variants(&cs(src), &cs("f"), &cs(""), &cs("mips"), &[cs("-mgp32")]).unwrap();
        assert!(got.iter().any(|(_, t)| st(t).contains("turn(f32, s32);")), "{:?}", got.iter().map(|(_, t)| st(t)).collect::<Vec<_>>());
        let small = src.replace("0x3C8EFA35", "3");
        assert!(variants(&cs(&small), &cs("f"), &cs(""), &cs("mips"), &[cs("-mgp32")]).unwrap().iter().all(|(_, t)| !st(t).contains("turn(f32")));
    }
}
