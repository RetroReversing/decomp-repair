//! o1_register_forms.py: spellings GCC 2.7.2 at `-O1` keeps apart that leave what the function does unchanged.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, close_paren, finditer, slice, slice_from};
use super::wave10_p_util::*;
use super::wave3_m_util::{lstrip, rstrip};

const FAMILIES: [&str; 4] = ["empty_cse_fence", "subterm_into_idle_local", "address_then_fence", "float_step_postfix"];
const FENCE: &str = "do { } while (0);";
const LIMIT: usize = 48;
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "sizeof", "return"];
const INTEGER: &str = r"(?:s32|u32|int|long)";

fn is_keyword(t: &[char]) -> bool {
    let w = st(t);
    w == "do" || KEYWORDS.contains(&w.as_str())
}

/// `_calls(clean, opening, end)`: `(start of the callee's name, end past the ;)` of every call statement.
fn calls(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let statement = rxf(r"(?<=[;{}])\s*(@ID@)\s*\(", 0);
    let semi = rxf(r"\s*;", 0);
    let mut found = vec![];
    for m in finditer(&statement, clean, opening, end) {
        if is_keyword(&clean[m[2].unwrap()..m[3].unwrap()]) {
            continue;
        }
        let Some(stop) = close_paren(clean, m[1].unwrap() - 1) else { continue };
        if let Some(t) = semi.match_at(clean, stop) {
            found.push((m[2].unwrap(), t[1].unwrap()));
        }
    }
    found
}

