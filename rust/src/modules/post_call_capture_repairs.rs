//! post_call_capture_repairs.py: delay an unescaped local narrow capture until after its sole intervening call.
//! Complete for every argument (no keep-Python domain).
use super::call_lifetime_repairs::block_path;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, split_args, IDENT, INTEGER};
use super::pattern_repairs::{close_paren, group, re, re_m, rstrip, slice, span, Edit};
use super::repair_source_view::read;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "post_call_narrow_capture";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn count(pattern: &str, text: &[char]) -> usize {
    re(pattern).find_all(text).len()
}

/// `variants(source, name, header='', arch=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<(String, Text)> {
    let Some(part) = read(source, name) else { return vec![] };
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    if re(r"\b(?:volatile|asm|__asm__|goto|setjmp|longjmp)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut macros: Vec<Text> = vec![];
    for m in re_m(&format!(r"^\s*#\s*define\s+({IDENT})")).find_all(&context) {
        let w = group(&context, &m, 1).to_vec();
        if !macros.contains(&w) {
            macros.push(w);
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    let clean = &part.clean;
    let body = part.body();
    let pattern = re(&format!(r"\b({INTEGER})\s+({IDENT})\s*=\s*(\(\s*({INTEGER})\s*\)\s*({IDENT}))\s*;"));
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    let semi = re(r"\s*;");
    let decls_only = re(&format!(r"(?:\s*{IDENT}\s*\*?\s*{IDENT}\s*;\s*)+\Z"));
    let body_has = |t: &[char]| t.iter().any(|&c| !crate::scan::py_isspace(c));
    for d in pattern.find_all(clean) {
        let (d0, d1) = span(&d, 0);
        if !(part.opening < d0 && d0 < part.end) {
            continue;
        }
        let t1 = group(clean, &d, 1);
        let t4 = group(clean, &d, 4);
        let abi = scalar(t4, &context, arch, &[]);
        match abi {
            Some((bits, _)) if bits == 8 || bits == 16 => {}
            _ => continue,
        }
        match scalar(t1, &context, arch, &[]) {
            Some((32, _)) => {}
            _ => continue,
        }
        let dest = group(clean, &d, 2);
        let operand = group(clean, &d, 5);
        let (de, oe) = (esc(dest), esc(operand));
        if count(&format!(r"\b{INTEGER}\s+\**\s*{de}\b"), body) != 1 {
            continue;
        }
        if re(&format!(r"\b{INTEGER}\s+{oe}\s*[;=]")).search(body, 0).is_none() {
            continue;
        }
        if re(&format!(r"(?<!&)&(?!&)\s*\(*\s*(?:{de}|{oe})\b")).search(body, 0).is_some() {
            continue;
        }
        if count(&format!(r"\b{INTEGER}\s+\**\s*{oe}\b"), body) != 1 {
            continue;
        }
        let region = slice(clean, d1, part.end);
        for call in call_re.find_all(region) {
            let start = d1 + call[0].unwrap();
            let opening = d1 + call[1].unwrap() - 1;
            let Some(end) = close_paren(clean, opening) else { continue };
            let Some(sm) = semi.match_at(clean, end) else { continue };
            let stop = end + sm[1].unwrap() - sm[0].unwrap();
            if block_path(&part, d0) != block_path(&part, start) {
                continue;
            }
            let before = rstrip(slice(clean, 0, start));
            if let Some(&last) = before.last() {
                if !";{}".contains(last) {
                    continue;
                }
            }
            let between = slice(clean, d1, start);
            if body_has(between) && decls_only.match_at(between, 0).is_none() {
                continue;
            }
            let args = slice(clean, opening + 1, end - 1);
            let spans = split_args(args);
            let hits: Vec<(usize, usize)> = spans
                .iter()
                .copied()
                .filter(|&(a, b)| {
                    let t = &args[a..b];
                    let mut lo = 0;
                    let mut hi = t.len();
                    while lo < hi && crate::scan::py_isspace(t[lo]) {
                        lo += 1;
                    }
                    while hi > lo && crate::scan::py_isspace(t[hi - 1]) {
                        hi -= 1;
                    }
                    &t[lo..hi] == dest
                })
                .collect();
            if hits.len() != 1 || count(&format!(r"\b{de}\b"), args) != 1 {
                continue;
            }
            if re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|{IDENT}\s*\(")).search(args, 0).is_some() {
                continue;
            }
            let seg = slice(clean, d0, stop);
            let used: Vec<Text> = re(IDENT).find_all(seg).iter().map(|m| group(seg, m, 0).to_vec()).collect();
            if macros.iter().any(|m| used.contains(m)) {
                continue;
            }
            let (a, b) = hits[0];
            let mut newargs: Text = args[..a].to_vec();
            newargs.extend_from_slice(group(clean, &d, 3));
            newargs.extend_from_slice(&args[b..]);
            let mut calltext: Text = source[start..opening + 1].to_vec();
            calltext.extend_from_slice(&newargs);
            calltext.extend_from_slice(&source[end - 1..stop]);
            calltext.push('\n');
            calltext.extend_from_slice(dest);
            calltext.extend(cs(" = "));
            calltext.extend_from_slice(group(clean, &d, 3));
            calltext.push(';');
            let mut decl: Text = t1.to_vec();
            decl.push(' ');
            decl.extend_from_slice(dest);
            decl.push(';');
            let edits: Vec<Edit> = vec![(d0, d1, decl), (start, stop, calltext)];
            result.push((FAMILY.to_string(), edit(source, &edits)));
            if result.len() >= 4 {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "post_call_capture_repairs.variants" => {
            let ar = if a[3] == "none" { None } else { Some(text(a[3])) };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), ar.as_deref());
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
