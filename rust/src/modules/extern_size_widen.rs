//! extern_size_widen.py: a small `extern` scalar widened to a two-word array. Complete (a non-ASCII flag string is handed back).
use super::csource::{blank, strip};
use super::float_literal_global::reads;
use super::int_global_array_read::{code_lines, kind_of};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "extern_size_widen";
const MAX_GLOBALS: usize = 4;
const MAX_CHILDREN: usize = 6;
const TYPE: &str = r"(?:[su](?:8|16|32)|f32|float|(?:unsigned|signed)\s+(?:char|short|int|long)|unsigned|signed|char|short|int|long)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `threshold(flags)`: the last `-G N` / `-GN` size, `None` when there is none.
pub fn threshold(flags: &[Text]) -> Option<usize> {
    let mut found = None;
    for (index, flag) in flags.iter().enumerate() {
        let digits = |t: &[char]| !t.is_empty() && t.iter().all(|c| c.is_ascii_digit());
        let num = |t: &[char]| t.iter().collect::<String>().parse::<usize>().ok();
        if flag == &cs("-G") && index + 1 < flags.len() && digits(&flags[index + 1]) {
            found = num(&flags[index + 1]);
        } else if flag.len() > 2 && flag[..2] == ['-', 'G'] && digits(&flag[2..]) {
            found = num(&flag[2..]);
        }
    }
    found
}

fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// `size_of(kind)`: the byte size of an `extern` scalar type, `None` when it is not one.
pub fn size_of(kind: &[char]) -> Option<usize> {
    let squashed = squash(strip(kind));
    if squashed.last() == Some(&'*') {
        return Some(4);
    }
    let table: [(&str, usize); 3] = [
        (r"(?:[su]8|(?:unsigned|signed)\s+char|char)$", 1),
        (r"(?:[su]16|(?:unsigned|signed)\s+short|short)$", 2),
        (r"(?:[su]32|f32|float|(?:unsigned|signed)\s+(?:int|long)|unsigned|signed|int|long)$", 4),
    ];
    table.iter().find(|(p, _)| re(p).match_at(&squashed, 0).is_some()).map(|&(_, n)| n)
}

/// `split_by_target(symbol, asm)`.
pub fn split_by_target(symbol: &[char], asm: &[char]) -> bool {
    let mut split = false;
    let mention = re(&format!(r"%(?:hi|lo|gp_rel)\(\s*{}\s*(?:[+-][^)]*)?\)", esc(symbol)));
    for code in code_lines(asm) {
        if mention.search(&code, 0).is_none() {
            continue;
        }
        if re(r"%gp_rel\(|\$gp\s*\)").search(&code, 0).is_some() {
            return false;
        }
        if let Some(high) = re(r"lui\s+\$(\w+)\s*,\s*%hi\(").match_at(&code, 0) {
            if group(&code, &high, 1) == cs("at").as_slice() {
                return false;
            }
            split = true;
        }
    }
    split
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let limit = threshold(flags);
    let Some(limit) = limit.filter(|&l| l != 0 && !asm.is_empty()) else { return vec![] };
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let body = slice(source, part.opening, part.end);
    let used: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| group(body, m, 0).to_vec()).collect();
    let decl = re_m(&format!(r"^(?P<indent>[ \t]*)extern[ \t]+(?P<type>{TYPE}|{IDENT}[ \t]*\*)[ \t]*(?P<name>{IDENT})[ \t]*;"));
    let g = |m: &[Option<usize>], n: &str| {
        let i = decl.names[n];
        outside[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    let mut found: Vec<(Text, Text, (usize, usize), Text, Vec<(usize, usize)>, usize)> = vec![];
    for hit in finditer(&decl, &outside, 0, outside.len()) {
        let (symbol, kind) = (g(&hit, "name"), kind_of(&g(&hit, "type")));
        if found.len() >= MAX_GLOBALS {
            break;
        }
        let size = size_of(&kind);
        let start = hit[0].unwrap();
        let Some(size) = size else { continue };
        if start >= part.opening || !used.contains(&symbol) || symbol.as_slice() == name || size > limit {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&symbol))).search(header, 0).is_some() || !split_by_target(&symbol, asm) {
            continue;
        }
        let Some(spans) = reads(&part, &symbol) else { continue };
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(&symbol))).find_all(&outside).len();
        if uses > re(&format!(r"\b{}\b[ \t]*;", esc(&symbol))).find_all(&outside).len() {
            continue;
        }
        found.push((symbol, kind, (start, hit[1].unwrap()), g(&hit, "indent"), spans, limit / size + 1));
    }
    if found.is_empty() {
        return vec![];
    }
    let plan = |e: &(Text, Text, (usize, usize), Text, Vec<(usize, usize)>, usize)| -> Vec<Edit> {
        let (symbol, kind, hit, indent, spans, count) = e;
        let line: String = format!("{}extern {} {}[{}];", indent.iter().collect::<String>(), kind.iter().collect::<String>(), symbol.iter().collect::<String>(), (*count).max(2));
        let mut out: Vec<Edit> = vec![(hit.0, hit.1, cs(&line))];
        let mut zero = symbol.clone();
        zero.extend(cs("[0]"));
        out.extend(spans.iter().map(|&(a, b)| (a, b, zero.clone())));
        out
    };
    let mut out: Vec<(String, Text)> = found.iter().map(|e| (FAMILY.to_string(), edit(source, &plan(e)))).collect();
    if found.len() > 1 {
        let all: Vec<Edit> = found.iter().flat_map(|e| plan(e)).collect();
        out.push((FAMILY.to_string(), edit(source, &all)));
    }
    let mut uniq: Vec<(String, Text)> = vec![];
    for p in out {
        if !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    uniq.truncate(MAX_CHILDREN);
    uniq
}

/// Flags as the generator passes them: a list of strings, or one string split on whitespace; `None` for non-ASCII text.
fn flag_list(a: &str) -> Option<Vec<Text>> {
    use super::fmt::*;
    if a == "none" {
        return Some(vec![]);
    }
    let words: Vec<Text> = if a.starts_with('[') { items(a).iter().map(|x| text(x)).collect() } else {
        text(a).split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
    };
    if words.iter().flatten().any(|c| !c.is_ascii()) { None } else { Some(words) }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_size_widen.variants" => {
            let Some(flags) = flag_list(a.get(4).copied().unwrap_or("none")) else { return Some("ni".into()) };
            let header = a.get(2).map_or(vec![], |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, &asm, &flags), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "extern_size_widen.threshold" => flag_list(a[0]).map_or(Some("ni".into()), |f| Some(opt(threshold(&f), i))),
        "extern_size_widen.size_of" => Some(opt(size_of(&text(a[0])), i)),
        "extern_size_widen.split_by_target" => Some(b(split_by_target(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
