//! loop_invariant_sum_stage.py: a loop's `base + i + K` written with the invariant part staged in a local.
//! `variants` is complete for every argument the Python accepts.
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice, span};
use super::{cs, escape};

const FAMILY: &str = "loop_invariant_sum_stage";
const LIMIT: usize = 6;
const KEYWORDS: [&str; 11] = ["if", "else", "for", "while", "do", "return", "switch", "case", "sizeof", "goto", "break"];
type Text = Vec<char>;

fn is_keyword(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    s == "continue" || KEYWORDS.contains(&s.as_str())
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fullmatch(p: &str, t: &[char]) -> bool {
    re(&format!(r"\A(?:{p})\Z")).search(t, 0).is_some()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_assigned(text, ident)`.
fn assigned(text: &[char], ident: &[char]) -> bool {
    let n = esc(ident);
    re(&format!(r"(?:(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+\s*{n}\b|--\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--))")).search(text, 0).is_some()
}

/// `_loops(clean, lo, hi)`: `(header start, body opening, body end)` of every braced loop.
fn loops(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, usize)> {
    let head = re(r"\b(?:for|while)\s*\(");
    let brace = re(r"\s*\{");
    let mut out = vec![];
    let prefix = slice(clean, 0, hi);
    for hit in finditer(&head, prefix, 0, prefix.len()) {
        if hit[0].unwrap() < lo {
            continue;
        }
        let Some(after) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        let Some(b) = brace.match_at(slice(clean, after, hi), 0) else { continue };
        let opening = after + b[1].unwrap() - 1;
        if let Some(end) = close(clean, opening, '{', '}') {
            out.push((hit[0].unwrap(), opening, end));
        }
    }
    out
}

/// `_type_of(clean, part, ident)`.
fn type_of(clean: &[char], part: &View, ident: &[char]) -> Option<Text> {
    let head = &clean[..part.opening];
    let params = &head[head.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1)..];
    let rx = re(&format!(r"(?:^|[;{{}},(])\s*((?:register\s+)?{INTEGER})\s+{}\s*(?=[;=,)])", esc(ident)));
    for text in [params, part.body()] {
        let found = finditer(&rx, text, 0, text.len());
        if found.len() == 1 {
            let g = &text[found[0][2].unwrap()..found[0][3].unwrap()];
            let s: String = g.iter().collect::<String>().replace("register", "");
            return Some(cs(s.trim_matches(|c: char| crate::scan::py_isspace(c))));
        }
    }
    None
}

/// `_declaration_end`.
fn declaration_end(clean: &[char], part: &View) -> usize {
    let mut at = part.opening + 1;
    let decl = re(&format!(
        r"\s*(?:(?:const|register|static|struct|union|unsigned|signed)\s+)*{IDENT}[\s*]+{IDENT}(?:\s*\[[^\];]*\])?(?:\s*=[^;{{}}]*)?\s*;[ \t]*"
    ));
    let limited = slice(clean, 0, part.end);
    loop {
        let Some(h) = decl.match_at(limited, at) else { return at };
        let first: Text = limited[at..h[1].unwrap()].iter().copied().skip_while(|&c| crate::scan::py_isspace(c)).take_while(|&c| !crate::scan::py_isspace(c)).collect();
        if is_keyword(&first) {
            return at;
        }
        at = h[1].unwrap();
    }
}

fn fresh(source: &[char], base: &[char]) -> Text {
    let mut name: Text = base.to_vec();
    name.extend(cs("_sum"));
    let mut n = 1;
    while re(&format!(r"\b{}\b", esc(&name))).search(source, 0).is_some() {
        n += 1;
        name = base.to_vec();
        name.extend(cs(&format!("_sum{n}")));
    }
    name
}

struct Site {
    start: usize,
    end: usize,
    fixed: Text,
    varying: Text,
    literal: Text,
    kind: Text,
    at: usize,
    own_line: bool,
}

fn sites(part: &View) -> Vec<Site> {
    let clean = &part.clean;
    let number_p = NUMBER;
    let chain = re(&format!(
        r"(?<![\w.>\]\)])((?:{IDENT}|{number_p}))\s*\+\s*((?:{IDENT}|{number_p}))\s*\+\s*((?:{IDENT}|{number_p}))(?![\w(\[.])"
    ));
    let else_rx = re(r"\s*(?:else|case|default)\b");
    let mut out: Vec<Site> = vec![];
    let mut seen: Vec<usize> = vec![];
    for (start, opening, end) in loops(clean, part.opening, part.end) {
        let looptext = slice(clean, start, end);
        let (body_lo, body_hi) = (opening + 1, end - 1);
        let region = slice(clean, 0, body_hi);
        for hit in finditer(&chain, region, body_lo, body_hi) {
            let (hs, he) = span(&hit, 0);
            if seen.contains(&hs) {
                continue;
            }
            let before = rstrip(slice(clean, body_lo, hs)).last().copied();
            let after = lstrip(slice(clean, he, body_hi)).first().copied();
            if !matches!(before, Some('(' | ',' | '=')) || !matches!(after, Some(')' | ',' | ';')) {
                continue;
            }
            if before == Some('=') {
                let s = rstrip(slice(clean, 0, hs));
                let sel = if s.len() >= 2 { Some(s[s.len() - 2]) } else { None };
                if sel.map_or(true, |c| "=!<>+-*/%&|^".contains(c)) {
                    continue;
                }
            }
            let terms: Vec<Text> = (1..=3).map(|k| slice(clean, span(&hit, k).0, span(&hit, k).1).to_vec()).collect();
            let literals: Vec<&Text> = terms.iter().filter(|t| fullmatch(number_p, t)).collect();
            let names: Vec<&Text> = terms.iter().filter(|t| !fullmatch(number_p, t)).collect();
            if literals.len() != 1 || names.len() != 2 || names.iter().any(|n| is_keyword(n)) {
                continue;
            }
            let varying: Vec<&Text> = names.iter().copied().filter(|t| assigned(looptext, t)).collect();
            let fixed: Vec<&Text> = names.iter().copied().filter(|t| !assigned(looptext, t)).collect();
            if varying.len() != 1 || fixed.len() != 1 {
                continue;
            }
            let Some(kind) = type_of(clean, part, fixed[0]) else { continue };
            if type_of(clean, part, varying[0]).is_none() {
                continue;
            }
            let statement = [';', '{', '}']
                .iter()
                .map(|&c| (body_lo - 1..hs).rev().find(|&i| clean[i] == c).map_or(-1isize, |i| i as isize))
                .max()
                .unwrap()
                + 1;
            let statement = statement as usize;
            let seg = slice(clean, statement, hs);
            if else_rx.match_at(seg, 0).is_some() {
                continue;
            }
            let (open, closed) = (seg.iter().filter(|&&c| c == '(').count(), seg.iter().filter(|&&c| c == ')').count());
            if open < closed {
                continue;
            }
            let begin = statement + seg.len() - lstrip(seg).len();
            let line = (0..begin).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
            let own_line = strip(slice(clean, line, begin)).is_empty();
            seen.push(hs);
            out.push(Site {
                start: hs,
                end: he,
                fixed: fixed[0].clone(),
                varying: varying[0].clone(),
                literal: literals[0].clone(),
                kind,
                at: if own_line { line } else { begin },
                own_line,
            });
        }
    }
    out
}

fn child(source: &[char], part: &View, chosen: &[Site]) -> Text {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut declared: Vec<Text> = vec![];
    let mut taken = source.to_vec();
    for site in chosen {
        let name = fresh(&taken, &site.fixed);
        taken.push(' ');
        taken.extend_from_slice(&name);
        taken.push(' ');
        let mut line: Text = vec![];
        if site.own_line {
            let rest = slice(source, site.at, source.len());
            line.extend(rest.iter().copied().take_while(|&c| c == ' ' || c == '\t'));
        }
        line.extend_from_slice(&name);
        line.extend(cs(" = "));
        line.extend_from_slice(&site.fixed);
        line.extend(cs(" + "));
        line.extend_from_slice(&site.literal);
        line.extend(cs(if site.own_line { ";\n" } else { "; " }));
        edits.push((site.at, site.at, line));
        let mut rep = site.varying.clone();
        rep.extend(cs(" + "));
        rep.extend_from_slice(&name);
        edits.push((site.start, site.end, rep));
        let mut d = site.kind.clone();
        d.push(' ');
        d.extend_from_slice(&name);
        d.push(';');
        declared.push(d);
    }
    let at = declaration_end(&part.clean, part);
    let mut probe = slice(source, part.opening, at + 1).to_vec();
    probe.extend(cs("\n    x"));
    let pad: Text = match re(r"\n([ \t]*)\S").search(&probe, 0) {
        Some(m) => probe[m[2].unwrap()..m[3].unwrap()].to_vec(),
        None => cs("    "),
    };
    let mut decls: Text = vec![];
    for d in declared {
        decls.push('\n');
        decls.extend_from_slice(&pad);
        decls.extend(d);
    }
    edits.push((at, at, decls));
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let ss = sites(&part);
    let mut out: Vec<(String, Text)> = ss.iter().take(LIMIT).map(|s| (FAMILY.to_string(), child(source, &part, std::slice::from_ref(s)))).collect();
    if ss.len() > 1 {
        out.push((FAMILY.to_string(), child(source, &part, &ss[..ss.len().min(LIMIT)])));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_invariant_sum_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
