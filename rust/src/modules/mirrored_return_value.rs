//! mirrored_return_value.py: m2c's second return variable, which always holds what the first one holds when the function returns
//! (`variants`). Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH`, a leading-zero literal (Python's
//! `int(text, 0)` raises) or a number past 127 bits is handed back (`ni`).
use super::csource::blank;
use super::integer_repair_support::{edit, view};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{group, re, re_m, rstrip, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{finditer, find_ch, fullmatch, rfind_ch, strip};
use super::cs;
use std::collections::{BTreeMap, VecDeque};

const FAMILY: &str = "mirrored_return_value";
const NUMBER: &str = r"-?(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?";
const MAX_WORK: usize = 100000;
const IDENT: &str = r"[A-Za-z_]\w*";

type State = (Option<i128>, Option<i128>, bool);

/// `_value(text)`: `int(text.rstrip('uU'), 0)`; `Err` where Python raises or the number does not fit.
fn value(text: &[char]) -> Result<i128, Bail> {
    let mut t = text;
    while let Some(c) = t.last() {
        if *c == 'u' || *c == 'U' {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    let (neg, digits) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    match super::wave3_m_util::int0(digits) {
        Ok(Some(v)) if v < (1u128 << 126) => Ok(if neg { -(v as i128) } else { v as i128 }),
        _ => Err(Bail),
    }
}

fn is_number(t: &[char]) -> bool {
    fullmatch(&[&cs(NUMBER)], 0, t).is_some()
}

/// `_step(state, text, v, w)`.
fn step(state: State, text: &[char], v: &[char], w: &[char]) -> Result<State, Bail> {
    let (mut known_w, mut known_v, mut equal) = state;
    let text = strip(text);
    let (vs, ws) = (st(v), st(w));
    let pat = cs(&format!(r"({vs}|{ws})\s*=\s*({NUMBER}|{vs}|{ws})\s*;"));
    if let Some(h) = fullmatch(&[&pat], 0, text) {
        let dest = &text[h[2].unwrap()..h[3].unwrap()];
        let val = &text[h[4].unwrap()..h[5].unwrap()];
        let num = is_number(val);
        if dest == w {
            known_w = if num { Some(value(val)?) } else if val == v { known_v } else { known_w };
        } else {
            known_v = if num { Some(value(val)?) } else if val == w { known_w } else { known_v };
        }
        equal = ((val == v || val == w) && val != dest) || (equal && val == dest) || (known_w.is_some() && known_w == known_v);
        return Ok((known_w, known_v, equal));
    }
    for name in [v, w] {
        let n = esc(name);
        if re(&format!(r"(?<![\w.>]){n}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*{n}\b")).search(text, 0).is_some() {
            equal = false;
            if name == w {
                known_w = None;
            } else {
                known_v = None;
            }
        }
    }
    Ok((known_w, known_v, equal))
}

fn meet(a: State, b: State) -> State {
    (if a.0 == b.0 { a.0 } else { None }, if a.1 == b.1 { a.1 } else { None }, a.2 && b.2)
}

/// `_holds(flow, v, w)`.
fn holds(flow: &Flow, v: &[char], w: &[char]) -> Result<bool, Bail> {
    let mut incoming: BTreeMap<usize, State> = BTreeMap::new();
    let entry = flow.entry.ok_or(Bail)?;
    incoming.insert(entry, (None, None, false));
    let mut pending: VecDeque<usize> = VecDeque::from([entry]);
    let mut work = 0;
    let ret = cs(&format!(r"\s*return\s+{}\s*;\s*", st(v)));
    while let Some(index) = pending.pop_front() {
        let node = &flow.nodes[index];
        let text = &flow.part.clean[node.start..node.end];
        if fullmatch(&[&ret], 0, text).is_some() {
            continue;
        }
        let out = step(incoming[&index], text, v, w)?;
        for &nxt in &node.successors {
            let merged = match incoming.get(&nxt) {
                None => out,
                Some(&old) => meet(old, out),
            };
            if incoming.get(&nxt) != Some(&merged) {
                incoming.insert(nxt, merged);
                pending.push_back(nxt);
            }
        }
        work += 1;
        if work > MAX_WORK {
            return Ok(false);
        }
    }
    let returned: Vec<usize> = flow
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| fullmatch(&[&ret], 0, &flow.part.clean[n.start..n.end]).is_some())
        .map(|(i, _)| i)
        .collect();
    Ok(!returned.is_empty() && returned.iter().all(|i| !incoming.contains_key(i) || incoming[i].2))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(flow) = analyze_checked(source, name, None, false)? else { return Ok(vec![]) };
    if flow.entry.is_none() || flow.locals.len() > 64 {
        return Ok(vec![]);
    }
    let clean = blank(source);
    let (opening, end) = (flow.part.opening, flow.part.end);
    let body = &clean[opening..end];
    let mut declared: Vec<(Text, Vec<usize>)> = vec![];
    for (i, d) in flow.locals.iter().enumerate() {
        let n = d.name(&flow.part).to_vec();
        match declared.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1.push(i),
            None => declared.push((n, vec![i])),
        }
    }
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (v, declarations) in &declared {
        let vs = esc(v);
        let returns = re(&format!(r"\breturn\s+{vs}\s*;")).find_all(body).len();
        if declarations.len() != 1 || returns == 0 {
            continue;
        }
        let Some(line) = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*(?:\s*\*+\s*|\s+){vs}\s*;[ \t]*\n")).search(body, 0) else { continue };
        let writes = finditer(&re_m(&format!(r"(?<![\w.>]){vs}\s*=\s*({NUMBER}|{IDENT})\s*;")), body, 0, body.len());
        if re(&format!(r"(?<![\w.>]){vs}\b")).find_all(body).len() != returns + writes.len() + 1 {
            continue;
        }
        let mut sources: Vec<Text> = vec![];
        for h in &writes {
            let g = group(body, h, 1);
            if !is_number(g) && !sources.contains(&g.to_vec()) {
                sources.push(g.to_vec());
            }
        }
        if sources.len() != 1 {
            continue;
        }
        let w = sources.pop().unwrap();
        let Some(wd) = declared.iter().find(|(k, _)| *k == w).map(|(_, d)| d) else { continue };
        if *v == w || wd.len() != 1 || flow.locals[wd[0]].type_(&flow.part) != flow.locals[declarations[0]].type_(&flow.part) || !holds(&flow, v, &w)? {
            continue;
        }
        let mut edits: Option<Vec<Edit>> = Some(vec![(opening + line[0].unwrap(), opening + line[1].unwrap(), vec![])]);
        for hit in &writes {
            let (start, stop) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
            let before = rstrip(&clean[opening..start]);
            if !matches!(before.last(), Some(';' | '{' | '}' | ':')) {
                edits = None;
                break;
            }
            let left = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
            let right = find_ch(source, '\n', stop, source.len());
            let e = edits.as_mut().unwrap();
            if strip(&source[left..start]).is_empty() && right.map_or(false, |r| strip(&source[stop..r]).is_empty()) {
                e.push((left, right.unwrap() + 1, vec![]));
            } else {
                e.push((start, stop, if before.last() == Some(&':') { cs(";") } else { vec![] }));
            }
        }
        let Some(mut edits) = edits else { continue };
        for hit in re(&format!(r"\breturn\s+({vs})\s*;")).find_all(body) {
            edits.push((opening + hit[2].unwrap(), opening + hit[3].unwrap(), w.clone()));
        }
        out.push((FAMILY, edit(source, &edits)));
        if out.len() >= 4 {
            break;
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "mirrored_return_value.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
