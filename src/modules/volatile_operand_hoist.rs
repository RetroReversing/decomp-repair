//! volatile_operand_hoist.py: a volatile read held in a local ahead of the assignment of the operand it is added to. Complete.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::wave3_m_util::{strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "volatile_operand_hoist";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";
const WORD: [&str; 7] = ["int", "s32", "u32", "unsigned int", "u16", "s16", "long"];

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_inline_types(text)`: inline function name -> return type (later definitions win).
fn inline_types(text: &[char]) -> Vec<(Text, Text)> {
    let pattern = re(&format!(r"(?:static\s+inline|inline\s+static|inline)\s+([A-Za-z_][\w ]*?\*?)\s*({ID})\s*\("));
    let blanked = blank(text);
    let spaces = re(r"\s+");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in pattern.find_all(&blanked) {
        let ty = strip(&sub(&spaces, &[' '], group(&blanked, &m, 1), 0)).to_vec();
        let n = group(&blanked, &m, 2).to_vec();
        match out.iter_mut().find(|e| e.0 == n) {
            Some(e) => e.1 = ty,
            None => out.push((n, ty)),
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let mut head = header.to_vec();
    head.push('\n');
    head.extend_from_slice(slice(source, 0, span.0));
    let inlines = inline_types(&head);
    let region = slice(&clean, opening, end).to_vec();
    let mut volatile_names: Vec<Text> = vec![];
    let vol = re_m(&format!(r"^[ \t]*[^;(){{}}\n]*\bvolatile\b[^;(){{}}\n]*?({ID})\s*;"));
    for m in vol.find_all(&region) {
        let n = group(&region, &m, 1).to_vec();
        if !volatile_names.contains(&n) {
            volatile_names.push(n);
        }
    }
    if inlines.is_empty() || volatile_names.is_empty() {
        return vec![];
    }
    let taken: Vec<Text> = re(r"[A-Za-z_]\w*").find_all(source).iter().map(|m| group(source, m, 0).to_vec()).collect();
    let pair = re(&format!(
        r"(?P<indent>[ \t]*)(?P<local>{ID})\s*=(?!=)\s*(?P<rhs>[^;{{}}]+);[ \t]*\n(?P<gap>[ \t]*)(?P<call>{ID})\s*\((?P<args>[^;{{}}]*)\)\s*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&pair, &clean, opening, end) {
        let call = group(&clean, &hit, 5);
        if ["if", "while", "for", "return", "switch"].iter().any(|k| call == &cs(k)[..]) {
            continue;
        }
        let rhs = group(&clean, &hit, 3);
        if re(&format!(r"\b{ID}\s*\(")).search(rhs, 0).is_some() {
            continue;
        }
        if re(r"\bvolatile\b").search(rhs, 0).is_some()
            || volatile_names.iter().any(|v| re(&format!(r"\*\s*{0}\b|\b{0}\s*(?:\[|->|\.)", esc(v))).search(rhs, 0).is_some())
        {
            continue;
        }
        let local = group(&clean, &hit, 2);
        let args = group(&clean, &hit, 6).to_vec();
        let finder = re(&format!(r"(?P<x>(?P<fn>{ID})\s*\(\s*(?P<arg>{ID})\s*\))\s*(?P<op>[-+])\s*{}\b", esc(local)));
        let mut found: Option<(Text, Text)> = None;
        for m in finder.find_all(&args) {
            let (x, f, arg) = (group(&args, &m, 1).to_vec(), group(&args, &m, 2), group(&args, &m, 3));
            if let Some(kind) = inlines.iter().find(|e| e.0 == f).map(|e| e.1.clone()) {
                if volatile_names.iter().any(|v| v == arg) && WORD.iter().any(|w| kind == cs(w)) {
                    found = Some((x, kind));
                    break;
                }
            }
        }
        let Some((x, kind)) = found else { continue };
        let mut fresh = cs("__repair_volatile_read");
        while taken.contains(&fresh) {
            fresh.push('_');
        }
        let (args_start, args_end) = (hit[12].unwrap(), hit[13].unwrap());
        let call_args = slice(source, args_start, args_end).to_vec();
        let new_args = {
            let at = (0..=call_args.len().saturating_sub(x.len())).find(|&i| call_args[i..].starts_with(&x));
            match at {
                Some(i) if call_args.len() >= x.len() => {
                    let mut v = call_args[..i].to_vec();
                    v.extend_from_slice(&fresh);
                    v.extend_from_slice(&call_args[i + x.len()..]);
                    v
                }
                _ => call_args.clone(),
            }
        };
        let mut text: Text = slice(source, 0, hit[0].unwrap()).to_vec();
        text.extend_from_slice(group(&clean, &hit, 1));
        text.extend_from_slice(&fresh);
        text.extend(cs(" = "));
        text.extend_from_slice(&x);
        text.extend(cs(";\n"));
        text.extend_from_slice(slice(source, hit[0].unwrap(), args_start));
        text.extend_from_slice(&new_args);
        text.extend_from_slice(slice_from(source, args_end));
        let mut decl: Text = cs("\n  ");
        decl.extend_from_slice(&kind);
        decl.push(' ');
        decl.extend_from_slice(&fresh);
        decl.push(';');
        let mut full = slice(&text, 0, opening + 1).to_vec();
        full.extend_from_slice(&decl);
        full.extend_from_slice(slice_from(&text, opening + 1));
        if full != source && out.iter().all(|(_, t)| *t != full) {
            out.push((cs(FAMILY), full));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_operand_hoist.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
