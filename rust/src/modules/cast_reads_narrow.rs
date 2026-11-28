//! cast_reads_narrow.py: a word local that is only ever read through one narrow cast, declared that narrow.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find, find_char};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, splice, Edit};
use super::{cs, escape};

const FAMILY: &str = "cast_reads_narrow";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, s.as_str()),
    };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') {
            return None;
        }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn range_of(k: &[char]) -> (i128, i128) {
    let s: String = k.iter().collect();
    match s.as_str() {
        "s8" => (-128, 127),
        "u8" => (0, 255),
        "s16" => (-32768, 32767),
        _ => (0, 65535),
    }
}

fn parameter_reads(clean: &[char], context: &[char], var: &[char], start: usize, end: usize) -> Vec<(Text, usize, usize)> {
    let arg_re = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(([^(){};]*)\)");
    let kind_re = re(r"\s*(s16|u16|s8|u8)(?:\s+[A-Za-z_]\w*)?\s*$");
    let mut found = vec![];
    for call in finditer(&arg_re, clean, start, end) {
        let callee: String = esc(group(clean, &call, 1));
        let args = group(clean, &call, 2);
        let mut at = call[4].unwrap();
        for (position, argument) in args.split(|&c| c == ',').enumerate() {
            let stripped = super::pattern_repairs::rstrip(super::pattern_repairs::lstrip(argument));
            if stripped == var {
                let proto = re(&format!(r"\b{callee}\s*\(([^(){{}};]*)\)\s*;")).search(context, 0);
                let params: Vec<&[char]> = proto.as_ref().map_or(vec![], |p| group(context, p, 1).split(|&c| c == ',').collect());
                if position < params.len() {
                    if let Some(km) = kind_re.match_at(params[position], 0) {
                        let begin = at + (argument.len() - super::pattern_repairs::lstrip(argument).len());
                        found.push((group(params[position], &km, 1).to_vec(), begin, begin + var.len()));
                    }
                }
            }
            at += argument.len() + 1;
        }
    }
    found
}

/// `_uses(clean, context, var, start, end, decl, init)`.
fn uses(
    clean: &[char],
    context: &[char],
    var_t: &[char],
    var: &str,
    start: usize,
    end: usize,
    decl: (usize, usize),
    init: Option<&[char]>,
) -> Result<Option<(Text, Vec<(usize, usize)>)>, ()> {
    let head = slice(clean, 0, end);
    let cast = re(&format!(
        r"\(\s*(s16|u16|s8|u8)\s*\)\s*{var}\b(?!\s*(?:\[|\.|->|\+\+|--|\(|(?:<<|>>|[-+*/%&|^])?=(?!=)))"));
    let mut kinds: Vec<Text> = vec![];
    let mut reads = vec![];
    let mut taken = vec![];
    for hit in finditer(&cast, head, 0, head.len()) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        if a >= start {
            let k = group(head, &hit, 1).to_vec();
            if !kinds.contains(&k) { kinds.push(k); }
            reads.push((a, b));
            taken.push((a, b));
        }
    }
    for (k, a, b) in parameter_reads(clean, context, var_t, start, end) {
        if !taken.iter().any(|&(x, y)| x <= a && a < y) {
            if !kinds.contains(&k) { kinds.push(k); }
            taken.push((a, b));
        }
    }
    if kinds.len() != 1 { return Ok(None); }
    let mut writes = 0;
    let word = re(&format!(r"(?<![\w.>]){var}\b"));
    let incdec = re(r"\s*;");
    let plain = re(r"\s*(?:(?:[-+&|^])?=(?!=)|(?:\+\+|--)\s*;)");
    let else_end = re(r"\belse$");
    for hit in finditer(&word, head, 0, head.len()) {
        let (at, hend) = (hit[0].unwrap(), hit[1].unwrap());
        if at < start || (decl.0 <= at && at < decl.1) || taken.iter().any(|&(a, b)| a <= at && at < b) { continue; }
        let mut before = super::pattern_repairs::rstrip(slice(clean, start - 1, at)).to_vec();
        let written;
        if before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']) {
            before.truncate(before.len() - 2);
            before = super::pattern_repairs::rstrip(&before).to_vec();
            written = incdec.match_at(slice(clean, hend, end), 0).is_some();
        } else {
            written = plain.match_at(slice(clean, hend, end), 0).is_some();
        }
        let last_ok = matches!(before.last(), Some(';' | '{' | '}' | ')' | ':'));
        if !written || !(last_ok || else_end.search(&before, 0).is_some()) { return Ok(None); }
        writes += 1;
    }
    let kind = kinds.pop().unwrap();
    if let Some(init_t) = init {
        let val = int0(init_t).ok_or(())?;
        let (low, high) = range_of(&kind);
        if !(low <= val && val <= high) {
            return Ok(None);
        }
    }
    Ok(if writes > 0 { Some((kind, reads)) } else { None })
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    splice(source.to_vec(), &sorted)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = find_char(&clean[..span.1.min(clean.len())], '{', span.0);
    let end = if opening >= 0 { close(&clean, opening as usize, '{', '}') } else { None };
    let Some(end) = end else { return Some(vec![]) };
    let opening = opening as usize;
    if re(r"#|\b(?:asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() { return Some(vec![]); }
    let mut context = blank(header);
    context.push('\n');
    context.extend_from_slice(&clean);
    let mut plans: Vec<Vec<Edit>> = vec![];
    let mut seen: Vec<Text> = vec![];
    let decl_re = re(&format!(
        r"(?<=[;{{}}])(\s*)(s32|u32|int|signed\s+int|unsigned\s+int|unsigned)\s+({IDENT})\s*(?:=\s*(-?(?:0[xX][0-9a-fA-F]+|[0-9]+))\s*)?;"
    ));
    let region = slice(&clean, 0, end);
    for decl in finditer(&decl_re, region, opening, end) {
        let var = group(region, &decl, 3).to_vec();
        let v = esc(&var);
        let body = slice(&clean, opening, end);
        let declarations = re(&format!(
            r"(?:\b(?:[su](?:8|16|32)|int|unsigned|char|short|float|double|f32|f64)|\*)\s+\*?\s*{v}\s*[;=,\[]")).find_all(body).len();
        if seen.contains(&var) || declarations != 1 || re(&format!(r"(?<![&\w\])])&\s*{v}\b")).search(body, 0).is_some() { continue; }
        seen.push(var.clone());
        let whole = (decl[0].unwrap(), decl[1].unwrap());
        let init = decl[8].map(|a| &region[a..decl[9].unwrap()]);
        if let Some((kind, reads)) = uses(&clean, &context, &var, &v, opening + 1, end, whole, init).ok()? {
            let mut plan: Vec<Edit> = vec![(decl[4].unwrap(), decl[5].unwrap(), kind)];
            plan.extend(reads.into_iter().map(|(a, b)| (a, b, var.clone())));
            plans.push(plan);
        }
    }
    let mut out: Vec<Text> = vec![];
    if plans.len() > 1 {
        let all: Vec<Edit> = plans.iter().flatten().cloned().collect();
        out.push(apply(source, &all));
    }
    for plan in &plans { out.push(apply(source, plan)); }
    let mut unique: Vec<Text> = vec![];
    for t in out { if !unique.contains(&t) { unique.push(t); } }
    let _ = slice_from;
    Some(unique.into_iter().filter(|t| t != source).take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_reads_narrow.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
