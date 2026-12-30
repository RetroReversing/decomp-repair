//! tail_shape_repairs.py: four m2c shapes written back as the game had them (`negated_flag_return`, `early_base_local`,
//! `hardware_register_store`, `used_before_set`). Left to Python (`None`) where Python would raise: an unmatched
//! `index`/`rindex`/`re.match(...).end()`, or a substitution template containing a backslash.
use super::cs;
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{grp, span, strip, sub};
use super::escape;
use crate::scan::py_isspace;

const NEGATED: &str = "negated_flag_return";
const EARLY_BASE: &str = "early_base_local";
const HARDWARE: &str = "hardware_register_store";
const USED_BEFORE_SET: &str = "used_before_set";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

type Text = Vec<char>;
type R<T> = Result<T, ()>;

struct Func {
    span: (usize, usize),
    clean: Text,
    opening: usize,
    end: usize,
}

fn function(source: &[char], name: &[char]) -> Option<Func> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    Some(Func { span: sp, clean, opening, end })
}

fn esc(x: &[char]) -> String {
    String::from_iter(escape(x))
}
fn tx(x: &[char]) -> String {
    String::from_iter(x)
}

fn word_count(clean: &[char], var: &[char]) -> usize {
    re(&format!(r"(?<![\w.>]){}\b", tx(var))).find_all(clean).len()
}

fn drop_declaration(text: Text, name: &[char], var: &[char]) -> Text {
    let Some(f) = function(&text, name) else { return text };
    let inner = slice(&f.clean, f.opening, f.end);
    if word_count(inner, var) != 1 {
        return text;
    }
    let Some(d) = re_m(&format!(r"^[ \t]*[\w ]+?\s+{}\s*;[ \t]*\n", tx(var))).search(inner, 0) else { return text };
    let mut out = text[..f.opening + d[0].unwrap()].to_vec();
    out.extend_from_slice(&text[f.opening + d[1].unwrap()..]);
    out
}

/// Whether `var` is a plain local of the function: declared in its body, its address never taken.
fn own_local(f: &Func, var: &[char]) -> bool {
    let body = slice(&f.clean, f.opening, f.end);
    let v = esc(var);
    re_m(&format!(r"^[ \t]*(?!(?:return|goto|static|extern)\b)[A-Za-z_][\w ]*?[\s*]+{v}\s*(?:=[^;]*)?;")).search(body, 0).is_some()
        && re(&format!(r"(?<!(?&))(?&)\s*{v}\b")).search(body, 0).is_none()
}

