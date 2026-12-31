//! tested_pointer_argument.py: a pointer the code has just tested through, passed on to a later call as one more argument.
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, slice_from};
use super::wave3_m_util::{find_ch, find_sub, grp, span, strip};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "tested_pointer_argument";
const LIMIT: usize = 12;
const PART: &str = r"(?:\.\w+|->\w+|\[\w+\])";

/// `variants(source, name, arch='', limit=LIMIT)`.
/// `unguarded`, without the children that pass a call an argument the target never sets (`call_slots::gains_fit`).
pub fn variants(source: &[char], name: &[char], arch: &[char], limit: usize, asm: &[char]) -> Vec<(Text, Text)> {
    let mut out = unguarded(source, name, arch, limit);
    out.retain(|(_, child)| super::call_slots::gains_fit(source, child, name, asm));
    out
}

fn unguarded(source: &[char], name: &[char], arch: &[char], limit: usize) -> Vec<(Text, Text)> {
    if !arch.is_empty() && !arch.starts_with(&['m', 'i', 'p', 's']) {
        return vec![];
    }
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(brace) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let Some(end) = close(&clean, brace, '{', '}') else { return vec![] };
    let test_re = re(&format!(
        r"\bif\s*\(\s*(?:\*\s*(?P<star>[A-Za-z_]\w*{PART}*)|(?P<index>[A-Za-z_]\w*{PART}*)\[0\])\s*[!=]="
    ));
    let call_re = re(r"\b(?P<callee>[A-Za-z_]\w*)\s*\(");
    let float = re(r"\b(?:f32|f64|float|double)\b|\.\.\.");
    let before: Text = slice(&clean, 0, sp.0).to_vec();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<(usize, Text)> = vec![];
    for test in finditer(&test_re, &clean, brace, end) {
        let value: Text = grp(&clean, &test, 1).or_else(|| grp(&clean, &test, 2)).unwrap().to_vec();
        for call in finditer(&call_re, &clean, test[1].unwrap(), end) {
            let callee: String = grp(&clean, &call, 1).unwrap().iter().collect();
            let decl = re(&format!(
                r"(?m)^[ \t]*(?:extern[ \t]+)?[A-Za-z_][\w \t]*[ \t*]\b{callee}[ \t]*\((?P<params>[^()]*)\)[ \t]*;"
            ));
            let Some(declared) = decl.search(&before, 0) else { continue };
            let params = grp(&before, &declared, 1).unwrap();
            let sp_ = strip(params);
            if sp_.is_empty() || sp_ == ['v', 'o', 'i', 'd'] || float.search(params, 0).is_some() {
                continue;
            }
            let (ce, cs_) = (call[1].unwrap(), call[0].unwrap());
            let Some(stop) = close_paren(&clean, ce - 1) else { continue };
            let args = strip(slice(source, ce, stop - 1));
            if args.is_empty() || find_sub(args, &value, 0).is_some() || seen.contains(&(cs_, value.clone())) {
                continue;
            }
            seen.push((cs_, value.clone()));
            let mut text: Text = source[..stop - 1].to_vec();
            text.extend(cs(", "));
            text.extend_from_slice(&value);
            text.extend_from_slice(slice_from(source, stop - 1));
            let (ps, pe) = span(&declared, 1);
            let mut cut: Text = text[..ps].to_vec();
            cut.extend_from_slice(&text[pe..]);
            out.push((cs(FAMILY), cut));
            if out.len() >= limit {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tested_pointer_argument.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { vec![] };
            let limit = if a.len() > 3 { int(a[3]) as usize } else { LIMIT };
            let asm = text(a.get(4).copied().unwrap_or("u:"));
            Some(list(&variants(&text(a[0]), &text(a[1]), &arch, limit, &asm), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
