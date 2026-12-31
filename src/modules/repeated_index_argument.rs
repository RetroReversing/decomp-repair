//! repeated_index_argument.py: a call's trailing argument that only repeats the index inside an earlier one, dropped with the prototype.
//!
//! `variants(source, name)` mirrors the Python module over `&[char]` code-point slices. Total on valid string inputs;
//! `"ni"` is returned only when wire arguments are missing or `"none"`.
use super::csource::{blank, find, strip};
use super::integer_repair_support::edit;
use super::m2cfix::split_top_level;
use super::pattern_repairs::{close_paren, re, re_m, Edit};
use super::wave3_m_util::find_ch;
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::sync::OnceLock;

pub const REPAIR_META: super::RustRepairMeta = super::RustRepairMeta {
    module: "repeated_index_argument",
    families: &["repeated_index_argument"],
    needs: &["source", "name", "asm"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "repeated_index_argument";

fn cast_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"^\(\s*(?:s8|u8|s16|u16|s32|u32|int)\s*\)\s*"))
}

fn ptr_cast_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\(\s*\(\s*[A-Za-z_]\w*\s*\*+\s*\)\s*([A-Za-z_]\w*)\s*\)"))
}

fn plain_fm_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:[A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*)*)\Z"))
}

fn call_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\("))
}

fn semi_rx() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;"))
}

fn arguments(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let mut start = opening + 1;
    for part in split_top_level(&clean[opening + 1..end - 1]) {
        found.push((start, start + part.len()));
        start += part.len() + 1;
    }
    found
}

fn value(raw: &[char]) -> Option<Text> {
    let mut text = strip(raw).to_vec();
    loop {
        let before = text.clone();
        while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
            text = strip(&text[1..text.len() - 1]).to_vec();
        }
        if let Some(m) = cast_rx().match_at(&text, 0) {
            text = text[m[1].unwrap()..].to_vec();
        }
        if text == before {
            break;
        }
    }
    let ptr_cast = ptr_cast_rx();
    let mut plain = Vec::with_capacity(text.len());
    let mut at = 0;
    for m in ptr_cast.find_all(&text) {
        plain.extend_from_slice(&text[at..m[0].unwrap()]);
        plain.extend_from_slice(&text[m[2].unwrap()..m[3].unwrap()]);
        at = m[1].unwrap();
    }
    plain.extend_from_slice(&text[at..]);
    if plain_fm_rx().match_at(&plain, 0).is_none() {
        return None;
    }
    Some(text.into_iter().filter(|&c| !py_isspace(c)).collect())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span_.0, span_.1) else { return vec![] };
    let skip_names: [&[char]; 7] = [
        &cs("if"),
        &cs("while"),
        &cs("for"),
        &cs("switch"),
        &cs("return"),
        &cs("sizeof"),
        &cs("M2C_FIELD"),
    ];
    let mut callees: Vec<(Text, Vec<Edit>)> = vec![];
    for hit in call_rx().find_all(&clean[opening..span_.1]) {
        let callee = &clean[opening + hit[2].unwrap()..opening + hit[3].unwrap()];
        if skip_names.iter().any(|&kw| kw == callee) {
            continue;
        }
        let at = opening + hit[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, at) else { continue };
        let args = arguments(&clean, at, end);
        if args.len() < 2 {
            continue;
        }
        let (ls, le) = args[args.len() - 1];
        let Some(last) = value(&source[ls..le]) else { continue };
        let mut earlier = Vec::new();
        for &(a, b) in &args[..args.len() - 1] {
            earlier.extend(source[a..b].iter().copied().filter(|&c| !py_isspace(c)));
        }
        let esc_last: String = escape(&last).into_iter().collect();
        if re(&format!(r"(?<![\w.>]){esc_last}(?![\w])"))
            .search(&earlier, 0)
            .is_some()
        {
            let new_edit: Edit = (args[args.len() - 2].1, args[args.len() - 1].1, vec![]);
            if let Some((_, edits)) = callees.iter_mut().find(|(c, _)| c.as_slice() == callee) {
                edits.push(new_edit);
            } else {
                callees.push((callee.to_vec(), vec![new_edit]));
            }
        }
    }
    let mut result = vec![];
    for (callee, mut edits) in callees {
        let esc_callee: String = escape(&callee).into_iter().collect();
        let proto_re = re_m(&format!(
            r"^[ \t]*(?:extern\s+)?[A-Za-z_][\w ]*?[\s*]+{esc_callee}\s*\("
        ));
        let Some(proto) = proto_re.search(&clean[..span_.0], 0) else { continue };
        let at = proto[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, at) else { continue };
        if end == 0 || semi_rx().match_at(&clean[end..], 0).is_none() {
            continue;
        }
        edits.push((at + 1, end - 1, vec![]));
        result.push((FAMILY.to_string(), edit(source, &edits)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_index_argument.variants" => {
            if a.len() < 2 || a[0] == "none" || a[1] == "none" {
                return Some("ni".to_string());
            }
            let (source, name) = (text(a[0]), text(a[1]));
            let asm = text(a.get(2).copied().unwrap_or(""));
            let mut v = variants(&source, &name);
            v.retain(|(_, child)| super::call_slots::keeps(&source, child, &name, &asm));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
