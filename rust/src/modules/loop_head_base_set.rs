//! loop_head_base_set.py: a local that only holds one global array's address, set as the first statement of the loop that reads it.
//! `Err(())` (the dispatch answers `ni`): a value with no identifier after its cast is removed, where Python raises.
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "loop_head_base_set";
const LIMIT: usize = 6;
type Text = Vec<char>;

fn tx(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    tx(&escape(t))
}

/// `c_scan._close(clean, opening)` with braces: index of the closing brace, -1 if none.
fn brace_close(clean: &[char], opening: usize) -> isize {
    let mut depth = 0;
    for i in opening..clean.len() {
        if clean[i] == '{' {
            depth += 1;
        } else if clean[i] == '}' {
            depth -= 1;
            if depth == 0 {
                return i as isize;
            }
        }
    }
    -1
}

fn value_pattern() -> String {
    format!(r"(?:\(\s*(?:(?:const|unsigned|signed|struct)\s+)*{IDENT}\s*\*+\s*\)\s*)?(?:&\s*)?{IDENT}(?:\s*\[\s*0\s*\])?")
}

fn pointer_rx() -> crate::pyre::Regex {
    re_m(&format!(r"^[ \t]*(?:(?:const|unsigned|signed|struct)\s+)*{IDENT}\s*\*+\s*(?P<name>{IDENT})\s*;"))
}

/// `_loops(part)`: `(start, body {, end)`.
fn loops(part: &View) -> Vec<(usize, usize, usize)> {
    let clean = &part.clean;
    let lrx = re(r"\b(?P<word>while|for|do)\b\s*");
    let gw = lrx.names["word"];
    let brace_rx = re(r"\s*\{");
    let tail_rx = re(r"\s*while\s*(?=\()");
    let mut out = vec![];
    for hit in finditer(&lrx, clean, part.opening + 1, part.end) {
        let word = tx(grp(clean, &hit, gw).unwrap());
        let mut at = hit[1].unwrap();
        if word != "do" {
            if clean.get(at) != Some(&'(') {
                continue;
            }
            match close(clean, at, '(', ')') {
                Some(a) if a > 0 => at = a,
                _ => continue,
            }
        }
        let Some(brace) = brace_rx.match_at(clean, at) else { continue };
        let bopen = brace[1].unwrap() - 1;
        let shut = brace_close(clean, bopen);
        if shut < 0 {
            continue;
        }
        let mut end = shut as usize + 1;
        if word == "do" {
            let Some(tail) = tail_rx.match_at(clean, end) else { continue };
            match close(clean, tail[1].unwrap(), '(', ')') {
                Some(a) if a > 0 => end = a,
                _ => continue,
            }
        }
        out.push((hit[0].unwrap(), bopen, end));
    }
    out
}

/// `_global_address(part, value, locals_)`.
fn global_address(part: &View, value: &[char], locals: &[Text]) -> Result<bool, ()> {
    let stripped = {
        let rx = re(r"^\(.*?\)\s*");
        match rx.search(value, 0) {
            Some(m) => value[m[1].unwrap()..].to_vec(),
            None => value.to_vec(),
        }
    };
    let ids = re(IDENT).find_all(&stripped);
    let Some(last) = ids.last() else { return Err(()) };
    let name = stripped[last[0].unwrap()..last[1].unwrap()].to_vec();
    if locals.contains(&name) {
        return Ok(false);
    }
    if value.contains(&'&') {
        return Ok(true);
    }
    let mut head = part.clean[..part.opening].to_vec();
    head.extend_from_slice(&part.clean[part.end..]);
    let decl = re(&format!(r"\b{}\s*\[[^\]\n]*\]\s*(?:\[[^\]\n]*\]\s*)*;", esc(&name)));
    Ok(decl.search(&head, 0).is_some() || re(r"D_[0-9A-Fa-f]{8}").match_at(&name, 0).is_some())
}

struct Assign {
    span: (usize, usize),
    replacement: Option<Text>,
    value_span: (usize, usize),
    text: Text,
}

