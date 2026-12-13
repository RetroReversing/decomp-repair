//! sink_float_constant_past_call.py: a float-local constant initialization moved past the call that follows it.
use super::csource::find;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};
use super::{cs, escape};

type Text = Vec<char>;

fn rg(p: &str, t: &[char]) -> bool {
    re(p).search(t, 0).is_some()
}

/// `variants(source, name, header='')`: `[(family, new_source)]`, at most 8.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let (part, span_) = (view(source, name), find(source, name));
    let mut macros = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let (Some(part), Some(span_)) = (part, span_) else { return vec![] };
    if rg(r"\b(?:volatile|asm|__asm__)\b", slice(&part.clean, span_.0, part.end)) {
        return vec![];
    }
    if rg(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;|(?m:^\s*#\s*(?:define|undef)\s+f32\b)", &macros) {
        return vec![];
    }
    let pair = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<local>{IDENT})\s*=\s*[-+]?\d+\.\d*[fF]\s*;[ \t]*\n(?P<callline>[ \t]*{IDENT}\s*=\s*[^;{{}}\n]*\b{IDENT}\s*\([^;{{}}\n]*;)"
    ));
    let (local_g, call_g) = (pair.names["local"], pair.names["callline"]);
    let mut out = vec![];
    for hit in finditer(&pair, &part.clean, part.opening + 1, part.end) {
        let local: String = group(&part.clean, &hit, local_g).iter().collect();
        let local = &local;
        let (hs, he) = span(&hit, 0);
        let call_start = span(&hit, call_g).0;
        let callline = &part.clean[call_start..he];
        let body = slice(&part.clean, part.opening, part.end);
        let esc: String = escape(&cs(local)).iter().collect();
        let declared = re_m(&format!(r"^\s*f32\s+{esc}\s*;")).find_all(body).len();
        if declared != 1
            || rg(&format!(r"(?&)\s*\(*\s*{esc}\b"), slice(&part.clean, span_.0, part.end))
            || rg(&format!(r"\b{esc}\b"), callline)
            || rg(&format!(r"(?m)^\s*#\s*(?:define|undef)\s+[^\n]*\b{esc}\b"), &macros)
            || rg(r"/[*/]|#", slice(source, hs, he))
        {
            continue;
        }
        let first = rstrip(slice(source, hs, call_start)).to_vec();
        let second = slice(source, call_start, he);
        let mut repl = second.to_vec();
        repl.push('\n');
        repl.extend(first);
        out.push((cs("sink_float_constant_past_call"), edit(source, &[(hs, he, repl)])));
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sink_float_constant_past_call.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