fn negated(source: &[char], name: &[char], f: &Func) -> R<Vec<Text>> {
    let mut found = vec![];
    let pattern = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({NUMBER})\s*;[ \t]*\n[ \t]*if\s*\(\s*!\s*\("));
    let clean = &f.clean;
    for hit in finditer(&pattern, clean, f.opening, f.end) {
        let (hs, he) = span(&hit, 0);
        let (indent, var, value) = (grp(clean, &hit, 1).unwrap(), grp(clean, &hit, 2).unwrap(), grp(clean, &hit, 3).unwrap());
        let bang = (he.saturating_sub(3)..clean.len()).find(|&i| clean[i] == '!').ok_or(())?;
        let cond_open = (bang..clean.len()).find(|&i| clean[i] == '(').ok_or(())?;
        let cond_close = close_paren(clean, cond_open);
        let outer_open = (hs..cond_open).rev().find(|&i| clean[i] == '(').ok_or(())?;
        let outer_close = close_paren(clean, outer_open);
        let (Some(cond_close), Some(outer_close)) = (cond_close, outer_close) else { continue };
        let arm_pat = cs(&format!(r"\s*\{{\s*return\s+({NUMBER})\s*;\s*\}}\s*return\s+{}\s*;\s*\}}\s*$", tx(var)));
        let rest = slice(clean, outer_close, f.end);
        let Some(arm) = re(&tx(&arm_pat)).match_at(rest, 0) else { continue };
        if word_count(slice(clean, f.opening, f.end), var) != 3 {
            continue;
        }
        let other = &rest[arm[2].unwrap()..arm[3].unwrap()];
        let condition = slice(source, cond_open + 1, cond_close - 1);
        let mut text = source[..hs].to_vec();
        for p in [indent, &cs("if ("), condition, &cs(") {\n"), indent, &cs("    return "), value, &cs(";\n"), indent, &cs("}\n"), indent, &cs("return "), other, &cs(";\n}")] {
            text.extend_from_slice(p);
        }
        text.extend_from_slice(slice_from(source, f.end));
        found.push(drop_declaration(text, name, var));
    }
    Ok(found)
}

fn early_base(source: &[char], f: &Func) -> R<Vec<Text>> {
    let clean = &f.clean;
    let signature = slice(clean, f.span.0, f.opening);
    let from = signature.iter().rposition(|&c| c == '(');
    let tail: &[char] = match from {
        Some(p) => &signature[p..],
        None => &signature[signature.len().saturating_sub(1)..],
    };
    let params: Vec<Text> = finditer(&re(&format!(r"({IDENT})\s*(?=[,)])")), tail, 0, tail.len())
        .iter()
        .map(|m| grp(tail, m, 1).unwrap().to_vec())
        .collect();
    let mut found = vec![];
    let inner = re(&format!(r"M2C_FIELD\(\s*M2C_FIELD\(\s*({IDENT})\s*,\s*void\s*\*\*\s*,\s*({NUMBER})\s*\)\s*,"));
    let body = slice(clean, f.opening, f.end);
    let first_if = re(r"\bif\s*\(").search(body, 0);
    for hit in inner.find_all(body) {
        let first_close = first_if.as_ref().and_then(|m| close_paren(body, m[1].unwrap() - 1)).filter(|&c| c != 0);
        let (p, o) = (grp(body, &hit, 1).unwrap(), grp(body, &hit, 2).unwrap());
        let hs = hit[0].unwrap();
        let Some(first_close) = first_close else { continue };
        // a first test of the pointer itself guards the load
        let guards = first_if.as_ref().is_some_and(|m| {
            re(&format!(r"(?<![\w.>]){}\b(?!\s*(?:,|->|\[))", esc(p))).search(slice(body, m[1].unwrap() - 1, first_close), 0).is_some()
        });
        if !params.iter().any(|x| x == p) || hs < first_close || guards {
            continue;
        }
        let mut load = cs("M2C_FIELD(");
        for x in [p, &cs(", void **, "), o, &cs(")")] {
            load.extend_from_slice(x);
        }
        let written = format!(r"M2C_FIELD\(\s*{}\s*,\s*void\s*\*\*\s*,\s*{}\s*\)", tx(p), esc(o));
        if re(&written).find_all(body).len() != 1 || re(&format!(r"(?<![\w.>=!<]){}\s*=(?!=)", tx(p))).search(body, 0).is_some() {
            continue;
        }
        let line = body[..hs].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        if re(r"\s*if\s*\(").match_at(&body[line..], 0).is_none() {
            continue;
        }
        let at = f.opening + hs + "M2C_FIELD(".len();
        let m = re(&written).match_at(slice_from(clean, at), 0).ok_or(())?;
        let stop = at + m[1].unwrap();
        let mut text = source[..f.opening + 1].to_vec();
        text.extend(cs("\n    void *__repair_base = "));
        text.extend_from_slice(&load);
        text.push(';');
        text.extend_from_slice(slice(source, f.opening + 1, at));
        text.extend(cs("__repair_base"));
        text.extend_from_slice(slice_from(source, stop));
        found.push(text);
    }
    found.truncate(2);
    Ok(found)
}

fn hardware(source: &[char], f: &Func) -> Vec<Text> {
    let clean = &f.clean;
    let mut found = vec![];
    let mut outside = clean[..f.span.0].to_vec();
    outside.extend_from_slice(slice_from(clean, f.span.1));
    let body = slice(clean, f.opening, f.end);
    let mut symbols: Vec<Text> = vec![];
    for m in re(r"\bD_(A[0-9A-F]{7}|B[0-9A-F]{7})\b").find_all(body) {
        let s = grp(body, &m, 1).unwrap().to_vec();
        if !symbols.contains(&s) {
            symbols.push(s);
        }
    }
    symbols.sort();
    for symbol in symbols {
        let sy = tx(&symbol);
        let address = u64::from_str_radix(&sy, 16).unwrap();
        if !(0xA0000000..0xC0000000).contains(&address) {
            continue;
        }
        let kind: Text = match re(&format!(r"extern\s+(?:volatile\s+)?([\w ]+?)\s+D_{sy}\s*;")).search(&outside, 0) {
            Some(d) => strip(grp(&outside, &d, 1).unwrap()).to_vec(),
            None => cs("s32"),
        };
        let mut text = source.to_vec();
        let bl = blank(&text);
        let stores = re(&format!(r"(?<![\w.>*&])D_{sy}(?=\s*=(?!=))")).find_all(&bl);
        if stores.is_empty() {
            continue;
        }
        for m in stores.iter().rev() {
            let mut n = text[..m[0].unwrap()].to_vec();
            n.extend(cs("*(volatile "));
            n.extend_from_slice(&kind);
            n.extend(cs(&format!(" *)0x{sy}")));
            n.extend_from_slice(&text[m[1].unwrap()..]);
            text = n;
        }
        found.push(text);
    }
    found
}

fn squash(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn used_before_set(source: &[char], name: &[char], f: &Func) -> R<Vec<Text>> {
    let clean = &f.clean;
    let mut found = vec![];
    let pattern = re_m(&format!(
        r"^([ \t]*)([^;{{}}\n=]+?)\s*=(?!=)([^;{{}}]*);[ \t]*\n[ \t]*({IDENT})\s*=\s*([^;{{}}\n]+?)\s*;[ \t]*\n"
    ));
    for hit in finditer(&pattern, clean, f.opening + 1, f.end) {
        let (hs, he) = span(&hit, 0);
        let var = grp(clean, &hit, 4).unwrap();
        let (lv, back) = (strip(grp(clean, &hit, 2).unwrap()), strip(grp(clean, &hit, 5).unwrap()));
        let rhs_clean = grp(clean, &hit, 3).unwrap();
        if squash(lv) != squash(back) || word_count(rhs_clean, var) == 0 || !own_local(f, var) {
            continue;
        }
        let before = slice(clean, f.opening, hs);
        let later = slice(clean, he, f.end);
        if re(&format!(r"(?<![\w.>]){}\s*=(?!=)", tx(var))).search(before, 0).is_some() || word_count(later, var) > 0 {
            continue;
        }
        let (l0, l1) = span(&hit, 2);
        let lv_raw = strip(slice(source, l0, l1)).to_vec();
        if lv_raw.contains(&'\\') {
            return Err(());
        }
        let (r0, r1) = span(&hit, 3);
        let mut repl = cs("(");
        repl.extend_from_slice(&lv_raw);
        repl.push(')');
        let rhs = sub(&re(&format!(r"(?<![\w.>]){}\b", tx(var))), &repl, slice(source, r0, r1), 0);
        let mut text = source[..hs].to_vec();
        text.extend_from_slice(grp(clean, &hit, 1).unwrap());
        text.extend_from_slice(&lv_raw);
        text.extend(cs(" ="));
        text.extend_from_slice(&rhs);
        text.extend(cs(";\n"));
        text.extend_from_slice(slice_from(source, he));
        found.push(drop_declaration(text, name, var));
    }
    Ok(found)
}

/// `variants(source, name)`; `None`: the Python would raise.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(f) = function(source, name) else { return Some(vec![]) };
    let mut result: Vec<(String, Text)> = vec![];
    let makers: [(&str, R<Vec<Text>>); 4] = [
        (NEGATED, negated(source, name, &f)),
        (EARLY_BASE, early_base(source, &f)),
        (HARDWARE, Ok(hardware(source, &f))),
        (USED_BEFORE_SET, used_before_set(source, name, &f)),
    ];
    for (family, made) in makers {
        for text in made.ok()? {
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((family.to_string(), text));
            }
        }
    }
    result.truncate(6);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_shape_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod audit14_tests {
    use super::*;

    #[test]
    fn a_global_store_is_not_a_value_used_before_set() {
        let src = "extern u8 D;\nvoid f(void) {\n    u8 v;\n\n    v = D - 1;\n    D = v;\n    g(v);\n}\n";
        assert!(variants(&cs(src), &cs("f")).unwrap().iter().all(|(k, _)| k != USED_BEFORE_SET));
        let guarded = "void f(void *p) {\n    if (p != NULL) {\n        if (M2C_FIELD(M2C_FIELD(p, void **, 4), s32 *, 0) != 0) {\n            g();\n        }\n    }\n}\n";
        assert!(variants(&cs(guarded), &cs("f")).unwrap().iter().all(|(k, _)| k != EARLY_BASE));
    }
}
