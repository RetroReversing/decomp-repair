//! loop_guard_pointer_sink.py: a pointer to a global set before a `for` loop that reads through it, set inside the
//! loop's entry guard instead.
use super::c_scan;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

/// `_parts(header)`: INIT, COND, INCR of a `for` header's text, or `None`.
fn parts(header: &[char]) -> Option<[Text; 3]> {
    let cuts = crate::scan::top_offsets(header, &[';'], 2)?;
    if cuts.len() != 2 { return None; }
    let strip = |t: &[char]| rstrip(lstrip(t)).to_vec();
    let p = [strip(&header[..cuts[0]]), strip(&header[cuts[0] + 1..cuts[1]]), strip(&header[cuts[1] + 1..])];
    if p.iter().all(|x| !x.is_empty()) { Some(p) } else { None }
}

/// `_indent(text, by='    ')`.
fn indent_text(text: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        let mut j = i;
        while j < text.len() {
            let c = text[j];
            j += 1;
            if c == '\n' || c == '\x0b' || c == '\x0c' || c == '\x1c' || c == '\x1d' || c == '\x1e' || c == '\u{85}' || c == '\u{2028}' || c == '\u{2029}' { break; }
            if c == '\r' { if j < text.len() && text[j] == '\n' { j += 1; } break; }
        }
        let line = &text[i..j];
        if line.iter().any(|&c| !py_isspace(c)) { out.extend(cs("    ")); }
        out.extend_from_slice(line);
        i = j;
    }
    out
}

/// `variants(source, name)`. `None` (keep the Python): the helper scanners refuse the arguments.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let end = part.end - 1;
    let mut found: Vec<(Text, Text)> = vec![];
    let set = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*((?&)\s*[A-Za-z_]\w*|[A-Za-z_]\w*)\s*;[ \t]*\n");
    let for_re = re_m(r"^([ \t]*)for\s*\(");
    let continue_re = re(r"\bcontinue\b");
    let cond_re = re(r"\w\s*\(|\+\+|--|[^=!<>]=[^=]");
    for hit in finditer(&set, clean, part.opening + 1, end) {
        let (pointer, value) = (group(clean, &hit, 2), group(clean, &hit, 3));
        let v = {
            let mut k = 0;
            while k < value.len() && value[k] == '&' { k += 1; }
            rstrip(lstrip(&value[k..]))
        };
        if pointer == v { continue; }
        let block = c_scan::enclosing_block(clean, hit[0].unwrap() as isize, part.opening as isize)?;
        let block_end = if block >= 0 { c_scan::close(clean, block, &['{'], &['}'])? } else { -1 };
        if block < 0 || block_end < 0 { continue; }
        let mention = re(&format!(r"(?<![\w.>]){}\b", escape(pointer).iter().collect::<String>()));
        let hit_end = hit[1].unwrap();
        let limit = &clean[..(block_end as usize).min(clean.len())];
        for lp in finditer(&for_re, limit, hit_end, limit.len()) {
            let paren = lp[1].unwrap() - 1;
            let paren_end = c_scan::close(clean, paren as isize, &['('], &[')'])?;
            if paren_end < 0 { break; }
            let mut brace = paren_end as usize + 1;
            while brace < clean.len() && py_isspace(clean[brace]) { brace += 1; }
            if brace >= clean.len() || clean[brace] != '{' { break; }
            let brace_end = c_scan::close(clean, brace as isize, &['{'], &['}'])?;
            let ps = parts(slice(clean, paren + 1, paren_end as usize));
            if brace_end < 0 { break; }
            let brace_end = brace_end as usize;
            let body = slice(clean, brace + 1, brace_end);
            let Some(ps) = ps else { break };
            let before_loop = &clean[..lp[0].unwrap()];
            let upto_end = &clean[..end.min(clean.len())];
            if mention.search(before_loop, hit_end).is_some()
                || (brace_end + 1 <= end && mention.search(upto_end, brace_end + 1).is_some())
                || mention.search(body, 0).is_none()
                || continue_re.search(body, 0).is_some()
                || cond_re.search(&ps[1], 0).is_some()
            { break; }
            let [init, cond, incr] = ps;
            let indent = group(clean, &lp, 1);
            let text = slice(source, brace + 1, brace_end);
            let mut n = text.len();
            while n > 0 && (text[n - 1] == ' ' || text[n - 1] == '\t') { n -= 1; }
            let inner = indent_text(&text[..n]);
            let s = |t: &[char]| t.iter().collect::<String>();
            let (ind, pt, vl) = (s(indent), s(pointer), s(value));
            let set_line = format!("{ind}    {pt} = {vl};\n");
            let as_do = format!("{ind}{};\n{ind}if ({}) {{\n{set_line}{ind}    do {{{}{ind}        {};\n{ind}    }} while ({});\n{ind}}}", s(&init), s(&cond), s(&inner), s(&incr), s(&cond));
            let as_for = format!("{ind}{};\n{ind}if ({}) {{\n{set_line}{ind}    for (; {}; {}) {{{}{ind}    }}\n{ind}}}", s(&init), s(&cond), s(&cond), s(&incr), s(&inner));
            let (hs, he) = span(&hit, 0);
            for replacement in [as_do, as_for] {
                found.push((cs("loop_guard_pointer_sink"), edit(source, &[(hs, he, vec![]), (lp[0].unwrap(), brace_end + 1, cs(&replacement))])));
            }
            break;
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_guard_pointer_sink.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
