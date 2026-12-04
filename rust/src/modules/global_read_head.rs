//! global_read_head.py: a global read into a local, moved from deep in a run of stores to the head of that run.
//! `None` (keep the Python): where `statement_slide`'s helpers hand back (`Err`: Python raises or struct layouts).
use super::field_offsets::Layouts;
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::statement_slide::{commutes, locals_of, record_cells, runs, REACH};
use super::wave3_m_util::grp;
use super::cs;
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "global_read_head";
const LIMIT: usize = 12;
const UNSAFE: &str = r"[A-Za-z_]\w*\s*\(|->|\.[A-Za-z_]|\[|(?<!&)&(?!&)\s*[A-Za-z_]|\+\+|--|(?<![=!<>])=(?!=)";
const NOT_GLOBAL: [&str; 24] = ["s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "f32", "f64", "int", "char", "short", "long", "float",
    "double", "unsigned", "signed", "void", "const", "volatile", "struct", "sizeof", "NULL"];

fn own_names(part: &View) -> BTreeSet<Text> {
    let clean = &part.clean;
    let sig = slice(clean, 0, part.opening);
    let open = sig.iter().rposition(|&c| c == '(').map_or(0, |p| p + 1);
    let close = sig.iter().rposition(|&c| c == ')').unwrap_or(sig.len().saturating_sub(1));
    let head = slice(sig, open, close);
    let mut names = BTreeSet::new();
    let tail = re(&format!(r"({IDENT})\s*(?:\[[^\]]*\])?\s*$"));
    for piece in head.split(|&c| c == ',') {
        if let Some(f) = tail.search(piece, 0) { names.insert(group(piece, &f, 1).to_vec()); }
    }
    let body = slice(clean, part.opening, part.end);
    let decl = re_m(&format!(
        r"^[ \t]*(?!(?:return|goto|else)\b)(?:(?:register|static|const|volatile|unsigned|signed|struct|union)[ \t]+)*{IDENT}(?:[ \t]*\*+[ \t]*|[ \t]+)({IDENT})[ \t]*(?:\[[^\]]*\])*[ \t]*[;=]"
    ));
    for m in finditer(&decl, body, 0, body.len()) { names.insert(group(body, &m, 1).to_vec()); }
    names
}

fn reads_global(value: &[char], own: &BTreeSet<Text>) -> bool {
    if re(UNSAFE).search(value, 0).is_some() || re(r"(?:^|[-+*/%|^<>=?:(,!~&])\s*\*").search(value, 0).is_some() { return false; }
    finditer(&re(&format!(r"(?<![\w.]){IDENT}\b")), value, 0, value.len()).iter().any(|m| {
        let id = &value[m[0].unwrap()..m[1].unwrap()];
        let s: String = id.iter().collect();
        !own.contains(id) && !NOT_GLOBAL.contains(&s.as_str())
    })
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let safe = locals_of(&part);
    let own = own_names(&part);
    let clean = &part.clean;
    let mut types = if clean.windows(2).any(|w| w == ['-', '>']) { Some(Layouts::new(source, header)) } else { None };
    let last = clean[part.opening..part.end.min(clean.len())].iter().rposition(|&c| c == '}')? + part.opening;
    let assign = super::rx(&[&cs(&format!(r"\s*(?P<local>{IDENT})\s*=(?!=)\s*(?P<value>[^;]+?)\s*;\s*$"))], DOTALL);
    let mut result: Vec<Text> = vec![];
    for run in runs(clean, part.opening + 1, last).ok()? {
        let texts: Vec<Text> = run.iter().map(|&(s, e)| slice(source, s, e).to_vec()).collect();
        let mut read: Vec<Text> = vec![];
        for t in &texts {
            read.push(match types.as_mut() { Some(l) => record_cells(t, l).ok()?, None => t.clone() });
        }
        for (index, text) in texts.iter().enumerate() {
            let Some(found) = assign.match_at(text, 0) else { continue };
            let (local, value) = (grp(text, &found, 1).unwrap(), grp(text, &found, 2).unwrap());
            if !safe.contains(local) || !reads_global(value, &own) { continue; }
            for target in [0usize, 1] {
                if index as isize - target as isize <= REACH as isize { continue; }
                let mut all = true;
                for k in target..index {
                    if !commutes(&read[index], &read[k]).ok()? { all = false; break; }
                }
                if !all { continue; }
                let mut order: Vec<usize> = (0..texts.len()).collect();
                let moved = order.remove(index);
                order.insert(target, moved);
                let mut child: Text = slice(source, 0, run[0].0).to_vec();
                for (k, &piece) in order.iter().enumerate() {
                    if k > 0 { child.extend_from_slice(slice(source, run[k - 1].1, run[k].0)); }
                    child.extend_from_slice(&texts[piece]);
                }
                child.extend_from_slice(slice(source, run[run.len() - 1].1, source.len()));
                if !result.contains(&child) { result.push(child); }
            }
        }
    }
    result.truncate(LIMIT);
    Some(result.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "global_read_head.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            let header = match a.get(2) { Some(h) => match str_arg(h, ffi) { Some(h) => h, None => return Some("ni".into()) }, None => vec![] };
            Some(variants(&source, &fname, &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
