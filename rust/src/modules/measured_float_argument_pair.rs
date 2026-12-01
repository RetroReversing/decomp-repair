//! measured_float_argument_pair.py: two leading float arguments recovered from their measured MIPS registers.
//! Keep-Python domain: `Err` where the Python raises (`int(text, 0)` on a literal with a leading zero) or where
//! `mips.normalized_integer_lines` hands back (non-ASCII hexadecimal digits).
use super::csource::{blank, find};
use super::float_bit_argument_repairs::{float_text, prototypes};
use super::integer_repair_support::{edit, split_args, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close_paren, re, slice};
use super::wave3_m_util::{fullmatch, grp, int0, strip};
use super::{cs, escape};

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const TYPE_WORDS: [&str; 9] = ["signed", "unsigned", "const", "s32", "u32", "int", "long", "M2C_UNK", "M2C_UNK32"];

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`; `rows` are the `(row[1], row[2])` texts.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text)]) -> R<Vec<(String, Text)>> {
    let none = Ok(vec![]);
    if !(15..=80).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.0.is_empty()).map(|r| r.0.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let join = |v: Vec<Text>| -> Text {
        let mut out: Text = vec![];
        for (k, l) in v.iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            out.extend_from_slice(l);
        }
        out
    };
    let target = join(normalized_integer_lines(&lefts).ok_or(())?);
    let pattern = re(&format!(r"lui \$at, (\d+)\nmtc1 \$at, \$f12\nlui \$at, (\d+)\nmtc1 \$at, \$f14\nlui \$a2, [^\n]+\njal ({IDENT})\n"));
    let observed = pattern.find_all(&target);
    if observed.len() != 1 {
        return none;
    }
    let hit = &observed[0];
    let (first, second, callee) = (grp(&target, hit, 1).unwrap(), grp(&target, hit, 2).unwrap(), grp(&target, hit, 3).unwrap());
    let bits_of = |d: &[char]| -> Option<u128> {
        let v: u128 = d.iter().collect::<String>().parse().ok()?;
        if v >= 1 << 100 { None } else { Some(v << 16) }
    };
    let (Some(b0), Some(b1)) = (bits_of(first), bits_of(second)) else { return none };
    let bits = [b0, b1];
    let (Some(v0), Some(v1)) = (float_text(b0), float_text(b1)) else { return none };
    let values = [v0, v1];
    let candidate = join(normalized_integer_lines(&rights).ok_or(())?);
    for (register, (value, digits)) in ["a0", "a1"].iter().zip(values.iter().zip([first, second])) {
        let _ = value;
        if re(&format!(r"lui \${register}, {}\b", e(digits))).search(&candidate, 0).is_none() {
            return none;
        }
    }
    let clean = blank(source);
    let Some(span) = find(source, name) else { return none };
    if callee == name || re(&format!(r"\b{}\s*\(", e(callee))).search(&blank(header), 0).is_some() {
        return none;
    }
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&clean, span.0, span.1), 0).is_some() {
        return none;
    }
    let found = prototypes(&clean, span);
    let Some((_, (low, high))) = found.iter().find(|(n, _)| n == callee) else { return none };
    let (low, high) = (*low, *high);
    let params: Vec<(usize, usize)> = split_args(slice(&clean, low, high)).iter().map(|&(a, b)| (low + a, low + b)).collect();
    let int_param = cs(&format!(r"\s*(?:(?:signed|unsigned|const)\s+)*(?:s32|u32|int|long|M2C_UNK|M2C_UNK32|unsigned)(?:\s+{IDENT})?\s*"));
    if params.len() != 3 || !params[..2].iter().all(|&(a, b)| fullmatch(&[&int_param], 0, &clean[a..b]).is_some()) {
        return none;
    }
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return none };
    let calls = re(&format!(r"(?<![\w.>]){}\s*\(", e(callee))).find_all(slice(&clean, opening, span.1));
    if calls.len() != 1 {
        return none;
    }
    let start = opening + calls[0][1].unwrap() - 1;
    let Some(end) = close_paren(&clean, start) else { return none };
    let args: Vec<(usize, usize)> = split_args(slice(&clean, start + 1, end - 1)).iter().map(|&(a, b)| (start + 1 + a, start + 1 + b)).collect();
    if args.len() != 3 {
        return none;
    }
    let literal_p = cs(r"\s*(?:\(\s*(?:(?:un)?signed\s+)?(?:short|char|int|long|s8|u8|s16|u16|s32|u32)\s*\)\s*)?(0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*");
    let mut changes: Vec<(usize, usize, Text)> = vec![];
    for (index, &(a, b)) in args[..2].iter().enumerate() {
        let seg = &clean[a..b];
        let Some(lit) = fullmatch(&[&literal_p], 0, seg) else { return none };
        if int0(grp(seg, &lit, 1).unwrap())? != Some(bits[index]) || source[a..b] != clean[a..b] {
            return none;
        }
        let v = if clean.get(a) == Some(&' ') { format!(" {}", values[index]) } else { values[index].clone() };
        changes.push((a, b, cs(&v)));
    }
    for &(a, b) in &params[..2] {
        if source[a..b] != clean[a..b] {
            return none;
        }
        let words: Vec<&[char]> = strip(&clean[a..b]).split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect();
        let last: String = words.last().map(|w| w.iter().collect()).unwrap_or_default();
        let param = if words.len() > 1 && !TYPE_WORDS.contains(&last.as_str()) { format!("f32 {last}") } else { "f32".to_string() };
        let lead = if clean.get(a) == Some(&' ') { " " } else { "" };
        changes.push((a, b, cs(&format!("{lead}{param}"))));
    }
    Ok(vec![("measured_float_argument_pair".to_string(), edit(source, &changes))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_float_argument_pair.variants" => {
            let rows: Vec<(Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let it = items(r);
                    (text(it[1]), text(it[2]))
                })
                .collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(()) => "ni".to_string(),
            })
        }
        _ => None,
    }
}
