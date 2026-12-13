//! small_data_global_local.py: a small-data global the target splits, declared as an incomplete array and read into a
//! once-set local. Complete (a non-ASCII flag string is handed back).
use super::csource::blank;
use super::extern_size_widen::{size_of, threshold};
use super::float_literal_global::reads;
use super::global_array_cast_form::flag_list;
use super::int_global_array_read::{early_address, kind_of};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
/// `FAMILY`.
pub const FAMILY: &str = "small_data_global_local";
const MAX_GLOBALS: usize = 2;
const MAX_CHILDREN: usize = 8;
const POSITIONS: usize = 6;
const TYPE: &str = r"(?:[su](?:8|16|32)|(?:unsigned|signed)\s+(?:char|short|int|long)|unsigned|signed|char|short|int|long)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// A read: `(start, end, cast type)`; `None` type is a plain read.
type Read = (usize, usize, Option<Text>);

/// `_casts(part, symbol)`: `*(T *)&G` reads of the global in the function.
fn casts(part: &View, symbol: &[char]) -> Vec<Read> {
    let pattern = re(&format!(r"\*\s*\(\s*(?P<type>{TYPE}|{IDENT}\s*\*)\s*\*\s*\)\s*&\s*{}\b", esc(symbol)));
    let i = pattern.names["type"];
    finditer(&pattern, &part.clean, part.opening, part.end)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), Some(kind_of(&part.clean[m[2 * i].unwrap()..m[2 * i + 1].unwrap()]))))
        .collect()
}

/// `_statements(clean, low, high)`: the top-level statements of `clean[low:high]`.
fn statements(clean: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut paren, mut start, mut index) = (0i64, 0i64, None::<usize>, low);
    let else_ = re(r"\s*else\b");
    while index < high {
        let c = clean[index];
        if start.is_none() {
            if py_isspace(c) {
                index += 1;
                continue;
            }
            start = Some(index);
        }
        if c == '(' {
            paren += 1;
        } else if c == ')' {
            paren -= 1;
        } else if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 && else_.match_at(slice(clean, index + 1, high), 0).is_none() {
                out.push((start.unwrap(), index + 1));
                start = None;
            }
        } else if c == ';' && depth == 0 && paren <= 0 {
            out.push((start.unwrap(), index + 1));
            start = None;
        }
        index += 1;
    }
    out
}

fn calls(text: &[char], macros: &BTreeSet<Text>) -> bool {
    for m in re(&format!(r"({IDENT})\s*\(")).find_all(text) {
        let word = group(text, &m, 1);
        if word != cs("sizeof").as_slice() && !macros.contains(word) {
            return true;
        }
    }
    re(r"\(\s*\*\s*\w+\s*\)\s*\(").search(text, 0).is_some()
}

struct Hit {
    start: usize,
    end: usize,
    indent: Text,
}

