//! symbol_store_pointer_share.py: a loop's `SYM[index] = value;` and another indexed use of the same extern table get a
//! shared pointer local. `variants(source, name, header)` returns `[(family, new_source)]`.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "symbol_store_pointer_share";
const LIMIT: usize = 6;
const KEYWORDS: [&str; 12] = ["if", "else", "for", "while", "do", "return", "switch", "case", "sizeof", "goto", "break", "continue"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_tables(text)`: `name -> type` of each `extern TYPE NAME[..];` (a later one replaces the type, keeps the position).
fn tables(text: &[char]) -> Vec<(Text, Text)> {
    let r = re_m(&format!(
        r"^\s*extern\s+((?:(?:const|volatile|unsigned|signed|struct)\s+)*{IDENT}[\s*]*?)\s*({IDENT})\s*\[[^\];]*\]\s*;"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in r.find_all(text) {
        let name = group(text, &m, 2).to_vec();
        let kind = strip(group(text, &m, 1)).to_vec();
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = kind,
            None => out.push((name, kind)),
        }
    }
    out
}

/// `_loops(clean, lo, hi)`: `(opening, end)` of each `for`/`while` body brace.
fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let head = &clean[..hi.min(clean.len())];
    let mut out = vec![];
    for hit in finditer(&re(r"\b(?:for|while)\s*\("), head, 0, head.len()) {
        if hit[0].unwrap() < lo {
            continue;
        }
        let Some(after) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, after, hi), 0) else { continue };
        let opening = after + brace[1].unwrap() - 1;
        if let Some(end) = close(clean, opening, '{', '}') {
            out.push((opening, end));
        }
    }
    out
}

/// `_line_start(clean, at)`.
fn line_start(clean: &[char], at: usize) -> Option<usize> {
    let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let before = super::pattern_repairs::rstrip(&clean[..line]);
    let last = before.last();
    if !matches!(last, Some(';') | Some('{') | Some('}')) || re(r"\s*(?:else|case|default)\b").match_at(&clean[line..], 0).is_some() {
        return None;
    }
    Some(line)
}

fn declaration_end(part: &View) -> usize {
    let mut at = part.opening + 1;
    let decl = re(&format!(
        r"\s*(?:(?:const|register|static|struct|union|unsigned|signed)\s+)*{IDENT}[\s*]+{IDENT}(?:\s*\[[^\];]*\])?(?:\s*=[^;{{}}]*)?\s*;[ \t]*"
    ));
    let limit = &part.clean[..part.end.min(part.clean.len())];
    loop {
        let Some(hit) = decl.match_at(limit, at) else { return at };
        let word: Text = limit[hit[0].unwrap()..hit[1].unwrap()].iter().copied().skip_while(|c| c.is_whitespace()).take_while(|c| !c.is_whitespace()).collect();
        if KEYWORDS.contains(&st(&word).as_str()) {
            return at;
        }
        at = hit[1].unwrap();
    }
}

fn fresh(source: &[char], base: &[char]) -> Text {
    let b = st(base);
    let (mut name, mut n) = (format!("{b}_p"), 1);
    while re(&format!(r"\b{name}\b")).search(source, 0).is_some() {
        n += 1;
        name = format!("{b}_p{n}");
    }
    cs(&name)
}

type Site = (Text, Text, usize, usize, usize, usize);

fn sites(header: &[char], part: &View) -> Option<Vec<Site>> {
    let clean = &part.clean;
    let mut ctx = header.to_vec();
    ctx.push('\n');
    ctx.extend_from_slice(&clean[..part.opening]);
    let tabs = tables(&ctx);
    let lps = loops(clean, part.opening, part.end);
    let mut out = vec![];
    for (sym, kind) in &tabs {
        let seg = slice(clean, part.opening, part.end);
        let r = re(&format!(r"(?<![\w.>]){}\s*\[", st(&escape(sym))));
        let uses: Vec<usize> = r.find_all(seg).iter().map(|m| part.opening + m[0].unwrap()).collect();
        if uses.len() < 2 {
            continue;
        }
        for &at in &uses {
            if !lps.iter().any(|&(lo, hi)| lo < at && at < hi) {
                continue;
            }
            let Some(line) = line_start(clean, at) else { continue };
            if !strip(&clean[line..at]).is_empty() {
                continue;
            }
            let bracket = at + clean[at..].iter().position(|&c| c == '[')?;
            let Some(after) = close(clean, bracket, '[', ']') else { continue };
            if re(r"\s*=(?!=)[^;{}]*;").match_at(slice(clean, after, part.end), 0).is_none() {
                continue;
            }
            for &other in &uses {
                if other == at {
                    continue;
                }
                let Some(ol) = line_start(clean, other) else { continue };
                if ol == line {
                    continue;
                }
                out.push((sym.clone(), kind.clone(), line, at, ol, other));
            }
        }
    }
    Some(out)
}

fn child(source: &[char], part: &View, site: &Site) -> Text {
    let (sym, kind, line, at, other_line, other) = site;
    let name = fresh(source, sym);
    let mut edits: Vec<Edit> = vec![];
    for &(start, usage) in &[(*line, *at), (*other_line, *other)] {
        let indent: Text = source[start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut ins = indent;
        ins.extend_from_slice(&name);
        ins.extend(" = ".chars());
        ins.extend_from_slice(sym);
        ins.extend(";\n".chars());
        edits.push((start, start, ins));
        edits.push((usage, usage + sym.len(), name.clone()));
    }
    let at2 = declaration_end(part);
    let mut probe: Text = slice(source, part.opening, at2 + 1).to_vec();
    probe.extend("\n    x".chars());
    let pad: Text = match re(r"\n([ \t]*)\S").search(&probe, 0) {
        Some(m) => group(&probe, &m, 1).to_vec(),
        None => "    ".chars().collect(),
    };
    let star = if kind.last() == Some(&'*') { "" } else { " " };
    let mut ins: Text = vec!['\n'];
    ins.extend_from_slice(&pad);
    ins.extend_from_slice(kind);
    ins.extend(star.chars());
    ins.push('*');
    ins.extend_from_slice(&name);
    ins.push(';');
    edits.push((at2, at2, ins));
    edit(source, &edits)
}

/// `variants(source, name, header='')`; `None`: Python raises for this input.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let s = sites(header, &part)?;
    Some(s.iter().take(LIMIT).map(|x| (FAMILY.to_string(), child(source, &part, x))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_store_pointer_share.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
