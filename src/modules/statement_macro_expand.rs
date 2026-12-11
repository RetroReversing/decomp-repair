//! statement_macro_expand.py: a function-like `#define` used inside the function, written out where it is used.
use super::csource::{find, strip};
use super::pattern_repairs::{close_paren, find_text, finditer, group, re, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "statement_macro_expand";
const ID: &str = r"[A-Za-z_]\w*";
const MAX_DEPTH: usize = 4;

struct Macro {
    name: Text,
    params: Vec<Text>,
    body: Text,
    define: Text,
}

fn replace_first_empty(text: &[char], needle: &[char]) -> Text {
    match find_text(text, needle, 0) {
        Some(i) => [&text[..i], &text[i + needle.len()..]].concat(),
        None => text.to_vec(),
    }
}

/// `_macros(source, upto)`: the function-like macros defined before `upto`, in first-defined order, a redefinition
/// replacing the earlier entry in place.
fn macros(source: &[char], upto: usize) -> Vec<Macro> {
    let define = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({ID})\(([^)]*)\)[ \t]*((?:[^\n\\]|\\\n)*)$"));
    let ident = re(&format!(r"{ID}\Z"));
    let mut found: Vec<Macro> = vec![];
    for hit in finditer(&define, source, 0, upto) {
        let mut body = Vec::new();
        let raw = group(source, &hit, 3);
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == '\\' && raw.get(i + 1) == Some(&'\n') {
                body.push(' ');
                i += 2;
            } else {
                body.push(raw[i]);
                i += 1;
            }
        }
        let body = strip(&body).to_vec();
        let raw_params = group(source, &hit, 2);
        let params: Vec<Text> = if strip(raw_params).is_empty() {
            vec![]
        } else {
            raw_params.split(|&c| c == ',').map(|p| strip(p).to_vec()).filter(|p| !p.is_empty()).collect()
        };
        if find_text(raw_params, &cs("..."), 0).is_some() || body.contains(&'#') || params.iter().any(|p| ident.match_at(p, 0).is_none()) {
            continue;
        }
        let m = Macro { name: group(source, &hit, 1).to_vec(), params, body, define: slice(source, hit[0].unwrap(), hit[1].unwrap()).to_vec() };
        match found.iter_mut().find(|f| f.name == m.name) {
            Some(slot) => *slot = m,
            None => found.push(m),
        }
    }
    found
}

/// `_arguments(text, at)`: the arguments of the call whose `(` is at `at` and the position after its `)`.
fn arguments(text: &[char], at: usize) -> Option<(Vec<Text>, usize)> {
    let end = close_paren(text, at)?;
    let (mut args, mut depth, mut start) = (vec![], 0i32, at + 1);
    for pos in at + 1..end.saturating_sub(1) {
        let c = text[pos];
        if "([{".contains(c) {
            depth += 1;
        } else if ")]}".contains(c) {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            args.push(strip(&text[start..pos]).to_vec());
            start = pos + 1;
        }
    }
    args.push(strip(slice(text, start, end - 1)).to_vec());
    Some((args, end))
}

/// `_expand(text, macros, depth)`.
fn expand(text: &[char], defs: &[Macro], depth: usize) -> Option<Text> {
    if depth > MAX_DEPTH {
        return None;
    }
    let (mut out, mut pos) = (vec![], 0);
    let call_re = re(&format!(r"(?<![\w.>])({ID})\s*\("));
    // The preprocessor replaces a parameter wherever it is a whole token, member names after `->` or `.` included
    // (`obj->field` with a `field` parameter); only the macro *calls* below skip member names.
    let word = re(&format!(r"(?<!\w)({ID})\b"));
    for call in call_re.find_all(text) {
        let (cstart, cend) = (call[0].unwrap(), call[1].unwrap());
        let Some(def) = defs.iter().find(|d| d.name == group(text, &call, 1)) else { continue };
        if cstart < pos {
            continue;
        }
        let (mut args, end) = arguments(text, cend - 1)?;
        if def.params.is_empty() && args == vec![Vec::<char>::new()] {
            args = vec![];
        }
        if args.len() != def.params.len() {
            return None;
        }
        let replaced = super::csource::sub_with(&word, &def.body, |t, m| {
            let w = group(t, m, 1);
            match def.params.iter().rposition(|p| p == w) {
                Some(k) => args[k].clone(),
                None => w.to_vec(),
            }
        });
        let nested = expand(&replaced, defs, depth + 1)?;
        out.extend_from_slice(&text[pos..cstart]);
        out.extend(nested);
        pos = end;
    }
    out.extend_from_slice(&text[pos.min(text.len())..]);
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let defs = macros(source, sp.0);
    if defs.is_empty() {
        return vec![];
    }
    let text = slice(source, sp.0, sp.1);
    if !defs.iter().any(|m| re(&format!(r"(?<![\w.>]){}\s*\(", escape(&m.name).iter().collect::<String>())).search(text, 0).is_some()) {
        return vec![];
    }
    let Some(expanded) = expand(text, &defs, 0) else { return vec![] };
    if expanded == text {
        return vec![];
    }
    let mut child = source[..sp.0].to_vec();
    child.extend(expanded);
    child.extend_from_slice(&source[sp.1.min(source.len())..]);
    for m in &defs {
        let without = replace_first_empty(&child, &m.define);
        let call = re(&format!(r"(?<![\w.>#]){}\s*\(", escape(&m.name).iter().collect::<String>()));
        if call.search(&without, 0).is_none() {
            child = without;
        }
    }
    vec![(FAMILY.to_string(), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "statement_macro_expand.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
