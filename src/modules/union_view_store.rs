//! union_view_store.py: a float stored as a word through a block-scoped union, written as the plain float store. Complete.
//! `variants` answers `None` (`ni`) only where the Python raises (the temporary_hoist child raising).
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, slice};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "union_view_store_plain";
const FAMILY_SHARED: &str = "union_view_store_plain_shared";
const SHARED_LIMIT: usize = 8;
const FLOAT: [&str; 2] = ["f32", "float"];
const INTEGER: [&str; 8] = ["int", "s32", "u32", "unsigned", "unsigned int", "long", "signed int", "\0"];
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
const TYPE: &str = r"(?:(?:unsigned|signed|const|volatile)\s+)*(?:unsigned|double|float|short|long|char|f32|s32|u32|int|f64|s64|u64|s16|u16|s8|u8)";

fn union_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        let base = format!(r"\(?\s*({IDENT})\s*\)?");
        let p = format!(
            r"\{{\s*union\s*\{{\s*({TYPE})\s+({IDENT})\s*;\s*({TYPE})\s+({IDENT})\s*;\s*\}}\s*({IDENT})\s*;\s*\5\s*\.\s*(\2|\4)\s*=(?!=)\s*(.+?)\s*;\s*\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*{base}\s*(?:\+\s*({NUMBER})\s*)?\)\s*=(?!=)\s*\5\s*\.\s*(\2|\4)\s*;\s*\}}"
        );
        rx(&[&cs(&p)], DOTALL)
    })
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn norm(t: &[char]) -> String {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(st).collect::<Vec<_>>().join(" ")
}

/// (begin, stop, replacement) of each union-view store of a float as a word in clean[start:end].
fn blocks(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, Text)> {
    let mut found = vec![];
    let region = slice(clean, start, end);
    for hit in re(r"\{\s*union\b").find_all(region) {
        let position = start + hit[0].unwrap();
        let Some(m) = union_re().match_at(source, position) else { continue };
        let g = |k: usize| group(source, &m, k);
        let (first, f1, second, f2, var, written, value, kind, base, read) = (g(1), g(2), g(3), g(4), g(5), g(6), g(7), g(8), g(9), g(11));
        let offset = if m[2 * 10].is_some() { Some(g(10)) } else { None };
        // types = {f1: first.strip(), f2: second.strip()}: the later key wins
        let ty_of = |k: &[char]| if k == f2 { strip(second) } else { strip(first) };
        let _ = f1;
        let tw = st(ty_of(written));
        let tr = st(ty_of(read));
        if written == read || !FLOAT.contains(&tw.as_str()) || !INTEGER.contains(&tr.as_str()) || !INTEGER.contains(&norm(kind).as_str()) {
            continue;
        }
        if re(&format!(r"(?<![\w.]){}\b", st(&escape(var)))).search(value, 0).is_some() {
            continue;
        }
        let mut address: Text = cs("(char *)");
        address.extend_from_slice(base);
        if let Some(o) = offset {
            if !o.is_empty() {
                address.extend(cs(" + "));
                address.extend_from_slice(o);
            }
        }
        let mut rep: Text = cs("*(");
        rep.extend(ty_of(written));
        rep.extend(cs(" *)("));
        rep.extend(address);
        rep.extend(cs(") = "));
        rep.extend_from_slice(strip(value));
        rep.push(';');
        found.push((m[0].unwrap(), m[1].unwrap(), rep));
    }
    found
}

fn splice1(s: &[char], b: usize, e: usize, t: &[char]) -> Text {
    let mut o = s[..b].to_vec();
    o.extend_from_slice(t);
    o.extend_from_slice(&s[e..]);
    o
}

/// `variants(source, name)`. `None`: Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let region = slice(&clean, part.0, part.1);
    let Some(def) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", st(&escape(name)))).search(region, 0) else { return Some(vec![]) };
    let opening = part.0 + def[1].unwrap() - 1;
    let end = close(&clean, opening, '{', '}').unwrap_or(part.1);
    let bl = blocks(source, &clean, opening + 1, end.saturating_sub(1));
    let mut result: Vec<(String, Text)> = vec![];
    for (b, e, t) in &bl {
        result.push((FAMILY.into(), splice1(source, *b, *e, t)));
    }
    let mut done = source.to_vec();
    for (b, e, t) in bl.iter().rev() {
        done = splice1(&done, *b, *e, t);
    }
    if bl.len() > 1 {
        result.push((FAMILY.into(), done.clone()));
    }
    if !bl.is_empty() {
        result.extend(shared(&done, name)?);
    }
    Some(result)
}

fn shared(plain: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let declared: BTreeSet<Text> = re(r"\b(\w+)\s*[;,]").find_all(plain).iter().map(|m| group(plain, m, 1).to_vec()).collect();
    let mut kept = vec![];
    let local_re = re(r"\bf32\s+(\w+)\s*;");
    for (_, text) in super::temporary_hoist_repairs::variants(plain, name, &[], None)?.iter().map(|(f, t)| (f, cs(t))) {
        if text == plain {
            continue;
        }
        let added: BTreeSet<Text> = local_re.find_all(&text).iter().map(|m| group(&text, m, 1).to_vec()).filter(|l| !declared.contains(l)).collect();
        for local in added {
            let uses = re(&format!(r"(?<![\w.]){}\b", st(&escape(&local)))).find_all(&text).len() as i64 - 2;
            if uses >= 2 {
                kept.push((FAMILY_SHARED.to_string(), text.clone()));
                break;
            }
        }
        if kept.len() == SHARED_LIMIT {
            break;
        }
    }
    Some(kept)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "union_view_store.variants" => {
            let ffi = is_ffi(a);
            if a.len() != 2 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            Some(match variants(&source, &fname) {
                None => "ni".into(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
