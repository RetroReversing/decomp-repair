//! base_sum_local.py: two sums of one base with different addends held in one local (`variants`).
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` (or a `brace_pairs` span Python reads in its own way) is handed back (`ni`).
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view};
use super::local_flow::analyze_checked;
use super::pattern_repairs::{close_paren, re, Edit};
use super::wave21a_util::*;
use super::wave3_m_util::{find_ch, fullmatch, rfind_ch, strip};
use super::cs;
use crate::pyre::MULTILINE;

const FAMILY: &str = "base_sum_local";
const LIMIT: usize = 16;
const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: [&str; 8] = ["s32", "int", "signed int", "long", "signed", "u32", "unsigned int", "unsigned"];

type Span = (usize, usize);

fn in_word(t: &[char]) -> bool {
    WORD.iter().any(|w| cs(w) == t)
}

fn array_pat() -> Text {
    cs(&format!(r"(?:(?:signed|unsigned|struct)\s+)?{IDENT}[\s*]+{IDENT}\s*\[[^\]]*\]\s*;"))
}

fn decl_pat() -> Text {
    cs(&format!(r"^[ \t]*((?:signed\s+|unsigned\s+|const\s+)?{IDENT})[ \t]*(\**)[ \t]*({IDENT})[ \t]*;"))
}

/// `_parameters(clean, opening, name)`.
fn parameters(clean: &[char], opening: usize, name: &[char]) -> Vec<Text> {
    let Some(hit) = re(&format!(r"\b{}\s*\(([^{{}};]*)\)\s*$", esc(name))).search(&clean[..opening], 0) else { return vec![] };
    let params = &clean[hit[2].unwrap()..hit[3].unwrap()];
    let one = cs(&format!(r"\s*((?:signed\s+|unsigned\s+)?{IDENT})\s+({IDENT})\s*"));
    let mut found = vec![];
    for piece in params.split(|&c| c == ',') {
        if let Some(m) = fullmatch(&[&one], 0, piece) {
            if in_word(&collapse(&piece[m[2].unwrap()..m[3].unwrap()])) {
                found.push(piece[m[4].unwrap()..m[5].unwrap()].to_vec());
            }
        }
    }
    found
}

/// `_top_locals(clean, part)`: (name to type spelling in declaration order, end of the last top declaration).
fn top_locals(clean: &[char], opening: usize, end: usize) -> Result<(Vec<(Text, Text)>, Option<usize>), Bail> {
    let mut names: Vec<(Text, Text)> = vec![];
    let mut last = None;
    let (dp, ap) = (decl_pat(), array_pat());
    for (s, e) in statements(clean, opening as isize + 1, end as isize - 1).ok_or(Bail)? {
        let text = strip(&clean[s..e]);
        let Some(h) = fullmatch(&[&dp], MULTILINE, text) else {
            if fullmatch(&[&ap], 0, text).is_some() {
                last = Some(e);
                continue;
            }
            break;
        };
        last = Some(e);
        let kind = collapse(&text[h[2].unwrap()..h[3].unwrap()]);
        let stars = &text[h[4].unwrap()..h[5].unwrap()];
        let var = text[h[6].unwrap()..h[7].unwrap()].to_vec();
        let ty = if !stars.is_empty() {
            let mut t = kind.clone();
            t.push(' ');
            t.extend_from_slice(stars);
            Some(t)
        } else if in_word(&kind) {
            Some(cs("s32"))
        } else {
            None
        };
        if let Some(t) = ty {
            match names.iter_mut().find(|(k, _)| *k == var) {
                Some(entry) => entry.1 = t,
                None => names.push((var, t)),
            }
        }
    }
    Ok((names, last))
}

fn innermost(pairs: &[(usize, usize)], at: usize) -> Option<Span> {
    let mut best: Option<Span> = None;
    for &(o, c) in pairs {
        if o < at && at < c && best.map_or(true, |b| o > b.0) {
            best = Some((o, c));
        }
    }
    best
}

fn statement_at(clean: &[char], block: Span, at: usize) -> Result<Option<Span>, Bail> {
    for (s, e) in statements(clean, block.0 as isize + 1, block.1 as isize).ok_or(Bail)? {
        if s <= at && at < e {
            return Ok(Some((s, e)));
        }
    }
    Ok(None)
}

type Site = (Text, (Span, Span), (Span, Span, Span));

/// `_sites(part)`.
fn sites(clean: &[char], opening: usize, end: usize) -> Result<Vec<Site>, Bail> {
    let pairs = match brace_pairs(clean, opening as isize, end as isize).ok_or(Bail)? {
        Some(p) if !p.is_empty() => p,
        _ => return Ok(vec![]),
    };
    let sum = re(&format!(r"\(\s*({IDENT})\s*\+(?!\+|=)"));
    let impure = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b{IDENT}\s*\(|,"));
    struct F {
        base: Text,
        addend: Text,
        span: Span,
        block: Span,
        statement: Span,
    }
    let mut found: Vec<F> = vec![];
    for hit in super::wave3_m_util::finditer(&sum, clean, opening, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some(stop) = close_paren(clean, hs) else { continue };
        if stop <= he {
            continue;
        }
        let base = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let addend = collapse(&clean[he..stop - 1]);
        if addend.is_empty() || impure.search(&addend, 0).is_some() || word_re(&base).search(&addend, 0).is_some() {
            continue;
        }
        let Some(block) = innermost(&pairs, hs) else { continue };
        let Some(statement) = statement_at(clean, block, hs)? else { continue };
        if !clean[statement.0..hs].contains(&'{') {
            found.push(F { base, addend, span: (hs, stop), block, statement });
        }
    }
    let mut out = vec![];
    for a in &found {
        for b in &found {
            if b.base != a.base || b.addend == a.addend || b.span.0 <= a.statement.1 {
                continue;
            }
            if b.block == a.block || (b.block.0 < a.statement.1 && a.statement.1 < b.block.1) || !(a.block.0 < b.block.0 && b.block.0 < a.block.1) {
                continue;
            }
            out.push((a.base.clone(), (a.statement, a.span), (b.block, b.statement, b.span)));
        }
    }
    Ok(out)
}

/// `_indent(source, at)`.
fn indent_of(source: &[char], at: usize) -> Text {
    let line = rfind_ch(source, '\n', 0, at).map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `_sum(source, span)`.
fn sum_text(source: &[char], span: Span) -> Result<Text, Bail> {
    let inner = &source[span.0 + 1..span.1 - 1];
    let Some(p) = inner.iter().position(|&c| c == '+') else { return Err(Bail) };
    let mut t = strip(&inner[..p]).to_vec();
    t.extend(cs(" + "));
    t.extend_from_slice(strip(&inner[p + 1..]));
    Ok(t)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if strip(part.body()).is_empty() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let found = sites(clean, part.opening, part.end)?;
    if found.is_empty() {
        return Ok(vec![]);
    }
    let (top, last) = top_locals(clean, part.opening, part.end)?;
    let params = parameters(clean, part.opening, name);
    let flow = analyze_checked(source, name, None, false)?;
    let mut fresh = cs("sum");
    while word_re(&fresh).search(clean, 0).is_some() {
        fresh.push('_');
    }
    let nl = |from: usize| find_ch(clean, '\n', from, clean.len()).map_or(0, |p| p + 1);
    let decl_at = match last {
        Some(l) => nl(l),
        None => nl(part.opening),
    };
    let indent = {
        let b = indent_of(source, nl(part.opening));
        if b.is_empty() { cs("    ") } else { b }
    };
    let body = &clean[part.opening..part.end];
    let loops = re(r"\b(?:for|while|do|goto)\b");
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (base, (statement, span), (block2, statement2, span2)) in found {
        let kind = top.iter().find(|(k, _)| *k == base).map(|(_, t)| t.clone()).unwrap_or_else(|| cs("s32"));
        let mut named = clean[statement.0..statement.1].to_vec();
        named.extend_from_slice(&clean[statement2.0..statement2.1]);
        let first = statements(clean, block2.0 as isize + 1, block2.1 as isize).ok_or(Bail)?.first().map_or(statement2.0, |s| s.0);
        let places: Vec<usize> = if first == statement2.0 { vec![first] } else { vec![first, statement2.0] };
        let mut choices: Vec<(Text, bool)> = vec![(fresh.clone(), true)];
        if let Some(f) = &flow {
            let nodes = [f.at(statement.0), f.at(statement2.0), f.at(first)];
            for (local, its) in &top {
                if *its != kind || *local == base || word_re(local).search(&named, 0).is_some() {
                    continue;
                }
                if nodes.iter().any(|n| n.map_or(true, |n| n.live.contains(local))) || nodes[0].unwrap().start != statement.0 {
                    continue;
                }
                choices.push((local.clone(), false));
            }
        }
        if kind == cs("s32") && loops.search(&clean[part.opening..statement2.1], 0).is_none() {
            for param in &params {
                if *param == base || re(&format!(r"(?&)\s*{}\b", esc(param))).search(body, 0).is_some() {
                    continue;
                }
                if word_re(param).find_all(body).iter().all(|h| part.opening + h[0].unwrap() < statement.0) {
                    choices.push((param.clone(), false));
                }
            }
        }
        for (local, new) in choices {
            for &place in &places {
                let mut e1 = local.clone();
                e1.extend(cs(" = "));
                e1.extend(sum_text(source, span)?);
                e1.extend(cs(";\n"));
                e1.extend(indent_of(source, statement.0));
                let mut e3 = local.clone();
                e3.extend(cs(" = "));
                e3.extend(sum_text(source, span2)?);
                e3.extend(cs(";\n"));
                e3.extend(indent_of(source, place));
                let mut edits: Vec<Edit> = vec![
                    (statement.0, statement.0, e1),
                    (span.0, span.1, local.clone()),
                    (place, place, e3),
                    (span2.0, span2.1, local.clone()),
                ];
                if new {
                    let pointer = kind.last() == Some(&'*');
                    let mut d = indent.clone();
                    d.extend_from_slice(&kind);
                    if !pointer {
                        d.push(' ');
                    }
                    d.extend_from_slice(&local);
                    d.extend(cs(";\n"));
                    edits.push((decl_at, decl_at, d));
                }
                let result = edit(source, &edits);
                if result != source && !out.iter().any(|(_, t)| *t == result) {
                    out.push((FAMILY, result));
                }
                if out.len() >= LIMIT {
                    return Ok(out);
                }
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "base_sum_local.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => encode(&r),
            Err(_) => "ni".to_string(),
        }),
        _ => Some("ni".to_string()),
    }
}