/// `_assignments(part, name)`: `None` when one assignment is odd.
fn assignments(part: &View, name: &[char]) -> Option<Vec<Assign>> {
    let clean = &part.clean;
    let n = esc(name);
    let find = re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)"
    ));
    let value_rx = re(&format!(r"{n}\s*=\s*(?P<value>{})\s*(?P<next>[;,)])", value_pattern()));
    let (gv, gn) = (value_rx.names["value"], value_rx.names["next"]);
    let ws = re(r"\s*");
    let mut found = vec![];
    for hit in find.find_all(&clean[..part.end]) {
        let hs = hit[0].unwrap();
        if hs <= part.opening {
            continue;
        }
        let value = value_rx.match_at(clean, hs)?;
        let mut before_end = hs;
        while before_end > 0 && py_isspace(clean[before_end - 1]) {
            before_end -= 1;
        }
        let before = &clean[..before_end];
        let vspan = (value[2 * gv].unwrap(), value[2 * gv + 1].unwrap());
        let text = clean[vspan.0..vspan.1].to_vec();
        let next = clean[value[2 * gn].unwrap()];
        let vend = value[1].unwrap();
        if next == ';' && before.last().map_or(false, |c| "{};".contains(*c)) {
            let mut start = (0..hs).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
            let mut stop = vend;
            if clean[start..hs].iter().all(|&c| py_isspace(c)) && clean.get(stop) == Some(&'\n') {
                stop += 1;
            } else {
                start = hs;
            }
            found.push(Assign { span: (start, stop), replacement: Some(vec![]), value_span: vspan, text });
        } else if next == ',' {
            let stop = vend + ws.match_at(&clean[vend..], 0).unwrap()[1].unwrap();
            found.push(Assign { span: (hs, stop), replacement: Some(vec![]), value_span: vspan, text });
        } else if next == ')' && before.last() == Some(&'(') {
            found.push(Assign { span: (before.len() - 1, vend), replacement: None, value_span: vspan, text });
        } else {
            return None;
        }
    }
    Some(found)
}

fn child(source: &[char], part: &View, name: &[char], lp: (usize, usize, usize), assigned: &[Assign]) -> Text {
    let (start, brace, end) = lp;
    let clean = &part.clean;
    let value = source[assigned[0].value_span.0..assigned[0].value_span.1].to_vec();
    let bare = fullmatch(&[&cs(IDENT)], 0, &value).is_some();
    let reads: Text = if bare {
        value.clone()
    } else {
        let mut o = vec!['('];
        o.extend_from_slice(&value);
        o.push(')');
        o
    };
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for a in assigned {
        edits.push((a.span.0, a.span.1, a.replacement.clone().unwrap_or_else(|| reads.clone())));
    }
    let shut = brace_close(clean, brace);
    for u in re(&format!(r"(?<![\w.>]){}\b", esc(name))).find_all(&clean[..part.end]) {
        let (at, ue) = (u[0].unwrap(), u[1].unwrap());
        let outside = (start <= at && at < brace) || (shut < at as isize && at < end);
        if outside && !assigned.iter().any(|a| a.span.0 <= at && at < a.span.1) {
            edits.push((at, ue, reads.clone()));
        }
    }
    let first = re(r"\s*?\n(?P<indent>[ \t]*)");
    let indent = match first.match_at(clean, brace + 1) {
        Some(m) => clean[m[2].unwrap()..m[3].unwrap()].to_vec(),
        None => cs("    "),
    };
    let mut ins = cs("\n");
    ins.extend(indent);
    ins.extend_from_slice(name);
    ins.extend(cs(" = "));
    ins.extend_from_slice(&value);
    ins.push(';');
    edits.push((brace + 1, brace + 1, ins));
    edit(source, &edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let prx = pointer_rx();
    let gname = prx.names["name"];
    let decls = finditer(&prx, clean, part.opening + 1, part.end);
    let pointers: Vec<Text> = decls.iter().map(|h| grp(clean, h, gname).unwrap().to_vec()).collect();
    let mut locals: Vec<Text> = vec![];
    for p in &pointers {
        if !locals.contains(p) {
            locals.push(p.clone());
        }
    }
    let lps = loops(&part);
    let mut out: Vec<(Text, Text)> = vec![];
    for local in &pointers {
        if address_taken(part.body(), local) {
            continue;
        }
        let Some(assigned) = assignments(&part, local) else { continue };
        if assigned.is_empty() {
            continue;
        }
        let distinct: std::collections::BTreeSet<Text> =
            assigned.iter().map(|a| a.text.iter().filter(|&&c| !py_isspace(c)).copied().collect()).collect();
        if distinct.len() != 1 {
            continue;
        }
        if !global_address(&part, &assigned[0].text, &locals)? {
            continue;
        }
        let declared = decls.iter().find(|h| grp(clean, h, gname).unwrap() == &local[..]).unwrap();
        let mut taken: Vec<(usize, usize)> = assigned.iter().map(|a| a.span).collect();
        taken.push((declared[0].unwrap(), declared[1].unwrap()));
        let uses: Vec<usize> = re(&format!(r"(?<![\w.>]){}\b", esc(local)))
            .find_all(clean)
            .iter()
            .map(|u| u[0].unwrap())
            .filter(|&at| part.opening < at && at < part.end && !taken.iter().any(|&(a, b)| a <= at && at < b))
            .collect();
        if uses.is_empty() {
            continue;
        }
        let holding: Vec<&(usize, usize, usize)> = lps
            .iter()
            .filter(|l| {
                uses.iter().all(|&at| l.0 <= at && at < l.2)
                    && uses.iter().any(|&at| l.1 < at && (at as isize) < brace_close(clean, l.1))
            })
            .collect();
        let Some(lp) = holding.into_iter().max() else { continue };
        let c = child(source, &part, local, *lp, &assigned);
        if c != source {
            out.push((cs(FAMILY), c));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_head_base_set.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
