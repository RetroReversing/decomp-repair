//! deferred_store_repairs.py: stores through one pointer, computed into locals first and stored together at the end.
//! `variants(source, name)`; `Err(())` where Python raises (`_inline_one` after an edit that lost the function or its
//! `{`), handed back as `ni`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{find_ch, grp, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;

const FAMILY: &str = "deferred_stores";
const IDENT: &str = r"[A-Za-z_]\w*";

fn store_rx() -> crate::pyre::Regex {
    re_m(&format!(r"^([ \t]*)M2C_FIELD\(\s*({IDENT})\s*,\s*({IDENT})\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*=(?!=)\s*([^;{{}}]+);[ \t]*\n"))
}

fn load_temp_rx() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*(M2C_FIELD\([^;{{}}]*\))\s*;[ \t]*\n"))
}

fn find_sub(t: &[char], needle: &[char], lo: usize, hi: usize) -> Option<usize> {
    let hi = hi.min(t.len());
    if hi < needle.len() {
        return None;
    }
    (lo..=hi - needle.len()).find(|&i| t[i..i + needle.len()] == *needle)
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(sp) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Ok(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(vec![]) };
    let mut runs: Vec<Vec<Hit>> = vec![];
    let mut run: Vec<Hit> = vec![];
    for hit in finditer(&store_rx(), &clean, opening, end) {
        if let Some(last) = run.last() {
            if hit[0] != last[1] || grp(&clean, &hit, 2) != grp(&clean, &run[0], 2) || grp(&clean, &hit, 1) != grp(&clean, &run[0], 1) {
                if run.len() >= 2 {
                    runs.push(std::mem::take(&mut run));
                }
                run = vec![];
            }
        }
        run.push(hit);
    }
    if run.len() >= 2 {
        runs.push(run);
    }
    let mut result: Vec<(Text, Text)> = vec![];
    let call = re(&format!(r"\b(?!M2C_FIELD\b){IDENT}\s*\("));
    for run in &runs {
        let values: Vec<Text> = run.iter().map(|h| strip(slice(source, h[10].unwrap(), h[11].unwrap())).to_vec()).collect();
        let m2c = cs("M2C_FIELD");
        if !values.iter().all(|v| find_sub(v, &m2c, 0, v.len()).is_some()) || values.iter().any(|v| call.search(v, 0).is_some()) {
            continue;
        }
        let indent = grp(&clean, &run[0], 1).unwrap().to_vec();
        let names: Vec<Text> = (0..run.len()).map(|i| cs(&format!("__repair_store_{i}"))).collect();
        let mut block: Text = vec![];
        for (n, v) in names.iter().zip(&values) {
            block.extend(cat(&[&indent, n, &cs(" = "), v, &cs(";\n")]));
        }
        for (h, n) in run.iter().zip(&names) {
            block.extend(cat(&[&indent, &cs("M2C_FIELD("), grp(&clean, h, 2).unwrap(), &cs(", "), grp(&clean, h, 3).unwrap(), &cs(" *, "),
                               grp(&clean, h, 4).unwrap(), &cs(") = "), n, &cs(";\n")]));
        }
        let mut decls: Text = vec![];
        for (h, n) in run.iter().zip(&names) {
            decls.extend(cat(&[&cs("\n    "), grp(&clean, h, 3).unwrap(), &cs(" "), n, &cs(";")]));
        }
        let mut text = slice(source, 0, run[0][0].unwrap()).to_vec();
        text.extend_from_slice(&block);
        text.extend_from_slice(slice_from(source, run.last().unwrap()[1].unwrap()));
        let mut t2 = slice(&text, 0, opening + 1).to_vec();
        t2.extend_from_slice(&decls);
        t2.extend_from_slice(slice_from(&text, opening + 1));
        text = t2;
        result.push((cs(FAMILY), text.clone()));
        let inlined = inline_loads(&text, name, &names)?;
        if !inlined.is_empty() && inlined != text {
            result.push((cs(FAMILY), inlined));
        }
    }
    result.truncate(4);
    Ok(result)
}

fn inline_loads(source: &[char], name: &[char], names: &[Text]) -> Result<Text, ()> {
    let mut text = source.to_vec();
    let mut done: BTreeSet<Text> = BTreeSet::new();
    loop {
        match inline_one(&text, name, names, &done)? {
            None => return Ok(text),
            Some((t, var)) => {
                text = t;
                done.insert(var);
            }
        }
    }
}

fn inline_one(source: &[char], name: &[char], names: &[Text], done: &BTreeSet<Text>) -> Result<Option<(Text, Text)>, ()> {
    let sp = find(source, name).ok_or(())?;
    let clean = blank(source);
    let opening = find_ch(&clean, '{', sp.0, sp.1).ok_or(())?;
    let end = close(&clean, opening, '{', '}').unwrap_or(clean.len());
    let n0 = &names[0];
    let first_sum = find_sub(&clean, &cat(&[n0, &cs(" =")]), opening, end);
    let first_store = find_sub(&clean, &cat(&[&cs("= "), n0, &cs(";")]), opening, end);
    let (Some(first_sum), Some(first_store)) = (first_sum, first_store) else { return Ok(None) };
    let region = slice(&clean, opening, end);
    for temp in finditer(&load_temp_rx(), &clean, opening, first_sum) {
        let var = grp(&clean, &temp, 1).unwrap().to_vec();
        if done.contains(&var) || names.contains(&var) {
            continue;
        }
        let vs: String = var.iter().collect();
        let mentions: Vec<usize> = re(&format!(r"(?<![\w.>]){vs}\b")).find_all(region).iter().map(|m| m[0].unwrap()).collect();
        let uses: Vec<usize> = mentions.iter().map(|p| opening + p).filter(|&p| first_sum <= p && p < first_store).collect();
        let assigned = re(&format!(r"(?<![\w.>]){vs}\s*=(?!=)")).find_all(region).len();
        let declared = re_m(&format!(r"^[ \t]*[\w ]+?\s+{vs}\s*;[ \t]*\n")).search(slice(&clean, opening, temp[0].unwrap()), 0);
        let Some(declared) = declared else { continue };
        if assigned != 1 || uses.is_empty() || mentions.len() != uses.len() + 2 {
            continue;
        }
        let load = slice(source, temp[4].unwrap(), temp[5].unwrap()).to_vec();
        let mut text = source.to_vec();
        for &at in uses.iter().rev() {
            let mut t = slice(&text, 0, at).to_vec();
            t.extend_from_slice(&load);
            t.extend_from_slice(slice_from(&text, at + var.len()));
            text = t;
        }
        let mut t = slice(&text, 0, temp[0].unwrap()).to_vec();
        t.extend_from_slice(slice_from(&text, temp[1].unwrap()));
        text = t;
        let decl_at = opening + declared[0].unwrap();
        let mut t = slice(&text, 0, decl_at).to_vec();
        t.extend_from_slice(slice_from(&text, opening + declared[1].unwrap()));
        return Ok(Some((t, var)));
    }
    Ok(None)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deferred_store_repairs.variants" => match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => Some(list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            Err(()) => Some("ni".into()),
        },
        _ => None,
    }
}
