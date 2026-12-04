//! arity_drop_store_step.py: a stray trailing argument `v + K` m2c passed a callee, dropped with the store of the same
//! sum stepped in place. Public: [`variants`] (`callees` defaults to empty). Complete for every argument, except that
//! the cases where Python raises (`str.index`/`rindex` failing in `_entry_inline`) cannot happen after its regex matched.
use super::callee_arity_trim::arguments;
use super::csource::{blank, find};
use super::missing_call_argument_local::definition;
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, rstrip, slice, splice, Edit};
use super::wave3_m_util::{fullmatch, rfind_ch, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "arity_drop_store_step";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn contains(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

/// `_pure(text)`: side-effect free: names, numbers, member and index reads, arithmetic; no calls, casts or assignments.
fn pure(text: &[char]) -> bool {
    let text = strip(text);
    !text.is_empty()
        && fullmatch(&[&cs(r"[\w\s.+\-*&|^<>\[\]~]*")], 0, text).is_some()
        && !contains(text, "++")
        && !contains(text, "--")
        && re(r"(?<![<>=!])=(?!=)").search(text, 0).is_none()
}

/// `_mentions(clean, name, start, end)`.
fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", e(name))).search(slice(clean, start, end), 0).is_some()
}

/// `_statement_start(clean, at)`.
fn statement_start(clean: &[char], at: usize) -> usize {
    let mut best: isize = -1;
    for ch in [';', '{', '}'] {
        if let Some(p) = rfind_ch(clean, ch, 0, at) {
            best = best.max(p as isize);
        }
    }
    (best + 1) as usize
}

/// `_indent(source, at)`.
fn indent(source: &[char], at: usize) -> Text {
    let line = rfind_ch(source, '\n', 0, at).map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

fn prototype_edits(clean: &[char], span: (usize, usize), callee: &[char], params: &[Text]) -> Vec<Edit> {
    let mut edits = vec![];
    let pat = re_m(&format!(r"^[^\n;{{}}#]*\b{}\s*\(([^()]*)\)\s*;", e(callee)));
    for hit in finditer(&pat, clean, 0, clean.len()) {
        let g = group(clean, &hit, 1);
        if (span.0 <= hit[0].unwrap() && hit[0].unwrap() < span.1) || contains(g, "...") {
            continue;
        }
        let declared = g.split(|&c| c == ',').filter(|p| !strip(p).is_empty() && strip(p) != cs("void").as_slice()).count();
        if declared > params.len() {
            let text = if params.is_empty() { cs("void") } else { params.join(&[',', ' '][..]) };
            edits.push((hit[2].unwrap(), hit[3].unwrap(), text));
        }
    }
    edits
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort();
    ordered.reverse();
    splice(source.to_vec(), &ordered)
}

/// `_entry_inline(source, clean, body_start, store_at, var)`.
fn entry_inline(clean: &[char], body_start: usize, store_at: usize, var: &[char]) -> Option<Vec<Edit>> {
    let v = e(var);
    let assign = re(&format!(
        r"(?<![\w.>]){v}\s*=(?!=)\s*([^;]*);\s*if\s*\(\s*(!\s*)?{v}\s*(?:([!=]=)\s*0\s*)?\)\s*{{"
    ));
    for hit in finditer(&assign, clean, body_start, store_at) {
        let value = strip(group(clean, &hit, 1)).to_vec();
        if !pure(&value) || mentions(&value, var, 0, value.len()) {
            continue;
        }
        let opening = hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let closing = end - 1;
        if closing < store_at {
            continue;
        }
        let Some(first) = re(&format!(r"(?<![\w.>]){v}\b")).search(slice(clean, opening, closing), 0) else { continue };
        let after = slice(clean, opening + first[1].unwrap(), closing);
        if re(r"\s*=(?!=)").match_at(after, 0).is_none() {
            continue;
        }
        if mentions(clean, var, closing, clean.len()) {
            continue;
        }
        let g2 = hit[4].is_some();
        let g3: Option<Text> = if hit[6].is_some() { Some(group(clean, &hit, 3).to_vec()) } else { None };
        let test: Text = if g2 || g3.as_deref() == Some(&cs("==")[..]) {
            let mut t = value.clone();
            t.extend(cs(" == 0"));
            t
        } else if g3.as_deref() == Some(&cs("!=")[..]) {
            let mut t = value.clone();
            t.extend(cs(" != 0"));
            t
        } else {
            value.clone()
        };
        let semi = (hit[0].unwrap()..clean.len()).find(|&i| clean[i] == ';')?;
        let if_at = (semi..clean.len()).find(|&i| clean[i..].starts_with(&['i', 'f']))?;
        let lparen = (if_at..clean.len()).find(|&i| clean[i] == '(')?;
        let rparen = rfind_ch(clean, ')', lparen, opening)?;
        return Some(vec![(hit[0].unwrap(), if_at, vec![]), (lparen + 1, rparen, test)]);
    }
    None
}

/// `variants(source, name, callees='')`.
pub fn variants(source: &[char], name: &[char], callees: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if callees.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let Some(head) = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", e(name))).search(slice(&clean, span.0, span.1), 0) else {
        return vec![];
    };
    let opening = span.0 + head[1].unwrap() - 1;
    // callee -> (params, [(call start, call end, cut, close, dropped)])
    type Site = (usize, usize, usize, usize, Vec<Text>);
    let mut calls: Vec<(Text, (Vec<Text>, Vec<Site>))> = vec![];
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let step = fullmatch_step();
    let _ = &step;
    for hit in finditer(&call_re, &clean, 0, span.1) {
        let callee = group(&clean, &hit, 1);
        if hit[0].unwrap() < opening || ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| callee == cs(k).as_slice()) {
            continue;
        }
        let Some(params) = definition(callees, callee) else { continue };
        let params: Vec<Text> = params.iter().map(|p| strip(p).to_vec()).filter(|p| !p.is_empty() && *p != cs("void")).collect();
        let count = params.len();
        let hend = hit[1].unwrap();
        let Some(end) = close_paren(&clean, hend - 1) else { continue };
        if end > span.1 {
            continue;
        }
        let close_at = end - 1;
        let inner = slice(&clean, hend, close_at);
        let args = arguments(inner);
        if args.len() <= count {
            continue;
        }
        let dropped: Vec<Text> = args[count..].iter().map(|&(a, b)| strip(&inner[a..b]).to_vec()).collect();
        let cut = hend + if count > 0 { args[count - 1].1 } else { 0 };
        let site = (hit[0].unwrap(), hend, cut, close_at, dropped);
        match calls.iter_mut().find(|(k, _)| k == callee) {
            Some(entry) => entry.1 .1.push(site),
            None => calls.push((callee.to_vec(), (params, vec![site]))),
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (callee, (params, sites)) in &calls {
        if !sites.iter().all(|s| s.4.iter().all(|d| pure(d))) {
            continue;
        }
        if !sites.iter().any(|s| s.4.iter().any(|d| step_match(d).is_some())) {
            continue;
        }
        let mut drop: Vec<Edit> = sites.iter().map(|s| (s.2, s.3, vec![])).collect();
        drop.extend(prototype_edits(&clean, span, callee, params));
        out.push((FAMILY.to_string(), apply(source, &drop)));
        for (hstart, _hend, cut, close_at, dropped) in sites {
            let call_start = statement_start(&clean, *hstart);
            for text in dropped {
                let Some(st) = step_match(text) else { continue };
                let (var, sign, amount) = (group(text, &st, 1).to_vec(), group(text, &st, 2).to_vec(), group(text, &st, 3).to_vec());
                let norm: Text = text.iter().filter(|&&c| !crate::scan::py_isspace(c)).copied().collect();
                let mut store: Option<(usize, usize, Text)> = None;
                let region = slice(&clean, opening, call_start);
                let found_re = re(r"([^;{}]*?)=(?!=)([^;{}]*);");
                for found in finditer(&found_re, region, 0, region.len()) {
                    let left = strip(group(region, &found, 1)).to_vec();
                    let right: Text = group(region, &found, 2).iter().filter(|&&c| !crate::scan::py_isspace(c)).copied().collect();
                    let bad_end = left.last().map_or(false, |c| "+-*/&|^<>!".contains(*c));
                    if right == norm && left != var && !bad_end {
                        store = Some((opening + found[0].unwrap(), opening + found[1].unwrap(), strip(group(region, &found, 1)).to_vec()));
                    }
                }
                let Some(store) = store else { continue };
                let mut store_at = statement_start(&clean, store.0);
                while " \t\n".contains(clean[store_at]) {
                    store_at += 1;
                }
                let mut later = slice(&clean, store.1, *cut).to_vec();
                later.extend_from_slice(slice(&clean, *close_at, span.1));
                if mentions(&later, &var, 0, later.len()) {
                    continue;
                }
                let v = st_s(&var);
                let bump = if sign == ['+'] && amount == ['1'] {
                    format!("{v}++;")
                } else if amount == ['1'] {
                    format!("{v}--;")
                } else {
                    format!("{v} {}= {};", st_s(&sign), st_s(&amount))
                };
                let ind = st_s(&indent(source, store_at));
                let mut stepped = drop.clone();
                stepped.push((store_at, store.1, cs(&format!("{bump}\n{ind}{} = {v};", st_s(&store.2)))));
                out.push((FAMILY.to_string(), apply(source, &stepped)));
                if let Some(entry) = entry_inline(&clean, opening + 1, store_at, &var) {
                    let mut all = stepped.clone();
                    all.extend(entry);
                    out.push((FAMILY.to_string(), apply(source, &all)));
                }
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for (family, text) in out {
        if text != source && !unique.iter().any(|(_, t)| *t == text) {
            unique.push((family, text));
        }
    }
    unique.truncate(LIMIT);
    let _ = rstrip;
    unique
}

fn st_s(t: &[char]) -> String {
    t.iter().collect()
}

fn fullmatch_step() {}

/// `_STEP.fullmatch(text)`.
fn step_match(text: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(&format!(r"({IDENT})\s*([+-])\s*({NUMBER})"))], 0, text)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arity_drop_store_step.variants" => {
            let callees = a.get(2).map_or(vec![], |c| text(c));
            let r = variants(&text(a[0]), &text(a[1]), &callees);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