fn plan(source: &[char], part: &View, symbol: &[char], hit: &Hit, element: &[char], reads_: &[Read], macros: &BTreeSet<Text>) -> Vec<Text> {
    let sym = |tail: &str| -> Text { [symbol.to_vec(), cs(tail)].concat() };
    let declaration: Edit = (hit.start, hit.end, [hit.indent.clone(), cs("extern "), element.to_vec(), cs(" "), sym("[];")].concat());
    let text = |kind: &Option<Text>| -> Text {
        match kind {
            None => sym("[0]"),
            Some(k) if k.as_slice() == element => sym("[0]"),
            Some(k) => [cs("*("), k.clone(), cs(" *) "), symbol.to_vec()].concat(),
        }
    };
    let mut first_edits: Vec<Edit> = vec![declaration.clone()];
    first_edits.extend(reads_.iter().map(|(a, b, k)| (*a, *b, text(k))));
    let mut out = vec![edit(source, &first_edits)];
    if reads_.len() != 1 {
        return out;
    }
    let (a, b, _) = (reads_[0].0, reads_[0].1, ());
    let clean = &part.clean;
    let stmts = statements(clean, part.opening + 1, part.end - 1);
    let Some(at) = stmts.iter().position(|&(s, e)| s <= a && a < e) else { return out };
    let statement = slice(clean, stmts[at].0, stmts[at].1);
    let before_block = slice(clean, part.opening + 1, stmts[at].0);
    let (opens, closes) = (before_block.iter().filter(|&&c| c == '{').count(), before_block.iter().filter(|&&c| c == '}').count());
    if opens != closes
        || re(r"\s*(?:\w+\s*:(?!:)|(?:if|else|while|for|do|switch|goto|break|continue|case|default)\b)").match_at(statement, 0).is_some()
        || statement.contains(&'{')
    {
        return out;
    }
    let mut local = cs("temp_");
    local.extend_from_slice(symbol);
    if re(IDENT).find_all(source).iter().any(|m| group(source, m, 0) == local.as_slice()) {
        return out;
    }
    let decl_re = re(
        r"(?:(?:const|volatile|register|unsigned|signed|struct)\s+)*[A-Za-z_]\w*[\s*]+[A-Za-z_]\w*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;\Z",
    );
    let first = stmts
        .iter()
        .position(|&(s, e)| decl_re.match_at(super::csource::strip(slice(clean, s, e)), 0).is_none())
        .unwrap_or(at);
    let anchor = if first > 0 { stmts[first - 1].1 } else { part.opening + 1 };
    let declare: Edit = (anchor, anchor, [cs("\n    "), element.to_vec(), cs(" "), local.clone(), cs(";")].concat());
    let control = re(r"(?:if|else|while|for|do|switch|goto|break|continue|case|default)\b");
    let label = re(r"\w+\s*:(?!:)");
    let mut low = at;
    while low > first && at - low < POSITIONS - 1 {
        let before = slice(clean, stmts[low - 1].0, stmts[low - 1].1);
        if before.contains(&'{') || control.match_at(before, 0).is_some() || label.match_at(before, 0).is_some() || calls(before, macros) {
            break;
        }
        low -= 1;
    }
    for position in (low..=at).rev() {
        let s = stmts[position].0;
        let line = source[..s.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let gap = slice(source, line, s);
        let pad: Text = if !super::csource::strip(gap).is_empty() { cs("    ") } else { gap.to_vec() };
        let mut ins = local.clone();
        ins.extend(cs(" = "));
        ins.extend(text(&reads_[0].2));
        ins.extend(cs(";\n"));
        ins.extend(pad);
        out.push(edit(source, &[declaration.clone(), declare.clone(), (s, s, ins), (a, b, local.clone())]));
    }
    out
}

/// `variants(source, name, header='', asm='', flags=())`: each small global the target's `lui` separates from its load,
/// retyped as an incomplete array, and that with the read held in a local at each neighbouring statement position.
pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let limit = match threshold(flags) {
        Some(l) if l != 0 && !asm.is_empty() => l,
        _ => return vec![],
    };
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let body = slice(source, part.opening, part.end);
    let used: BTreeSet<Text> = re(IDENT).find_all(body).iter().map(|m| group(body, m, 0).to_vec()).collect();
    let mut hs = header.to_vec();
    hs.push('\n');
    hs.extend_from_slice(source);
    let macros: BTreeSet<Text> = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})\("))
        .find_all(&hs)
        .iter()
        .map(|m| group(&hs, m, 1).to_vec())
        .collect();
    let decl = re_m(&format!(r"^(?P<indent>[ \t]*)extern[ \t]+(?P<type>{TYPE}|{IDENT}[ \t]*\*)[ \t]*(?P<name>{IDENT})[ \t]*;"));
    let g = |m: &[Option<usize>], n: &str| {
        let i = decl.names[n];
        outside[m[2 * i].unwrap()..m[2 * i + 1].unwrap()].to_vec()
    };
    let mut found: Vec<Vec<Text>> = vec![];
    for h in finditer(&decl, &outside, 0, outside.len()) {
        let (symbol, kind) = (g(&h, "name"), kind_of(&g(&h, "type")));
        if found.len() >= MAX_GLOBALS {
            break;
        }
        let start = h[0].unwrap();
        let Some(size) = size_of(&kind) else { continue };
        if start >= part.opening || !used.contains(&symbol) || symbol.as_slice() == name || size > limit {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&symbol))).search(header, 0).is_some() || !early_address(&symbol, asm) {
            continue;
        }
        let cs_ = casts(&part, &symbol);
        let masked: Text = if cs_.is_empty() {
            part.clean.clone()
        } else {
            part.clean
                .iter()
                .enumerate()
                .map(|(i, &c)| if cs_.iter().any(|&(a, b, _)| a <= i && i < b) { ' ' } else { c })
                .collect()
        };
        let region = slice(&masked, part.opening, part.end);
        let plain: Option<Vec<(usize, usize)>> =
            if re(&format!(r"(?<![\w.]){}\b", esc(&symbol))).search(region, 0).is_some() {
                reads(&View { source: part.source.clone(), clean: masked.clone(), opening: part.opening, end: part.end }, &symbol)
            } else {
                Some(vec![])
            };
        let Some(plain) = plain else { continue };
        if plain.is_empty() && cs_.is_empty() {
            continue;
        }
        if re(&format!(r"(?&)\s*{}\b", esc(&symbol))).search(region, 0).is_some() {
            continue;
        }
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(&symbol))).find_all(&outside).len();
        if uses > re(&format!(r"\b{}\b[ \t]*;", esc(&symbol))).find_all(&outside).len() {
            continue;
        }
        let mut kinds: Vec<Text> = vec![];
        for (_, _, k) in &cs_ {
            let k = k.clone().unwrap();
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
        let element: Text = if plain.is_empty() && kinds.len() == 1 && size_of(&kinds[0]).map_or(false, |n| n > 0) { kinds[0].clone() } else { kind.clone() };
        let mut rs: Vec<Read> = plain.iter().map(|&(a, b)| (a, b, None)).collect();
        rs.extend(cs_.iter().cloned());
        rs.sort_by_key(|r| (r.0, r.1));
        let hit = Hit { start, end: h[1].unwrap(), indent: g(&h, "indent") };
        found.push(plan(source, &part, &symbol, &hit, &element, &rs, &macros));
    }
    let mut out: Vec<Text> = vec![];
    let rounds = found.iter().map(|f| f.len()).max().unwrap_or(0);
    for rank in 0..rounds {
        for one in &found {
            if rank < one.len() {
                out.push(one[rank].clone());
            }
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in out {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq.truncate(MAX_CHILDREN);
    uniq.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "small_data_global_local.variants" => {
            let Some(flags) = flag_list(a.get(4).copied().unwrap_or("none")) else { return Some("ni".into()) };
            let header = a.get(2).map_or(vec![], |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header, &asm, &flags), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => Some("ni".into()),
    }
}
