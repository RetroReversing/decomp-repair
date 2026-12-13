//! index_slot_addresses_first.py: take slot addresses before the first load in a run of table lookups.
use super::cs;
use super::csource::{blank, find, find_char, splitlines_keep};
use super::pattern_repairs::{close, finditer, group, py_int, re};
use super::wave10_p_util::{gn, gspan};
use super::wave3_m_util::{find_ch, fullmatch};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "index_slot_addresses_first";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";

fn rstrip_nl(t: &[char]) -> &[char] {
    let mut n = t.len();
    while n > 0 && t[n - 1] == '\n' {
        n -= 1;
    }
    &t[..n]
}

fn line_re() -> Regex {
    re(&format!(r"[ \t]*(?P<target>{IDENT})[ \t]*=(?!=)(?P<value>[^;{{}}\n]*);[ \t]*"))
}

fn lookup_re() -> Regex {
    re(&format!(
        r"(?<![\w.>&])(?P<table>{IDENT})[ \t]*\[[ \t]*(?P<index>{IDENT})[ \t]*\](?![ \t]*(?:\[|\.|->))"
    ))
}

struct Hit {
    start: usize,
    end: usize,
    table: Text,
    index: Text,
}

fn lookup(line: &[char], line_rx: &Regex, bad_rx: &Regex, look_rx: &Regex) -> Option<(Text, Vec<Hit>)> {
    let stmt = fullmatch(&[&cs(&format!(r"[ \t]*(?P<target>{IDENT})[ \t]*=(?!=)(?P<value>[^;{{}}\n]*);[ \t]*"))], 0, line)?;
    let (vs, ve) = gspan(&stmt, line_rx, "value").unwrap();
    if bad_rx.search(&line[vs..ve], 0).is_some() {
        return None;
    }
    let target = gn(line, &stmt, line_rx, "target");
    let hits = finditer(look_rx, line, vs, ve)
        .into_iter()
        .map(|m| Hit {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            table: gn(line, &m, look_rx, "table"),
            index: gn(line, &m, look_rx, "index"),
        })
        .collect();
    Some((target, hits))
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn children(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', span.0, span.1);
    let Some(end) = opening.and_then(|op| close(&clean, op, '{', '}').filter(|&e| e != 0)) else {
        return Some(vec![]);
    };
    let opening = opening.unwrap();
    if clean[opening..end].contains(&'#') || re(r"\b(?:asm|__asm__|volatile)\b").search(&clean[opening..end], 0).is_some() {
        return Some(vec![]);
    }
    let function = &clean[span.0..end];
    let mut max_taken: i128 = -1;
    for m in re(r"\bslot(\d+)\b").find_all(function) {
        let v = py_int(group(function, &m, 1), 10)?;
        if v > max_taken {
            max_taken = v;
        }
    }
    let base = max_taken.checked_add(1)?;
    let lines = splitlines_keep(&clean[opening..end]);
    let mut starts = Vec::with_capacity(lines.len());
    let mut at = opening;
    for line in &lines {
        starts.push(at);
        at += line.len();
    }
    let line_rx = line_re();
    let look_rx = lookup_re();
    let bad_rx = re(&format!(r"\+\+|--|\b(?!sizeof\b){IDENT}\s*\((?!\s*(?:{IDENT}\s*)?\*+\s*\))"));
    let indent_re = re(r"[ \t]*");

    let mut out: Vec<(String, Text)> = Vec::new();
    let mut i = 1usize;
    while i < lines.len() && out.len() < LIMIT {
        let first = lookup(rstrip_nl(lines[i]), &line_rx, &bad_rx, &look_rx);
        let tables: BTreeSet<Text> = match &first {
            Some((_, hits)) => hits.iter().map(|h| h.table.clone()).collect(),
            None => BTreeSet::new(),
        };
        let mut used: Option<(Text, Text, Vec<(usize, Text, Hit)>, usize)> = None;
        for table in tables {
            let tbl_s = st(&table);
            let kind_re = re(&format!(
                r"\b((?:(?:const|struct|union|unsigned|signed)\s+)*{IDENT})\s*\*\s*{tbl_s}\s*(?=[,;)=])"
            ));
            let Some(kind_m) = kind_re.search(function, 0) else { continue };
            let kind = group(function, &kind_m, 1).to_vec();
            let mut run: Vec<(usize, Text, Hit)> = Vec::new();
            let mut j = i;
            while j < lines.len() && run.len() < 4 {
                let found = lookup(rstrip_nl(lines[j]), &line_rx, &bad_rx, &look_rx);
                let Some((target, hits)) = found else { break };
                let mut matching: Vec<Hit> = hits.into_iter().filter(|h| h.table == table).collect();
                if matching.len() != 1 {
                    break;
                }
                run.push((j, target, matching.remove(0)));
                j += 1;
            }
            if run.len() < 2 {
                continue;
            }
            let targets: BTreeSet<Text> = run.iter().map(|(_, t, _)| t.clone()).collect();
            if targets.len() != run.len() {
                continue;
            }
            let mut read: BTreeSet<Text> = run.iter().map(|(_, _, h)| h.index.clone()).collect();
            read.insert(table.clone());
            if !targets.is_disjoint(&read) {
                continue;
            }
            if targets.iter().any(|t| {
                let ts = st(t);
                re(&format!(r"(?&)\s*{ts}\b")).search(function, 0).is_some()
                    || re(&format!(r"\b{IDENT}[ \t*]+{ts}\s*(?=[;,)=\[])|,\s*\*?\s*{ts}\s*(?=[,;])"))
                        .search(function, 0)
                        .is_none()
            }) {
                continue;
            }
            used = Some((table, kind, run, j));
            break;
        }
        let Some((table, kind, run, j)) = used else {
            i += 1;
            continue;
        };
        let ind_m = indent_re.match_at(lines[i], 0).unwrap();
        let indent = st(&lines[i][..ind_m[1].unwrap()]);
        let tbl_s = st(&table);
        let mut middle = Text::new();
        for (n, (_, _, hit)) in run.iter().enumerate() {
            let slot_n = base.checked_add(n as i128)?;
            middle.extend(format!("{indent}slot{slot_n} = &{tbl_s}[{}];\n", st(&hit.index)).chars());
        }
        for (n, (row, _, hit)) in run.iter().enumerate() {
            let slot_n = base.checked_add(n as i128)?;
            let begin = starts[*row];
            middle.extend_from_slice(&source[begin..begin + hit.start]);
            middle.extend(format!("*slot{slot_n}").chars());
            middle.extend_from_slice(&source[begin + hit.end..begin + lines[*row].len()]);
        }
        let mut text = source[..starts[i]].to_vec();
        text.extend_from_slice(&middle);
        text.extend_from_slice(&source[starts[j - 1] + lines[j - 1].len()..]);
        let nl = find_char(&text, '\n', opening);
        if nl < 0 {
            return None;
        }
        let head = (nl as usize) + 1;
        let kind_norm: String = kind
            .split(|&c| py_isspace(c))
            .filter(|w| !w.is_empty())
            .map(st)
            .collect::<Vec<_>>()
            .join(" ");
        let mut decls = Vec::with_capacity(run.len());
        for n in 0..run.len() {
            decls.push(format!("*slot{}", base.checked_add(n as i128)?));
        }
        let decl_line = format!("    {kind_norm} {};\n", decls.join(", "));
        let mut final_text = text[..head].to_vec();
        final_text.extend(decl_line.chars());
        final_text.extend_from_slice(&text[head..]);
        out.push((FAMILY.to_string(), final_text));
        i = j;
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = children(source, name)?;
    if out.len() > 1 {
        let mut every = source.to_vec();
        for _ in 0..LIMIT {
            let child = children(&every, name)?;
            if child.is_empty() {
                break;
            }
            every = child[0].1.clone();
        }
        out.insert(0, (FAMILY.to_string(), every));
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_slot_addresses_first.variants" => Some(
            variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| {
                list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
            }),
        ),
        _ => None,
    }
}
