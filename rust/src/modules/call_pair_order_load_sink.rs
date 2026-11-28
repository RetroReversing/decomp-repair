//! call_pair_order_load_sink.py: reader/writer call swaps and loads sunk past a call to their use.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::cs;
use super::rx;
use crate::pyre::Regex;

const FAMILY: &str = "call_pair_order_load_sink";
const COMBINED: &str = "call_pair_order_load_sink_all";
const I: &str = r"[A-Za-z_]\w*";

type Call = (Vec<char>, Vec<char>, Option<Vec<char>>);

fn call_re() -> Regex {
    rx(&[&cs(&format!(r"^[ \t]*(?:(?P<res>{I})\s*=\s*)?(?P<f>{I})\s*\(\s*(?:\(\s*\w+\s*\*\s*\)\s*)?(?P<a>{I})\s*[,)].*;\s*$"))], 0)
}

fn call(re: &Regex, line: &[char]) -> Option<Call> {
    let m = re.match_at(line, 0)?;
    // groups: 1 res, 2 f, 3 a
    Some((grp(line, &m, 2)?.to_vec(), grp(line, &m, 3)?.to_vec(), grp(line, &m, 1).map(|x| x.to_vec())))
}

fn orders(re: &Regex, lines: &[&[char]]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut seen: Vec<(Vec<char>, Vec<char>)> = vec![];
    for w in lines.windows(2) {
        if let (Some(a), Some(b)) = (call(re, w[0]), call(re, w[1])) {
            if a.1 == b.1 && a.0 != b.0 && a.2.is_none() {
                let p = (a.0, b.0);
                if !seen.contains(&p) { seen.push(p); }
            }
        }
    }
    seen
}

fn swaps(re: &Regex, lines: &[&[char]]) -> Vec<usize> {
    let ord = orders(re, lines);
    let mut out = vec![];
    for i in 0..lines.len().saturating_sub(1) {
        if let (Some(a), Some(b)) = (call(re, lines[i]), call(re, lines[i + 1])) {
            if a.1 == b.1 && ord.contains(&(b.0.clone(), a.0.clone())) && a.2.is_some() && b.2.is_none() {
                out.push(i);
            }
        }
    }
    out
}

fn has_word(line: &[char], w: &[char]) -> bool {
    rx(&[&cs(r"\b"), w, &cs(r"\b")], 0).search(line, 0).is_some()
}

fn sinks(re: &Regex, lines: &[&[char]]) -> Vec<(usize, usize)> {
    let load = rx(&[&cs(&format!(r"^[ \t]*(?P<v>{I})\s*=\s*(?P<e>[^;(]*\([^;]*\)[^;]*|[^;]*);\s*$"))], 0);
    let cast = rx(&[&cs(r"\(\s*\w+\s*\*\s*\)")], 0);
    let callish = rx(&[&cs(I), &cs(r"\s*\(")], 0);
    let brace = rx(&[&cs(r"[{}]")], 0);
    let ident = rx(&[&cs(I)], 0);
    let mut out = vec![];
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = load.match_at(line, 0) else { continue };
        let (v, e) = (grp(line, &m, 1).unwrap(), grp(line, &m, 2).unwrap());
        if callish.search(&sub(&cast, &[], e, 0), 0).is_some() { continue; }
        if has_word(e, v) { continue; }
        let assign_v = rx(&[&cs(r"\s*"), v, &cs(r"\s*=(?!=)")], 0);
        let ws: Vec<Vec<char>> = ident.find_all(e).iter().map(|c| grp(e, c, 0).unwrap().to_vec()).collect();
        let mut crossed = false;
        for j in i + 1..(i + 12).min(lines.len()) {
            if brace.search(lines[j], 0).is_some() { break; }
            if has_word(lines[j], v) {
                if crossed && assign_v.match_at(lines[j], 0).is_none() { out.push((i, j)); }
                break;
            }
            if call(re, lines[j]).is_some() {
                crossed = true;
            } else if ws.iter().any(|w| {
                has_word(lines[j], w) && rx(&[&cs(r"\s*"), w, &cs(r"\s*=(?!=)")], 0).match_at(lines[j], 0).is_some()
            }) {
                break;
            }
        }
    }
    out
}

fn apply(lines: &[&[char]], sw: &[usize], sk: &[(usize, usize)]) -> Vec<Vec<char>> {
    let mut l: Vec<Vec<char>> = lines.iter().map(|x| x.to_vec()).collect();
    for &i in sw { l.swap(i, i + 1); }
    let mut moved = sk.to_vec();
    moved.sort_by(|a, b| b.0.cmp(&a.0)); // stable, descending by i
    for (i, j) in moved {
        let line = l.remove(i);
        l.insert(j - 1, line);
    }
    l
}

pub fn split_nl(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| c == '\n').collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return vec![] };
    let lines = split_nl(&source[opening..sp.1]);
    let re = call_re();
    let sw = swaps(&re, &lines);
    let sk: Vec<(usize, usize)> = sinks(&re, &lines).into_iter().filter(|s| !sw.iter().any(|&i| s.0 <= i + 1 && i <= s.1)).collect();
    let wrap = |ls: Vec<Vec<char>>| -> Vec<char> {
        let body: Vec<char> = ls.join(&'\n');
        join(&[&source[..opening], &body, &source[sp.1..]])
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    if !sk.is_empty() {
        out.push((cs(COMBINED), wrap(apply(&lines, &[], &sk))));
        for &i in &sw { out.push((cs(COMBINED), wrap(apply(&lines, &[i], &sk)))); }
    }
    if !sw.is_empty() && (sw.len() > 1 || sk.is_empty()) {
        out.push((cs(COMBINED), wrap(apply(&lines, &sw, &sk))));
    }
    for s in sk.iter().take(6) { out.push((cs(FAMILY), wrap(apply(&lines, &[], &[*s])))); }
    for &i in sw.iter().take(6) { out.push((cs(FAMILY), wrap(apply(&lines, &[i], &[])))); }
    out.truncate(16);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_pair_order_load_sink.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
