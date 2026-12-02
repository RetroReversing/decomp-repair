//! compound_global_update_repairs.py: a global updated through m2c's temporary, written as the compound assignment it was
//! (`variants`, `split_variants`). Complete.
use super::csource::{blank, find};
use super::pattern_repairs::{close, re, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "compound_global_update";
const SPLIT: &str = "split_read_modify_write";
const LIMIT: usize = 12;
const I: &str = r"[A-Za-z_]\w*";

fn shape() -> Regex {
    re(&format!(
        r"(?m)^([ \t]*)(?:register\s+)?({I})\s*=\s*({I})\s*([-+|&^])\s*([^;\n]+);[ \t]*\n(?:[ \t]*(?:register\s+)?({I})\s*=\s*\2\s*;[ \t]*\n)?[ \t]*\3\s*=\s*\2\s*;[ \t]*\n"
    ))
}

fn word_in(word: &[char], text: &[char]) -> bool {
    let e: String = escape(word).iter().collect();
    re(&format!(r"\b{e}\b")).search(text, 0).is_some()
}

fn function_bounds(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    Some((clean, opening, end))
}

fn compound(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, opening, end)) = function_bounds(source, name) else { return vec![] };
    let mut result = vec![];
    for hit in super::pattern_repairs::finditer(&shape(), &clean, opening, end) {
        let g = |k: usize| hit[2 * k].map(|a| &clean[a..hit[2 * k + 1].unwrap()]);
        let (ind, t, gl, op) = (g(1).unwrap(), g(2).unwrap(), g(3).unwrap(), g(4).unwrap());
        let v = g(6);
        let x = strip(&source[hit[10].unwrap()..hit[11].unwrap()]);
        let rest = slice(&clean, hit[1].unwrap(), end);
        if word_in(t, rest) || word_in(t, x) {
            continue;
        }
        let s = |t: &[char]| -> String { t.iter().collect() };
        let (ind, gl, op, x) = (s(ind), s(gl), s(op), s(x));
        let forms: Vec<String> = match v {
            Some(v) => {
                let v = s(v);
                vec![format!("{ind}{v} = {gl} {op}= {x};\n"), format!("{ind}{gl} {op}= {x};\n{ind}{v} = {gl};\n")]
            }
            None => vec![format!("{ind}{gl} {op}= {x};\n")],
        };
        for form in forms {
            let mut text = source[..hit[0].unwrap()].to_vec();
            text.extend(cs(&form));
            text.extend_from_slice(&source[hit[1].unwrap()..]);
            result.push((FAMILY.to_string(), text));
        }
    }
    result.truncate(4);
    result
}

struct Statement {
    ind: Text,
    lhs: Text,
    op: Option<Text>,
    rhs: Text,
}

fn statement(line: &[char]) -> Option<Statement> {
    let hit = re(r"^([ \t]*)([^;=\n{}]+?)\s*([-+|&^*/]|<<|>>)?=(?!=)\s*([^;\n{}]+);[ \t]*$").match_at(line, 0)?;
    let g = |k: usize| hit[2 * k].map(|a| line[a..hit[2 * k + 1].unwrap()].to_vec());
    let call = re(r"\b[A-Za-z_]\w*\s*\(");
    let (ind, lhs, op, rhs) = (g(1).unwrap(), g(2).unwrap(), g(3), g(4).unwrap());
    if call.search(&rhs, 0).is_some() || call.search(&lhs, 0).is_some() {
        return None;
    }
    Some(Statement { ind, lhs: strip(&lhs).to_vec(), op, rhs: strip(&rhs).to_vec() })
}

fn word(name: &[char]) -> Regex {
    let e: String = escape(name).iter().collect();
    re(&format!(r"(?<![\w.])(?<!->){e}\b"))
}

fn wrap(text: &[char]) -> Text {
    if fullmatch(&[&cs(r"\*?[\w.]+(?:->\w+)*")], 0, text).is_some() {
        text.to_vec()
    } else {
        let mut o = vec!['('];
        o.extend_from_slice(text);
        o.push(')');
        o
    }
}

type Site = (usize, usize, Option<usize>, Text, Text);

fn sites(lines: &[Text], start: usize, end: usize) -> Vec<Site> {
    let mut out = vec![];
    let ident = cs(&format!("{I}"));
    let alpha = re(r"[A-Za-z_]");
    for i in start..end {
        let Some(load) = statement(&lines[i]) else { continue };
        if load.op.is_some() || fullmatch(&[&ident], 0, &load.lhs).is_none() {
            continue;
        }
        let (ind, t, value) = (load.ind, load.lhs, load.rhs);
        let w = word(&t);
        if w.search(&value, 0).is_some() || alpha.search(&value, 0).is_none() {
            continue;
        }
        let (mut update, mut store): (Option<usize>, Option<usize>) = (None, None);
        let mut j = i + 1;
        while j < end {
            let line = &lines[j];
            if strip(line).is_empty() {
                j += 1;
                continue;
            }
            let Some(st) = statement(line) else { break };
            if st.ind != ind {
                break;
            }
            if w.search(line, 0).is_some() {
                if update.is_none() {
                    if st.lhs == t && (st.op.is_some() || w.search(&st.rhs, 0).is_some()) && w.find_all(&st.rhs).len() <= 1 {
                        update = Some(j);
                        j += 1;
                        continue;
                    }
                } else if st.lhs == value && st.op.is_none() && st.rhs == t {
                    store = Some(j);
                }
                break;
            }
            if st.lhs == value || st.lhs == t {
                break;
            }
            j += 1;
        }
        let Some(update) = update else { continue };
        if let Some(s) = store {
            let mut rest: Text = vec![];
            for (k, l) in lines[(s + 1).min(end)..end].iter().enumerate() {
                if k > 0 {
                    rest.push('\n');
                }
                rest.extend_from_slice(l);
            }
            if let Some(later) = w.search(&rest, 0) {
                if re(r"\s*=(?!=)").match_at(&rest, later[1].unwrap()).is_none() {
                    store = None;
                }
            }
        }
        out.push((i, update, store, t, value));
    }
    out
}

