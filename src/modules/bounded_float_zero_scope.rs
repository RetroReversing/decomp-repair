//! bounded_float_zero_scope.py: a bounded float lifetime carrier with an allocator-weight scope. Complete.
//! `variants` returns `None` ("ni") where Python's `float()` of a literal cannot be reproduced (a non-ASCII digit).
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::loop_weight_set_repairs::strip;
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::run_weight_scope::statement_end;
use super::{cs, escape, rx};
use crate::pyre::{IGNORECASE, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
pub const FAMILY: &str = "bounded_float_zero_scope";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"-?(?:\d+\.\d*|\.\d+)[fF]";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn rstrip(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) {
        b -= 1;
    }
    &t[..b]
}

fn count(t: &[char], c: char) -> isize {
    t.iter().filter(|&&x| x == c).count() as isize
}

/// `float(text)` for a decimal literal like `-1.5` (`None` when Python's float() might read it differently).
fn parse(t: &[char]) -> Option<f64> {
    let s: String = t.iter().collect();
    if !s.is_ascii() {
        return None;
    }
    s.parse().ok()
}

/// Python 3.12's `sum()` of floats (Neumaier compensated).
fn py_sum(values: &[f64]) -> f64 {
    let (mut f, mut c) = (0.0f64, 0.0f64);
    for &x in values {
        let t = f + x;
        if f.abs() >= x.abs() {
            c += (f - t) + x;
        } else {
            c += (x - t) + f;
        }
        f = t;
    }
    if c != 0.0 && c.is_finite() {
        f += c;
    }
    f
}

fn findall_group(pattern: &str, flags: u32, text: &[char]) -> Vec<Text> {
    finditer(&rx(&[&cs(pattern)], flags), text, 0, text.len()).iter().map(|m| group(text, m, 1).to_vec()).collect()
}

