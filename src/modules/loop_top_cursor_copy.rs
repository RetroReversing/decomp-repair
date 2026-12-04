//! loop_top_cursor_copy.py: a loop's cursor copy written at the top of the body, where m2c wrote it before the loop and
//! again at the bottom. Complete; `None` (`ni`) only where the scanners' Python would raise (never for valid indexes).
use super::c_scan::{close, normal, own_loop_statements};
use super::guarded_loop_for::{names, written_before_read};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice_from, Edit};
use super::wave3_m_util::{grp, rfind_ch, rstrip, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "loop_top_cursor_copy";
const LIMIT: usize = 8;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_line(source, start, end)`: widened to the whole line when the statement is alone on it.
fn line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let first = rfind_ch(source, '\n', 0, start).map_or(0, |p| p + 1);
    let last = (end..source.len()).find(|&i| source[i] == '\n');
    if let Some(last) = last {
        if strip(&source[first..start]).is_empty() && strip(&source[end..last]).is_empty() {
            return (first, last + 1);
        }
    }
    (start, end)
}

type Found = ((usize, usize), (usize, usize), Edit);

fn loops(source: &[char], clean: &[char], low: usize, high: usize) -> Option<Vec<Found>> {
    let lp = re(&format!(
        r"((?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}=]+?)\s*;)\s*(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\)|(do(?![\w])))\s*\{{"
    ));
    let tail_re = re(r"\s*while\s*\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)\s*;");
    let impure = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!(?:if|while|for|switch|return|sizeof)\b){IDENT}\s*\(|\bvolatile\b"));
    let blocked = re(r"\bgoto\b|\bswitch\b");
    let ident = re(IDENT);
    let cmp_eq = re(r"[=!<>]=");
    let mut found = vec![];
    for hit in finditer(&lp, clean, low, high) {
        let v = grp(clean, &hit, 2).unwrap();
        let e = strip(grp(clean, &hit, 3).unwrap());
        let idents: Vec<&[char]> = ident.find_all(e).iter().map(|m| &e[m[0].unwrap()..m[1].unwrap()]).collect();
        if impure.search(e, 0).is_some() || idents.is_empty() || idents.contains(&v) {
            continue;
        }
        let opening = hit[1].unwrap() - 1;
        let closing = close(clean, opening as isize, &['{'], &['}'])?;
        if closing < 0 || blocked.search(&clean[opening..closing as usize], 0).is_some() {
            continue;
        }
        let closing = closing as usize;
        let body = &clean[opening + 1..closing];
        let copy_re = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}=]+?)\s*;", esc(v)));
        let ne = normal(e);
        let copies: Vec<_> = copy_re.find_all(body).into_iter().filter(|m| normal(grp(body, m, 1).unwrap()) == ne).collect();
        if copies.len() != 1 {
            continue;
        }
        let copy = &copies[0];
        let (cs0, ce0) = (copy[0].unwrap(), copy[1].unwrap());
        let after = &body[ce0..];
        if !names(after, v).is_empty() || impure.search(&sub(&cmp_eq, &[], after, 0), 0).is_some() {
            continue;
        }
        let base = opening + 1;
        let mut end = closing + 1;
        if hit[8].is_some() {
            let tail = tail_re.match_at(clean, end);
            let Some(tail) = tail else { continue };
            let c = grp(clean, &tail, 1).unwrap();
            let last = rstrip(&body[..cs0]).last().copied();
            if !strip(after).is_empty()
                || !names(c, v).is_empty()
                || impure.search(c, 0).is_some()
                || strip(c) == ['0']
                || !matches!(last, None | Some(';') | Some('{') | Some('}'))
            {
                continue;
            }
            end = tail[1].unwrap();
        }
        let early = own_loop_statements(clean, base as isize, (base + cs0) as isize, &cs("continue"))?;
        if !early.is_empty() || !written_before_read(clean, end, low, high, v) {
            continue;
        }
        let (ps, pe) = (hit[2].unwrap(), hit[3].unwrap());
        let pre = line(source, ps, pe);
        let bottom = line(source, base + cs0, base + ce0);
        let mut text = cs("\n");
        text.extend_from_slice(&source[ps..pe]);
        found.push((pre, bottom, (opening + 1, opening + 1, text)));
    }
    let _ = slice_from;
    Some(found)
}

fn edits(source: &[char], items: &[&Found]) -> Text {
    let mut e: Vec<Edit> = vec![];
    for item in items {
        e.push((item.0 .0, item.0 .1, vec![]));
        e.push((item.1 .0, item.1 .1, vec![]));
    }
    for item in items {
        e.push(item.2.clone());
    }
    edit(source, &e)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut all = loops(source, &part.clean, part.opening + 1, part.end)?;
    all.truncate(LIMIT);
    let mut children: Vec<(String, Text)> = all.iter().map(|l| (FAMILY.to_string(), edits(source, &[l]))).collect();
    if all.len() > 1 {
        children.push((FAMILY.to_string(), edits(source, &all.iter().collect::<Vec<_>>())));
    }
    Some(children)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_top_cursor_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