fn first_replaced(t: &[char], rhs: &[char], value: &[char]) -> Text {
    super::wave3_m_util::sub(&word(t), &wrap(value), rhs, 1)
}

fn folded(update_line: &[char], t: &[char], value: &[char]) -> Text {
    let st = statement(update_line).unwrap();
    let mut o = st.ind.clone();
    o.extend_from_slice(t);
    o.extend(cs(" = "));
    match &st.op {
        Some(op) => {
            o.extend(wrap(value));
            o.push(' ');
            o.extend_from_slice(op);
            o.push(' ');
            o.extend_from_slice(&st.rhs);
        }
        None => o.extend(first_replaced(t, &st.rhs, value)),
    }
    o.push(';');
    o
}

fn collapsed(update_line: &[char], store_line: &[char], t: &[char], value: &[char]) -> Text {
    let st = statement(update_line).unwrap();
    let mut o = statement(store_line).unwrap().ind;
    o.extend_from_slice(value);
    match &st.op {
        Some(op) => {
            o.push(' ');
            o.extend_from_slice(op);
            o.extend(cs("= "));
            o.extend_from_slice(&st.rhs);
        }
        None => {
            o.extend(cs(" = "));
            o.extend(first_replaced(t, &st.rhs, value));
        }
    }
    o.push(';');
    o
}

type Edits = BTreeMap<usize, Option<Text>>;

fn apply(lines: &[Text], edits: &Edits) -> Vec<Text> {
    let mut out = lines.to_vec();
    for (index, text) in edits.iter().rev() {
        match text {
            None => {
                out.remove(*index);
            }
            Some(t) => out[*index] = t.clone(),
        }
    }
    out
}

pub fn split_variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((clean, opening, end)) = function_bounds(source, name) else { return vec![] };
    let _ = clean;
    let head = &source[..opening + 1];
    let body = slice(source, opening + 1, end);
    let tail = slice(source, end, source.len());
    let nl = |t: &[char]| t.iter().filter(|&&c| c == '\n').count();
    if nl(body) != nl(&blank(body)) {
        return vec![];
    }
    let lines: Vec<Text> = body.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let all = sites(&lines, 0, lines.len());
    if all.is_empty() {
        return vec![];
    }
    let mut groups: Vec<(usize, Vec<&Site>)> = vec![];
    for site in &all {
        let last = site.2.unwrap_or(site.1);
        match groups.last_mut() {
            Some(g) if site.0 < g.0 => {
                g.0 = g.0.max(last);
                g.1.push(site);
            }
            _ => groups.push((last, vec![site])),
        }
    }
    let (mut singles, mut folded_all, mut collapsed_all): (Vec<Edits>, Edits, Edits) = (vec![], Edits::new(), Edits::new());
    let mut grouped: Vec<Edits> = vec![];
    for (_, members) in &groups {
        let (mut folded_group, mut collapsed_group) = (Edits::new(), Edits::new());
        for (load, update, store, t, value) in members.iter().map(|s| (s.0, s.1, s.2, &s.3, &s.4)) {
            let mut fold = Edits::new();
            fold.insert(load, None);
            fold.insert(update, Some(folded(&lines[update], t, value)));
            singles.push(fold.clone());
            folded_group.extend(fold.clone());
            if let Some(store) = store {
                let mut whole = Edits::new();
                whole.insert(load, None);
                whole.insert(update, None);
                whole.insert(store, Some(collapsed(&lines[update], &lines[store], t, value)));
                singles.push(whole.clone());
                collapsed_group.extend(whole);
            } else {
                collapsed_group.extend(fold);
            }
        }
        if members.len() > 1 {
            grouped.push(collapsed_group.clone());
            grouped.push(folded_group.clone());
        }
        folded_all.extend(folded_group);
        collapsed_all.extend(collapsed_group);
    }
    let mut edits: Vec<Edits> = vec![];
    if all.len() > 1 {
        edits.push(collapsed_all);
        edits.push(folded_all);
    }
    edits.extend(grouped);
    edits.extend(singles);
    let mut result: Vec<(String, Text)> = vec![];
    for edit in &edits {
        let mut text = head.to_vec();
        for (k, l) in apply(&lines, edit).iter().enumerate() {
            if k > 0 {
                text.push('\n');
            }
            text.extend_from_slice(l);
        }
        text.extend_from_slice(tail);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((SPLIT.to_string(), text));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut out = compound(source, name);
    out.extend(split_variants(source, name));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_global_update_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "compound_global_update_repairs.split_variants" => {
            let r = split_variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