fn tables_in(text: &[char]) -> Vec<Text> {
    let r = rxf(r"\b(@ID@)\s*\[", 0);
    let mut out: Vec<Text> = vec![];
    for m in r.find_all(text) {
        let t = text[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

fn fences(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let calls_ = calls(clean, part.opening, part.end);
    let mut sites: Vec<usize> = vec![];
    let if_rx = rxf(r"\bif\s*\(", 0);
    for m in if_rx.find_all(slice(clean, part.opening, part.end)) {
        let paren = part.opening + m[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        let tables = tables_in(slice(clean, paren, stop));
        if tables.is_empty() {
            continue;
        }
        let following: Vec<&(usize, usize)> = calls_.iter().filter(|c| c.0 > stop).take(3).collect();
        for (index, (start, finish)) in following.iter().enumerate().map(|(i, c)| (i, **c)) {
            let there = tables_in(slice(clean, start, finish));
            if tables.iter().any(|t| there.contains(t)) {
                sites.extend(following[..=index].iter().map(|c| c.0));
                break;
            }
        }
    }
    let mut seen: Vec<usize> = vec![];
    let mut result = vec![];
    for site in sites {
        if seen.contains(&site) {
            continue;
        }
        seen.push(site);
        let before = rstrip(slice(clean, 0, site));
        if !before.ends_with(&tx(FENCE)) {
            result.push(edit(source, &[(site, site, tx(&format!("{FENCE} ")))]));
        }
    }
    result.truncate(LIMIT);
    result
}

fn blocks_of(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut found) = (vec![], vec![]);
    for (i, &c) in slice(clean, opening, end).iter().enumerate() {
        let p = opening + i;
        if c == '{' {
            stack.push(p);
        } else if c == '}' {
            if let Some(s) = stack.pop() {
                found.push((s, p));
            }
        }
    }
    found.sort();
    found
}

fn block(blocks: &[(usize, usize)], opening: usize, position: usize) -> usize {
    blocks.iter().filter(|&&(s, e)| s < position && position < e).map(|&(s, _)| s).max().unwrap_or(opening)
}

fn live_spans(clean: &[char], blocks: &[(usize, usize)], opening: usize, end: usize, name: &[char]) -> Option<Vec<(usize, usize)>> {
    let body = slice(clean, opening, end);
    let n = st(name);
    if rxf(&format!(r"(?&)\s*{n}\b|\b{n}\s*(?:\+\+|--|[-+*/|&^]=|<<=|>>=)|(?:\+\+|--)\s*{n}\b"), 0).search(body, 0).is_some() {
        return None;
    }
    let mut assigned: Vec<(usize, usize)> = vec![];
    let mut spans = vec![];
    let declaration = rxf(&format!(r"\b{INTEGER}\s+{n}\s*;"), 0).search(body, 0);
    let eq = rxf(r"\s*=(?!=)", 0);
    for m in rxf(&format!(r"\b{n}\b"), 0).find_all(body) {
        let position = opening + m[0].unwrap();
        if let Some(d) = &declaration {
            if d[0].unwrap() <= m[0].unwrap() && m[0].unwrap() < d[1].unwrap() {
                continue;
            }
        }
        let blk = block(blocks, opening, position);
        let before = rstrip(slice(clean, 0, position));
        if eq.match_at(clean, position + name.len()).is_some() && matches!(before.last(), Some(';' | '{' | '}' | ':')) {
            match assigned.iter_mut().find(|(b, _)| *b == blk) {
                Some(e) => e.1 = position,
                None => assigned.push((blk, position)),
            }
            continue;
        }
        let mut chain = blk;
        while !assigned.iter().any(|(b, _)| *b == chain) && chain > opening {
            chain = block(blocks, opening, chain);
        }
        match assigned.iter().find(|(b, _)| *b == chain) {
            None => return None,
            Some(&(_, a)) => spans.push((a, position)),
        }
    }
    if assigned.is_empty() { None } else { Some(spans) }
}

fn borrowed(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let names_rx = rxf(&format!(r"^\s*{INTEGER}\s+(@ID@)\s*;"), crate::pyre::MULTILINE);
    let blocks = blocks_of(clean, part.opening, part.end);
    let mut locals_: Vec<(Text, Option<Vec<(usize, usize)>>)> = vec![];
    for m in names_rx.find_all(body) {
        let name = body[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !locals_.iter().any(|(k, _)| *k == name) {
            let v = live_spans(clean, &blocks, part.opening, part.end, &name);
            locals_.push((name, v));
        }
    }
    let arg_rx = rxf(r"(?<=[(,])(\s*)(@ID@\s*\*\s*(?:0[xX][0-9a-fA-F]+|\d+))(?=\s*\+)", 0);
    let mut result = vec![];
    for (start, finish) in calls(clean, part.opening, part.end) {
        for m in arg_rx.find_all(slice(clean, start, finish)) {
            let (site, stop) = (start + m[4].unwrap(), start + m[5].unwrap());
            let text = &clean[site..stop];
            let factor = super::wave3_m_util::strip(text.split(|&c| c == '*').next().unwrap()).to_vec();
            for (name, spans) in &locals_ {
                let Some(spans) = spans else { continue };
                if *name == factor || spans.iter().any(|&(a, b)| a < site && site < b) {
                    continue;
                }
                let repl = tx(&format!("({} = {})", st(name), st(slice(source, site, stop))));
                result.push(edit(source, &[(site, stop, repl)]));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

fn is_upper(v: &[char]) -> bool {
    v.iter().any(|c| c.is_uppercase() || c.is_lowercase()) && !v.iter().any(|c| c.is_lowercase())
}

fn address_fences(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let ptr_rx = rxf(r"^\s*@ID@\s*\*\s*(@ID@)\s*;", crate::pyre::MULTILINE);
    let pointers: Vec<Text> = ptr_rx.find_all(body).iter().map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let assign = rxf(r"(?<=[;{}])\s*(@ID@)\s*=(?!=)([^;{}]*);", 0);
    let callish = rxf(r"[\w\]]\s*\(", 0);
    let mut result = vec![];
    for m in assign.find_all(body) {
        let value = super::wave3_m_util::strip(&body[m[4].unwrap()..m[5].unwrap()]);
        let var = &body[m[2].unwrap()..m[3].unwrap()];
        if !pointers.iter().any(|p| &p[..] == var) || !(matches!(value.first(), Some('&' | '(')) || is_upper(value)) {
            continue;
        }
        if callish.search(value, 0).is_some() {
            continue;
        }
        let site = part.opening + m[1].unwrap();
        if !lstrip(slice_from(clean, site)).starts_with(&tx(FENCE)) {
            result.push(edit(source, &[(site, site, tx(&format!(" {FENCE}")))]));
        }
    }
    result.truncate(LIMIT);
    result
}

fn float_steps(source: &[char], part: &View) -> Vec<Text> {
    let r = rxf(r"\s*([-+])=\s*1(?:\.0*)?[fF]\s*(?=;)", 0);
    let mut result = vec![];
    for m in r.find_all(slice(&part.clean, part.opening, part.end)) {
        let (start, stop) = (part.opening + m[0].unwrap(), part.opening + m[1].unwrap());
        let c = part.clean[part.opening + m[2].unwrap()];
        result.push(edit(source, &[(start, stop, vec![c, c])]));
    }
    result.truncate(LIMIT);
    result
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let both: Text = [source, header].concat();
    if both.windows(8).any(|w| w == ['_', '_', 'L', 'I', 'N', 'E', '_', '_']) {
        return vec![];
    }
    let mut out = vec![];
    out.extend(fences(source, &part).into_iter().map(|c| (FAMILIES[0].to_string(), c)));
    out.extend(borrowed(source, &part).into_iter().map(|c| (FAMILIES[1].to_string(), c)));
    out.extend(address_fences(source, &part).into_iter().map(|c| (FAMILIES[2].to_string(), c)));
    out.extend(float_steps(source, &part).into_iter().map(|c| (FAMILIES[3].to_string(), c)));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "o1_register_forms.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, x)| tuple(&[s(&super::cs(f)), s(x)])))
        }
        _ => None,
    }
}
