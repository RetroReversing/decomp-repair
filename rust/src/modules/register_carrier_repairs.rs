//! register_carrier_repairs.py: m2c's `var_aN` (a register's leftover value it passed as an extra argument) taken out again.
//! Texts are `&[char]`, every index a code-point offset.
//!
//! One difference from the Python: it visits `set(callees)` in hash order when it trims the callees' prototypes; this
//! visits them in first-use order. The answer differs only when two callees' prototypes both shrink and the shrinking
//! changes where a later prototype search starts (the search is on `whole[:span[0]]`), which no draft shape produces.
use super::csource::{blank, find, rfind_char, strip, sub, sub_with};
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from};
use super::cs;

const FAMILY: &str = "register_carrier_argument";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { super::escape(t).iter().collect() }

/// `str.split(',')`.
fn split_comma(t: &[char]) -> Vec<&[char]> { t.split(|&c| c == ',').collect() }

fn join(parts: &[Text], sep: &str) -> Text {
    let mut out = vec![];
    for (i, p) in parts.iter().enumerate() {
        if i > 0 { out.extend(cs(sep)); }
        out.extend_from_slice(p);
    }
    out
}

/// `re.sub(pattern, '', text, count=1)`.
fn sub_first(re: &crate::pyre::Regex, t: &[char], repl: &[char]) -> Text {
    match re.search(t, 0) {
        Some(m) => {
            let mut out = t[..m[0].unwrap()].to_vec();
            out.extend_from_slice(repl);
            out.extend_from_slice(&t[m[1].unwrap()..]);
            out
        }
        None => t.to_vec(),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = super::csource::find_char(&clean[..span.1.min(clean.len())], '{', span.0);
    let end = if opening >= 0 { close(&clean, opening as usize, '{', '}') } else { None };
    let Some(end) = end else { return vec![] };
    let opening = opening as usize;
    let signature = slice(&clean, span.0, opening);
    let sig_params = &signature[(rfind_char(signature, '(', signature.len()) + 1) as usize..];
    let params: Vec<Text> = re(&format!(r"({IDENT})\s*(?:,|\))")).find_all(sig_params).iter().map(|m| group(sig_params, m, 1).to_vec()).collect();
    let mut vars: Vec<char> = re(r"\bvar_a([0-3])\b").find_all(slice(&clean, opening, end)).iter().map(|m| clean[opening + m[2].unwrap()]).collect();
    vars.sort();
    vars.dedup();
    let mut result = vec![];
    for var in vars {
        let v = format!("var_a{var}");
        let register = var.to_digit(10).unwrap() as usize;
        let body = slice(source, opening, end);
        let cbody = slice(&clean, opening, end);
        let Some(first) = re_m(&format!(r"^[ \t]*{v}\s*=\s*({IDENT})\s*;[ \t]*\n")).search(cbody, 0) else { continue };
        let param = group(cbody, &first, 1).to_vec();
        if !params.contains(&param) { continue; }
        let p = esc(&param);
        let mut text = body.to_vec();
        // set inside a comma: `(v = K, (cond))` -> `(cond)`
        text = sub(&re(&format!(r"\(\s*{v}\s*=\s*[^,;()]*(?:\([^()]*\)[^,;()]*)*,\s*")), &text, &['(']);
        // copies: `x = v;` -> `x = param;`
        text = sub_with(&re_m(&format!(r"^([ \t]*{IDENT}\s*=\s*){v}\s*;")), &text, |t, m| {
            let mut r = group(t, m, 1).to_vec();
            r.extend_from_slice(&param);
            r.push(';');
            r
        });
        // the first assignment goes
        text = sub_first(&re_m(&format!(r"^[ \t]*{v}\s*=\s*{p}\s*;[ \t]*\n")), &text, &[]);
        // the trailing argument in the register's own position goes, and the callee's prototype loses it
        let mut callees: Vec<Text> = vec![];
        let mut arity: Vec<(Text, usize)> = vec![];
        let mut real = false;
        let vt = cs(&v);
        text = sub_with(&re(&format!(r"({IDENT})\(([^()]*(?:\([^()]*\)[^()]*)*)\)")), &text, |t, m| {
            let f = group(t, m, 1).to_vec();
            let parts: Vec<Text> = split_comma(group(t, m, 2)).iter().map(|x| strip(x).to_vec()).collect();
            let n = parts.len();
            if parts[..n - 1].contains(&vt) || (parts[n - 1] == vt && n - 1 == register) {
                real = true;
                return slice(t, m[0].unwrap(), m[1].unwrap()).to_vec();
            }
            if parts[n - 1] == vt {
                callees.push(f.clone());
                match arity.iter_mut().find(|(k, _)| *k == f) {
                    Some((_, a)) => *a = n,
                    None => arity.push((f.clone(), n)),
                }
                let mut r = f;
                r.push('(');
                r.extend(join(&parts[..n - 1], ", "));
                r.push(')');
                return r;
            }
            slice(t, m[0].unwrap(), m[1].unwrap()).to_vec()
        });
        let stripped = sub(&re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{v}\s*;")), &text, &[]);
        if re(&format!(r"(?<![\w.>]){v}\b")).search(&stripped, 0).is_some() { continue; }
        if callees.is_empty() || real { continue; }
        text = sub_first(&re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{v}\s*;[ \t]*\n")), &text, &[]);
        let mut whole = slice(source, 0, opening).to_vec();
        whole.extend_from_slice(&text);
        whole.extend_from_slice(slice_from(source, end));
        let mut outside_ok = true;
        let mut seen: Vec<&Text> = vec![];
        for callee in &callees {
            if seen.contains(&callee) { continue; }
            seen.push(callee);
            let head = slice(&whole, 0, span.0).to_vec();
            let Some(proto) = re_m(&format!(r"^([^\n;{{}}]*\b{}\s*\()([^()]*)\)\s*;", esc(callee))).search(&head, 0) else { continue };
            let (ps, pe) = (proto[4].unwrap(), proto[5].unwrap());
            let parts: Vec<Text> = split_comma(&head[ps..pe]).iter().map(|x| strip(x).to_vec()).collect();
            let want = arity.iter().find(|(k, _)| k == callee).map(|(_, a)| *a);
            if Some(parts.len()) != want { outside_ok = false; break; }
            let mut next = whole[..ps].to_vec();
            next.extend(join(&parts[..parts.len() - 1], ", "));
            next.extend_from_slice(slice_from(&whole, pe));
            whole = next;
        }
        if outside_ok && whole != source { result.push((FAMILY.to_string(), whole)); }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "register_carrier_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
