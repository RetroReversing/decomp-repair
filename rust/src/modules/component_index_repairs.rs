//! component_index_repairs.py: capture a real component index shared by a load macro and an array read.
//! Public: [`variants`]`(source, name, header, language, int_bits)`; `FAMILY`, `LIMIT`. Complete; a flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back (`Err(Bail)`, answered `ni`).
use super::allocator_call_guards::dominators;
use super::csource::{blank, strip as strip_text};
use super::integer_repair_support::{edit, split_args, view, IDENT};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, re_m, slice};
use super::wave21a_util::{dedup, encode, Bail, Text};
use super::cs;
use std::collections::BTreeSet;

pub const FAMILY: &str = "component_index_capture";
pub const LIMIT: usize = 8;

fn idents(t: &[char]) -> BTreeSet<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn balanced(text: &[char]) -> bool {
    let mut stack = vec![];
    for &c in text {
        if c == '(' || c == '[' {
            stack.push(c);
        } else if c == ')' || c == ']' {
            let want = if c == ')' { '(' } else { '[' };
            if stack.pop() != Some(want) {
                return false;
            }
        }
    }
    stack.is_empty()
}

pub fn variants(source: &[char], name: &[char], header: &[char], language: Option<&[char]>, int_bits: Option<i128>) -> Result<Vec<(&'static str, Text)>, Bail> {
    if language != Some(&cs("c")[..]) || int_bits != Some(32) || source.len().max(header.len()) > 64000 {
        return Ok(vec![]);
    }
    let mut sh = source.to_vec();
    sh.push('\n');
    sh.extend_from_slice(header);
    let context = blank(&sh);
    if re(r"\\(?:\r\n?|\n)|\?\?|%:").search(&sh, 0).is_some()
        || re_m(r"^\s*#\s*(\w+)").find_all(&context).iter().any(|m| group(&context, m, 1) != cs("define").as_slice())
        || re(r"\b(?:asm|__asm|__asm__|goto|setjmp|longjmp|_Pragma|typeof|__typeof__|_Generic|__LINE__|__COUNTER__|__attribute__|__declspec|class|template|namespace)\b|\b__builtin_(?!sqrtf\b)\w+")
            .search(&context, 0)
            .is_some()
    {
        return Ok(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Ok(vec![]) };
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    if re(r"\bsizeof\b").search(part.body(), 0).is_some() {
        return Ok(vec![]);
    }
    match close(&part.clean, part.opening, '{', '}') {
        Some(e) if e != 0 => part.end = e,
        _ => return Ok(vec![]),
    }
    let clean = part.clean.clone();
    let dominance = dominators(&flow);
    let mut definitions: Vec<(Text, Option<Text>, Text)> = vec![];
    for m in re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^\n)]*\))?[ \t]*([^\n]*)")).find_all(&context) {
        let key = group(&context, &m, 1).to_vec();
        if definitions.iter().any(|d| d.0 == key) {
            return Ok(vec![]);
        }
        let params = if m[4].is_some() { Some(group(&context, &m, 2).to_vec()) } else { None };
        definitions.push((key, params, group(&context, &m, 3).to_vec()));
    }
    if definitions.iter().any(|d| d.0 == cs("int") || d.0 == name) {
        return Ok(vec![]);
    }
    let mut safe: BTreeSet<Text> = BTreeSet::new();
    let bad = re(r"[{};#=?:]|\+\+|--|&&|\|\||\b(?:if|else|for|while|do|switch|case|return|break|continue|typedef|sizeof)\b");
    for _ in 0..16 {
        let before = safe.clone();
        for (macro_, parameters, body) in &definitions {
            let words = idents(body);
            let params = idents(parameters.as_deref().unwrap_or(&[]));
            let unsafe_word = words.difference(&params).any(|w| definitions.iter().any(|d| d.0 == *w) && !safe.contains(w));
            if strip_text(body).is_empty()
                || !balanced(body)
                || bad.search(body, 0).is_some()
                || body.iter().any(|c| matches!(c, '"' | '\'' | '\\'))
                || unsafe_word
            {
                continue;
            }
            safe.insert(macro_.clone());
        }
        if before == safe {
            break;
        }
    }
    let used: BTreeSet<Text> = idents(part.body()).into_iter().filter(|w| definitions.iter().any(|d| d.0 == *w)).collect();
    if !used.is_subset(&safe) {
        return Ok(vec![]);
    }
    let mut fresh = "__repair_component_index".to_string();
    let names = idents(&context);
    while names.contains(&cs(&fresh)) {
        fresh.push('_');
    }
    let head = re(&format!(r"\s*{IDENT}\s*(?:\[[^;{{}}]*?\]\s*)?=(?!=)"));
    let assignment_at = |position: usize| -> Option<usize> {
        let index = flow.nodes.iter().position(|n| n.start <= position && position < n.end)?;
        let node = &flow.nodes[index];
        let text = slice(&clean, node.start, node.end);
        let hit = head.match_at(text, 0)?;
        if position < node.start + hit[1].unwrap() {
            return None;
        }
        Some(index)
    };
    let outer = |index: usize| -> bool {
        let prefix = slice(&clean, part.opening + 1, flow.nodes[index].start);
        let c = |ch: char| prefix.iter().filter(|&&x| x == ch).count();
        c('{') == c('}') && c('(') == c(')')
    };
    let plain = re(&format!(r"\s*{IDENT}\s*=(?!=)"));
    let declarations: Vec<usize> = (0..flow.nodes.len())
        .filter(|&i| outer(i) && plain.match_at(slice(&clean, flow.nodes[i].start, flow.nodes[i].end), 0).is_some())
        .collect();
    if declarations.is_empty() {
        return Ok(vec![]);
    }
    let declaration_at = declarations.iter().map(|&i| flow.nodes[i].start).min().unwrap();
    let mut arrays: Vec<(Text, usize, usize, usize)> = vec![];
    for hit in finditer(&re(&format!(r"\b{IDENT}\s*\[\s*([12])\s*\]")), &clean, part.opening + 1, part.end) {
        if let Some(node) = assignment_at(hit[2].unwrap()) {
            arrays.push((group(&clean, &hit, 1).to_vec(), hit[2].unwrap(), hit[3].unwrap(), node));
        }
    }
    let mut macros: Vec<(Text, usize, usize, usize)> = vec![];
    for hit in finditer(&re(&format!(r"\b({IDENT})\s*\(")), &clean, part.opening + 1, part.end) {
        let callee = group(&clean, &hit, 1).to_vec();
        let Some(def) = definitions.iter().find(|d| d.0 == callee) else { continue };
        if !safe.contains(&callee) || def.1.is_none() {
            continue;
        }
        let Some(end) = close_paren(&clean, hit[1].unwrap() - 1).filter(|&e| e != 0) else { continue };
        let text = slice(&clean, hit[1].unwrap(), end - 1);
        for (a, b) in split_args(text) {
            let seg = &text[a..b];
            let value = strip_text(seg).to_vec();
            if value != cs("1") && value != cs("2") {
                continue;
            }
            let start = hit[1].unwrap() + a + (seg.len() - lstrip(seg).len());
            if let Some(node) = assignment_at(start) {
                if outer(node) && flow.nodes[node].start >= declaration_at {
                    macros.push((value, start, start + 1, node));
                }
            }
        }
    }
    let empty = BTreeSet::new();
    let mut result: Vec<(&'static str, Text)> = vec![];
    for (value, a, b, first) in &macros {
        for (other, c, d, last) in &arrays {
            if value != other || *c <= *b || flow.nodes[*first].start >= flow.nodes[*last].start || !dominance.get(last).unwrap_or(&empty).contains(first) {
                continue;
            }
            let f = cs(&fresh);
            let mut decl = cs("int ");
            decl.extend_from_slice(&f);
            decl.extend(cs(";\n"));
            let mut set = f.clone();
            set.extend(cs(" = "));
            set.extend_from_slice(value);
            set.extend(cs(";\n"));
            let changes = [(declaration_at, declaration_at, decl), (flow.nodes[*first].start, flow.nodes[*first].start, set), (*a, *b, f.clone()), (*c, *d, f)];
            result.push((FAMILY, edit(source, &changes)));
            if result.len() >= LIMIT {
                return Ok(dedup(result));
            }
        }
    }
    Ok(dedup(result))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "component_index_repairs.variants" => {
            if a.len() != 5 || a[0] == "none" || a[1] == "none" || a[2] == "none" || (a[4] != "none" && a[4].parse::<i128>().is_err()) {
                return Some("ni".into());
            }
            let language = if a[3] == "none" { None } else { Some(text(a[3])) };
            let bits = if a[4] == "none" { None } else { a[4].parse::<i128>().ok() };
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), language.as_deref(), bits) {
                Ok(r) => encode(&r),
                Err(_) => "ni".into(),
            })
        }
        _ => None,
    }
}
