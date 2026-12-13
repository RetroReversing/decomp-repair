//! unsigned_shift_repairs.py: stage unsigned shift/add packing without moving neighbouring statements.
//! Complete for every argument (`language`/`int_bits` are the keyword-only arguments, `None` allowed).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::grp;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "unsigned_shift_staging";
const LIMIT: usize = 5;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn balanced(prefix: &[char], a: char, b: char) -> bool {
    prefix.iter().filter(|&&c| c == a).count() == prefix.iter().filter(|&&c| c == b).count()
}

/// `number(text)`: `int(text.rstrip('uUlL'), 16 / 8 / 10)`; `None` where Python raises ValueError. Capped at 2**40.
fn number(text: &[char]) -> Option<u64> {
    let mut end = text.len();
    while end > 0 && "uUlL".contains(text[end - 1]) {
        end -= 1;
    }
    let value = &text[..end];
    let hex = value.len() >= 2 && value[0] == '0' && (value[1] == 'x' || value[1] == 'X');
    let (digits, base) = if hex { (&value[2..], 16u32) } else if value.first() == Some(&'0') { (value, 8) } else { (value, 10) };
    if digits.is_empty() {
        return None;
    }
    let mut v: u64 = 0;
    for c in digits {
        let d = c.to_digit(base)?;
        v = (v * base as u64 + d as u64).min(1 << 40);
    }
    Some(v)
}

/// `variants(source, name, header='', *, language=None, int_bits=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], language: Option<&[char]>, int_bits: Option<i128>) -> Vec<(Text, Text)> {
    if language != Some(&cs("c")[..]) || int_bits != Some(32) || source.len().max(header.len()) > 128000 {
        return vec![];
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    let context = blank(&both);
    if re(r"\\(?:\r\n?|\n)|\?\?|%:").search(&both, 0).is_some() {
        return vec![];
    }
    let directive = re_m(r"^\s*#\s*(\w+)");
    if directive.find_all(&context).iter().any(|m| st(grp(&context, m, 1).unwrap()) != "define") {
        return vec![];
    }
    if re(r"\b(?:asm|__asm|__asm__|setjmp|longjmp|_Pragma|class|namespace|template|__attribute__|__declspec|typeof|__typeof__|__auto_type|_Generic|__LINE__|__COUNTER__)\b").search(&context, 0).is_some() {
        return vec![];
    }
    let Some(mut part) = view(source, name) else { return vec![] };
    match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => part.end = e,
        _ => return vec![],
    }
    let clean = &part.clean;
    let body: Text = slice(clean, part.opening + 1, part.end.saturating_sub(1)).to_vec();
    let mut macros: Vec<(Text, Text)> = vec![];
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})([^\n]*)")).find_all(&context) {
        let key = grp(&context, &m, 1).unwrap().to_vec();
        let val = grp(&context, &m, 2).unwrap().to_vec();
        match macros.iter_mut().find(|(k, _)| *k == key) {
            Some(e) => e.1 = val,
            None => macros.push((key, val)),
        }
    }
    let mut aliases = vec!["unsigned int".to_string()];
    let defs = re(r"\btypedef\s+([^;{}]+)\s+u32\s*;").find_all(&context);
    if !defs.is_empty()
        && defs.iter().all(|m| {
            let d = grp(&context, m, 1).unwrap();
            let words: Vec<String> = d.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(st).collect();
            words.join(" ") == "unsigned int"
        })
    {
        aliases.push("u32".to_string());
    }
    aliases.sort();
    let name_s = st(name);
    if macros.iter().any(|(k, _)| ["unsigned", "int", "u32"].contains(&st(k).as_str()) || st(k) == name_s) {
        return vec![];
    }
    let declaration = re(&format!(r"(?<=[;{{}}])\s*({})\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;", aliases.join("|")));
    let mut bindings: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    for hit in finditer(&declaration, clean, part.opening, part.end) {
        let hs = hit[0].unwrap();
        let prefix = slice(clean, part.opening + 1, hs);
        if !balanced(prefix, '{', '}') || !balanced(prefix, '(', ')') {
            continue;
        }
        let names = grp(clean, &hit, 2).unwrap();
        for v in re(IDENT).find_all(names) {
            let variable = names[v[0].unwrap()..v[1].unwrap()].to_vec();
            let sp = (hs, hit[1].unwrap());
            match bindings.iter_mut().find(|(k, _)| *k == variable) {
                Some((_, l)) => l.push(sp),
                None => bindings.push((variable, vec![sp])),
            }
        }
    }
    let mut eligible: Vec<Text> = vec![];
    for (variable, spans) in &bindings {
        let vs = st(variable);
        if spans.len() != 1 || macros.iter().any(|(k, _)| k == variable) || re(&format!(r"(?&)\s*\(*\s*\b{vs}\b")).search(&body, 0).is_some() {
            continue;
        }
        let (a, b) = spans[0];
        let mut others: Text = slice(clean, part.opening + 1, a).to_vec();
        others.extend(std::iter::repeat(' ').take(b - a));
        others.extend_from_slice(slice(clean, b, part.end));
        if re(&format!(r"(?:\b(?!return\b){IDENT}(?:\s+|(?=[(*]))|,)\s*[*()\s]*\b{vs}\b")).search(&others, 0).is_some() {
            continue;
        }
        let shadow = re(&format!(r"\b{vs}\b|[{{}};#]"));
        if macros.iter().any(|(_, r)| shadow.search(r, 0).is_some()) {
            continue;
        }
        if macros.iter().any(|(k, _)| re(&format!(r"\b{}\s*\([^;{{}}]*\b{vs}\b", st(k))).search(&body, 0).is_some()) {
            continue;
        }
        eligible.push(variable.clone());
    }
    let pattern = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT})\s*=\s*\(\s*({IDENT})\s*<<\s*({NUMBER})\s*\)\s*\+\s*({NUMBER})\s*;"
    ));
    let mut changes: Vec<Edit> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let (h1, h2, h3, h4) = (grp(clean, &hit, 1).unwrap(), grp(clean, &hit, 2).unwrap(), grp(clean, &hit, 3).unwrap(), grp(clean, &hit, 4).unwrap());
        if !(eligible.iter().any(|e| e == h1) && eligible.iter().any(|e| e == h2)) || h1 == h2 {
            continue;
        }
        let hs = hit[0].unwrap();
        if !balanced(slice(clean, part.opening + 1, hs), '(', ')') {
            continue;
        }
        let (Some(shift), Some(tag)) = (number(h3), number(h4)) else { continue };
        if !(1..=31).contains(&shift) || !(1..=0xffff_ffffu64).contains(&tag) {
            continue;
        }
        let (n1, n2, n3, n4) = (st(h1), st(h2), st(h3), st(h4));
        changes.push((hs, hit[1].unwrap(), cs(&format!("\n{n1} = {n2} << {n3}; {n1} += {n4};"))));
        if changes.len() == 32 {
            break;
        }
    }
    if changes.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<Edit>> = vec![changes.clone()];
    if changes.len() > 1 {
        groups.extend(changes.iter().map(|c| vec![c.clone()]));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for g in groups {
        let item = (cs(FAMILY), edit(source, &g));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_shift_repairs.variants" => {
            let language = if a[3] == "none" { None } else { Some(text(a[3])) };
            let bits = if a[4] == "none" { None } else { Some(a[4].parse::<i128>().unwrap()) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), language.as_deref(), bits), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