/// `variants(source, name, asm, flags=(), header='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], flags: &[Text], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let none: Option<Vec<(Text, Text)>> = Some(vec![]);
    let o1 = cs("-O1");
    if !flags.iter().any(|f| *f == o1)
        || rx(&[&cs(r"\bsdc1\s+\$(?:f20|fs0)\b")], IGNORECASE).search(asm, 0).is_none()
        || rx(&[&cs(r"\bsdc1\s+\$(?:f22|fs1)\b")], IGNORECASE).search(asm, 0).is_none()
    {
        return none;
    }
    let mut context = blank(source);
    context.push('\n');
    context.extend(blank(header));
    if re_m(r"^\s*#\s*(?:define|undef)\s+(?:s8|s32|f32)\b|\btypedef\b[^;]*\bvolatile\b[^;]*\b(?:s8|s32|f32)\s*;").search(&context, 0).is_some() {
        return none;
    }
    for t in findall_group(r"\btypedef\s+([^;]+?)\s+s8\s*;", 0, &context) {
        let t = strip(&t);
        if ![cs("signed char"), cs("unsigned char"), cs("char")].iter().any(|k| k.as_slice() == t) {
            return none;
        }
    }
    let Some(part) = view(source, name) else { return none };
    let body = slice(&part.clean, part.opening, part.end);
    if re(r"\b(?:volatile|goto|asm|__asm__|setjmp|longjmp|for|while|do|switch|case|default)\b").search(body, 0).is_some()
        || re_m(r"^\s*#").search(body, 0).is_some()
    {
        return none;
    }
    let mut floats: Vec<Text> = vec![];
    for d in findall_group(&format!(r"^\s*f32\s+({IDENT}(?:\s*,\s*{IDENT})*)\s*;"), MULTILINE, body) {
        for m in re(IDENT).find_all(&d) {
            floats.push(d[m[0].unwrap()..m[1].unwrap()].to_vec());
        }
    }
    let ints = findall_group(&format!(r"^\s*s32\s+({IDENT})\s*;"), MULTILINE, body);
    let inputs: BTreeSet<Text> = findall_group(&format!(r"\bextern\s+s8\s+({IDENT})\s*;"), 0, &context).into_iter().collect();
    let outputs: BTreeSet<Text> = findall_group(&format!(r"\bextern\s+s32\s+({IDENT})\s*;"), 0, &context).into_iter().collect();
    let macros: Vec<Text> = re_m(r"^\s*#\s*define\b(?:[^\n\\]|\\\n)*")
        .find_all(&context)
        .iter()
        .map(|m| context[m[0].unwrap()..m[1].unwrap()].to_vec())
        .collect();
    let mut result: Vec<(Text, Text)> = vec![];
    let ident = IDENT;
    for floating in &floats {
        if floats.iter().filter(|x| *x == floating).count() != 1 {
            continue;
        }
        let f = esc(floating);
        if re(&format!(r"(?&)\s*{f}\b|(?:\+\+|--)\s*{f}\b|\b{f}\s*(?:\+\+|--)")).search(body, 0).is_some()
            || re(&format!(r"\b(?!(?:if|while|for|switch|sizeof)\b){ident}\s*\([^;{{}}]*\b{f}\b")).search(body, 0).is_some()
        {
            continue;
        }
        let write_re = re(&format!(r"\b{f}\s*(?P<op>(?:<<|>>|[+\-*/%&|^])?=)(?!=)\s*(?P<rhs>[^;]+);"));
        let writes = finditer(&write_re, body, 0, body.len());
        if writes.is_empty() || group(body, &writes[0], 1) != cs("=").as_slice() || !inputs.contains(strip(group(body, &writes[0], 2))) {
            continue;
        }
        let input_name = strip(group(body, &writes[0], 2)).to_vec();
        let ie = esc(&input_name);
        let before = &part.clean[..part.opening];
        let lo = [before.iter().rposition(|&c| c == ';'), before.iter().rposition(|&c| c == '}')]
            .iter()
            .map(|p| p.map_or(-1isize, |x| x as isize))
            .max()
            .unwrap()
            + 1;
        if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+{ie}\b")).search(&context, 0).is_some()
            || re(&format!(r"\b(?:s8|u8|s16|u16|s32|u32|int|char|short|long|float|double)\s+{ie}\b")).search(body, 0).is_some()
            || re(&format!(r"\b{ie}\b")).search(slice(&part.clean, lo as usize, part.opening), 0).is_some()
        {
            continue;
        }
        let fre = re(&format!(r"\b{f}\b"));
        if macros.iter().any(|m| fre.search(m, 0).is_some()) {
            continue;
        }
        let w0s = writes[0][0].unwrap();
        let prefix = &body[..w0s];
        let last_line = &prefix[prefix.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)..];
        if count(prefix, '{') - count(prefix, '}') != 1
            || re_m(r"^[ \t]*$").search(last_line, 0).is_none()
            || re(r"\b(?:if|else|while|for|switch)\b[^;{}]*$").search(rstrip(prefix), 0).is_some()
        {
            continue;
        }
        let num_full = re(&format!(r"(?:{NUM})\Z"));
        let mut bad = false;
        let mut amounts: Vec<f64> = vec![];
        for w in &writes[1..] {
            let op = group(body, w, 1);
            let rhs = strip(group(body, w, 2));
            if !(op == cs("=").as_slice() || op == cs("+=").as_slice() || op == cs("-=").as_slice()) || num_full.match_at(rhs, 0).is_none() {
                bad = true;
                break;
            }
        }
        if bad {
            continue;
        }
        for w in &writes[1..] {
            let rhs = strip(group(body, w, 2));
            amounts.push(parse(&rhs[..rhs.len() - 1])?.abs());
        }
        if py_sum(&amounts) > 10000.0 {
            continue;
        }
        let after = &body[writes[0][1].unwrap()..];
        let Some(sm) = re(&format!(r"\s*if\s*\(\s*{f}\s*[<>]\s*{NUM}\s*\)")).match_at(after, 0) else { continue };
        let matched = &after[..sm[1].unwrap()];
        let lead = matched.iter().position(|&c| !py_isspace(c)).unwrap_or(matched.len());
        let block_start = part.opening + writes[0][1].unwrap() + sm[0].unwrap() + lead;
        let block_end = statement_end(&part.clean, block_start, part.end);
        if block_end < 0 {
            continue;
        }
        let block_end = block_end as usize;
        if re(&format!(r"\b(?:break|continue|goto|case|default)\b|(?<![\w?:]){ident}\s*:(?!:)")).search(slice(&part.clean, block_start, block_end), 0).is_some() {
            continue;
        }
        let store_re = re(&format!(r"\b({ident})\s*=\s*0\s*;"));
        let rest = slice(body, block_end - part.opening, body.len());
        for store in finditer(&store_re, rest, 0, rest.len()) {
            let out = group(rest, &store, 1).to_vec();
            if !outputs.contains(&out) {
                continue;
            }
            let start = block_end + store[0].unwrap();
            let stop = block_end + store[1].unwrap();
            for carrier in &ints {
                let c = esc(carrier);
                if re(&format!(r"\b{c}\b")).search(slice(&part.clean, stop, part.end), 0).is_some() || re(&format!(r"(?&)\s*{c}\b")).search(body, 0).is_some() {
                    continue;
                }
                if re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{c}|{f}|{})\b", esc(&out))).search(&context, 0).is_some() {
                    continue;
                }
                let cc: String = carrier.iter().collect();
                let ff: String = floating.iter().collect();
                let oo: String = out.iter().collect();
                let replacement = cs(&format!("{{ {cc} = (s32){ff}; {oo} = {cc} & ~{cc}; }}"));
                let e: Vec<Edit> = vec![(block_start, block_start, cs("do { ")), (block_end, block_end, cs(" } while (0);")), (start, stop, replacement)];
                result.push((cs(FAMILY), edit(source, &e)));
            }
        }
    }
    result.truncate(32);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    if a.len() != 5 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "bounded_float_zero_scope.variants" => {
            let flags: Vec<Text> = items(a[3]).into_iter().map(text).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags, &text(a[4])) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => Some("ni".into()),
    }
}
