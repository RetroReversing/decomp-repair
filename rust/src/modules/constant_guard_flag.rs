//! constant_guard_flag.py: m2c's `if (0 == 0) goto L;` before dead stores, written back as the flag test the compiler kept.
//! `None` (keep the Python): the live `return` contains a backslash (Python's `re.sub` would read it as an escape),
//! the function has no `{`, a literal needs more than 18 digits, or `frame_array_block_copy` hands over.
use super::csource::{blank, find, grp, sl, strip, sub_with};
use super::{cs, escape, frame_array_block_copy, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "constant_guard_flag";
const COMBINED: &str = "constant_guard_flag_stores";
const I: &str = r"[A-Za-z_]\w*";
type S = Vec<char>;

fn cat(parts: &[&[char]]) -> S { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn t(s: &str) -> S { cs(s) }

fn guard() -> Regex {
    rx(&[&cs(&format!(
        r"^(?P<ind>[ \t]*)if \(0 == 0\)\s*\{{\s*goto (?P<dead>{I});\s*\}}\n(?P<body>(?:(?![ \t]*goto\b)[^\n{{}}]*;\n)+)[ \t]*goto (?P<live>{I});\n"
    ))], MULTILINE)
}

fn find_sub(text: &[char], pat: &[char]) -> Option<usize> {
    if pat.is_empty() { return Some(0); }
    (0..text.len().saturating_sub(pat.len() - 1)).find(|&i| text[i..i + pat.len()] == *pat)
}

/// `_element_stores(text, source)`; `None` for a literal that does not fit.
fn element_stores(text: &[char], source: &[char]) -> Option<S> {
    let re = rx(&[&cs(&format!(
        r"^(?P<ind>[ \t]*)\*\(\((?P<kind>{I}) \*\) (?P<p>{I})\) = \*\(\((?P=kind) \*\) \(&(?P<x>{I})\)\);"
    ))], MULTILINE);
    let mut bad = false;
    let out = sub_with(&re, text, |tx, m| {
        let g = |n: &str| grp(tx, m, re.names[n]).unwrap();
        let (kind, ind, p, x) = (g("kind"), g("ind"), g("p"), g("x"));
        let whole = tx[m[0].unwrap()..m[1].unwrap()].to_vec();
        let f = rx(&[&cs(r"typedef struct\s*\{\s*f32 (\w+);\s*f32 (\w+);\s*f32 (\w+);\s*\}\s*"), &escape(kind), &cs(r"\s*;")], 0);
        if f.search(source, 0).is_none() { return whole; }
        let d = rx(&[&cs(r"^#define\s+"), &escape(x), &cs(&format!(r"\s+({I})\s*\[\s*(\d+)\s*\]"))], MULTILINE);
        let Some(dm) = d.search(source, 0) else { return whole };
        let base = &source[dm[2].unwrap()..dm[3].unwrap()];
        let digits: String = source[dm[4].unwrap()..dm[5].unwrap()].iter().collect();
        let Some(first) = (if digits.len() <= 18 { digits.parse::<i64>().ok() } else { None }) else { bad = true; return whole };
        let mut lines: Vec<S> = vec![];
        for k in 0..3 {
            let mut l = ind.to_vec();
            l.extend(t("((Field_f32 *) (((char *) "));
            l.extend_from_slice(p);
            l.extend(t(&format!(") + {}))->v = ", 4 * k)));
            l.extend_from_slice(base);
            l.extend(t(&format!("[{}];", first + k)));
            lines.push(l);
        }
        lines.join(&'\n')
    });
    if bad { None } else { Some(out) }
}

/// `_init(text, flag, first)`: `flag = NULL;` before the first depth-1 line matching `first`.
fn init(text: &[char], flag: &[char], first: &str) -> Option<S> {
    let re = rx(&[&cs(r"[ \t]+"), &cs(first)], 0);
    let ind = rx(&[&cs(r"[ \t]*")], 0);
    let (mut depth, mut k) = (0i64, 0usize);
    for line in text.split(|&c| c == '\n') {
        if depth == 1 && re.match_at(line, 0).is_some() {
            let e = ind.match_at(line, 0).unwrap()[1].unwrap();
            let mut out = text[..k].to_vec();
            out.extend_from_slice(&line[..e]);
            out.extend_from_slice(flag);
            out.extend(t(" = NULL;\n"));
            out.extend_from_slice(&text[k..]);
            return Some(out);
        }
        depth += line.iter().filter(|&&c| c == '{').count() as i64 - line.iter().filter(|&&c| c == '}').count() as i64;
        k += line.len() + 1;
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = span.1;
    let body: S = sl(source, opening, end).to_vec();
    let gre = guard();
    let Some(m) = gre.search(&body, 0) else { return Some(vec![]) };
    if find_sub(source, &t("Field_f32")).is_none() { return Some(vec![]); }
    let g = |n: &str| -> S { grp(&body, &m, gre.names[n]).unwrap().to_vec() };
    let (dead, live, mind, mbody) = (g("dead"), g("live"), g("ind"), g("body"));
    let live_re = rx(&[&cs(r"^[ \t]*"), &live, &cs(r":\s*\n(?P<ret>[ \t]*return [^;]+;)\n")], MULTILINE);
    let dead_re = rx(&[&cs(r"^(?P<ind>[ \t]*)"), &dead, &cs(r":\s*\n[ \t]*return 0;\n")], MULTILINE);
    let (Some(live_at), Some(dead_at)) = (live_re.search(&body, 0), dead_re.search(&body, 0)) else { return Some(vec![]) };
    let goto_dead = rx(&[&cs(r"\bgoto "), &dead, &cs(";")], 0);
    if goto_dead.find_all(&body).len() != 1 { return Some(vec![]); }
    let mut flag = t("found");
    loop {
        let re = rx(&[&cs(r"\b"), &flag, &cs(r"\b")], 0);
        if re.search(&clean, 0).is_none() { break; }
        flag.push('_');
    }
    let ind: S = grp(&body, &dead_at, dead_re.names["ind"]).unwrap().to_vec();
    let ret: S = strip(&body[live_at[live_re.names["ret"] * 2].unwrap()..live_at[live_re.names["ret"] * 2 + 1].unwrap()]).to_vec();
    if ret.contains(&'\\') { return None; }
    let copies: Vec<S> = {
        let b = &mbody[mbody.iter().position(|&c| c != '\n').unwrap_or(mbody.len())..];
        let b = &b[..b.iter().rposition(|&c| c != '\n').map_or(0, |i| i + 1)];
        b.split(|&c| c == '\n').map(|l| strip(l).to_vec()).collect()
    };
    let fl = |p: &str| -> S { let mut v = ind.clone(); v.extend(t(p)); v };
    let mut tail: S = vec![];
    tail.extend(fl("return 0;\n"));
    tail.extend(fl("check_"));
    tail.extend_from_slice(&flag);
    tail.extend(t(":\n"));
    tail.extend(fl("if ("));
    tail.extend_from_slice(&flag);
    tail.extend(t(" == NULL)\n"));
    tail.extend(fl("{\n"));
    tail.extend(fl("  return 0;\n"));
    tail.extend(fl("}\n"));
    for c in &copies {
        tail.extend(ind.clone());
        tail.extend_from_slice(c);
        tail.push('\n');
    }
    tail.extend(ind.clone());
    tail.extend_from_slice(&ret);
    tail.push('\n');
    let (ds, de) = (dead_at[0].unwrap(), dead_at[1].unwrap());
    let mut text = cat(&[sl(&body, 0, ds), &tail, sl(&body, de, body.len())]);
    let (ms, me) = (m[0].unwrap(), m[1].unwrap());
    let mut goto = mind.clone();
    goto.extend(t("goto check_"));
    goto.extend_from_slice(&flag);
    goto.extend(t(";\n"));
    text = cat(&[sl(&text, 0, ms), &goto, sl(&text, me, text.len())]);
    let label = rx(&[&cs(r"^[ \t]*"), &live, &cs(r":\s*\n")], MULTILINE);
    if let Some(lm) = label.search(&text, 0) {
        text = cat(&[&text[..lm[0].unwrap()], &text[lm[1].unwrap()..]]);
    }
    let gl = rx(&[&cs(r"\bgoto "), &live, &cs(";")], 0);
    text = super::csource::sub(&gl, &text, &ret);
    let mut decl = t("\n  void *");
    decl.extend_from_slice(&flag);
    decl.push(';');
    text = cat(&[sl(&text, 0, 1), &decl, sl(&text, 1, text.len())]);
    let texts: Vec<S> = [init(&text, &flag, r"[\w.>\[\]-]+\s*=(?!=)"), init(&text, &flag, r"if\b")].into_iter().flatten().collect();
    if texts.is_empty() { return Some(vec![]); }
    let mut out: Vec<(S, S)> = vec![];
    let chk = {
        let mut p = t("check_");
        p.extend_from_slice(&flag);
        p.extend(t(r":[^}]*\}[^}]*\*\(\(Block"));
        rx(&[&p], 0)
    };
    for tx in &texts {
        let stored = element_stores(tx, source)?;
        let whole = cat(&[&source[..opening], &stored, &source[end.min(source.len())..]]);
        let blocks: Vec<S> = frame_array_block_copy::variants(&whole, name)?
            .into_iter().map(|x| x.1).filter(|x| chk.search(x, 0).is_some()).collect();
        if let Some(b) = blocks.first() { out.push((cs(COMBINED), b.clone())); }
        if stored != *tx { out.push((cs(COMBINED), whole)); }
    }
    for tx in &texts {
        out.push((cs(FAMILY), cat(&[&source[..opening], tx, &source[end.min(source.len())..]])));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_guard_flag.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
